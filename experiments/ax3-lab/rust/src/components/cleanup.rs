//! Disk maintenance is an allow-list, not a recursive search for extensions.
//! The browser can only return opaque IDs from a fresh inventory. The same
//! writer and configuration locks cover revalidation and the entire removal.
use super::{history, valid_tag, Checked, BIN, CLIENTS, LOCAL, MANIFEST};
use crate::{
    native,
    router::image_update::{self, cleanup_tar as ros},
    storage,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
const BUSY: &str = "Идёт установка или обновление. Повторите поиск позже";
const STALE: &str = "Состав файлов изменился. Повторите поиск";
const BAD: &str = "Проверьте выбранные файлы";
const UPDATES: &str = "/usr/local/lib/uvpnc-updates";
const DATA: &str = "/etc/mihomo";
const COUNT: usize = 512;
const MAX_ENTRIES: usize = 4096;

#[derive(Debug)]
struct Part {
    path: PathBuf,
    key: String,
    bytes: u64,
    dir: bool,
}
#[derive(Debug)]
struct Item {
    key: String,
    kind: &'static str,
    volume: &'static str,
    name: String,
    size: u64,
    parts: Vec<Part>,
    remote: Option<ros::Tar>,
}
#[derive(Default)]
struct Scan {
    items: Vec<Item>,
    skipped: bool,
    router: bool,
    router_free: Option<u64>,
    container_size: Option<u64>,
    protected_backup: Option<Value>,
}
fn number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 24 && s.bytes().all(|c| c.is_ascii_digit())
}
fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|v| v.is_ascii_hexdigit())
}
fn plain(s: &str) -> bool {
    (1..=180).contains(&s.len())
        && s.bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"._+-".contains(&v))
        && !matches!(s, "." | "..")
}
fn digest(data: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn actual_dir(path: &Path) -> bool {
    // Reject links even in fixed parents, e.g. /etc/apk/cache redirected
    // to an administrator-owned offline package repository.
    path.ancestors()
        .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
}
fn part(path: &Path, dir: bool) -> Option<Part> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !(if dir { meta.is_dir() } else { meta.is_file() }) {
        return None;
    }
    #[cfg(unix)]
    let (identity, bytes) = {
        use std::os::unix::fs::MetadataExt;
        if !dir && meta.nlink() != 1 {
            return None;
        }
        let parent = fs::symlink_metadata(path.parent()?).ok()?;
        if parent.dev() != meta.dev() {
            return None;
        }
        (
            format!(
                "{}:{}:{}:{}:{}:{}",
                meta.dev(),
                meta.ino(),
                meta.ctime(),
                meta.ctime_nsec(),
                meta.mtime(),
                meta.mtime_nsec()
            ),
            meta.blocks().saturating_mul(512),
        )
    };
    #[cfg(not(unix))]
    let (identity, bytes) = (format!("{:?}", meta.modified().ok()?), meta.len());
    Some(Part {
        key: digest(format!(
            "{}|{}|{}|{identity}",
            path.to_str()?,
            meta.len(),
            dir
        )),
        bytes,
        path: path.into(),
        dir,
    })
}
impl Item {
    fn local(kind: &'static str, volume: &'static str, path: &Path, parts: Vec<Part>) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let size = parts.iter().map(|p| p.bytes).sum();
        let key = digest(format!("{kind}|{volume}|{:?}", parts));
        Self {
            key,
            kind,
            name,
            volume,
            size,
            parts,
            remote: None,
        }
    }
    fn remote(file: ros::Tar) -> Self {
        Self {
            key: digest(format!("{file:?}")),
            volume: "router",
            kind: "tar",
            name: file.path.clone(),
            size: file.bytes,
            parts: vec![],
            remote: Some(file),
        }
    }
    fn valid(&self) -> bool {
        self.parts.iter().all(|p| {
            p.path.parent().is_some_and(actual_dir)
                && part(&p.path, p.dir).is_some_and(|v| v.key == p.key)
        })
    }
    fn remove(&self) -> Checked<()> {
        if let Some(tar) = &self.remote {
            return tar.remove();
        }
        if !self.valid() {
            return Err(STALE);
        }
        for p in &self.parts {
            if !p.dir && part(&p.path, false).is_none_or(|m| m.key != p.key) {
                return Err(STALE);
            }
            remove_entry(p)?;
        }
        Ok(())
    }
    fn view(&self) -> Value {
        let at = self
            .parts
            .last()
            .and_then(|part| fs::symlink_metadata(&part.path).ok())
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        json!({"id":self.key,"name":self.name,"kind":self.kind,"at":at,"volume":self.volume,"bytes":self.size,
            "selected":matches!(self.kind,"apk"|"temporary"|"orphan"|"tar")})
    }
}
#[cfg(target_os = "linux")]
fn remove_entry(p: &Part) -> Checked<()> {
    use std::{
        ffi::CString,
        os::fd::{AsRawFd, FromRawFd},
        os::unix::ffi::OsStrExt,
    };
    // Keep parent directory descriptors pinned through unlinkat. Walk one
    // component at a time, never through symlinks or browser-supplied paths.
    let mut dir = fs::File::open("/").map_err(|_| STALE)?;
    let parent = p.path.parent().ok_or(STALE)?;
    if !parent.is_absolute() {
        return Err(STALE);
    }
    for comp in parent.components() {
        if comp == std::path::Component::RootDir {
            continue;
        }
        let std::path::Component::Normal(leaf) = comp else {
            return Err(STALE);
        };
        let name = CString::new(leaf.as_bytes()).map_err(|_| STALE)?;
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_RDONLY,
            )
        };
        if fd < 0 {
            return Err(STALE);
        }
        dir = unsafe { fs::File::from_raw_fd(fd) };
    }
    let leaf = p.path.file_name().ok_or(STALE)?;
    let name = CString::new(leaf.as_bytes()).map_err(|_| STALE)?;
    use std::os::unix::fs::MetadataExt;
    let actual = dir.metadata().map_err(|_| STALE)?;
    let expected = fs::symlink_metadata(parent).map_err(|_| STALE)?;
    if !expected.is_dir() || actual.ino() != expected.ino() || actual.dev() != expected.dev() {
        return Err(STALE);
    }
    if !p.dir && part(&p.path, false).is_none_or(|m| m.key != p.key) {
        return Err(STALE);
    }
    // AT_REMOVEDIR succeeds only for an empty directory.
    let flags = if p.dir { libc::AT_REMOVEDIR } else { 0 };
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), flags) } != 0 {
        return Err("Не удалось удалить файл");
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn remove_entry(p: &Part) -> Checked<()> {
    (if p.dir {
        fs::remove_dir(&p.path)
    } else {
        fs::remove_file(&p.path)
    })
    .map_err(|_| STALE)
}

fn apk(name: &str) -> bool {
    if !plain(name) {
        return false;
    }
    if name.ends_with(".apk") {
        return true;
    }
    let Some(rest) = name.strip_prefix("APKINDEX.") else {
        return false;
    };
    [".tar.gz", ".adb"].iter().any(|tail| {
        rest.strip_suffix(tail)
            .is_some_and(|hash| !hash.is_empty() && hash.bytes().all(|v| v.is_ascii_hexdigit()))
    })
}
fn release(name: &str) -> bool {
    if !plain(name) {
        return false;
    }
    for arch in ["arm64", "armv7", "amd64", "386"] {
        if super::files_for("xray", "v1", arch)
            .iter()
            .any(|v| v == name)
        {
            return true;
        }
        for v in name.split('-') {
            let version = v.strip_suffix(".gz").unwrap_or(v);
            if valid_tag(version)
                && ["mihomo", "sing-box"].iter().any(|client| {
                    super::files_for(client, version, arch)
                        .iter()
                        .any(|v| v == name)
                })
            {
                return true;
            }
        }
    }
    false
}
fn temp(name: &str) -> bool {
    matches!(name, "result.writing" | "transaction.writing")
        || ["panel", "mihomo"].iter().any(|c| {
            name.strip_prefix(c).is_some_and(|tail| {
                matches!(
                    tail,
                    ".github-tmp" | ".next.sha256.writing" | ".previous.sha256.writing"
                )
            })
        })
}
fn stage(name: &str) -> bool {
    name.strip_prefix(".uvpnc-stage-")
        .and_then(|v| v.split_once('-'))
        .is_some_and(|(pid, t)| number(pid) && number(t))
}
fn held(name: &str) -> Option<&str> {
    let (kind, id) = name.strip_prefix("held-")?.rsplit_once('-')?;
    (matches!(kind, "panel" | "mihomo") && number(id)).then_some(kind)
}
fn orphan(name: &str, manifest: &Value) -> bool {
    CLIENTS.iter().any(|client| {
        let Some(hash) = name
            .strip_prefix(&format!(".uvpnc-{client}-"))
            .and_then(|s| s.strip_suffix(".previous"))
        else {
            return false;
        };
        let row = &manifest[client];
        let Some(previous) = row["previous_digest"].as_str() else {
            return false;
        };
        // A missing or malformed manifest is not evidence that a file is unused.
        history::path(Path::new(BIN), client, hash).is_some()
            && row["digest"]
                .as_str()
                .is_some_and(|s| hex(s, 64) && hash != s)
            && (previous.is_empty() || hex(previous, 64))
            && previous != hash
    })
}
fn snapshot(name: &str) -> bool {
    let Some((kind, hash)) = name
        .strip_prefix(".uvpnc-before-")
        .and_then(|s| s.rsplit_once('-'))
    else {
        return false;
    };
    matches!(
        kind,
        "wizard"
            | "speed"
            | "cf"
            | "hist"
            | "site"
            | "colo"
            | "cleanup"
            | "recovery"
            | "rollback-diag"
            | "import"
    ) && hex(hash, 12)
}
fn snapshot_member(s: &str) -> bool {
    matches!(
        s,
        ".panel-users.json"
            | ".quick-setup-pending"
            | "active.json"
            | "catalog.json"
            | "core.pid"
            | "run.json"
            | "traffic.json"
            | "speed-history.json"
            | "uvpnc-lab"
            | "mihomo"
            | ".subscription-hwid"
            | "panel.previous"
            | "panel.previous.sha256"
            | "mihomo.previous"
            | "mihomo.previous.sha256"
    )
}
fn bundle(
    path: &Path,
    kind: &'static str,
    volume: &'static str,
    allow: impl Fn(&str) -> bool,
) -> Option<Item> {
    if !actual_dir(path) {
        return None;
    }
    let directory = part(path, true)?;
    let mut entries = vec![];
    for child in fs::read_dir(path).ok()? {
        let child = child.ok()?;
        let name = child.file_name();
        if !allow(name.to_str()?) || entries.len() >= 24 {
            return None;
        }
        entries.push(part(&child.path(), false)?);
    }
    if kind == "backup"
        && ![
            "core.pid",
            "active.json",
            "catalog.json",
            "run.json",
            "uvpnc-lab",
        ]
        .iter()
        .all(|n| entries.iter().any(|e| e.path.ends_with(n)))
    {
        return None;
    }
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    entries.push(directory);
    Some(Item::local(kind, volume, path, entries))
}
impl Scan {
    fn add(&mut self, row: Item) {
        if self.items.len() < COUNT {
            self.items.push(row)
        } else {
            self.skipped = true
        }
    }
    fn dir(&mut self, path: &Path, mut visit: impl FnMut(&mut Self, &str, &Path)) {
        if !actual_dir(path) {
            if fs::symlink_metadata(path).is_ok_and(|m| !m.is_symlink()) {
                self.skipped = true
            }
            return;
        }
        let Ok(all) = fs::read_dir(path) else {
            self.skipped = true;
            return;
        };
        for (i, d) in all.enumerate() {
            if i >= MAX_ENTRIES {
                self.skipped = true;
                break;
            }
            let Ok(d) = d else {
                self.skipped = true;
                continue;
            };
            let file = d.file_name();
            if let Some(n) = file.to_str().filter(|n| plain(n)) {
                visit(self, n, &d.path())
            }
        }
    }
    fn file(&mut self, path: &Path, kind: &'static str, volume: &'static str) {
        if let Some(p) = part(path, false) {
            self.add(Item::local(kind, volume, path, vec![p]))
        }
    }
    fn collect(&mut self, root: &Path) {
        let dir = |v: &str| root.join(v.trim_start_matches('/'));
        let manifest = native::read(dir(MANIFEST).to_str().unwrap_or("")).unwrap_or(Value::Null);
        for name in ["/var/cache/apk", "/etc/apk/cache"] {
            self.dir(&dir(name), |s, n, p| {
                if apk(n) {
                    s.file(p, "apk", "root")
                }
            });
        }
        self.dir(&dir(UPDATES), |s, n, p| {
            if temp(n) {
                s.file(p, "temporary", "root")
            } else if let Some(component) = held(n) {
                if let Some(row) = bundle(p, "held", "root", |v| {
                    v == format!("{component}.next") || v == format!("{component}.next.sha256")
                }) {
                    s.add(row)
                }
            }
        });
        self.dir(&dir(BIN), |s, n, p| {
            if stage(n) {
                if let Some(row) = bundle(p, "temporary", "root", |f| {
                    matches!(f, "binary" | "release")
                }) {
                    s.add(row)
                }
            } else if orphan(n, &manifest) {
                s.file(p, "orphan", "root")
            }
        });
        self.dir(&dir(LOCAL), |s, n, p| {
            if !release(n) {
                return;
            }
            if CLIENTS
                .iter()
                .any(|c| manifest[c]["previous"]["asset"] == n)
            {
                return;
            }
            s.file(p, "archive", "data")
        });
        self.backups(&dir(DATA));
    }
    fn backups(&mut self, root: &Path) {
        let mut dirs = vec![];
        self.dir(root, |_, n, p| {
            if snapshot(n) {
                if let Ok(meta) = fs::symlink_metadata(p) {
                    if meta.is_dir() {
                        dirs.push((meta.modified().ok(), p.to_path_buf()))
                    }
                }
            }
        });
        if self.skipped || dirs.iter().any(|(t, _)| t.is_none()) {
            return;
        }
        // A partial, newer snapshot must not make the last complete copy
        // eligible. With equal timestamps, keep every newest snapshot.
        let mut complete = dirs
            .into_iter()
            .filter_map(|(time, path)| {
                Some((time?, bundle(&path, "backup", "data", snapshot_member)?))
            })
            .collect::<Vec<_>>();
        complete.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        let Some((newest, first)) = complete.first() else {
            return;
        };
        let latest = *newest;
        self.protected_backup = Some(first.view());
        for (time, row) in complete {
            if time < latest {
                self.add(row)
            }
        }
    }
    fn check() -> Checked<()> {
        super::check_exclusive()?;
        if super::component_busy()
            || crate::queue::busy()
            || image_update::busy()
            || crate::veth::moving()
            || crate::router::recovery::pending()
            || Path::new(UPDATES).join("transaction").exists()
        {
            return Err(BUSY);
        }
        Ok(())
    }
    fn scan() -> Self {
        let mut found = Self::default();
        found.collect(Path::new("/"));
        if crate::router::configured() {
            if let Ok(ros) = ros::scan() {
                found.router = true;
                found.router_free = Some(ros.free);
                found.container_size = Some(ros.size);
                for f in ros.files {
                    found.add(Item::remote(f))
                }
            }
        }
        found
            .items
            .sort_by(|a, b| (&a.kind, &a.name).cmp(&(&b.kind, &b.name)));
        found
    }
    fn report(&self) -> Value {
        json!({"ok":true,"router":self.router,"partial":self.skipped,
            "protected_backup":self.protected_backup,
            "items":self.items.iter().map(Item::view).collect::<Vec<_>>(),
            "space":space(self)})
    }
}
fn space(scan: &Scan) -> Value {
    json!({"root":storage::available(storage::Target::Apk).ok(),"data":storage::available(storage::Target::Data).ok(),
        "router":scan.router_free,"container":scan.container_size})
}
fn selection(scan: &Scan, args: &Value) -> Checked<Vec<usize>> {
    if args["confirm"] != true
        || args
            .as_object()
            .is_none_or(|o| o.keys().any(|k| !matches!(k.as_str(), "ids" | "confirm")))
    {
        return Err(BAD);
    }
    let ids = args["ids"]
        .as_array()
        .filter(|ids| !ids.is_empty() && ids.len() <= COUNT)
        .ok_or(BAD)?;
    let keys = scan
        .items
        .iter()
        .enumerate()
        .map(|(i, f)| (f.key.as_str(), i))
        .collect::<BTreeMap<_, _>>();
    let mut seen = BTreeSet::new();
    let mut picked = vec![];
    for id in ids {
        let id = id.as_str().filter(|v| hex(v, 64)).ok_or(BAD)?;
        let Some(&i) = keys.get(id) else {
            return Err(STALE);
        };
        if !seen.insert(i) {
            return Err(BAD);
        }
        if !scan.items[i].valid() {
            return Err(STALE);
        }
        picked.push(i);
    }
    Ok(picked)
}
pub(super) fn run(action: &str, args: &Value) -> Checked<Value> {
    let _change = native::CHANGE.try_lock().map_err(|_| BUSY)?;
    Scan::check()?;
    let _writer = storage::writer()?;
    let scan = Scan::scan();
    if action == "cleanup_scan" {
        return Ok(scan.report());
    }
    let picked = selection(&scan, args)?;
    let before = space(&scan);
    let mut removed = 0;
    let mut bytes = 0u64;
    let mut failed = vec![];
    for i in picked {
        let item = &scan.items[i];
        if Scan::check().and_then(|_| item.remove()).is_ok() {
            removed += 1;
            bytes += item.size;
        } else {
            failed.push(item.name.clone())
        }
    }
    let mut report = Scan::scan().report();
    report["result"] = json!({"removed":removed,"bytes":bytes,"failed":failed,"before":before});
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!(
                "uvpnc-maint-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&d).unwrap();
            Self(d)
        }
        fn make(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, b"fixture").unwrap();
            p
        }
        fn scan(&self) -> Scan {
            let mut inv = Scan::default();
            inv.collect(&self.0);
            inv
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn exact_names_and_snapshots_only() {
        let d = Dir::new();
        let protected = [
            "etc/mihomo/native/active.json",
            "etc/mihomo/native/releases/secret.tar",
            "etc/mihomo/root.tar",
            "usr/local/lib/uvpnc-updates/mihomo.next",
            "usr/local/lib/uvpnc-updates/panel.previous",
            "usr/local/lib/uvpnc-updates/panel.rescue",
            "usr/local/lib/uvpnc-updates/transaction",
            "usr/local/bin/.uvpnc-stage-12-47/old",
            "usr/local/bin/.uvpnc-stage-12-47/binary",
            "usr/local/bin/xray",
            "usr/local/bin/uvpnc-lab",
            "var/cache/apk/test.npk",
            "etc/mihomo/native/speed-history.json",
            "etc/mihomo/native/geo/domain-x.mrs",
            "etc/mihomo/.uvpnc-before-test-faa342a9ddef/active.json",
        ];
        for name in protected {
            d.make(name);
        }
        for name in [
            "usr/local/lib/uvpnc-updates/panel.github-tmp",
            "usr/local/bin/.uvpnc-stage-12-48/binary",
            "var/cache/apk/busybox-1.0.apk",
            "var/cache/apk/APKINDEX.abb0bca1.tar.gz",
            "etc/mihomo/native/releases/Xray-linux-arm64-v8a.zip",
            "etc/mihomo/native/releases/sing-box-1.12.3-linux-arm64-musl.tar.gz",
            "usr/local/lib/uvpnc-updates/held-panel-123/panel.next",
        ] {
            d.make(name);
        }
        let scan = d.scan();
        assert_eq!(scan.items.len(), 7);
        let ids = scan.items.iter().map(|r| &r.key).collect::<Vec<_>>();
        let args = json!({"confirm":true,"ids":ids});
        for i in selection(&scan, &args).unwrap() {
            scan.items[i].remove().unwrap();
        }
        assert!(d.scan().items.is_empty());
        for name in protected {
            assert!(d.0.join(name).exists(), "{name}")
        }
    }
    #[test]
    fn rejects_paths_duplicates_no_confirm_and_changed_files() {
        let d = Dir::new();
        let path = d.make("var/cache/apk/demo.apk");
        let scan = d.scan();
        let id = &scan.items[0].key;
        for args in [
            json!({"confirm":true,"ids":[id,id]}),
            json!({"ids":[id]}),
            json!({"confirm":true,"path":path,"ids":[id]}),
            json!({"confirm":true,"ids":["../../file"]}),
        ] {
            assert!(selection(&scan, &args).is_err());
        }
        fs::write(&path, "different contents").unwrap();
        assert!(selection(&d.scan(), &json!({"confirm":true,"ids":[id]})).is_err());
        assert!(scan.items[0].remove().is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "different contents");
    }
    #[test]
    fn protects_linked_rollback_and_untracked_files() {
        let d = Dir::new();
        let current = "a".repeat(64);
        let backup = "b".repeat(64);
        let unused = "c".repeat(64);
        for hash in [&current, &backup, &unused] {
            d.make(&format!("usr/local/bin/.uvpnc-xray-{hash}.previous"));
        }
        assert!(d.scan().items.is_empty());
        let meta = d.make(MANIFEST.trim_start_matches('/'));
        fs::write(
            meta,
            json!({"xray":{"digest":current,"previous_digest":backup}}).to_string(),
        )
        .unwrap();
        let rows = d.scan().items;
        assert_eq!(rows.len(), 1);
        assert!(rows[0].name.contains(&unused))
    }
    #[cfg(unix)]
    #[test]
    fn refuses_links_and_parent_substitution() {
        use std::os::unix::fs::symlink;
        let d = Dir::new();
        let real = d.make("other/x.apk");
        let path = d.make("var/cache/apk/x.apk");
        let scan = d.scan();
        fs::rename(path.parent().unwrap(), d.0.join("saved")).unwrap();
        symlink(d.0.join("other"), path.parent().unwrap()).unwrap();
        assert!(scan.items[0].remove().is_err());
        assert!(d.scan().items.is_empty());
        assert!(real.exists());
        fs::remove_file(path.parent().unwrap()).unwrap();
        fs::create_dir(path.parent().unwrap()).unwrap();
        symlink(&real, &path).unwrap();
        fs::hard_link(&real, path.with_file_name("link.apk")).unwrap();
        assert!(d.scan().items.is_empty());
    }
    #[test]
    fn newest_private_backup_survives() {
        assert!(snapshot(".uvpnc-before-recovery-421a096cb89b"));
        assert!(!snapshot(".uvpnc-before-recovery-manual"));
        let d = Dir::new();
        for (i, key) in ["111111111111", "222222222222", "333333333333"]
            .iter()
            .enumerate()
        {
            let relative = format!("etc/mihomo/.uvpnc-before-colo-{key}");
            for name in [
                "active.json",
                "catalog.json",
                "core.pid",
                "run.json",
                "uvpnc-lab",
            ] {
                d.make(&format!("{relative}/{name}"));
            }
            if i == 0 {
                d.make(&format!("{relative}/unknown"));
            }
            #[cfg(unix)]
            fs::File::open(d.0.join(relative))
                .unwrap()
                .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(i as u64 + 1))
                .unwrap();
        }
        let rows = d.scan().items;
        #[cfg(unix)]
        {
            assert_eq!(rows.len(), 1);
            assert!(rows[0].name.ends_with("222222222222"));
        }
        assert!(rows
            .iter()
            .all(|v| v.kind == "backup" && !v.name.ends_with("111111111111")));
    }
}

#[cfg(all(test, target_arch = "aarch64"))]
#[test]
#[ignore = "opt-in storage smoke test, only files created by the lab harness"]
fn ax3_disk() {
    assert_eq!(
        std::env::var("UVPNC_LAB_CHECK").as_deref(),
        Ok("cleanup-only-fixture")
    );
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let dir = super::Stage::new().unwrap();
    let staged = dir.0.join("binary");
    fs::write(&staged, vec![42u8; 2 * 1048576]).unwrap();
    let snapshot = || run("cleanup_scan", &json!({})).unwrap();
    let before = snapshot();
    let rows = before["items"].as_array().unwrap();
    let stage_name = dir.0.file_name().unwrap().to_str().unwrap();
    let test_tar = "usb1-part1/universal-vpn/uvpnc-0.9876b-ax3-redirect-arm64.tar";
    let to_remove = rows
        .iter()
        .filter(|v| v["name"] == stage_name || (v["name"] == test_tar && v["bytes"] == 1048576))
        .map(|v| v["id"].clone())
        .collect::<Vec<_>>();
    println!(
        "router={} items={} temp={} tar={} backup={}",
        before["router"],
        rows.len(),
        to_remove.len(),
        rows.iter().filter(|v| v["kind"] == "tar").count(),
        rows.iter().filter(|v| v["kind"] == "backup").count()
    );
    assert_eq!(to_remove.len(), 2);
    let args = json!({"confirm":true,"ids":to_remove});
    let after = run("cleanup_apply", &args).unwrap();
    println!(
        "{} free before={} after={}",
        after["result"], before["space"]["root"], after["space"]["root"]
    );
    assert_eq!(after["result"]["removed"], 2);
    assert!(!staged.exists());
    assert_eq!(after["items"].as_array().unwrap().len() + 2, rows.len());
    assert!(run("cleanup_apply", &args).is_err());
}
