//! Local and transferable configuration backups, action history and live diagnostics.
#[cfg(target_os = "linux")]
mod apk_ram;
pub(crate) mod command;
mod legacy;
mod portable;
#[cfg(test)]
pub(crate) use portable::portable_roundtrip;
pub(crate) mod supervised;
use crate::native;
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
type Checked<T> = Result<T, &'static str>;
const LOG: &str = "/etc/mihomo/native/events.json";
const KEY: &str = "/etc/mihomo/native/.backup-key";
const CACHE: &str = if crate::components::AMD64 {
    "/etc/mihomo/native/versions-amd64.json"
} else if crate::components::I386 {
    "/etc/mihomo/native/versions-386.json"
} else if crate::components::ARMV7 {
    "/etc/mihomo/native/versions-armv7.json"
} else {
    "/etc/mihomo/native/versions.json"
};
const BACKUP: &str = "uvpnc.rust/1";
static EVENTS: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
static SERIAL: AtomicU64 = AtomicU64::new(1);
static BACKUPS: Mutex<()> = Mutex::new(());
static PACKAGES: Mutex<()> = Mutex::new(());

// Native dispatch and completion run on the same thread, including in the
// queue worker. Only explicit form validation may suppress an immediate error.
thread_local! {
    static REJECTED_INPUT: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}
pub(crate) fn reject_input(error: &'static str) -> &'static str {
    REJECTED_INPUT.set(Some(error));
    error
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn token(key: &str) -> &str {
    if key.len() <= 40
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b"_-".contains(&b))
    {
        key
    } else {
        "other"
    }
}
fn active(item: &Value) -> bool {
    matches!(s(&item["state"]), "running" | "queued")
}
const HISTORY:usize=100;
fn trim(q: &mut VecDeque<Value>) {
    // Active commands never displace completed commands, even on restart.
    let mut kept=0;
    q.retain(|row| {
        if active(row) {return true}
        kept+=1;
        kept<=HISTORY
    });
}
// Keep only bounded, non-secret facts. A receipt can contain provider credentials.
fn event(key: u64, module: &str, action: &str, path: &str, args: &Value, queued: bool) -> Value {
    let mut row = json!({"key":key, "at":now(), "module":module, "action":action,
        "state":if queued {"queued"} else {"running"}, "queued":queued});
    if let Some(rev) = args["revision"].as_u64() {
        row["revision"] = rev.into();
    }
    if path == "/api/native/edit" {
        row["edit"] = true.into();
    }
    if native::immediate_request(path, args) {
        row["immediate"] = true.into();
    }
    if module == "network" {
        let kind = s(&args["args"]["kind"]);
        if matches!(
            kind,
            "rules" | "routes" | "clients" | "groups" | "hosts" | "zones" | "dhcp"
        ) {
            row["kind"] = kind.into();
        }
    }
    row
}

pub fn queued(path: &str, args: &Value) -> Checked<u64> {
    let module = if matches!(path, "/api/native/edit" | "/api/native/run") {
        token(s(&args["module"]))
    } else {
        ""
    };
    let action = if module.is_empty() {
        token(path.rsplit('/').next().unwrap_or(""))
    } else {
        token(s(&args["action"]))
    };
    // Preserve ordering and the worker receipt, without creating a public
    // history entry for a latency measurement or a discarded draft.
    let n = SERIAL.fetch_add(1, Ordering::Relaxed);
    if silent_action(module, action) {
        return Ok(n);
    }
    let row = event(n, module, action, path, args, true);
    let mut q = EVENTS.lock().map_err(|_| "Журнал операций недоступен")?;
    q.push_front(row);
    trim(&mut q);
    persist(&q);
    Ok(n)
}
// Only verified address ranges and counts, never request bodies, lease names or credentials.
pub(crate) fn note_lan_sync(id: u64, report: &Value) {
    let mut q = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(row) = q.iter_mut().find(|r| r["key"] == id && r["module"]=="network" && r["action"]=="client_sync") {
        let summary = [("added","Добавлено"),("removed","Удалено"),("unchanged","Без изменений"),("kept","Сохранено вручную"),
            ("panel_added","Добавлено пробросов"),("panel_removed","Удалено пробросов"),
            ("panel_unchanged","Пробросов без изменений"),("panel_conflicts","Конфликтов порта 19091")]
            .into_iter().map(|(key,title)| {
                let addresses = report[key].as_array().map(Vec::as_slice).unwrap_or_default();
                let mut part = format!("{title} {}",addresses.len());
                if matches!(key,"added"|"removed"|"panel_added"|"panel_removed"|"panel_conflicts") && !addresses.is_empty() {
                    let subset = addresses.iter().filter_map(Value::as_str)
                        .filter(|s| s.len() <= 18 && s.bytes().all(|c| c.is_ascii_digit() || c==b'.' || c==b'/'))
                        .take(4).collect::<Vec<_>>();
                    part.push_str(&format!(" ({})",subset.join(", ")));
                }
                part
            }).collect::<Vec<_>>().join(" · ");
        row["message"] = summary.into();
    }
}

// Return true only when the error belongs in the private editor receipt.
pub fn stage(id: u64, state: &str, elapsed: Option<Duration>, error: Option<&str>) -> bool {
    stage_result(id, state, elapsed, error, None)
}
pub fn stage_result(id: u64, state: &str, elapsed: Option<Duration>, error: Option<&str>, result: Option<&Value>) -> bool {
    let mut q = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(index) = q.iter().position(|r| r["key"] == id) else {
        return false;
    };
    let item = &mut q[index];
    item["state"] = state.into();
    if editor_rejection(item, error) {
        q.remove(index);
        persist(&q);
        return true;
    }
    if state == "running" {
        item["started"] = now().into();
    }
    if let Some(d) = elapsed {
        item["ms"] = (d.as_millis() as u64).into();
    }
    if let Some(e) = error {
        // Keep the original error and the failed inverse together after restart.
        let limit = if e.starts_with(crate::router::transaction::PREFIX) { 1400 } else { 360 };
        item["message"] = e.chars().take(limit).collect::<String>().into();
    }
    if state == "done" && item["module"] == "system" && item["action"] == "versions" {
        if let Some(report) = result {
            catalog_result(item, &report["errors"]);
        }
    }
    if state != "running" {
        item["finished"]=now().into();
        command::attach(item);
        trim(&mut q);
        persist(&q);
    }
    false
}
// Listing routes and opening GeoDAT categories must not consume the bounded
// action history, write to flash or displace failures from the toolbar.
fn silent_action(module: &str, action: &str) -> bool {
    (action == "probe" && matches!(module, "" | "vpn")) || (module.is_empty() && action=="discard")
}
fn editor_rejection(item: &Value, error: Option<&str>) -> bool {
    let rejected = REJECTED_INPUT.replace(None);
    draft_error(item) || (item["immediate"] == true && item["state"] == "error"
        && rejected.is_some() && rejected == error)
}

// Match only settings operations that stop before publishing the shared draft.
// Downloads (including VPN refresh, GeoDAT and domain refresh), restore,
// activation and interrupted jobs remain diagnosable. Old logs can lack "edit".
fn draft_error(row: &Value) -> bool {
    if row["state"] != "error" || row["immediate"] == true {
        return false;
    }
    let module = s(&row["module"]);
    let action = s(&row["action"]);
    match (module, action) {
        ("" | "scenario", "draft") | ("scenario", "settings" | "select")
        | ("channel", "select") | ("library", "create" | "clone" | "rename" | "delete" | "import_file")
        | ("automation", "save_task" | "delete_task" | "save_balancer" | "delete_balancer" | "profile_strategy" | "clone_profile")
        | ("network", "upsert" | "replace" | "reset" | "remove" | "toggle" | "up" | "down"
            | "client_change" | "client_lease" | "domain_filters" | "domain_clear" | "domain_dns"
            | "domain_add" | "domain_enable" | "domain_disable" | "domain_delete")
        | ("geo", "target" | "mirrors" | "register" | "delete")
        | ("vpn", "import" | "profile_channel" | "automation" | "assign_client" | "set_enabled" | "delete" | "reset") => true,
        ("vpn", "connection") => row["edit"] == true,
        ("vpn", "subscription") => row["draft_only"] == true,
        _ => false,
    }
}
fn visible(row: &Value) -> bool {
    !silent_action(s(&row["module"]), s(&row["action"])) && !draft_error(row)
}
fn inspection(module: &str, action: &str) -> bool {
    silent_action(module, action)
        || matches!(
            (module, action),
            ("diagnostics","connections" | "trace" | "health")
                | ("geo", "browse" | "catalog" | "index_search")
                | ("network", "routes_page" | "router_zones")
                | ("router" | "scenario", "inspect")
                | ("scenario", "legacy" | "lookup" | "capture" | "export_file")
                | ("system", "legacy_preview" | "veth-check" | "memory-read")
                | ("upgrade", "status" | "versions" | "preview")
                | ("image", "check")
                | ("vpn", "delete_preview" | "subscription_address")
        )
}

pub(crate) type Ticket = (u64, Instant);

pub fn track(post: bool, path: &str, args: &Value) -> Option<Ticket> {
    REJECTED_INPUT.set(None);
    if !post || crate::queue::in_worker() {
        return None;
    }
    let module = token(s(&args["module"]));
    let action = token(
        args["action"]
            .as_str()
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or("")),
    );
    if inspection(module, action)
        || (path != "/api/native/edit" && matches!(action, "connection" | "subscription"))
    {
        return None;
    }
    if matches!(
        action,
        "portable_challenge"
            | "events"
            | "status"
            | "inventory"
            | "cleanup_scan"
            | "details"
            | "connections"
            | "components"
            | "logs"
            | "preview"
            | "leases"
            | "profile"
            | "compatibility"
            | "rule_counts"
            | "reports"
            | "domains"
            | "router_clients"
            | "router_diff" | "router_audit" | "guard_status" | "routes_page"
    ) {
        return None;
    }
    let n = SERIAL.fetch_add(1, Ordering::Relaxed);
    let row = event(n, module, action, path, args, false);
    let mut q = EVENTS.lock().ok()?;
    q.push_front(row);
    trim(&mut q);
    Some((n, Instant::now()))
}
fn persist(q: &VecDeque<Value>) {
    let _ = native::save(LOG, &json!(q));
}
// A restart must leave evidence of an interrupted release operation even
// when no other request reached the ledger during a long download.
pub(crate) fn checkpoint_component(id: u64, client: &str) -> Checked<()> {
    let mut q = EVENTS.lock().map_err(|_| "Журнал операций недоступен")?;
    let item = q.iter_mut()
        .find(|row| row["key"] == id && row["module"] == "components" && row["state"] == "running")
        .ok_or("В журнале нет операции обновления")?;
    if !client.is_empty() {
        item["component"] = client.into();
        item["message"] = client.into();
    }
    command::attach(item);
    native::save(LOG, &json!(&*q))
}

pub fn finish((id, at): Ticket, error: Option<&'static str>) {
    finish_result((id, at), error, None);
}
pub fn finish_result((id, at): Ticket, error: Option<&'static str>, result: Option<&Value>) {
    let message = error.map(crate::router::transaction::message);
    stage_result(id, if error.is_some() { "error" } else { "done" }, Some(at.elapsed()), message.as_deref(), result);
}
pub(crate) fn public_queue_count() -> usize {
    EVENTS.lock().unwrap_or_else(|e|e.into_inner()).iter()
        .filter(|item|visible(item) && active(item)).count()
}
pub fn summary() -> Value {
    let mut q = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    supervised::reconcile(&mut q);
    summarize(&q)
}
pub(crate) fn observed_summary()->Value{
    let q=EVENTS.lock().unwrap_or_else(|e|e.into_inner());
    summarize(&q)
}
pub(crate) fn observed_entries()->Value{
    let q=EVENTS.lock().unwrap_or_else(|e|e.into_inner());
    json!(q.iter().filter(|v|visible(v)).map(command::brief).collect::<Vec<_>>())
}
pub(crate) fn observed_events()->Value{
    json!({"entries":observed_entries(),"pool":crate::pool::status(),"tasks":crate::automation::reports()})
}
fn summarize(q: &VecDeque<Value>) -> Value {
    // Filter before taking the latest 30 so hidden events cannot displace real failures.
    let q: Vec<_> = q.iter().filter(|v| visible(v)).collect();
    let pending = q.iter().filter(|v| active(v)).count();
    let waiting = q.iter().filter(|v| v["state"] == "queued").count();
    let failures: Vec<_> = q
        .iter()
        .take(30)
        .filter(|r| matches!(s(&r["state"]), "error" | "interrupted"))
        .map(|r| json!([r["key"], r["at"]]))
        .collect();
    json!({"running":pending,"waiting":waiting,"failures":failures,"error":q.iter().find(|v|!active(v)).is_some_and(|v|matches!(s(&v["state"]),"error"|"interrupted"))})
}
pub(crate) fn entries() -> Value {
    let mut q = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    supervised::reconcile(&mut q);
    let entries: Vec<_> = q.iter().filter(|v| visible(v)).map(command::brief).collect();
    json!(entries)
}
pub fn events() -> Value {
    json!({"entries":entries(),"pool":crate::pool::status(),"tasks":crate::automation::reports()})
}
pub fn start() {
    if let Ok(old) = native::read(LOG) {
        let mut q = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        for mut row in old.as_array().into_iter().flatten().cloned() {
            if active(&row) && !supervised::awaiting(&row) {
                row["state"] = "interrupted".into();
                row["message"] =
                    "Панель перезапущена. Проверьте конфигурацию перед повтором действия".into()
            }
            SERIAL.fetch_max(
                row["key"].as_u64().unwrap_or_default().saturating_add(1),
                Ordering::Relaxed,
            );
            if visible(&row) {
                q.push_back(row);
            }
        }
        trim(&mut q);
        supervised::reconcile(&mut q);
    }
}
fn random<const N: usize>() -> Checked<[u8; N]> {
    let mut v = [0; N];
    SystemRandom::new()
        .fill(&mut v)
        .map_err(|_| "Недоступен генератор случайных чисел")?;
    Ok(v)
}
fn backup_key() -> Checked<LessSafeKey> {
    let _guard = BACKUPS.lock().map_err(|_| "Идёт резервирование")?;
    if !Path::new(KEY).exists() {
        native::save(KEY, &json!(STANDARD.encode(random::<32>()?)))?
    }
    let key = STANDARD
        .decode(s(&native::read(KEY)?))
        .map_err(|_| "Недоступен ключ копии")?;
    make_key(&key)
}
fn make_key(key: &[u8]) -> Checked<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::CHACHA20_POLY1305, key).map_err(|_| "Проверьте ключ")?,
    ))
}
fn seal(value: &Value, key: &LessSafeKey) -> Checked<Value> {
    let mut data = serde_json::to_vec(value).map_err(|_| "Ошибка создания копии")?;
    if data.len() > 8 * 1024 * 1024 {
        return Err("Слишком большая копия");
    }
    let nonce = random::<12>()?;
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(BACKUP),
        &mut data,
    )
    .map_err(|_| "Не удалось защитить копию")?;
    Ok(
        json!({"format":BACKUP,"created":now(),"nonce":STANDARD.encode(nonce),"data":STANDARD.encode(data)}),
    )
}
fn open(value: &Value, key: &LessSafeKey) -> Checked<Value> {
    let err = "Копия повреждена или создана на другом томе";
    if value["format"] != BACKUP {
        return Err("Неизвестный формат копии");
    }
    let nonce = STANDARD.decode(s(&value["nonce"])).map_err(|_| err)?;
    let mut data = STANDARD.decode(s(&value["data"])).map_err(|_| err)?;
    let raw = key
        .open_in_place(
            Nonce::try_assume_unique_for_key(&nonce).map_err(|_| err)?,
            Aad::from(BACKUP),
            &mut data,
        )
        .map_err(|_| err)?;
    serde_json::from_slice(raw).map_err(|_| err)
}
// Store only the applied configuration. RouterOS intent travels inside the
// authenticated payload, never as an instruction supplied by the browser.
fn backup_payload(base: &Value, modules: Value) -> Checked<Value> {
    let mut saved = json!({
        "id":base["id"], "edits":base["edits"], "overrides":base["overrides"],
        "routeros":crate::router::backup::export(base)?,
    });
    saved["modules"] = modules;
    Ok(saved)
}

fn validate_routeros(saved: &Value) -> Checked<()> {
    // Applied network policies are portable, one-shot lease and address-list
    // edits are not. router::transact consumes these before publication.
    for key in ["dhcp", "captured"] {
        let edits = &saved["modules"]["network"][key];
        if !edits.is_null() && !edits.as_array().is_some_and(Vec::is_empty) {
            return Err("В копии обнаружены незавершённые действия RouterOS");
        }
    }
    // Older archives lack this field. Do not invent a default failure policy
    // or allow a malformed section to turn into an implicit omission.
    if let Some(section) = saved.get("routeros") {
        crate::router::backup::validate(section)?;
    }
    Ok(())
}

fn local_archive(saved: &Value, key: &LessSafeKey) -> Checked<Value> {
    validate_routeros(saved)?;
    let mut result = seal(saved, key)?;
    if saved["routeros"]["incomplete"] == true {
        result["routeros_incomplete"] = true.into();
    }
    Ok(result)
}

fn local_restore(args: &Value, key: &LessSafeKey) -> Checked<Value> {
    let saved = open(args, key)?;
    if !saved["modules"].is_object() || !saved["id"].is_string() {
        return Err("Нет сохранённого состояния");
    }
    validate_routeros(&saved)?;
    Ok(saved)
}

pub fn restore(args: &Value, base: &Value) -> Checked<Value> {
    if args["format"] == legacy::FORMAT {
        return legacy::restore(args, base);
    }
    if args["format"] == portable::FORMAT {
        return portable::restore(args);
    }
    local_restore(args, &backup_key()?)
}
const APK: [&str; 13] = [
    "openvpn",
    "wireguard-tools-wg",
    "sing-box",
    "xray",
    "busybox",
    "apk-tools",
    "ca-certificates",
    "iptables-legacy",
    "nftables",
    "musl",
    "libssl3",
    "libcrypto3",
    "python3",
];
fn apk_list() -> Value {
    let db = std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default();
    let mut items = installed_packages(&db);
    items.as_object_mut().unwrap().retain(|k,_| APK.contains(&k.as_str()));
    items
}
fn installed_packages(db: &str) -> Value {
    let mut items = json!({});
    for paragraph in db.split("\n\n") {
        let f = |tag: &str| paragraph.lines().find_map(|l| l.strip_prefix(tag));
        if let Some(k) = f("P:") {
            items[k] = f("V:").into();
        }
    }
    items
}
const APK_SIZE: &str = "Не удалось определить размер пакета и зависимостей. Обновите список версий";

fn apk_peak(plan: &Value, installed: &Value, name: &str, version: &str) -> Checked<u64> {
    let mut found = false;
    let mut total = 0u64;
    for row in plan.as_array().ok_or(APK_SIZE)? {
        let package = row["name"].as_str().ok_or(APK_SIZE)?;
        let ver = row["version"].as_str().ok_or(APK_SIZE)?;
        if package == name {
            if ver != version {
                return Err(APK_SIZE);
            }
            found = true; // Include the requested package even for apk fix.
        } else if installed[package] == ver {
            continue;
        }
        // --no-cache streams each archive. Only extracted files consume disk.
        let files = row["installed-size"].as_u64().ok_or(APK_SIZE)?;
        total = total.checked_add(files).ok_or(APK_SIZE)?;
    }
    found.then_some(total).ok_or(APK_SIZE)
}

fn apk_command(cmd: &str, names: &[&str], shm: Option<u64>) -> Command {
    let mut apk = Command::new("/sbin/apk");
    // Disable both index and package caching, including /etc/apk/cache.
    // Some RouterOS containers have no /dev/shm. Streaming still works there.
    apk.arg("--no-cache").arg(cmd).args(names);
    if shm.is_some_and(|free| free > 0) {
        apk.env("TMPDIR", "/dev/shm");
    } else {
        apk.env_remove("TMPDIR");
    }
    apk
}

fn package(cmd: &str, names: &[&str]) -> Checked<String> {
    run_apk(apk_command(cmd, names, crate::storage::ram::shm()))
}
fn run_apk(mut command:Command)->Checked<String>{
    let mut child = command.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "В образе нет менеджера APK")?;
    // Recursive JSON output can exceed the pipe capacity. Keep the timeout
    // active while consuming it and bound memory even for a broken repository.
    use std::io::Read;
    let stdout = child.stdout.take().ok_or(APK_SIZE)?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(1024 * 1024 + 1).read_to_end(&mut bytes).map(|_| bytes)
    });
    let begin = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => {
                return Err("Не удалось выполнить операцию APK. Проверьте репозитории и сеть")
            }
            _ if begin.elapsed().as_secs() > 38 => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Превышено время ожидания APK");
            }
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    let out = reader.join().ok().and_then(Result::ok)
        .filter(|s| s.len() <= 1024 * 1024).ok_or("Нет ответа от APK")?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}
fn available() -> Checked<Value> {
    let mut args = vec!["--all-matches", "--available", "--no-progress"];
    args.extend(APK);
    let output = package("list", &args)?;
    let mut rows = json!({});
    for line in output.lines() {
        for name in APK {
            if let Some(ver) = line
                .strip_prefix(&format!("{name}-"))
                .and_then(|v| v.split_whitespace().next())
                .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
            {
                if rows[name].is_null() {
                    rows[name] = json!([])
                }
                if let Some(list) = rows[name].as_array_mut() {
                    if !list.iter().any(|v| v == ver) {
                        list.push(ver.into())
                    }
                }
            }
        }
    }
    if rows == json!({}) {
        return Err("Индекс пакетов недоступен");
    }
    Ok(rows)
}
// The same conditional GitHub response supplies the visible list and the
// approved archives for the running architecture. Keep the prior list on a failed or partial fetch.
fn merge_catalog(cache: &mut Value, catalog: &Value, errors: &mut Value) {
    for name in crate::components::SOURCES {
        if let Some(err) = catalog[name]["error"].as_str() {
            errors[name] = err.into();
        }
        if catalog[name]["tags"]
            .as_array()
            .is_some_and(|t| !t.is_empty())
        {
            cache["releases"][name] = catalog[name]["tags"].clone();
            cache["verified_at"][name] = catalog[name]["checked"].clone();
        }
    }
}

// Store only the names of unavailable sources in the public operation log.
fn catalog_result(item: &mut Value, errors: &Value) {
    let sources = [("uvpnc", "Universal VPN Core"),
        ("sing-box", "sing-box"), ("xray", "Xray"), ("apk", "Alpine")];
    let missing: Vec<_> = sources.iter().filter_map(|&(key, label)| {
        (errors[key].is_string() || (errors["github"].is_string()
            && crate::components::SOURCES.contains(&key))).then_some(label)
    }).collect();
    if !missing.is_empty() {
        item["state"] = if missing.len() == sources.len() { "error" } else { "partial" }.into();
        item["message"] = format!("Не удалось проверить {}", missing.join(", ")).into();
    }
}

fn merge_native(cache: &mut Value, result: Checked<Value>, errors: &mut Value) {
    match result {
        Ok(item) => {
            cache["uvpnc"] = item;
            cache["verified_at"]["uvpnc"] = now().into();
        }
        // Keep the last known release and its original verification time.
        // upgrade::github::download still rechecks the live tag and digest.
        Err(e) => errors["uvpnc"] = e.into(),
    }
}

fn versions() -> Checked<Value> {
    let _lock = PACKAGES
        .try_lock()
        .map_err(|_| "Уже выполняется операция с пакетами")?;
    if crate::upgrade::pending() || crate::components::component_busy() {
        return Err("Дождитесь завершения обновления компонентов");
    }
    let mut cache = native::read(CACHE)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let mut errors = json!({});
    let native_release = std::thread::Builder::new()
        .name("native-release".into())
        .spawn(crate::upgrade::github::catalog);
    let apk = std::thread::Builder::new()
        .name("apk-list".into())
        .spawn(available);
    match crate::components::catalog() {
        Ok(data) => merge_catalog(&mut cache, &data, &mut errors),
        Err(e) => errors["github"] = e.into(),
    }
    match apk
        .ok()
        .and_then(|h| h.join().ok())
        .unwrap_or(Err("Нет ответа APK"))
    {
        Ok(rows) => {
            cache["apk"] = rows;
            cache["verified_at"]["apk"] = now().into();
        }
        Err(e) => errors["apk"] = e.into(),
    }
    let release = native_release.ok().and_then(|h| h.join().ok()).unwrap_or(Err("Нет ответа GitHub"));
    merge_native(&mut cache, release, &mut errors);
    cache["errors"] = errors;
    cache["checked"] = now().into();
    native::save(CACHE, &cache)?;
    Ok(cache)
}
fn components() -> Value {
    let mut versions = apk_list();
    let mut core = crate::dashboard::snapshot()["system"]["core"].clone();
    if s(&core).is_empty() {
        if let Ok(v) = native::query("/version") {
            if let Some(tag) = v["version"].as_str().filter(|v| {
                v.len() <= 64
                    && v.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b))
            }) {
                core = tag.into();
            }
        }
    }
    versions["mihomo"] = core;
    versions["panel"] = native::PANEL_VERSION.into();
    let names = APK
        .into_iter()
        .filter(|n| APK[..4].contains(n) || !versions[*n].is_null())
        .collect::<Vec<_>>();
    let mut cache = native::read(CACHE).unwrap_or(Value::Null);
    let builds = crate::upgrade::github::component_choices(&mut cache);
    json!({"installed":versions,"cache":cache,"mihomo_builds":builds,"names":names,
        "github":crate::components::snapshot(),"apk":Path::new("/sbin/apk").is_file()})
}
pub(crate) fn packages_busy() -> bool {
    PACKAGES.try_lock().is_err()
}
fn manage(args: &Value) -> Checked<Value> {
    let _lock = PACKAGES
        .try_lock()
        .map_err(|_| "Уже выполняется операция с пакетами")?;
    {
        // A supervisor request must observe PACKAGES locked, or already be
        // visible here. Don't hold CHANGE during apk network operations.
        let _admission = native::CHANGE
            .try_lock()
            .map_err(|_| "Дождитесь завершения изменения конфигурации")?;
        if crate::upgrade::pending() || crate::components::component_busy() {
            return Err("Дождитесь завершения обновления панели, ядра или VPN-клиентов");
        }
    }
    let name = s(&args["name"]);
    let version = s(&args["version"]);
    if !APK.contains(&name) {
        return Err("Пакет недоступен");
    }
    let optional = APK[..4].contains(&name);
    match s(&args["operation"]) {
        "delete" if optional => {
            package("del", &["--no-progress", name])?;
        }
        "install" => {
            let catalog = native::read(CACHE)?;
            if version.is_empty()
                || !catalog["apk"][name]
                    .as_array()
                    .is_some_and(|versions| versions.iter().any(|v| v == version))
            {
                return Err("Сначала обновите доступные версии");
            }
            let spec = format!("{name}={version}");
            let _writer = crate::storage::writer()?;
            let root = crate::storage::Target::Apk;
            crate::storage::ram::check(0)?;
            let query = package("query", &["--recursive", "--fields",
                "name,version,installed-size", "--format", "json", "--no-progress", &spec])
                .map_err(|_| APK_SIZE)?;
            let plan = serde_json::from_str(&query).map_err(|_| APK_SIZE)?;
            let db = std::fs::read_to_string("/lib/apk/db/installed").map_err(|_| APK_SIZE)?;
            let installed = installed_packages(&db);
            let peak=apk_peak(&plan,&installed,name,version)?;
            #[cfg(target_os = "linux")]
            if crate::storage::low::needed(root,peak)? {
                apk_ram::install(name,version,peak,installed[name]==version)?;
                let mut status=components();
                status["ram_update"]=true.into();
                return Ok(status);
            }
            root.check(peak)?;
            crate::storage::ram::check(0)?;
            if installed[name] == version {
                package("fix", &["--no-progress", "--reinstall", name])?;
            } else {
                package("add", &["--no-progress", &spec])?;
            }
        }
        _ => return Err("Операция недоступна"),
    }
    Ok(components())
}
pub fn run(action: &str, args: &Value, base: &Value) -> Checked<Value> {
    match action {
        "legacy_preview" => legacy::preview(args, base),
        "portable_challenge" => portable::challenge(),
        "portable" => portable::export(args, base),
        "backup" => {
            let modules = base.get("modules").cloned().unwrap_or_else(|| json!({}));
            local_archive(&backup_payload(base, modules)?, &backup_key()?)
        }
        "versions" => versions(),
        "components" => Ok(components()),
        "package" => manage(args),
        "events" => Ok(events()),
        "clear" => {
            let mut q = EVENTS.lock().map_err(|_| "Не удалось открыть журнал")?;
            q.retain(active);
            persist(&q);
            Ok(json!({"ok":true}))
        }
        "core" => native::query("/version"),
        "connections" => {
            let response = native::query("/connections")?;
            let rows:Vec<_>=response["connections"].as_array().into_iter().flatten().take(400).map(|r|json!({
       "source":r["metadata"]["sourceIP"],"network":r["metadata"]["network"],"host":r["metadata"]["host"],
       "port":r["metadata"]["destinationPort"],"rule":r["rule"],"route":r["chains"].as_array().and_then(|a|a.last()),"upload":r["upload"],"download":r["download"]
    })).collect();
            Ok(json!({"rows":rows}))
        }
        _ => Err("Неизвестная системная операция"),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_peak_includes_reinstall_and_changed_dependencies_only() {
        let installed = installed_packages("P:openvpn\nV:2\n\nP:lib\nV:1\n\nP:other\nV:2\n");
        let row = |name,version| json!({"name":name,"version":version,"file-size":5,"installed-size":17});
        let plan = json!([row("openvpn","2"),row("lib","2"),row("other","2"),row("new","1")]);
        assert_eq!(apk_peak(&plan,&installed,"openvpn","2"), Ok(51));
        assert_eq!(apk_peak(&plan,&installed,"openvpn","1"), Err(APK_SIZE));
        assert_eq!(apk_peak(&json!([]),&installed,"openvpn","2"), Err(APK_SIZE));
        let mut broken = plan;
        broken[1]["file-size"] = Value::Null;
        assert_eq!(apk_peak(&broken,&installed,"openvpn","2"), Ok(51));
        broken[1]["installed-size"] = Value::Null;
        assert_eq!(apk_peak(&broken,&installed,"openvpn","2"), Err(APK_SIZE));
        broken[1]["installed-size"] = u64::MAX.into();
        assert_eq!(apk_peak(&broken,&installed,"openvpn","2"), Err(APK_SIZE));
    }
    #[test]
    fn apk_disables_disk_cache_with_or_without_tmpfs() {
        use std::ffi::OsStr;
        for action in ["list", "query", "fix", "add", "del"] {
            for shm in [None, Some(0), Some(4096)] {
                let cmd = apk_command(action, &["--no-progress", "openvpn"], shm);
                assert!(cmd.get_args().eq(["--no-cache", action, "--no-progress", "openvpn"]));
                let tmp = cmd.get_envs().find(|(k, _)| *k == "TMPDIR").unwrap().1;
                assert_eq!(tmp, (shm == Some(4096)).then(|| OsStr::new("/dev/shm")));
            }
        }
    }
    #[test]
    fn native_catalog_preserves_release_and_original_timestamp_during_outage() {
        let mut cache = json!({"uvpnc":{"tag":"v0.83b"},"verified_at":{"uvpnc":123}});
        let mut errors = json!({});
        merge_native(&mut cache, Err("timeout"), &mut errors);
        assert_eq!(cache["uvpnc"]["tag"], "v0.83b");
        assert_eq!(cache["verified_at"]["uvpnc"], 123);
        let mut job = json!({"state":"done"});
        catalog_result(&mut job, &errors);
        assert_eq!(job["state"],"partial");
        assert_eq!(job["message"],"Не удалось проверить Universal VPN Core");
        catalog_result(&mut job, &json!({"apk":"a","github":"b","uvpnc":"c"}));
        assert_eq!(job["state"],"error");
        let mut empty = json!({});
        merge_native(&mut empty, Err("offline"), &mut errors);
        assert!(empty.get("uvpnc").is_none());
        let mut fresh = json!({});
        merge_native(&mut cache, Ok(json!({"tag":"v0.84b"})), &mut fresh);
        assert_eq!(cache["uvpnc"]["tag"], "v0.84b");
        assert!(cache["verified_at"]["uvpnc"].as_u64().unwrap() > 123);
        assert_eq!(fresh,json!({}));
    }
    #[test]
    fn component_versions_keep_previous_when_source_fails() {
        let mut cache = json!({"releases":{"mihomo":["v1.19.34"],"xray":["v26.1.1"]}});
        let mut errors = json!({});
        merge_catalog(
            &mut cache,
            &json!({
                "mihomo":{"error":"timeout"},
                "xray":{"checked":123,"tags":["v26.2.1","v26.1.1"]},
                "sing-box":{"tags":[],"error":"offline"}
            }),
            &mut errors,
        );
        assert_eq!(cache["releases"]["mihomo"], json!(["v1.19.34"]));
        assert_eq!(cache["releases"]["xray"], json!(["v26.2.1", "v26.1.1"]));
        assert_eq!(cache["verified_at"]["xray"], 123);
        assert_eq!(errors, json!({"sing-box":"offline"}));
    }

    #[test]
    fn opening_pages_does_not_consume_action_history() {
        for (module, action) in [
            ("geo", "catalog"),
            ("geo", "index_search"),
            ("geo", "browse"),
            ("network", "routes_page"),
            ("scenario", "inspect"),
            ("router", "inspect"),
        ] {
            assert!(inspection(module, action));
        }
        assert!(inspection("scenario", "legacy"));
        assert!(inspection("vpn", "subscription_address"));
        assert!(inspection("", "discard"));
        assert!(track(true,"/api/native/discard",&json!({})).is_none());
        for state in ["done","running","queued","error"] {
            assert!(!visible(&json!({"module":"","action":"discard","state":state})));
        }
        assert!(visible(&json!({"module":"","action":"draft"})));
        assert!(inspection("scenario", "lookup"));
        assert!(inspection("scenario", "capture"));
        let args = json!({"revision":14,"args":{"kind":"rules","row":{"password":"secret"}}});
        let item = event(2, "network", "upsert", "/api/native/edit", &args, true);
        assert_eq!(item["revision"], 14);
        assert_eq!(item["kind"], "rules");
        assert!(!item.to_string().contains("secret"));
        assert!(!inspection("geo", "refresh"));
        assert!(!inspection("vpn", "subscription"));
        for module in ["", "vpn"] {
            assert!(inspection(module, "probe"));
            for state in ["done", "queued", "running", "error", "interrupted"] {
                assert!(!visible(
                    &json!({"module":module,"action":"probe","state":state})
                ));
            }
        }
        assert!(visible(
            &json!({"module":"vpn","action":"refresh","state":"error"})
        ));
        assert!(visible(&json!({"module":"automation","action":"run"})));
        assert!(track(true, "/api/native/probe", &json!({})).is_none());
        assert!(track(
            true,
            "/api/native/run",
            &json!({"module":"vpn","action":"probe"})
        )
        .is_none());
    }

    #[test]
    fn keep_a_hundred_commands_in_addition_to_active_jobs() {
        let mut rows:VecDeque<_>=(1..=140).rev().map(|n|json!({"state":"done","key":n})).collect();
        rows[0]["state"]="queued".into();
        rows[139]["state"]="running".into();
        trim(&mut rows);
        assert_eq!(rows.len(),102);
        assert_eq!(rows[100]["key"],40);
        assert_eq!(rows[101]["key"],1);
        rows[0]["state"]="done".into();
        trim(&mut rows);
        assert_eq!(rows.len(),101);
        assert_eq!(rows[99]["key"],41);
        assert_eq!(rows[100]["key"],1);
    }

    #[test]
    fn rejected_draft_is_local_but_downloads_and_apply_failures_are_public() {
        let mut rows = VecDeque::new();
        for (module, action) in [
            ("", "draft"), ("scenario", "settings"), ("library", "create"), ("library", "clone"),
            ("network", "upsert"), ("network", "client_change"), ("automation", "save_task"),
            ("vpn", "connection"), ("geo", "register")
        ] {
            let mut item = event(1082, module, action, "/api/native/edit", &json!({}), true);
            for state in ["done", "running", "queued", "interrupted", "canceled"] {
                item["state"] = state.into();
                assert!(visible(&item));
            }
            item["state"] = "error".into();
            assert!(!visible(&item));
            rows.push_back(item);
        }
        // Legacy logs explicitly marked subscription edits saved in the draft.
        let local = json!({"module":"vpn","action":"subscription","draft_only":true,"state":"error"});
        assert!(!visible(&local));
        let lost = json!({"module":"network","action":"upsert","state":"error"});
        rows.extend(std::iter::repeat_n(lost, 32));
        assert_eq!(summarize(&rows), json!({"running":0,"waiting":0,"failures":[],"error":false}));
        for (module, action) in [
            ("", "apply"), ("", "policy"), ("", "switch"), ("upgrade", "install"),
            ("vpn", "refresh"), ("vpn", "usage"), ("vpn", "subscription"),
            ("network", "domain_refresh"), ("geo", "preset"), ("geo", "refresh"),
            ("automation", "run_task"), ("system", "restore")
        ] {
            assert!(visible(&json!({"state":"error","module":module,"action":action,"edit":true})));
        }
        rows.push_back(json!({"key":1083,"at":30,"module":"","action":"apply","state":"error"}));
        assert_eq!(summarize(&rows)["failures"], json!([[1083,30]]));
        assert_eq!(summarize(&rows)["error"], true);
    }

    #[test]
    fn immediate_failures_are_visible_except_for_explicit_input_rejection() {
        let path = "/api/native/edit";
        for action in ["subscription", "connection", "refresh", "usage", "delete", "set_enabled"] {
            let args = json!({"module":"vpn","action":action,"revision":7,
                "args":{"subscription":"s","refresh":false,"url":"SECRET"}});
            let mut item = event(5, "vpn", action, path, &args, true);
            assert_eq!(item["immediate"], true);
            assert!(item.get("draft_only").is_none());
            assert!(!item.to_string().contains("SECRET"));
            item["state"] = "error".into();
            assert!(visible(&item));
            assert!(!editor_rejection(&item, Some("Не удалось применить")));
            let err = reject_input("Проверьте параметры");
            assert!(editor_rejection(&item, Some(err)));
            assert!(!editor_rejection(&item, Some(err)));
            reject_input("Проверьте параметры");
            assert!(!editor_rejection(&item, Some("Ошибка применения")));
        }
        for (module, action) in [("", "draft"), ("scenario", "settings")] {
            let row = json!({"module":module,"action":action,"immediate":true,"state":"error"});
            assert!(visible(&row));
            assert!(!editor_rejection(&row, Some("Ошибка применения")));
        }
        for action in ["subscription", "connection"] {
            assert!(track(true, "/api/native/run", &json!({"module":"vpn","action":action})).is_none());
        }
    }

    #[test]
    fn backup_authenticates_all_settings() {
        let a = make_key(&[1; 32]).unwrap();
        let b = make_key(&[2; 32]).unwrap();
        let data = json!({"name":"private","modules":{"vpn":{"key":"secret"}}});
        let mut blob = seal(&data, &a).unwrap();
        assert!(!blob.to_string().contains("secret"));
        assert!(open(&blob, &b).is_err());
        assert_eq!(open(&blob, &a).unwrap(), data);
        blob["data"] = "AAAA".into();
        assert!(open(&blob, &a).is_err());
    }
    #[test]
    fn local_routeros_policy_is_authenticated_and_legacy_absence_is_preserved() {
        let key = make_key(&[7; 32]).unwrap();
        let mut saved = json!({"id":"aabbcc1122334455","modules":{}});
        let legacy = seal(&saved, &key).unwrap();
        let restored = local_restore(&legacy, &key).unwrap();
        assert!(restored.get("routeros").is_none());
        for field in ["dhcp", "captured"] {
            let mut pending = saved.clone();
            pending["modules"]["network"][field] = json!([{"id":"old","action":"disable"}]);
            assert!(local_restore(&seal(&pending, &key).unwrap(), &key).is_err());
        }
        saved["routeros"] = json!({"version":1,"managed":true,"guard":{
            "mode":"individual","locks":["192.168.53.7"],"dns":"9.9.9.9"}});
        let mut archive = local_archive(&saved, &key).unwrap();
        assert!(archive.get("routeros").is_none());
        assert!(!archive.to_string().contains("192.168.53.7"));
        archive["routeros"] = json!({"script":"ignore"});
        archive["routeros_incomplete"] = true.into();
        assert_eq!(local_restore(&archive, &key).unwrap(), saved);
        saved["routeros"]["guard"]["command"] = "invalid".into();
        assert!(local_restore(&seal(&saved, &key).unwrap(), &key).is_err());
        saved["routeros"] = json!({"version":1,"managed":true,"guard":null,"incomplete":true});
        let archive = local_archive(&saved, &key).unwrap();
        assert_eq!(archive["routeros_incomplete"], true);
        assert_eq!(local_restore(&archive, &key).unwrap(), saved);
    }
    #[test]
    fn no_secret_in_queue() {
        assert_eq!(token("https://provider/token"), "other");
        assert_eq!(token("set_enabled"), "set_enabled")
    }
}
