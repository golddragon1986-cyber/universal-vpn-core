//! Offline updates for privately built ARM binaries. Only the container
//! administrator can stage executables and digests, never the HTTP client.
use crate::storage::low;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

type Checked<T> = Result<T, &'static str>;
const DIR: &str = "/usr/local/lib/uvpnc-updates";
const REQUEST: &str = "/run/uvpnc-update.json";
#[cfg(target_os = "linux")]
const WATCH: &str = "/run/uvpnc-watch";
const READY: &str = "/run/uvpnc-ready";
const PANEL: &str = "/usr/local/bin/uvpnc-lab";
const CORE: &str = "/mihomo";
const IO: &str = "Ошибка файлов обновления";
const BAD: &str = "Сборка отсутствует или не прошла проверку SHA-256";
const BUSY: &str = "Дождитесь завершения текущей операции";
const ABI: &str = "UVPNC-AX3-SUPERVISOR-1";
pub(crate) const REDIRECT_ABI: &str = "UVPNC-AX3-SUPERVISOR-1+REDIRECT-1";
pub(crate) mod github;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Panel,
    Mihomo,
}
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Mihomo => "mihomo",
        }
    }
    fn live(self) -> &'static Path {
        Path::new(match self {
            Self::Panel => PANEL,
            Self::Mihomo => CORE,
        })
    }
    fn slot(self, suffix: &str) -> PathBuf {
        Path::new(DIR).join(format!("{}.{}", self.name(), suffix))
    }
}
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Job {
    component: Kind,
    rollback: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ram: bool,
    current: String,
    digest: String,
}
impl Job {
    fn input(&self) -> PathBuf {
        if self.ram {
            return ram_slot(self.component, "next");
        }
        self.component
            .slot(if self.rollback { "previous" } else { "next" })
    }
    fn verify(&self) -> Checked<()> {
        if self.ram {
            if self.rollback {
                return Err(BAD);
            }
            low::dir(0)?;
        }
        if self.current == self.digest
            || !valid(&self.current)
            || !valid(&self.digest)
            || digest(self.component.live())? != self.current
            || manifest(&self.input())? != self.digest
            || digest(&self.input())? != self.digest
        {
            return Err(BAD);
        }
        crate::components::check_elf(&self.input())?;
        Ok(())
    }
}
const RESTART_RAM: &str =
    "Для обновления через RAM-диск перезапустите контейнер с новым супервизором";
fn ram_capable() -> bool {
    supervised() && std::env::var("UVPNC_WATCH_RAM").as_deref() == Ok("1")
}
fn ram_slot(kind: Kind, suffix: &str) -> PathBuf {
    Path::new(low::DIR).join(format!("{}.{suffix}", kind.name()))
}
fn valid(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}
fn regular(p: &Path, max: u64) -> Checked<fs::Metadata> {
    let m = fs::symlink_metadata(p).map_err(|_| BAD)?;
    if !m.is_file() || m.len() > max || m.len() == 0 {
        return Err(BAD);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o022 != 0 {
            return Err(BAD);
        }
    }
    Ok(m)
}
fn digest(p: &Path) -> Checked<String> {
    regular(p, 160 * 1024 * 1024)?;
    let mut f = File::open(p).map_err(|_| BAD)?;
    let mut buf = [0u8; 32 * 1024];
    let mut hash = Sha256::new();
    loop {
        let n = f.read(&mut buf).map_err(|_| BAD)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
fn suffix(p: &Path, ext: &str) -> PathBuf {
    let mut name = p.as_os_str().to_owned();
    name.push(".");
    name.push(ext);
    name.into()
}
fn manifest(p: &Path) -> Checked<String> {
    let path = suffix(p, "sha256");
    regular(&path, 128)?;
    let expected = fs::read_to_string(path).map_err(|_| BAD)?.trim().to_owned();
    if !valid(&expected) {
        return Err(BAD);
    }
    Ok(expected)
}
#[cfg(target_os = "linux")]
fn read_job(p: &Path) -> Checked<Job> {
    regular(p, 1024)?;
    serde_json::from_slice(&fs::read(p).map_err(|_| IO)?).map_err(|_| IO)
}
fn write(p: &Path, bytes: &[u8]) -> Checked<()> {
    use std::io::Write;
    let tmp = suffix(p, "writing");
    let _ = fs::remove_file(&tmp);
    let mut f = File::create_new(&tmp).map_err(|_| IO)?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| IO)?;
    drop(f);
    fs::rename(&tmp, p).map_err(|_| IO)?;
    sync_dir(p)
}
fn sync_dir(p: &Path) -> Checked<()> {
    #[cfg(unix)]
    File::open(p.parent().ok_or(IO)?)
        .and_then(|d| d.sync_all())
        .map_err(|_| IO)?;
    #[cfg(not(unix))]
    let _ = p;
    Ok(())
}
// Use a hard link on the same filesystem. The live path is never absent.
#[cfg(any(target_os = "linux", test))]
fn replace(src: &Path, dst: &Path) -> Checked<()> {
    let stage = suffix(dst, "replacing");
    let _ = fs::remove_file(&stage);
    fs::hard_link(src, &stage)
        .and_then(|_| fs::rename(&stage, dst))
        .map_err(|_| IO)?;
    let _ = fs::remove_file(stage);
    sync_dir(dst)
}
fn journal() -> PathBuf {
    Path::new(DIR).join("transaction")
}
#[cfg(target_os = "linux")]
fn record(job: &Job, result: &str) -> Checked<()> {
    let event = json!({"component":job.component,"rollback":job.rollback,"digest":job.digest,"result":result,"ram":job.ram});
    write(&Path::new(DIR).join("result"), event.to_string().as_bytes())
}
#[cfg(target_os = "linux")]
fn complete(job: &Job, healthy: bool) -> Checked<()> {
    let kind = job.component;
    let rescue = kind.slot("rescue");
    if digest(&rescue)? != job.current {
        return Err(BAD);
    }
    if healthy {
        let prev = kind.slot("previous");
        replace(&rescue, &prev)?;
        write(&suffix(&prev, "sha256"), job.current.as_bytes())?;
    } else {
        replace(&rescue, kind.live())?;
    }
    record(job, if healthy { "ready" } else { "recovered" })?;
    fs::remove_file(journal()).map_err(|_| IO)?;
    sync_dir(&journal())?;
    let _ = fs::remove_file(rescue);
    if healthy && !job.rollback && digest(&job.input()).as_ref() == Ok(&job.digest) {
        let _ = fs::remove_file(job.input());
        let _ = fs::remove_file(suffix(&job.input(), "sha256"));
    }
    Ok(())
}
pub(crate) fn pending() -> bool {
    Path::new(REQUEST).exists() || journal().exists()
}
fn supervised() -> bool {
    #[cfg(target_os = "linux")]
    if let Ok(pid) = fs::read_to_string(WATCH) {
        return pid.parse::<u32>().ok() == Some(unsafe { libc::getppid() } as u32);
    }
    false
}
pub(crate) fn ready() {
    if supervised() {
        let _ = fs::write(READY, std::process::id().to_string());
    }
}
fn info(kind: Kind) -> Value {
    // Hash only on entry or after a replacement. SHA-256 of both files is also
    // recalculated by the supervisor just before switching.
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<
        Mutex<std::collections::HashMap<&'static str, (std::time::SystemTime, u64, String)>>,
    > = OnceLock::new();
    let current = (|| {
        let m = regular(kind.live(), 160 * 1024 * 1024).ok()?;
        let time = m.modified().ok()?;
        let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
        if let Some((t, n, hash)) = cache.get(kind.name()) {
            if (*t, *n) == (time, m.len()) {
                return Some(hash.clone());
            }
        }
        let hash = digest(kind.live()).ok()?;
        cache.insert(kind.name(), (time, m.len(), hash.clone()));
        Some(hash)
    })();
    let mut row = json!({"component":kind,"current":current});
    for label in ["next", "previous"] {
        let mut path = kind.slot(label);
        let mut memory = false;
        if label == "next"
            && !path.exists()
            && ram_capable()
            && ram_slot(kind, label).exists()
            && low::dir(0).is_ok()
        {
            path = ram_slot(kind, label);
            memory = true;
        }
        if let Ok(hash) = manifest(&path) {
            if path.is_file() && current.as_ref() != Some(&hash) {
                row[label] = hash.into();
                if memory {
                    row["next_ram"] = true.into();
                }
            }
        }
    }
    row
}
fn can_restart() -> bool {
    supervised() && std::env::var("UVPNC_WATCH_RESTART").as_deref() == Ok("1")
}

fn restart_request(args: &Value) -> Checked<Value> {
    if *args != json!({"component":"mihomo"}) {
        return Err("Для перезапуска выберите Mihomo");
    }
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| IO)?
        .as_nanos()
        .to_string();
    Ok(json!({"restart":id}))
}

// Keep the request format compatible with the supervisor already running as PID 1.
// Its result file is atomically replaced, even on a retry of the same digest.
pub(crate) fn result_path() -> PathBuf {
    Path::new(DIR).join("result")
}

fn submit(log: &mut Option<crate::system::Ticket>, request: &Value) -> Checked<()> {
    let bytes = serde_json::to_vec(request).map_err(|_| IO)?;
    crate::native::snapshot_run()?;
    crate::system::supervised::publish(log, request, || write(Path::new(REQUEST), &bytes))
}

pub(crate) fn run(
    action: &str,
    args: &Value,
    log: &mut Option<crate::system::Ticket>,
) -> Checked<Value> {
    if action == "versions" { return github::list(args); }
    if action == "preview" { return github::preview(args); }
    if action == "status" {
        let result = fs::read(result_path())
            .ok()
            .and_then(|v| serde_json::from_slice::<Value>(&v).ok());
        return Ok(
            json!({"ok":true,"supervised":supervised(),"can_restart":can_restart(),"ram_updates":ram_capable(),"disk_budget":crate::storage::Target::Upgrade.check(0).unwrap_or(0),"busy":pending(),
                   "transfer":crate::components::progress_report(),
                   "result":result,"items":[info(Kind::Panel),info(Kind::Mihomo)]}),
        );
    }
    if !matches!(action, "install" | "rollback" | "restart" | "github") {
        return Err("Нет такой операции обновления");
    }
    if !supervised() {
        return Err("Обновите программу запуска контейнера");
    }
    let _guard = crate::native::CHANGE.try_lock().map_err(|_| BUSY)?;
    if pending()
        || crate::system::packages_busy()
        || crate::components::component_busy()
        || crate::queue::busy()
    {
        return Err(BUSY);
    }
    if action == "github" {
        return github::install(args, log);
    }
    if action == "restart" {
        if !can_restart() {
            return Err("Сначала перезапустите контейнер с обновлённым супервизором");
        }
        let request = restart_request(args)?;
        submit(log, &request)?;
        return Ok(json!({"ok":true,"request":request["restart"]}));
    }
    if args.get("ram").is_some() {
        return Err(BAD);
    }
    let mut job: Job = serde_json::from_value(args.clone()).map_err(|_| BAD)?;
    if !job.rollback
        && !job.input().try_exists().map_err(|_| BAD)?
        && ram_slot(job.component, "next").is_file()
    {
        if !ram_capable() {
            return Err(RESTART_RAM);
        }
        job.ram = true;
    }
    if job.rollback != (action == "rollback") {
        return Err(BAD);
    }
    job.verify()?;
    if job.ram {
        let bytes = regular(&job.input(), 160 * crate::storage::MIB)?.len();
        low::space(crate::storage::Target::Upgrade, job.component.live(), bytes)?;
    } else if !job.rollback {
        crate::storage::Target::Upgrade.check(0)?;
    }
    submit(log, &serde_json::to_value(&job).map_err(|_| IO)?)?;
    Ok(json!({"ok":true,"message":"Сборка проверена. Ожидается перезапуск"}))
}
#[cfg(target_os = "linux")]
mod watch;
#[cfg(target_os = "linux")]
pub(crate) use watch::supervise;

#[cfg(any(target_os = "linux", test))]
fn compatible(k: Kind, s: &str) -> bool {
    match k {
        Kind::Panel => {
            s == if crate::tcp_ingress::enabled() {
                REDIRECT_ABI
            } else {
                ABI
            }
        }
        Kind::Mihomo => {
            s.starts_with("Mihomo Meta ")
                && s.split_ascii_whitespace()
                    .skip_while(|v| *v != "linux")
                    .nth(1)
                    == Some(crate::components::GOARCH)
                && s.contains("uvpnc-accounting-dns-v1")
        }
    }
}
pub(crate) fn abi() -> &'static str {
    ABI
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_job_has_no_ram_flag_and_ram_input_cannot_be_a_rollback() {
        let old = json!({"component":"panel","rollback":false,"current":"old","digest":"new"});
        let mut job: Job = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&job).unwrap(), old);
        assert!(job.input().starts_with(DIR));
        job.ram = true;
        assert!(job.input().starts_with(low::DIR));
        job.rollback = true;
        assert_eq!(job.verify(), Err(BAD));
    }
    #[test]
    fn restart_targets_only_installed_core() {
        let a = restart_request(&json!({"component":"mihomo"})).unwrap();
        assert!(a["restart"].as_str().unwrap().parse::<u128>().is_ok());
        assert!(serde_json::from_value::<Job>(a).is_err());
        assert!(restart_request(&json!({"component":"panel"})).is_err());
        assert!(restart_request(&json!({"component":"mihomo","digest":"test"})).is_err());
    }
    #[test]
    fn patch_is_required() {
        for arch in ["arm", "arm64", "amd64", "386", "arm64-extra"] {
            let version = format!("Mihomo Meta v1.19.35 linux {arch} with go1.26");
            assert!(!compatible(Kind::Mihomo, &version));
            let patched = format!("{version} uvpnc-accounting-dns-v1");
            let expected = crate::components::GOARCH;
            assert_eq!(compatible(Kind::Mihomo, &patched), arch == expected);
        }
        assert!(!compatible(Kind::Panel, "UVPNC-AX3-SUPERVISOR-0"));
        assert_eq!(compatible(Kind::Panel, ABI), !crate::tcp_ingress::enabled());
        assert_eq!(compatible(Kind::Panel, REDIRECT_ABI), crate::tcp_ingress::enabled());
    }
    #[test]
    fn browser_cannot_supply_a_path_or_a_url() {
        assert!(serde_json::from_value::<Job>(json!({"component":"panel","rollback":false,"current":"a","digest":"b","url":"file:///tmp/other"})).is_err());
        assert!(serde_json::from_value::<Job>(
            json!({"component":"../panel","rollback":false,"current":"a","digest":"b"})
        )
        .is_err());
    }
    #[test]
    fn recovery_keeps_a_complete_previous_file() {
        let root = std::env::temp_dir().join(format!("uvpnc-swap-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let live = root.join("live");
        let rescue = root.join("rescue");
        let candidate = root.join("candidate");
        write(&live, b"previous").unwrap();
        write(&candidate, b"new").unwrap();
        let original = digest(&live).unwrap();
        assert!(manifest(&candidate).is_err());
        write(&suffix(&candidate, "sha256"), original.as_bytes()).unwrap();
        assert_ne!(manifest(&candidate).unwrap(), digest(&candidate).unwrap());
        replace(&live, &rescue).unwrap();
        replace(&candidate, &live).unwrap();
        assert_eq!(fs::read(&live).unwrap(), b"new");
        replace(&rescue, &live).unwrap();
        assert_eq!(digest(&live).unwrap(), original);
        fs::remove_dir_all(&root).unwrap();
    }
}
