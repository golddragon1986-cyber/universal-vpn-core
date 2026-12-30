//! Peak additional space, measured on the destination filesystem. Existing
//! files (including rollback hard links) are already reflected in f_bavail.
pub(crate) mod ram;
pub(crate) mod low;
use std::cell::Cell;
use std::sync::{Mutex, MutexGuard};

pub const MIB: u64 = 1024 * 1024;
pub(crate) const RESERVE: u64 = 8 * MIB;
const LOW: &str = "Недостаточно места на носителе";
const UNKNOWN: &str = "Не удалось проверить свободное место на носителе";
const BUSY: &str = "Дождитесь завершения записи пакетов или GeoDAT";
type Checked<T> = Result<T, &'static str>;

// A package worker can outlive the queue request. Never let two large writers
// budget the same free blocks. Do not wait while holding the configuration lock.
static WRITER: Mutex<()> = Mutex::new(());
pub fn writer() -> Checked<MutexGuard<'static, ()>> {
    WRITER.try_lock().map_err(|_| BUSY)
}

#[derive(Clone, Copy)]
pub enum Target {
    Apk,
    Client,
    Upgrade,
    Data,
}

// The dispatcher uses static error codes. Format only local numbers at the
// worker's response/log boundary, never remote text or an unbounded string leak.
thread_local! {
    static SHORTAGE: Cell<Option<(u64,u64)>> = const { Cell::new(None) };
    #[cfg(test)]
    static MOCK: Cell<Option<u64>> = const { Cell::new(None) };
}

pub fn fatal(e: &str) -> bool {
    matches!(e, LOW | UNKNOWN | BUSY)
}

pub fn message(e: &str) -> std::borrow::Cow<'_, str> {
    if let Some(detail) = ram::message(e) {
        return detail.into();
    }
    if e == LOW {
        if let Some((need, free)) = SHORTAGE.get() {
            let up = need.div_ceil(MIB);
            let down = free / MIB;
            return format!("{LOW}. Нужно {up} МиБ с резервом 8 МиБ, свободно {down} МиБ. Операция остановлена.").into();
        }
    }
    e.into()
}

pub fn shortage(bytes: u64, budget: u64) -> &'static str {
    SHORTAGE.set(Some((bytes.saturating_add(RESERVE), budget.saturating_add(RESERVE))));
    LOW
}

pub(crate) fn available(target:Target)->Checked<u64>{target.available().ok_or(UNKNOWN)}

impl Target {
    fn available(self) -> Option<u64> {
        #[cfg(test)]
        if let Some(n) = MOCK.get() {
            return Some(n);
        }
        #[cfg(target_os = "linux")]
        {
            crate::dashboard::available_on(match self {
                Self::Apk => c"/",
                Self::Client => c"/usr/local/bin",
                Self::Upgrade => c"/usr/local/lib/uvpnc-updates",
                Self::Data => c"/etc/mihomo",
            })
        }
        #[cfg(not(target_os = "linux"))]
        { Some(u64::MAX) }
    }

    pub fn check(self, bytes: u64) -> Checked<u64> {
        let free = self.available().ok_or(UNKNOWN)?;
        if bytes > free.saturating_sub(RESERVE) || free < RESERVE {
            SHORTAGE.set(Some((bytes.saturating_add(RESERVE), free)));
            return Err(LOW);
        }
        Ok(free - RESERVE)
    }
}

#[cfg(test)]
pub fn with_free<T>(n: u64, f: impl FnOnce() -> T) -> T {
    let old = MOCK.replace(Some(n));
    let value = f();
    MOCK.set(old);
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_boundary_reserve_and_diagnostics() {
        with_free(13*MIB, || {
            assert_eq!(Target::Apk.check(5*MIB),Ok(5*MIB));
            let err = Target::Data.check(5*MIB+1).unwrap_err();
            assert!(message(err).contains("14 МиБ с резервом 8 МиБ, свободно 13 МиБ"));
            assert!(std::thread::spawn(||message(LOW)==LOW).join().unwrap());
            assert_eq!(Target::Upgrade.check(u64::MAX),Err(LOW));
            assert_eq!(message("другая ошибка"),"другая ошибка");
        });
        with_free(RESERVE-1, || assert_eq!(Target::Client.check(0),Err(LOW)));
    }
}
