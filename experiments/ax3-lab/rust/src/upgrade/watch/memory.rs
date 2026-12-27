//! Low-space updates use a verified temporary executable and an in-memory
//! rescue. The permanent .previous slots are never used as scratch space.
use super::*;
use crate::storage::{ram, Target, MIB};
use std::os::unix::fs::MetadataExt;

struct Link(PathBuf);
impl Drop for Link {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) fn clear_input(job: &Job) {
    if job.rollback || low::dir(0).is_err() {
        return;
    }
    let input = job.input();
    if manifest(&input).as_ref() == Ok(&job.digest) && digest(&input).as_ref() == Ok(&job.digest) {
        let _ = fs::remove_file(&input);
        let _ = fs::remove_file(suffix(&input, "sha256"));
    }
}

impl Services {
    pub(super) fn adopt(value: &str) -> Checked<Self> {
        let (panel, core) = value.split_once(',').ok_or(BAD)?;
        let panel = Service::adopt(panel)?;
        let core = Service::adopt(core)?;
        if panel.0 == core.0 {
            return Err(BAD);
        }
        let helper = Path::new(low::DIR).join("supervisor");
        if fs::read_link("/proc/self/exe").ok().as_ref() == Some(&helper) {
            fs::remove_file(helper).map_err(|_| IO)?;
        }
        Ok(Self {
            panel: Some(panel),
            core: Some(core),
        })
    }

    fn handover(&self, path: &Path) -> Checked<()> {
        let pid = format!("{},{}", self.panel.ok_or(BAD)?.0, self.core.ok_or(BAD)?.0);
        // Only our own supervisor, or a tested build speaking the same
        // handover protocol, can take over these two live child processes.
        let _ = Command::new(path)
            .arg("native-supervise")
            .env(HANDOVER, pid)
            .exec();
        Err(IO)
    }
    fn detach_panel(&self, job: &Job) -> Checked<()> {
        let here = fs::metadata("/proc/self/exe").map_err(|_| IO)?;
        let live = regular(Path::new(PANEL), 160 * MIB)?;
        if (here.dev(), here.ino()) != (live.dev(), live.ino()) {
            return Ok(());
        }
        // PID 1 also holds the old panel inode. Merely unlinking the panel
        // would not release its blocks. Re-exec the exact same bytes in RAM.
        let helper = low::dir(live.len())?.join("supervisor");
        let mut f = File::open(PANEL).map_err(|_| IO)?;
        low::copy_checked(&mut f, &helper, live.len(), &job.current)?;
        let path = Link(helper);
        low::executable(&path.0)?;
        self.handover(&path.0)
    }
    pub(super) fn resume_disk(&self) {
        if std::env::var_os(HANDOVER).is_none() {
            return;
        }
        let Ok(current) = fs::read_link("/proc/self/exe") else {
            return;
        };
        if !current.starts_with(low::DIR) {
            return;
        }
        if Command::new(PANEL)
            .arg("native-ram-abi")
            .env_remove(HANDOVER)
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|v| v.status.success() && v.stdout == b"UVPNC-RAM-1\n")
        {
            let _ = self.handover(Path::new(PANEL));
        }
    }

    pub(super) fn exchange_ram(&mut self, job: &Job) -> Checked<()> {
        let kind = job.component;
        let live = kind.live();
        let size = regular(&job.input(), 160 * MIB)?.len();
        let target = Target::Upgrade;
        low::space(target, live, size)?;
        if kind == Kind::Panel {
            self.detach_panel(job)?;
        }
        let file = low::dir(0)?.join(live.file_name().ok_or(BAD)?);
        fs::hard_link(job.input(), &file).map_err(|_| IO)?;
        let trial = Link(file);
        let mut backup = low::Backup::new(target, live, &job.current, size)?;
        let panel = kind == Kind::Panel;
        if digest(&trial.0)? != job.digest {
            return Err(BAD);
        }
        // Only panel upgrades may migrate the stored view. Do not copy
        // live counters or the queue, which continue across the transaction.
        let mut snapshots = Vec::new();
        if panel {
            for path in [crate::native::ACTIVE, "/etc/mihomo/native/run.json"] {
                let bytes = fs::metadata(path).map_err(|_| IO)?.len();
                ram::check(bytes.saturating_mul(4))?;
                snapshots.push((path, crate::native::read(path)?));
            }
        }
        ram::check(0)?;
        self.pause(!panel);
        let ok = !stopping() && self.start_from(Some((kind, &trial.0))).is_ok() && self.healthy();
        // Keep the installed version intact through the entire RAM trial.
        // On success the new process must also pass the same checks from disk.
        let mut written = false;
        if ok && !stopping() {
            written = true;
            if backup.install(&trial.0, &job.digest).is_ok() {
                self.pause(!panel);
                if self.start().is_ok()
                    && self.healthy()
                    && digest(live).as_ref() == Ok(&job.digest)
                {
                    if record(job, "ready").is_ok() {
                        return Ok(());
                    }
                }
            }
        }
        let stop_core = !panel || !self.core.as_ref().is_some_and(Service::running);
        self.pause(stop_core);
        if written && backup.restore(&job.digest).is_err() {
            backup.retain();
            return Err(low::RESTORE);
        }
        for (path, old) in snapshots {
            if crate::native::read(path).as_ref() != Ok(&old) {
                if self.core.is_some() {
                    self.pause(true);
                }
                crate::native::save(path, &old).map_err(|_| low::RESTORE)?;
            }
        }
        if digest(live).as_ref() != Ok(&job.current)
            || self.start().is_err()
            || (!stopping() && !self.healthy())
        {
            return Err(low::RESTORE);
        }
        record(job, "recovered")
    }
}
