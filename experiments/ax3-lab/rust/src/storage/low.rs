//! Space planning and reversible replacement for executable components.
//! A trial must succeed while the original still exists. Keep a verified,
//! compressed copy in volatile memory until the installed build is healthy.
use super::{ram, Checked, Target, MIB, RESERVE, UNKNOWN};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Path, PathBuf};

pub(crate) const RESTORE: &str =
    "Не удалось восстановить компонент. Сохраните резерв из ОЗУ до перезапуска";
pub(crate) const REVERTED: &str =
    "Ошибка обновления через RAM-диск. Предыдущая версия восстановлена";
pub(crate) const INVALID: &str = "Не удалось проверить файл для обновления через RAM-диск";
pub(crate) const DIR: &str = "/dev/shm/uvpnc-updates";
const INVALID_DISK: &str = "Нельзя подтвердить освобождение места при замене файла компонента";
const SPACE: &str = "Недостаточно места для новой версии даже после замены старой";
const TEMP: &str = "Недостаточно места на RAM-диске контейнера для обновления";
const IO: &str = "Ошибка записи компонента на носитель";

pub fn needed(target: Target, new: u64) -> Checked<bool> {
    Ok(target.available().ok_or(UNKNOWN)? < new.saturating_add(RESERVE))
}

// Never count a hard link as independently reclaimable. With OverlayFS,
// writing the lower image may consume space rather than release it.
#[cfg(target_os = "linux")]
pub(crate) fn reclaim(path: &Path) -> Checked<u64> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;
    let m = fs::symlink_metadata(path).map_err(|_| INVALID_DISK)?;
    if !m.is_file()
        || m.nlink() != 1
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o022 != 0
    {
        return Err(INVALID_DISK);
    }
    let file = File::open(path).map_err(|_| INVALID_DISK)?;
    let mut st = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor stays open; statfs fields are used only on success.
    if unsafe { libc::fstatfs(file.as_raw_fd(), st.as_mut_ptr()) } != 0 {
        return Err(INVALID_DISK);
    }
    if unsafe { st.assume_init() }.f_type as u64 == 0x794c7630 {
        return Ok(0);
    }
    Ok(m.blocks()
        .saturating_mul(512)
        .min(m.len().next_multiple_of(4096)))
}
#[cfg(not(target_os = "linux"))]
pub(crate) fn reclaim(path: &Path) -> Checked<u64> {
    fs::metadata(path)
        .map(|m| m.len())
        .map_err(|_| INVALID_DISK)
}

pub(crate) fn fits(free: u64, old: u64, new: u64) -> Checked<()> {
    // A component may already be larger than the normal reserve. If there
    // is less than 8 MiB left, only a non-growing replacement is allowed.
    if free < MIB || new > old.saturating_add(free.saturating_sub(RESERVE)) {
        return Err(SPACE);
    }
    Ok(())
}
pub(crate) fn space(target: Target, live: &Path, new: u64) -> Checked<()> {
    let free = target.available().ok_or(UNKNOWN)?;
    fits(free, reclaim(live)?, new)
}
pub(crate) fn dir(bytes: u64) -> Checked<PathBuf> {
    if ram::shm().is_none_or(|n| n < bytes.saturating_add(64 * 1024)) {
        return Err(TEMP);
    }
    ram::check(bytes)?;
    let path = Path::new(DIR);
    let mut mkdir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        mkdir.mode(0o700);
    }
    match mkdir.create(path) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        _ => return Err(TEMP),
    }
    let meta = fs::symlink_metadata(path).map_err(|_| TEMP)?;
    if !meta.is_dir() {
        return Err(INVALID);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.mode() & 0o077 != 0
            || meta.uid() != unsafe { libc::geteuid() }
            || !ram::is_tmpfs(&File::open(path).map_err(|_| TEMP)?)
        {
            return Err(INVALID);
        }
    }
    Ok(path.to_owned())
}

pub(crate) fn hash(path: &Path) -> Checked<String> {
    let mut src = File::open(path).map_err(|_| INVALID)?;
    let mut digest = Sha256::new();
    io::copy(&mut src, &mut digest).map_err(|_| INVALID)?;
    Ok(format!("{:x}", digest.finalize()))
}

pub(crate) fn copy_checked(
    input: &mut impl Read,
    path: &Path,
    len: u64,
    expected: &str,
) -> Checked<()> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| IO)?;
    let result = (|| {
        if io::copy(&mut input.take(len + 1), &mut out).map_err(|_| IO)? != len {
            return Err(INVALID);
        }
        out.sync_all().map_err(|_| IO)?;
        drop(out);
        if hash(path)? != expected {
            return Err(INVALID);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}
pub(crate) fn executable(path: &Path) -> Checked<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|_| IO)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub(crate) struct Backup {
    file: File,
    digest: String,
    len: u64,
    live: PathBuf,
    target: Target,
}
impl Backup {
    pub fn new(target: Target, live: &Path, expected: &str, bytes: u64) -> Checked<Self> {
        space(target, live, bytes)?;
        let mut src = File::open(live).map_err(|_| INVALID)?;
        let len = src.metadata().map_err(|_| INVALID)?.len();
        if len == 0 || len > 160 * MIB {
            return Err(INVALID);
        }
        let mut file = ram::archive(len + MIB)?;
        let mut enc = zstd::stream::write::Encoder::new(&mut file, 1).map_err(|_| ram::WRITE)?;
        if io::copy(&mut src, &mut enc).map_err(|_| ram::WRITE)? != len {
            return Err(INVALID);
        }
        enc.finish().map_err(|_| ram::WRITE)?;
        let mut saved = Self {
            file,
            digest: expected.to_owned(),
            len,
            live: live.to_owned(),
            target,
        };
        let mut hash = Sha256::new();
        if io::copy(&mut saved.reader()?, &mut hash).map_err(|_| INVALID)? != len
            || format!("{:x}", hash.finalize()) != expected
        {
            return Err(INVALID);
        }
        Ok(saved)
    }
    fn reader(&mut self) -> Checked<impl Read + '_> {
        self.file.rewind().map_err(|_| INVALID)?;
        zstd::stream::read::Decoder::new(&mut self.file).map_err(|_| INVALID)
    }
    // Only the verified candidate can become live before the final health
    // check. No symlink in the live path points into volatile storage.
    pub fn install(&self, source: &Path, expected: &str) -> Checked<()> {
        let size = fs::metadata(source).map_err(|_| INVALID)?.len();
        if hash(source)? != expected || hash(&self.live)? != self.digest {
            return Err(INVALID);
        }
        space(self.target, &self.live, size)?;
        let mut input = File::open(source).map_err(|_| INVALID)?;
        fs::remove_file(&self.live).map_err(|_| IO)?;
        if self.target.available().ok_or(UNKNOWN)? < size.saturating_add(MIB) {
            return Err(SPACE);
        }
        copy_checked(&mut input, &self.live, size, expected)?;
        executable(&self.live)?;
        sync(&self.live)
    }
    pub fn retain(&mut self) {
        // Last resort for an underlying I/O failure: preserve a verified
        // recovery stream if the mounted tmpfs can still accept it.
        let _ = (|| -> Checked<()> {
            let size = self.file.metadata().map_err(|_| RESTORE)?.len();
            let path = dir(size)?.join(format!("rescue-{}.zst", self.digest));
            let mut out = File::create_new(path).map_err(|_| RESTORE)?;
            self.file.rewind().map_err(|_| RESTORE)?;
            io::copy(&mut self.file, &mut out).map_err(|_| RESTORE)?;
            Ok(())
        })();
    }
    pub fn restore(&mut self, expected: &str) -> Checked<()> {
        if self.live.try_exists().map_err(|_| RESTORE)? {
            let hash = hash(&self.live).map_err(|_| RESTORE)?;
            if hash == self.digest {
                return executable(&self.live).map_err(|_| RESTORE);
            }
            if hash != expected {
                return Err(RESTORE);
            }
            fs::remove_file(&self.live).map_err(|_| RESTORE)?;
        }
        let (live, len, digest) = (self.live.clone(), self.len, self.digest.clone());
        copy_checked(&mut self.reader()?, &live, len, &digest).map_err(|_| RESTORE)?;
        executable(&live)
            .and_then(|_| sync(&live))
            .map_err(|_| RESTORE)
    }
}
pub(crate) fn sync(path: &Path) -> Checked<()> {
    #[cfg(unix)]
    File::open(path.parent().ok_or(IO)?)
        .and_then(|d| d.sync_all())
        .map_err(|_| IO)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn ram_restore_after_write_failure_and_wrong_candidate() {
        let live = dir(MIB)
            .unwrap()
            .join(format!("test-live-{}", std::process::id()));
        let staged = live.with_extension("candidate");
        fs::write(&live, b"first").unwrap();
        fs::write(&staged, b"other").unwrap();
        let (before, after) = (hash(&live).unwrap(), hash(&staged).unwrap());
        let mut tx = Backup::new(Target::Client, &live, &before, 5).unwrap();
        assert!(tx.install(&staged, &before).is_err());
        assert_eq!(hash(&live).unwrap(), before);
        tx.install(&staged, &after).unwrap();
        assert_eq!(hash(&live).unwrap(), after);
        tx.restore(&after).unwrap();
        assert_eq!(hash(&live).unwrap(), before);
        fs::remove_file(&live).unwrap();
        tx.restore(&after).unwrap();
        assert_eq!(hash(&live).unwrap(), before);
        fs::remove_file(&live).unwrap();
        fs::remove_file(&staged).unwrap();
    }
    #[test]
    fn separate_peak_from_permanent_space() {
        assert_eq!(fits(9 * MIB, 54 * MIB, 55 * MIB), Ok(()));
        assert_eq!(fits(9 * MIB, 54 * MIB, 55 * MIB + 1), Err(SPACE));
        assert_eq!(fits(4 * MIB, 8 * MIB, 8 * MIB), Ok(()));
        assert_eq!(fits(4 * MIB, 8 * MIB, 9 * MIB), Err(SPACE));
        assert_eq!(fits(0, 55 * MIB, 5 * MIB), Err(SPACE));
        assert_eq!(fits(10 * MIB, 0, 55 * MIB), Err(SPACE));
        super::super::with_free(10 * MIB, || {
            assert!(needed(Target::Upgrade, 55 * MIB).unwrap());
            assert!(!needed(Target::Client, 2 * MIB).unwrap());
        });
    }
}
