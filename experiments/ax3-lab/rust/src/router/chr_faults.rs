//! Destructive ONLY on a disposable CHR/QEMU disk. See RECOVERY-FAULTS.md.
use super::*;
use crate::native::{prepare, read, save, ACTIVE};
use std::fs::{self, File};
use std::io::Write;
use transaction::{FileJournal, Store};

const DATA: &str = "/etc/mihomo";
const RUN: &str = "/etc/mihomo/native/run.json";
const FILL: &str = "/etc/mihomo/lab-fill";
const A: &str = "192.0.2.161/32";
const B: &str = "192.0.2.162/32";

fn marker(text: &str) {
    println!("UVPNCHECK {text}");
    std::io::stdout().flush().unwrap();
}

fn pause(text: &str) -> ! {
    marker(text);
    std::thread::sleep(Duration::from_secs(120));
    panic!("host did not interrupt QEMU");
}

fn metric(api: &Session, dest: &str) -> Checked<Option<u16>> {
    let rows = select::rows(api, ROUTE, select::ROUTE_FIELDS, select::eq("dst-address", dest))?;
    Ok(current_route(&rows, dest)?.map(|(_, m)| m))
}

fn fill() {
    let mut tail = File::create_new("/etc/mihomo/lab-tail").unwrap();
    let mut file = File::create_new(FILL).unwrap();
    let block = [0x53; 65536];
    for _ in 0..2048 {
        if let Err(e) = file.write_all(&block) {
            assert_eq!(e.raw_os_error(), Some(libc::ENOSPC));
            break;
        }
    }
    file.sync_all().unwrap();
    // ext4 in the 128 MiB CHR image uses 1 KiB blocks. Force allocation
    // after delayed writeback and verify a single byte really fails.
    for _ in 0..1024 {
        match file.write_all(&block[..1024]).and_then(|_| file.sync_all()) {
            Ok(()) => continue,
            Err(e) if e.raw_os_error() == Some(libc::ENOSPC) => break,
            Err(e) => panic!("{e}"),
        }
    }
    drop(file);
    // A large extent may require more metadata than the tiny journal.
    // Consume the tail with a small file on the same volume.
    for _ in 0..1024 {
        match tail.write_all(&block[..1024]).and_then(|_| tail.sync_all()) {
            Ok(()) => continue,
            Err(e) if e.raw_os_error() == Some(libc::ENOSPC) => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(tail.write_all(&block[..1]).unwrap_err().raw_os_error(), Some(libc::ENOSPC));
    marker(&format!("free={:?}", crate::dashboard::available_on(c"/etc/mihomo")));
    marker("ENOSPC");
}

struct Injection<'a>(&'a str);
impl Store for Injection<'_> {
    fn read(&self) -> Checked<Value> { FileJournal.read() }
    fn clear(&self) -> Checked<()> { FileJournal.clear() }
    fn write(&self, value: &Value) -> Checked<()> {
        FileJournal.write(value)?;
        if self.0 == "cut-before" { pause("BEFORE_REST"); }
        Ok(())
    }
}

#[test]
#[ignore = "isolated CHR/QEMU, disposable 128 MiB ext4 only"]
fn recovery() -> Checked<()> {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("disposable-chr"));
    let mode = std::env::var("UVPNC_FAULT").unwrap();
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let api = Session::new()?;
    let resource = api.get("system/resource")?;
    let board = resource.as_array().and_then(|r| r.first()).unwrap_or(&resource);
    assert!(s(board, "board-name").starts_with("CHR QEMU"));
    api.check_write()?;
    assert_eq!(fs::read_to_string(format!("{DATA}/.lab-only")).unwrap().trim(), "disposable-chr");
    let mut st = std::mem::MaybeUninit::<libc::statfs>::uninit();
    assert_eq!(unsafe { libc::statfs(c"/etc/mihomo".as_ptr(), st.as_mut_ptr()) }, 0);
    let st = unsafe { st.assume_init() };
    assert_eq!(st.f_type as u64, 0xef53);
    assert!((96..=128).contains(&(st.f_blocks as u64 * st.f_bsize as u64 >> 20)));
    if mode == "init" {
        assert!(!Path::new(ACTIVE).exists() && !Path::new(JOURNAL).exists());
        assert_eq!(metric(&api, A)?, None);
        assert_eq!(metric(&api, B)?, Some(10));
        prepare()?;
        assert_eq!(read(ACTIVE)?["generation"], 1);
        assert_eq!(fs::metadata("/etc/mihomo/native/.uvpnc-boot-space-v1").unwrap().len(), 524288);
        marker("INIT_OK");
        return Ok(());
    }
    if mode.starts_with("boot-") {
        let committed = mode == "boot-new";
        assert!(Path::new(JOURNAL).exists());
        let raw = FileJournal.read()?;
        assert_eq!(raw["started"], 1);
        assert_eq!(raw["from"], 1);
        assert_eq!(raw["to"], 2);
        let generation = if committed { 2 } else { 1 };
        assert_eq!(read(ACTIVE)?["generation"], generation);
        marker(&format!("BEFORE_REPLAY generation={generation} route={:?}", metric(&api, A)?));
        if mode == "boot-full" {
            assert_eq!(read(RUN)?["stale"], true);
        }
        prepare()?;
        assert!(read(RUN)?["rules"].is_array());
        for _ in 0..2 {
            let state = read(ACTIVE)?;
            assert_eq!(state["generation"], generation);
            recover(&state)?;
            assert!(!Path::new(JOURNAL).exists());
            assert_eq!(metric(&api, A)?, committed.then_some(7));
            assert_eq!(metric(&api, B)?, Some(10));
        }
        if mode == "boot-full" {
            assert!(Path::new(FILL).exists());
            assert!(!Path::new("/etc/mihomo/native/.uvpnc-boot-space-v1").exists());
            fs::remove_file(FILL).unwrap();
            fs::remove_file("/etc/mihomo/lab-tail").unwrap();
            prepare()?;
            assert!(Path::new("/etc/mihomo/native/.uvpnc-boot-space-v1").exists());
        }
        marker(&format!("REPLAY_OK generation={generation}"));
        return Ok(());
    }
    assert!(!Path::new(JOURNAL).exists());
    let old = read(ACTIVE)?;
    assert_eq!(old["generation"], 1);
    assert_eq!(metric(&api, A)?, None);
    assert_eq!(metric(&api, B)?, Some(10));
    let mut next = old.clone();
    next["generation"] = 2.into();
    let mut changes = vec![Change::Route { network: A.into(), before: None, after: Some(7) }];
    if mode == "manual" {
        changes.push(Change::Route { network: B.into(), before: Some(10), after: Some(20) });
        marker("EDIT_METRIC");
        for _ in 0..40 {
            if metric(&api, B)? == Some(20) { break; }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert_eq!(metric(&api, B)?, Some(20));
    }
    if mode == "full-before" { fill(); }
    let journal = Journal { from: 1, to: 2, started: 0, changes };
    let result = transaction::apply(&api, journal, None, &next, |value| {
        assert_eq!(metric(&api, A)?, Some(7));
        match mode.as_str() {
            "manual-after" => {
                marker("CHANGE_NEW_ROUTE");
                for _ in 0..40 {
                    if metric(&api, A)? == Some(9) { break; }
                    std::thread::sleep(Duration::from_millis(500));
                }
                assert_eq!(metric(&api, A)?, Some(9));
                Err("Тест отмены публикации")
            }
            "cut-after" => pause("AFTER_REST"),
            "cut-full" => {
                save(RUN, &json!({"stale":true}))?;
                fill();
                pause("FULL_PENDING");
            }
            "cut-published" => {
                save(ACTIVE, value)?;
                pause("PUBLISHED");
            }
            "full-publish" => { fill(); save(ACTIVE, value) }
            _ => panic!("unexpected publish"),
        }
    }, &Injection(&mode));
    let error = result.unwrap_err();
    let detail = transaction::message(error);
    if mode == "manual-after" {
        assert_eq!(error, transaction::FAILED);
        assert!(Path::new(JOURNAL).exists());
        assert_eq!(recover(&old), Err(transaction::FAILED));
        assert_eq!(metric(&api, A)?, Some(9));
        assert!(Path::new(JOURNAL).exists());
        marker("CONFLICT_HELD");
        for _ in 0..40 {
            if metric(&api, A)? == Some(7) { break; }
            std::thread::sleep(Duration::from_millis(500));
        }
        assert_eq!(metric(&api, A)?, Some(7));
        recover(&old)?;
    } else if mode == "manual" {
        assert!(detail.contains("шаг 2/2"), "{detail}");
        assert_eq!(metric(&api, B)?, Some(20));
    } else {
        assert!(detail.contains("Недостаточно места"), "{detail}");
        fs::remove_file(FILL).unwrap();
        fs::remove_file("/etc/mihomo/lab-tail").unwrap();
    }
    assert_eq!(metric(&api, A)?, None);
    assert_eq!(read(ACTIVE)?, old);
    assert!(!Path::new(JOURNAL).exists());
    assert!(!Path::new(&format!("{ACTIVE}.next")).exists());
    assert!(!Path::new(&format!("{JOURNAL}.next")).exists());
    marker(&format!("ABORT_OK {mode}"));
    Ok(())
}
