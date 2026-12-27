//! Run apk, including its solver and triggers, against an ephemeral Alpine
//! filesystem. Publish only verified changed files and keep their preimages
//! in RAM until the live package DB and the managed client have been checked.
use super::{apk_command, installed_packages, run_apk, Checked, APK_SIZE};
use crate::storage::{low, ram, Target, MIB};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

const BAD: &str = "Не удалось безопасно подготовить пакет Alpine на RAM-диске";
const CHANGED: &str = "Во время проверки изменились файлы Alpine. Повторите операцию";
const VERIFY: &str = "Проверка установленного пакета Alpine не пройдена";
const LIMIT: usize = 30000;
const DB: &str = "lib/apk/db/installed";
type Tree = BTreeMap<PathBuf, Node>;

#[derive(Debug, PartialEq, Eq, Clone)]
enum Body {
    Directory,
    File(u64, String),
    Link(PathBuf),
}
#[derive(Debug, PartialEq, Eq, Clone)]
struct Node {
    body: Body,
    mode: u32,
    uid: u32,
    gid: u32,
}
impl Node {
    fn read(path: &Path) -> Checked<Self> {
        let meta = fs::symlink_metadata(path).map_err(|_| BAD)?;
        let body = if meta.is_file() {
            Body::File(meta.len(), low::hash(path)?)
        } else if meta.is_dir() {
            Body::Directory
        } else if meta.is_symlink() {
            Body::Link(fs::read_link(path).map_err(|_| BAD)?)
        } else {
            return Err(BAD);
        };
        Ok(Self {
            body,
            mode: meta.mode() & 0o7777,
            uid: meta.uid(),
            gid: meta.gid(),
        })
    }
    fn bytes(&self) -> u64 {
        match &self.body {
            Body::File(n, _) => n.next_multiple_of(4096),
            _ => 4096,
        }
    }
    fn copy(&self, src: &Path, dst: &Path) -> Checked<()> {
        match &self.body {
            Body::Directory => fs::create_dir(dst).map_err(|_| BAD)?,
            Body::Link(target) => symlink(target, dst).map_err(|_| BAD)?,
            Body::File(size, sum) => {
                let mut input = fs::File::open(src).map_err(|_| BAD)?;
                low::copy_checked(&mut input, dst, *size, sum)?;
            }
        }
        let m = fs::symlink_metadata(dst).map_err(|_| BAD)?;
        if m.uid() != self.uid || m.gid() != self.gid {
            std::os::unix::fs::lchown(dst, Some(self.uid), Some(self.gid)).map_err(|_| BAD)?;
        }
        if !matches!(self.body, Body::Link(_)) {
            fs::set_permissions(dst, fs::Permissions::from_mode(self.mode)).map_err(|_| BAD)?;
        }
        Ok(())
    }
}

fn ignored(path: &Path) -> bool {
    [
        "etc/mihomo",
        "usr/local",
        "var/cache",
        "var/log",
        "var/run",
        "var/lock",
        "var/tmp",
        "var/local",
    ]
    .iter()
    .any(|s| path.starts_with(s))
}
fn collect(root: &Path) -> Checked<Tree> {
    fn walk(root: &Path, path: &Path, depth: u8, tree: &mut Tree) -> Checked<()> {
        if depth > 40 || tree.len() >= LIMIT {
            return Err(BAD);
        }
        let full = root.join(path);
        let node = Node::read(&full)?;
        let dir = node.body == Body::Directory;
        tree.insert(path.to_owned(), node);
        if dir {
            for child in fs::read_dir(full).map_err(|_| BAD)? {
                let key = path.join(child.map_err(|_| BAD)?.file_name());
                if !ignored(&key) {
                    walk(root, &key, depth + 1, tree)?;
                }
            }
        }
        Ok(())
    }
    let mut t = Tree::new();
    for dir in ["bin", "sbin", "lib", "usr", "etc", "var"] {
        walk(root, Path::new(dir), 0, &mut t)?;
    }
    Ok(t)
}

struct Work(PathBuf);
impl Drop for Work {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn workspace(bytes: u64) -> Checked<Work> {
    use std::os::unix::fs::DirBuilderExt;
    let parent = low::dir(bytes)?;
    let dir = parent.join(format!("apk-{}-{}", std::process::id(), super::now()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|_| BAD)?;
    Ok(Work(dir))
}
fn sum<'a>(nodes: impl Iterator<Item = &'a Node>) -> Checked<u64> {
    nodes
        .map(Node::bytes)
        .try_fold(0u64, |a, n| a.checked_add(n).ok_or(BAD))
}
fn verify(root: &Path, name: &str, version: &str) -> Checked<()> {
    let packages = installed_packages(&fs::read_to_string(root.join(DB)).map_err(|_| VERIFY)?);
    if packages[name] != version {
        return Err(VERIFY);
    }
    let mut cmd = Command::new(root.join("sbin/apk"));
    cmd.args(["--no-cache", "--no-network", "--root"])
        .arg(root)
        .args(["info", "--installed", name]);
    run_apk(cmd).map_err(|_| VERIFY)?;
    Ok(())
}

fn matches(path: &Path, node: Option<&Node>) -> bool {
    match node {
        Some(n) => Node::read(path).is_ok_and(|ref actual| n == actual),
        None => fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
    }
}
fn remove(path: &Path, node: &Node) -> Checked<()> {
    if node.body == Body::Directory {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(|_| BAD)
}

// Never follow a changed symlink through an ancestor or alter ownership of
// an unrelated directory. Keep existing directories, even if now empty.
fn changes(before: &Tree, after: &Tree) -> Checked<Vec<PathBuf>> {
    let mut result = Vec::new();
    for p in before.keys().chain(after.keys()).collect::<BTreeSet<_>>() {
        let (old, new) = (before.get(p), after.get(p));
        if old == new {
            continue;
        }
        if [
            "etc/resolv.conf",
            "etc/hostname",
            "etc/hosts",
            "etc/apk/repositories",
        ]
        .iter()
        .any(|s| p == Path::new(s))
            || p.starts_with("etc/apk/keys")
        {
            return Err(BAD);
        }
        if old.is_some_and(|n| n.body == Body::Directory) {
            if new.is_none() {
                continue;
            }
            return Err(BAD);
        }
        if old.is_some() && new.is_some_and(|n| n.body == Body::Directory) {
            return Err(BAD);
        }
        result.push(p.to_owned());
    }
    result.sort_by_key(|p| {
        if p.starts_with("lib/apk/db") || p == Path::new("etc/apk/world") {
            3
        } else if after.get(p).is_some_and(|n| n.body == Body::Directory) {
            0
        } else if before.contains_key(p) {
            1
        } else {
            2
        }
    });
    Ok(result)
}

struct Transaction<'a> {
    root: &'a Path,
    trial: &'a Path,
    backup: &'a Path,
    before: &'a Tree,
    after: &'a Tree,
    plan: Vec<PathBuf>,
    touched: usize,
}
impl Transaction<'_> {
    fn backup(&self) -> Checked<()> {
        for (i, p) in self.plan.iter().enumerate() {
            let dest = self.root.join(p);
            if !matches(&dest, self.before.get(p)) {
                return Err(CHANGED);
            }
            if let Some(old) = self.before.get(p) {
                let b = self.backup.join(i.to_string());
                old.copy(&dest, &b)?;
                if !matches(&b, Some(old)) {
                    return Err(BAD);
                }
            }
        }
        Ok(())
    }
    fn apply(&mut self) -> Checked<()> {
        for (i, p) in self.plan.iter().enumerate() {
            let dest = self.root.join(p);
            let new = self.after.get(p);
            let old = self.before.get(p);
            if !matches(&dest, old) {
                return Err(CHANGED);
            }
            if let Some(n) = old {
                remove(&dest, n)?;
            }
            self.touched = i + 1;
            if let Some(n) = new {
                n.copy(&self.trial.join(p), &dest)?;
            }
            if !matches(&dest, new) {
                return Err(VERIFY);
            }
            low::sync(&dest)?;
        }
        Ok(())
    }
    fn undo(&mut self) -> Checked<()> {
        for i in (0..self.touched).rev() {
            let p = &self.plan[i];
            let dest = self.root.join(p);
            if let Some(n) = self.after.get(p) {
                if fs::symlink_metadata(&dest).is_ok() {
                    remove(&dest, n)?;
                }
            }
            if let Some(old) = self.before.get(p) {
                old.copy(&self.backup.join(i.to_string()), &dest)?;
            }
            if !matches(&dest, self.before.get(p)) {
                return Err(low::RESTORE);
            }
            low::sync(&dest)?;
            self.touched = i;
        }
        Ok(())
    }
}

pub(super) fn install(name: &str, version: &str, peak: u64, reinstall: bool) -> Checked<()> {
    let root = Path::new("/");
    let before = collect(root)?;
    let base = sum(before.values())?;
    let work = workspace(
        base.checked_add(peak)
            .and_then(|v| v.checked_add(2 * MIB))
            .ok_or(APK_SIZE)?,
    )?;
    let trial = work.0.join("root");
    let backup = work.0.join("backup");
    fs::create_dir(&trial).map_err(|_| BAD)?;
    fs::create_dir(&backup).map_err(|_| BAD)?;
    for (p, n) in &before {
        n.copy(&root.join(p), &trial.join(p))?;
    }
    for p in [
        "tmp",
        "dev",
        "proc",
        "run",
        "var/tmp",
        "var/cache",
        "var/log",
    ] {
        fs::create_dir_all(trial.join(p)).map_err(|_| BAD)?;
    }
    fs::File::create_new(trial.join("dev/null")).map_err(|_| BAD)?;
    let mut cmd = apk_command(if reinstall { "fix" } else { "add" }, &[], ram::shm());
    cmd.arg("--root").arg(&trial).arg("--no-progress");
    if reinstall {
        cmd.args(["--reinstall", name]);
    } else {
        cmd.arg(format!("{name}={version}"));
    }
    run_apk(cmd)?;
    verify(&trial, name, version)?;
    let after = collect(&trial)?;
    let plan = changes(&before, &after)?;
    let previous = sum(plan.iter().filter_map(|p| before.get(p)))?;
    let next = sum(plan.iter().filter_map(|p| after.get(p)))?;
    let reclaim = plan
        .iter()
        .filter_map(|p| before.get(p).map(|v| (p, v)))
        .try_fold(0u64, |acc, (p, n)| {
            let size = if matches!(n.body, Body::File(..)) {
                low::reclaim(&root.join(p))?
            } else {
                0
            };
            acc.checked_add(size).ok_or(BAD)
        })?;
    low::fits(crate::storage::available(Target::Apk)?, reclaim, next)?;
    low::dir(previous)?;
    let mut tx = Transaction {
        root,
        trial: &trial,
        backup: &backup,
        before: &before,
        after: &after,
        plan,
        touched: 0,
    };
    tx.backup()?;
    let _guard = crate::native::CHANGE.try_lock().map_err(|_| CHANGED)?;
    let old_version = installed_packages(&fs::read_to_string(DB_PATH).map_err(|_| BAD)?);
    let tx = std::cell::RefCell::new(&mut tx);
    let apply = || tx.borrow_mut().apply();
    let commit = || verify(root, name, version);
    let undo = || {
        tx.borrow_mut().undo().map_err(|_| low::RESTORE)?;
        if let Some(v) = old_version[name].as_str() {
            verify(root, name, v).map_err(|_| low::RESTORE)?;
        }
        Ok(())
    };
    let result = if matches!(name, "sing-box" | "xray") {
        crate::vpn::replace_client(name, apply, commit, undo)
    } else {
        apply()
            .and_then(|_| commit())
            .or_else(|e| undo().and(Err(e)))
    };
    if result == Err(low::RESTORE) {
        // Preserve the private tree and the ordered path map for recovery.
        let keep: Vec<_> = tx
            .borrow()
            .plan
            .iter()
            .map(|p| p.to_string_lossy())
            .map(|p| p.into_owned())
            .collect();
        if let Ok(bytes) = serde_json::to_vec(&keep) {
            let _ = fs::write(backup.join("paths.json"), bytes);
        }
        std::mem::forget(work);
        return result;
    }
    if result.is_err() {
        return Err(low::REVERTED);
    }
    Ok(())
}
const DB_PATH: &str = "/lib/apk/db/installed";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_package_restores_library_symlink_and_database() {
        let work = workspace(MIB).unwrap();
        let root = work.0.join("live");
        let trial = work.0.join("trial");
        let backup = work.0.join("saved");
        fs::create_dir(&backup).unwrap();
        for (dir, version) in [(&root, "old"), (&trial, "new")] {
            for sub in ["etc/apk", "lib/apk/db", "var", "usr/bin", "sbin", "bin"] {
                fs::create_dir_all(dir.join(sub)).unwrap();
            }
            for path in ["lib/demo.so", "etc/apk/world", DB] {
                fs::write(dir.join(path), version).unwrap();
            }
            symlink(version, dir.join("usr/bin/link")).unwrap();
        }
        fs::write(trial.join("usr/bin/newtool"), "addition").unwrap();
        fs::write(root.join("lib/retired"), "old dependency").unwrap();
        let before = collect(&root).unwrap();
        let after = collect(&trial).unwrap();
        let plan = changes(&before, &after).unwrap();
        let mut tx = Transaction {
            root: &root,
            trial: &trial,
            backup: &backup,
            before: &before,
            after: &after,
            plan,
            touched: 0,
        };
        tx.backup().unwrap();
        tx.apply().unwrap();
        assert_eq!(collect(&root).unwrap(), after);
        tx.undo().unwrap();
        assert_eq!(collect(&root).unwrap(), before);
        // Same undo routine when a write aborts halfway through.
        fs::remove_file(trial.join(DB)).unwrap();
        assert!(tx.apply().is_err());
        assert!(tx.touched > 0);
        tx.undo().unwrap();
        assert_eq!(collect(&root).unwrap(), before);
    }
}
