//! Optional tmpfs-only search index. The SQLite handle owns the unlinked file.
use super::{Checked, Connection, INVALID};
use crate::storage::MIB;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const UNAVAILABLE: &str = "RAM-диск недоступен. Выберите хранение индекса на носителе";
const LOW: &str = "Недостаточно ОЗУ или места на RAM-диске для индекса";
const IDLE: Duration = Duration::from_secs(300);
const MAX_ARCHIVE: u64 = 12 * MIB;
static CACHE: Mutex<Option<(Connection, Instant)>> = Mutex::new(None);

fn fits(tmp: u64, memory: u64, group: &serde_json::Value, bytes: u64, archive: u64) -> Checked<()> {
    let headroom = ["high", "limit"].iter()
        .filter_map(|k| group[*k].as_u64())
        .fold(memory, |left, limit| left.min(limit.saturating_sub(group["total"].as_u64().unwrap_or(limit))));
    if tmp < bytes.saturating_add(MIB)
        || headroom < bytes.saturating_add(archive).saturating_add(12 * MIB)
    {
        return Err(LOW);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(super) fn check(bytes: u64, archive: u64) -> Checked<()> {
    let path = c"/dev/shm";
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: NUL-terminated constant. Only inspect the initialized result on success.
    if unsafe { libc::statfs(path.as_ptr(), info.as_mut_ptr()) } != 0
        || unsafe { info.assume_init() }.f_type as u64 != libc::TMPFS_MAGIC as u64
    {
        return Err(UNAVAILABLE);
    }
    let mem = std::fs::read_to_string("/proc/meminfo").map_err(|_| UNAVAILABLE)?;
    fits(
        crate::dashboard::available_on(path).ok_or(UNAVAILABLE)?,
        crate::dashboard::bytes(&mem, "MemAvailable:").ok_or(UNAVAILABLE)?,
        &crate::panel::container_memory(), bytes, archive,
    )
}
#[cfg(not(target_os = "linux"))]
pub(super) fn check(_: u64, _: u64) -> Checked<()> { Err(UNAVAILABLE) }

fn load(route: &str) -> Checked<Connection> {
    use ring::rand::{SecureRandom, SystemRandom};
    check(super::ESTIMATE, MAX_ARCHIVE)?;
    let (raw, _) = crate::fetch::geodata(super::INDEX_URL, MAX_ARCHIVE as usize, route, false)?;
    let mut nonce = [0;16];
    SystemRandom::new().fill(&mut nonce).map_err(|_| UNAVAILABLE)?;
    let path = std::path::Path::new("/dev/shm").join(format!(".uvpnc-{:032x}",u128::from_ne_bytes(nonce)));
    super::unpack(&raw, &path, true)
}

fn remaining(slot: &mut Option<(Connection, Instant)>) -> Duration {
    let Some((_, last)) = slot.as_ref() else { return Duration::ZERO };
    let delay = IDLE.saturating_sub(last.elapsed());
    if delay.is_zero() {
        *slot = None;
    }
    delay
}

fn expire() {
    let mut delay = IDLE;
    loop {
        std::thread::sleep(delay);
        let mut slot = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        delay = remaining(&mut slot);
        if delay.is_zero() {
            return;
        }
    }
}

pub(super) fn query<T>(
    route: &str, refresh: bool, read: impl FnOnce(&Connection, bool) -> Checked<T>,
) -> Checked<T> {
    let mut slot = CACHE.lock().map_err(|_| INVALID)?;
    if refresh || slot.is_none() {
        let db = load(route)?;
        if slot.is_none() {
            std::thread::Builder::new().name("geo-expiry".into())
                .spawn(expire).map_err(|_| UNAVAILABLE)?;
        }
        *slot = Some((db,Instant::now()));
    }
    let (db,last) = slot.as_mut().ok_or(INVALID)?;
    *last = Instant::now();
    read(db,false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn queries_reuse_ram_and_release_after_idle_without_touching_disk() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE categories(kind,name,count);
            INSERT INTO categories VALUES ('geosite','news',4);").unwrap();
        *CACHE.lock().unwrap() = Some((db,Instant::now()));
        crate::storage::with_free(0, || {
            let args = json!({"meta":{"kind":"geosite","name":"news"},"index_storage":"ram"});
            for _ in 0..2 {
                assert_eq!(super::super::source(&args).unwrap()["kind"],"domain");
            }
        });
        let mut slot = CACHE.lock().unwrap();
        assert!(remaining(&mut slot) > Duration::ZERO);
        slot.as_mut().unwrap().1 = Instant::now()-IDLE;
        assert_eq!(remaining(&mut slot),Duration::ZERO);
        assert!(slot.is_none());
    }
    #[test]
    fn ram_disk_requires_space_and_cgroup_headroom() {
        let group=json!({"total":80*MIB,"limit":128*MIB,"high":"max"});
        let ok=|tmp,ram|fits(tmp,ram,&group,18*MIB,12*MIB);
        assert!(ok(64*MIB,200*MIB).is_ok());
        assert_eq!(ok(18*MIB,200*MIB),Err(LOW));
        assert_eq!(ok(64*MIB,32*MIB),Err(LOW));
        assert_eq!(fits(64*MIB,200*MIB,&json!({"total":95*MIB,"limit":128*MIB}),18*MIB,12*MIB),Err(LOW));
    }
}
