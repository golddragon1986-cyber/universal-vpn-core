//! Inspect only the supervisor's fixed slots. A repair can move the selected
//! .next pair aside, never promote it, replace a live file or touch a journal.
use super::*;
use std::io::ErrorKind;
use std::time::{Duration, SystemTime};

const CHANGED: &str = "CMP_CHANGED · Подготовленные файлы изменились. Проверьте состояние ещё раз.";
const UNSAFE: &str = "CMP_ACCESS · Проверьте права и тип файлов обновления. Ссылки не перемещаются.";
const HOLD: &str = "CMP_HOLD · Не удалось отложить файлы. Проверьте свободное место и права на каталог обновления.";
const PARTIAL: &str = "CMP_HOLD_PARTIAL · Перенос прерван. Сохраните файлы из каталога held-* и повторите проверку.";
const LIMIT: u64 = 160 * crate::storage::MIB;

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Scope { Disk, Ram }
impl Scope {
    fn root(self) -> &'static Path {
        Path::new(if self == Self::Disk { DIR } else { low::DIR })
    }
    fn name(self) -> &'static str {
        if self == Self::Disk { "disk" } else { "ram" }
    }
}

fn issue(component: &str, scope: &str, code: &str) -> Value {
    let (message, action, message_en, action_en) = match code {
        "CMP_SUPERVISOR" => (
            "Нет связи с супервизором.",
            "Проверьте запуск контейнера через native-entrypoint.sh и журнал RouterOS. Не перезапускайте при незавершённом восстановлении.",
            "Supervisor unavailable.",
            "Check native-entrypoint.sh and the RouterOS log. Do not restart during recovery."),
        "CMP_PENDING" => (
            "Супервизор выполняет обновление.", "Дождитесь результата. Не повторяйте установку.",
            "Supervisor update in progress.", "Wait for the result. Do not submit another installation."),
        "CMP_STALLED" => (
            "Больше пяти минут нет подтверждения от супервизора.",
            "Проверьте журнал контейнера, uvpnc-update.json и transaction. Сохраните файлы восстановления. Не удаляйте блокировку вручную.",
            "No supervisor confirmation for over five minutes.",
            "Check the container log, uvpnc-update.json and transaction. Preserve recovery files and leave the lock in place."),
        "CMP_LIVE" => (
            "Не удалось проверить установленный файл.",
            "Проверьте права владельца, целостность и доступность файла в контейнере.",
            "The installed executable could not be verified.", "Check its ownership, integrity and availability in the container."),
        "CMP_INCOMPLETE" => (
            "Нет файла .next или его контрольной суммы.",
            "Завершите копирование или отложите остаток загрузки и заново выберите выпуск.",
            "The .next file or its checksum is missing.",
            "Finish copying or set aside the partial download and select the release again."),
        "CMP_DIGEST" => (
            "Контрольная сумма подготовленной сборки недействительна.",
            "Отложите повреждённые файлы и повторите загрузку из официального выпуска.",
            "The staged build failed checksum verification.",
            "Set aside the damaged files and download the official release again."),
        "CMP_ELF" => (
            "Файл не подходит для запуска на этой платформе.",
            "Проверьте архитектуру и право запуска. Отложите неподходящую сборку.",
            "The file cannot run on this platform.",
            "Check architecture and execute permissions. Set aside the incompatible build."),
        "CMP_DUPLICATE" => (
            "Подготовленная сборка уже установлена.", "Отложите дубликат, чтобы загрузить другую версию.",
            "The staged build is already installed.", "Set the duplicate aside to download another version."),
        "CMP_CONFLICT" => (
            "Подготовленные файлы есть и на диске, и в ОЗУ.",
            "Сверьте контрольные суммы и отложите лишнюю копию.",
            "Files are staged both on disk and in RAM.", "Compare the checksums and set one copy aside."),
        "CMP_RAM" => (
            "Супервизор не поддерживает установку из ОЗУ.",
            "Отложите сборку в ОЗУ. Для установки с диска освободите место под новый файл и резерв 8 МиБ.",
            "The supervisor does not support RAM installation.",
            "Set the RAM build aside. For disk installation allow space for the new file and an 8 MiB reserve."),
        "CMP_ACCESS" => (
            "Не удалось безопасно прочитать каталог или файлы обновления.",
            "Проверьте владельца и права доступа к каталогу и файлам .next и .next.sha256. Символические ссылки не поддерживаются.",
            "Cannot safely read the update directory or files.",
            "Check ownership and access to the directory, .next and .next.sha256. Symbolic links are unsupported."),
        "CMP_ABI" => (
            "Последняя сборка несовместима с супервизором или режимом TCP.",
            "Отложите эту сборку и выберите совместимый выпуск или обновите образ целиком.",
            "The last build is incompatible with the supervisor or TCP mode.",
            "Set this build aside and select a compatible release or update the entire image."),
        "CMP_PROBE_TIMEOUT" => (
            "Проверка совместимости превысила 8 секунд.",
            "Проверьте загрузку процессора и свободную ОЗУ перед новой попыткой.",
            "The compatibility check exceeded 8 seconds.",
            "Check CPU load and available RAM before retrying."),
        "CMP_WRITE" => (
            "Супервизор не смог записать обновление.",
            "Проверьте свободное место и доступность каталога для записи.",
            "The supervisor could not write the update.",
            "Check available space and directory write permissions."),
        "CMP_REJECTED" => (
            "Супервизор отклонил предыдущую сборку.",
            "Проверьте SHA-256, платформу и право запуска. Подготовьте совместимую сборку заново.",
            "The supervisor rejected the previous build.",
            "Check SHA-256, platform and execute permissions. Stage a compatible build again."),
        "CMP_RECOVERED" => (
            "Последняя сборка не запустилась. Возвращена предыдущая версия.",
            "Проверьте работу ядра и журнал контейнера. Выберите другой выпуск.",
            "The last build failed to start. The previous version was restored.",
            "Check the core and container log. Select another release."),
        "CMP_RESTORE_FAILED" => (
            "Восстановление не подтверждено.",
            "Не перезагружайте устройство. Сохраните резерв из ОЗУ и проверьте журнал контейнера.",
            "Recovery is unconfirmed.",
            "Do not reboot. Save the RAM backup and inspect the container log."),
        _ => unreachable!(),
    };
    json!({"code":code, "component":component, "scope":scope, "blocking":scope!="history",
           "message":message,"action":action,"message_en":message_en,"action_en":action_en})
}

// Include the inode and change time on Linux. An atomic replacement can have
// the same size and timestamp as an earlier file. Never use a cached hash at
// the commit boundary.
fn identity(m: &fs::Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}:{}:{}:{}", m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec())
    }
    #[cfg(not(unix))]
    { format!("{}:{:?}", m.len(), m.modified().ok()) }
}

pub(super) fn cached(path: &Path) -> Checked<String> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<std::collections::HashMap<PathBuf, (String, String)>>> = OnceLock::new();
    let stamp = identity(&regular(path, LIMIT)?);
    let mut cache = CACHE.get_or_init(Default::default).lock().map_err(|_| BUSY)?;
    if let Some((saved, hash)) = cache.get(path) {
        if stamp == *saved { return Ok(hash.clone()); }
    }
    let hash = digest(path)?;
    if identity(&regular(path, LIMIT)?) != stamp { return Err(CHANGED); }
    cache.insert(path.to_owned(), (stamp, hash.clone()));
    Ok(hash)
}

fn owned(m: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o022 == 0
    }
    #[cfg(not(unix))]
    { let _ = m; true }
}

fn slot_file(path: &Path, max: u64) -> Checked<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && m.len() <= max && owned(&m) => Ok(Some(m)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(UNSAFE),
    }
}

struct Stage {
    paths: Vec<PathBuf>,
    token: String,
    digest: Option<String>,
    problem: Option<&'static str>,
}

fn inspect(root: &Path, kind: Kind, scope: Scope, fresh: bool) -> Checked<Option<Stage>> {
    match fs::symlink_metadata(root) {
        Ok(m) if m.is_dir() && owned(&m) => (),
        Err(e) if e.kind() == ErrorKind::NotFound && scope == Scope::Ram => return Ok(None),
        _ => return Err(UNSAFE),
    }
    let file = root.join(format!("{}.next", kind.name()));
    let sum = suffix(&file, "sha256");
    let bin = slot_file(&file, LIMIT)?;
    let checksum = slot_file(&sum, 4096)?;
    if bin.is_none() && checksum.is_none() { return Ok(None); }
    #[cfg(target_os = "linux")]
    if scope == Scope::Ram {
        use std::os::unix::fs::MetadataExt;
        let dir = File::open(root).map_err(|_| UNSAFE)?;
        if dir.metadata().map_err(|_| UNSAFE)?.mode() & 0o077 != 0 || !crate::storage::ram::is_tmpfs(&dir) {
            return Err(UNSAFE);
        }
    }
    let mut paths = Vec::new();
    let mut fingerprint = Sha256::new();
    fingerprint.update(format!("{}:{}",kind.name(),scope.name()));
    let mut actual = None;
    for (p, meta) in [(&file, &bin), (&sum, &checksum)] {
        if let Some(m) = meta {
            let hash = if m.len() == 0 {
                String::new()
            } else if fresh || p == &sum {
                digest(p)?
            } else {
                cached(p)?
            };
            let stamp = identity(m);
            if identity(&fs::symlink_metadata(p).map_err(|_| CHANGED)?) != stamp {
                return Err(CHANGED);
            }
            if p == &file && !hash.is_empty() { actual = Some(hash.clone()); }
            fingerprint.update(format!("|{}:{stamp}:{hash}",paths.len()));
            paths.push(p.clone());
        }
    }
    let problem = if bin.is_none() || checksum.is_none() {
        Some("CMP_INCOMPLETE")
    } else if actual.is_none() || manifest(&file).ok() != actual {
        Some("CMP_DIGEST")
    } else if !executable(bin.as_ref().unwrap()) || crate::components::check_elf(&file).is_err() {
        Some("CMP_ELF")
    } else {
        None
    };
    // Include which files exist, even for an island consisting of just an
    // empty checksum or binary. Never move a different staging pair.
    fingerprint.update([u8::from(bin.is_some()), u8::from(checksum.is_some())]);
    Ok(Some(Stage{paths,token:format!("{:x}",fingerprint.finalize()),digest:actual,problem}))
}

fn executable(m: &fs::Metadata) -> bool {
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; m.permissions().mode() & 0o100 != 0 }
    #[cfg(not(unix))]
    { let _ = m; true }
}

fn scan(kind: Kind, row: &mut Value, issues: &mut Vec<Value>) {
    if row["current"].is_null() {
        issues.push(issue(kind.name(),"live","CMP_LIVE"));
    }
    let mut stages = Vec::new();
    for scope in [Scope::Disk, Scope::Ram] {
        match inspect(scope.root(),kind,scope,false) {
            Err(_) => issues.push(issue(kind.name(),scope.name(),"CMP_ACCESS")),
            Ok(Some(stage)) => stages.push((scope,stage)),
            Ok(None) => (),
        }
    }
    if stages.len()>1 {
        issues.push(issue(kind.name(),"both","CMP_CONFLICT"));
    }
    let mut slots = Vec::new();
    for (scope,stage) in &stages {
        let problem = stage.problem.or_else(|| {
            if row["current"].as_str() == stage.digest.as_deref() { Some("CMP_DUPLICATE") }
            else if *scope == Scope::Ram && !ram_capable() { Some("CMP_RAM") }
            else { None }
        });
        if let Some(code) = problem {
            issues.push(issue(kind.name(),scope.name(),code));
        } else if stages.len()==1 && !issues.iter().any(|v| v["component"]==kind.name()) {
            row["next"] = json!(stage.digest);
            if *scope == Scope::Ram { row["next_ram"] = true.into(); }
        }
        slots.push(json!({"scope":scope,"token":stage.token,"digest":stage.digest}));
    }
    row["stages"] = json!(slots);
}

fn pending_code(request: &Path, transaction: &Path, now: SystemTime) -> Option<&'static str> {
    let age = [request,transaction].iter().filter_map(|path| {
        let m = fs::symlink_metadata(path).ok()?;
        now.duration_since(m.modified().ok()?).ok()
    }).min()?;
    Some(if age >= Duration::from_secs(300) { "CMP_STALLED" } else { "CMP_PENDING" })
}

// A local result file can be stale or corrupt. Never relay arbitrary fields,
// paths, command output or user-supplied strings to the browser.
fn receipt(raw: &Value) -> Option<Value> {
    let component = raw["component"].as_str().filter(|v| matches!(*v,"panel"|"mihomo"))?;
    let result = raw["result"].as_str()?;
    let mut value = json!({"component":component,"result":result});
    if matches!(result, "restarted"|"failed") && component=="mihomo" {
        let id = raw["request"].as_str()?;
        if id.len()>39 || id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) { return None; }
        value["request"] = id.into();
        return Some(value);
    }
    let code = match result {
        "ready" => None,
        "recovered" => Some("CMP_RECOVERED"),
        "restore_failed" => Some("CMP_RESTORE_FAILED"),
        "rejected" => Some(match raw["code"].as_str() {
            Some(c @ ("CMP_ABI"|"CMP_PROBE_TIMEOUT"|"CMP_WRITE")) => c,
            _ => "CMP_REJECTED",
        }),
        _ => return None,
    };
    if let Some(c) = code { value["code"] = c.into(); }
    value["digest"] = raw["digest"].as_str().filter(|s|valid(s))?.into();
    value["rollback"] = raw["rollback"].as_bool()?.into();
    value["ram"] = raw["ram"].as_bool().unwrap_or(false).into();
    Some(value)
}

pub(super) fn status() -> Value {
    let mut issues = Vec::new();
    let mut items = [info(Kind::Panel),info(Kind::Mihomo)];
    let busy = pending();
    let supervised = supervised();
    if busy {
        let code = pending_code(Path::new(REQUEST),&journal(),SystemTime::now()).unwrap_or("CMP_PENDING");
        issues.push(issue("all","supervisor",code));
    } else {
        if !supervised { issues.push(issue("all","supervisor","CMP_SUPERVISOR")); }
        if !crate::components::component_busy() {
            scan(Kind::Panel,&mut items[0],&mut issues);
            scan(Kind::Mihomo,&mut items[1],&mut issues);
        }
    }
    let report = result_path();
    let result = regular(&report,4096).ok().and_then(|_| File::open(report).ok()).and_then(|file|{
        let stamp = identity(&file.metadata().ok()?);
        let value:Value = serde_json::from_reader(file.take(4097)).ok()?;
        Some((format!("{:x}",Sha256::digest(stamp)),receipt(&value)?))
    });
    let (id, value) = result.unwrap_or_default();
    if !busy {
        if let (Some(component), Some(code)) = (value["component"].as_str(), value["code"].as_str()) {
            issues.push(issue(component, "history", code));
        }
    }
    json!({"ok":true,"fixpack":crate::native::FIXPACK,"supervised":supervised,"can_restart":can_restart(),"ram_updates":ram_capable(),
           "disk_budget":crate::storage::Target::Upgrade.check(0).unwrap_or(0),"busy":busy,
           "transfer":crate::components::progress_report(),"result":value,"result_id":id,
           "items":items,"issues":issues})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    component: Kind,
    scope: Scope,
    current: String,
    token: String,
    confirm: bool,
}

fn hold(root: &Path, request: &Request) -> Checked<PathBuf> {
    if !request.confirm || !valid(&request.token) || !valid(&request.current) {
        return Err(CHANGED);
    }
    let stage = inspect(root,request.component,request.scope,true)?.ok_or(CHANGED)?;
    if stage.token != request.token { return Err(CHANGED); }
    let nonce = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|_| HOLD)?.as_nanos();
    let destination = root.join(format!("held-{}-{nonce}",request.component.name()));
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    { use std::os::unix::fs::DirBuilderExt; dir.mode(0o700); }
    dir.create(&destination).map_err(|_| HOLD)?;
    sync_dir(&destination).map_err(|_| HOLD)?;
    // No copy of a large executable is needed. The destination is a private,
    // new directory on this filesystem. Never overwrite a previous hold.
    for (i,p) in stage.paths.iter().enumerate() {
        let dest = destination.join(p.file_name().ok_or(UNSAFE)?);
        if fs::rename(p, &dest).is_err() {
            if i==0 { return Err(HOLD); }
            // If another writer has claimed the original slot, leave the
            // moved file safely in held-* instead of replacing that writer.
            let first = &stage.paths[0];
            let saved = destination.join(first.file_name().ok_or(UNSAFE)?);
            return Err(if fs::hard_link(saved,first).is_ok() { HOLD } else { PARTIAL });
        }
        sync_dir(&dest).map_err(|_| PARTIAL)?;
    }
    sync_dir(&destination).map_err(|_| PARTIAL)?;
    Ok(destination)
}

pub(super) fn isolate(args: &Value) -> Checked<Value> {
    let req:Request = serde_json::from_value(args.clone()).map_err(|_| CHANGED)?;
    if crate::veth::moving() || crate::router::image_update::busy()
        || Path::new("/etc/mihomo/native/router-pending.json").exists() {
        return Err(BUSY);
    }
    let _writer = crate::storage::writer()?;
    if pending() || digest(req.component.live())? != req.current { return Err(CHANGED); }
    let held = hold(req.scope.root(),&req)?;
    Ok(json!({"ok":true,"held":held,"scope":req.scope}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        let nonce = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("uvpnc-stage-{name}-{nonce}"));
        fs::create_dir(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path,fs::Permissions::from_mode(0o700)).unwrap();
        }
        path
    }

    fn read(path: &Path) -> Stage {
        inspect(path,Kind::Panel,Scope::Disk,false).unwrap().unwrap()
    }

    #[test]
    fn stage_repair_is_explicit_bound_to_exact_contents_and_preserves_every_copy() {
        let root = fixture("stale");
        let binary = root.join("panel.next");
        let sum = root.join("panel.next.sha256");
        let others = ["panel.rescue", "panel.previous", "panel.previous.sha256", "mihomo.next"];
        for item in others { fs::write(root.join(item),b"untouched").unwrap(); }
        assert!(inspect(&root,Kind::Panel,Scope::Disk,true).unwrap().is_none());
        fs::write(&binary,b"original").unwrap();
        let stage = read(&root);
        assert_eq!(stage.problem,Some("CMP_INCOMPLETE"));
        let mut req=Request{component:Kind::Panel,scope:Scope::Disk,confirm:false,
            token:stage.token,current:"b".repeat(64)};
        assert_eq!(hold(&root,&req),Err(CHANGED));
        req.confirm=true;
        fs::write(&binary,b"replaced").unwrap();
        assert_eq!(hold(&root,&req),Err(CHANGED));
        req.token=read(&root).token;
        fs::write(&sum,b"wrong").unwrap();
        assert_eq!(hold(&root,&req),Err(CHANGED));
        let stage=read(&root);
        assert_eq!(stage.problem,Some("CMP_DIGEST"));
        req.token=stage.token;
        let held=hold(&root,&req).unwrap();
        assert_eq!(fs::read(held.join("panel.next")).unwrap(),b"replaced");
        assert_eq!(fs::read(held.join("panel.next.sha256")).unwrap(),b"wrong");
        assert!(inspect(&root,Kind::Panel,Scope::Disk,true).unwrap().is_none());
        assert_eq!(hold(&root,&req),Err(CHANGED));
        for item in others { assert_eq!(fs::read(root.join(item)).unwrap(),b"untouched"); }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stage_type_elf_and_input_paths_are_checked() {
        let root=fixture("kind");
        let file=root.join("panel.next");
        let sum=suffix(&file,"sha256");
        fs::create_dir(&file).unwrap();
        assert!(inspect(&root,Kind::Panel,Scope::Disk,false).is_err());
        fs::remove_dir(&file).unwrap();
        fs::write(&sum,b"unused").unwrap();
        assert_eq!(read(&root).problem,Some("CMP_INCOMPLETE"));
        fs::write(&file,b"plain text").unwrap();
        fs::write(&sum,digest(&file).unwrap()).unwrap();
        assert_eq!(read(&root).problem,Some("CMP_ELF"));
        let args=json!({"component":"panel","scope":"disk","token":"a".repeat(64),
                        "current":"b".repeat(64),"confirm":true});
        for (key,value) in [("path","/tmp/file"),("scope","previous"),("component","../mihomo")] {
            let mut bad=args.clone();
            bad[key]=value.into();
            assert!(serde_json::from_value::<Request>(bad).is_err());
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stalled_diagnosis_is_read_only_and_result_fields_are_bounded() {
        let root=fixture("pending");
        let request=root.join("request");
        let txn=root.join("transaction");
        fs::write(&request,b"control").unwrap();
        let modified=fs::metadata(&request).unwrap().modified().unwrap();
        assert_eq!(pending_code(&request,&txn,modified+Duration::from_secs(299)),Some("CMP_PENDING"));
        assert_eq!(pending_code(&request,&txn,modified+Duration::from_secs(300)),Some("CMP_STALLED"));
        assert_eq!(fs::read(&request).unwrap(),b"control");
        let mut raw=json!({"component":"panel","digest":"f".repeat(64),"result":"rejected",
                           "rollback":false,"code":"CMP_ABI","untrusted":"secret"});
        let safe=receipt(&raw).unwrap();
        assert_eq!(safe["code"],"CMP_ABI");
        assert!(!safe.to_string().contains("secret"));
        raw["code"]="secret".into();
        assert_eq!(receipt(&raw).unwrap()["code"],"CMP_REJECTED");
        raw["result"]="secret".into();
        assert!(receipt(&raw).is_none());
        fs::remove_dir_all(&root).unwrap();
    }
}
