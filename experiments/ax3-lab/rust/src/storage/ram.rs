//! Compressed components live only on Linux shmem. Closing the descriptor
//! releases the archive, including on an aborted transfer or a process crash.
use super::{Checked, MIB};
use std::cell::Cell;
use std::fs::File;

const RESERVE: u64 = 12 * MIB;
const LOW: &str = "Недостаточно ОЗУ для установки компонента";
const UNKNOWN: &str = "Не удалось проверить доступную ОЗУ для установки компонента";
const UNAVAILABLE: &str = "RAM-диск для архива недоступен. Установка остановлена";
pub(crate) const WRITE: &str = "Не удалось записать архив на RAM-диск. Проверьте доступную ОЗУ";
thread_local! {
    static SHORTAGE: Cell<Option<(u64,u64)>> = const { Cell::new(None) };
}

pub(super) fn message(e: &str) -> Option<String> {
    if e != LOW {
        return None;
    }
    let (need, free) = SHORTAGE.get()?;
    let (up, down) = (need.div_ceil(MIB), free / MIB);
    Some(format!("{LOW}. Нужно {up} МиБ с резервом 12 МиБ, доступно {down} МиБ. Операция остановлена."))
}

pub(crate) fn headroom(memory: u64, group: &serde_json::Value) -> u64 {
    ["high", "limit"].iter()
        .filter_map(|k| group[*k].as_u64())
        .fold(memory, |left, limit| left.min(limit.saturating_sub(group["total"].as_u64().unwrap_or(limit))))
}

fn fits(bytes: u64, free: u64) -> Checked<()> {
    if free < RESERVE || bytes > free - RESERVE {
        SHORTAGE.set(Some((bytes.saturating_add(RESERVE), free)));
        return Err(LOW);
    }
    Ok(())
}

pub(crate) fn check(bytes: u64) -> Checked<()> {
    let mem = std::fs::read_to_string("/proc/meminfo").map_err(|_| UNKNOWN)?;
    let available = crate::dashboard::bytes(&mem, "MemAvailable:").ok_or(UNKNOWN)?;
    fits(bytes, headroom(available, &crate::panel::container_memory()))
}

#[cfg(target_os = "linux")]
pub(crate) fn shm() -> Option<u64> {
    let path = c"/dev/shm";
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: path is a NUL-terminated constant. Only inspect the initialized result on success.
    if unsafe { libc::statfs(path.as_ptr(), info.as_mut_ptr()) } != 0
        || unsafe { info.assume_init() }.f_type as u64 != libc::TMPFS_MAGIC as u64
    {
        return None;
    }
    crate::dashboard::available_on(path)
}
#[cfg(not(target_os = "linux"))]
pub(crate) fn shm() -> Option<u64> { None }

#[cfg(target_os = "linux")]
pub(crate) fn archive(bytes: u64) -> Checked<File> {
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    check(bytes)?;
    // An anonymous tmpfs file is seekable for ZIP, needs no mount privileges
    // and is independent of the size and even the presence of /dev/shm.
    // SAFETY: the name is NUL-terminated. On success we own the returned fd.
    let fd = unsafe { libc::memfd_create(c"uvpnc-archive".as_ptr(), libc::MFD_CLOEXEC) };
    if fd >= 0 {
        return Ok(unsafe { File::from_raw_fd(fd) });
    }
    // Some hosts restrict memfd. Only try an anonymous file on verified tmpfs.
    if shm().is_none_or(|free| free < bytes) {
        return Err(UNAVAILABLE);
    }
    let file = std::fs::OpenOptions::new().read(true).write(true)
        .custom_flags(libc::O_TMPFILE | libc::O_NOFOLLOW).mode(0o600)
        .open("/dev/shm").map_err(|_| UNAVAILABLE)?;
    if !is_tmpfs(&file) {
        return Err(UNAVAILABLE);
    }
    Ok(file)
}

#[cfg(target_os = "linux")]
pub(crate) fn is_tmpfs(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: file stays open and fstatfs initializes info on success.
    unsafe {
        libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) == 0
            && info.assume_init().f_type as u64 == libc::TMPFS_MAGIC as u64
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn archive(_: u64) -> Checked<File> { Err(UNAVAILABLE) }

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reserve_is_limited_by_both_host_and_container() {
        let group = json!({"total":65*MIB, "high":100*MIB,"limit":128*MIB});
        assert_eq!(headroom(99*MIB, &group),35*MIB);
        assert_eq!(headroom(20*MIB, &group),20*MIB);
        assert_eq!(headroom(99*MIB, &json!({"high":"max","limit":40,"total":42})),0);
        assert_eq!(headroom(99, &json!({"limit":"max"})),99);
        assert_eq!(fits(23*MIB,35*MIB),Ok(()));
        assert_eq!(fits(23*MIB+1,35*MIB),Err(LOW));
        let msg = crate::storage::message(LOW);
        assert!(msg.contains("36 МиБ") && msg.contains("доступно 35 МиБ"));
        assert_eq!(fits(u64::MAX,u64::MAX),Err(LOW));
        assert_eq!(fits(0,RESERVE-1),Err(LOW));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn archive_is_anonymous_tmpfs_and_close_on_exec() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;
        let f = archive(MIB).unwrap();
        assert!(is_tmpfs(&f));
        assert_eq!(f.metadata().unwrap().nlink(),0);
        // SAFETY: this operation only queries flags on an open fd.
        let flags = unsafe { libc::fcntl(f.as_raw_fd(),libc::F_GETFD) };
        assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0);
    }
}
