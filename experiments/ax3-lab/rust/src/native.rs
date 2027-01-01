//! Standalone ax³ experiment. Only the catalog can address a snapshot.
//! The durable selection and all policy edits share one atomic commit point.
use crate::{apply, dashboard, merge, panel, pool};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::sync::{Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

#[cfg(all(test, target_arch = "aarch64"))]
#[path = "router/ax3_scenario.rs"]
mod active_exports;
#[cfg(all(test, target_arch = "aarch64"))]
#[path = "vpn/ax3_channels.rs"]
mod active_channels;

#[path = "native_draft.rs"]
mod draft;
mod restore;
#[path = "setup_probe.rs"]
mod setup_probe;
pub(crate) use setup_probe::temporary_child;
#[cfg(target_os = "linux")]
mod boot_space;
#[path = "native_immediate.rs"]
mod immediate;
#[path = "native_reader.rs"]
pub(crate) mod reader;
pub(crate) use immediate::immediate_request;

pub(crate) const PANEL_VERSION: &str = match option_env!("UVPNC_BUILD_VERSION"){Some(v)=>v,None=>"0.93b"};
pub(crate) const FIXPACK: &str = match option_env!("UVPNC_BUILD_VERSION"){Some(v)=>v,None=>"0.93b-fix1"};
const ROOT: &str = "/etc/mihomo/native";
const API: &str = "http://127.0.0.1:9090";
pub(crate) const ACTIVE: &str = "/etc/mihomo/native/active.json";
const RUN: &str = "/etc/mihomo/native/run.json";
const CATALOG: &str = "/etc/mihomo/native/catalog.json";
type Checked<T> = Result<T, &'static str>;
pub static CHANGE: Mutex<()> = Mutex::new(());
static VIEW: RwLock<Value> = RwLock::new(Value::Null);
#[cfg(test)]
pub(crate) fn browser_fixture(view:Value){
    *VIEW.write().unwrap()=view;
}
pub(crate) fn diagnostic_labels() -> crate::diagnostics::Labels {
    let view = VIEW.read().unwrap_or_else(|e| e.into_inner());
    if view["pending"] == true {
        return crate::diagnostics::Labels::default();
    }
    crate::diagnostics::Labels::from_view(&view)
}
static START: OnceLock<Instant> = OnceLock::new();
pub(crate) fn uptime_seconds()->u64{
    START.get_or_init(Instant::now).elapsed().as_secs()
}
pub(crate) const PROBE_LIMIT: usize = 10;

// The toolbar and background callers can also reach the core without
// passing through the interactive queue. Share one limit across them.
#[derive(Default)]
struct ProbePool {
    active: Mutex<usize>,
    available: Condvar,
}
struct ProbePermit<'a>(&'a ProbePool);
impl ProbePool {
    fn acquire(&self) -> ProbePermit<'_> {
        let count = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let mut count = self.available.wait_while(count, |n| *n >= PROBE_LIMIT)
            .unwrap_or_else(|e| e.into_inner());
        *count += 1;
        ProbePermit(self)
    }
}
impl Drop for ProbePermit<'_> {
    fn drop(&mut self) {
        *self.0.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.available.notify_one();
    }
}
static PROBES: std::sync::LazyLock<ProbePool> = std::sync::LazyLock::new(ProbePool::default);

pub fn enabled() -> bool {
    std::env::var("UVPNC_NATIVE").as_deref() == Ok("1")
}

pub(crate) fn read(path: &str) -> Checked<Value> {
    let bytes = crate::read_snapshot(Path::new(path)).map_err(|e| {
        match (e.kind(), path) {
            (std::io::ErrorKind::PermissionDenied, ACTIVE) =>
                "Нет доступа к native/active.json. Проверьте владельца файла и режим privileged",
            (std::io::ErrorKind::PermissionDenied, CATALOG) =>
                "Нет доступа к native/catalog.json. Проверьте владельца файла и режим privileged",
            (std::io::ErrorKind::PermissionDenied, RUN) =>
                "Нет доступа к native/run.json. Проверьте владельца файла и режим privileged",
            (std::io::ErrorKind::PermissionDenied, _) => "Нет доступа к файлу конфигурации",
            _ => "Ошибка чтения конфигурации",
        }
    })?;
    let mut value = serde_json::from_slice(&bytes).map_err(|_| "Ошибка формата конфигурации")?;
    if path == ACTIVE { crate::rule_ids::restore_keys(&mut value); }
    Ok(value)
}

// A privileged boot can see the ordinary container root as a different UID.
// Only hand a fresh private inode to that user when the image and the existing
// volume agree. Never take the owner from a replaceable destination file.
pub(crate) fn sync_config(file: &fs::File, path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    if path.parent() == Some(Path::new(ROOT))
        || (path.starts_with("/etc/mihomo/profile-runtime") && path.ends_with("pool.json"))
    {
        use std::os::unix::fs::{fchown, MetadataExt};
        let parent = fs::symlink_metadata(path.parent().unwrap())?;
        if parent.uid() != 0 && unsafe { libc::geteuid() } == 0 {
            let image = fs::symlink_metadata("/usr/local/bin/native-entrypoint.sh")?;
            let catalog = fs::symlink_metadata(CATALOG)?;
            let owner = (parent.uid(), parent.gid());
            if !parent.is_dir() || !image.is_file() || !catalog.is_file()
                || matches!(owner.0, 65534 | u32::MAX)
                || matches!(owner.1, 0 | 65534 | u32::MAX)
                || (image.mode() | catalog.mode() | parent.mode()) & 0o022 != 0
                || (image.uid(), image.gid()) != owner
                || (catalog.uid(), catalog.gid()) != owner
            {
                return Err(std::io::ErrorKind::PermissionDenied.into());
            }
            fchown(file, Some(owner.0), Some(owner.1))?;
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = path;
    file.sync_all()
}

const NO_SPACE: &str = "Недостаточно места для записи конфигурации. Освободите место на накопителе";

fn write_error(e: std::io::Error, fallback: &'static str) -> &'static str {
    if matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded) {
        NO_SPACE
    } else {
        fallback
    }
}

pub(crate) fn save(path: &str, data: &Value) -> Checked<()> {
    save_json(path, data, false)
}

pub(crate) fn save_journal(path: &str, data: &Value) -> Checked<()> {
    save_json(path, data, true)
}

fn save_json(path: &str, data: &Value, _journal: bool) -> Checked<()> {
    let tmp = format!("{path}.next");
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let compatible;
    let data = if path == ACTIVE && crate::rule_ids::has_keys(data) {
        compatible = crate::rule_ids::pack_keys(data.clone());
        &compatible
    } else { data };
    let bytes = serde_json::to_vec(data).map_err(|_| "Ошибка кодирования")?;
    if bytes.len() as u64 > crate::MAX_CONFIG {
        return Err("Размер конфигурации превышен");
    }
    // A previous boot may have left a .next file. Do not truncate or chown it.
    let _ = fs::remove_file(&tmp);
    let mut f = options
        .create_new(true)
        .write(true)
        .open(&tmp)
        .map_err(|e| write_error(e, "Не удалось создать временный файл конфигурации"))?;
    let staged = f.write_all(&bytes).and_then(|_| sync_config(&f, Path::new(path)));
    drop(f);
    let result = staged.and_then(|_| fs::rename(&tmp, path));
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            return Err("Не удалось сохранить конфигурацию. Проверьте владельца файлов и режим privileged");
        }
        return Err(write_error(e, "Не удалось сохранить изменения"));
    }
    #[cfg(unix)]
    if let Some(dir) = Path::new(path).parent() {
        // A journal must be durable before the corresponding REST mutation.
        // ACTIVE, in contrast, is committed once renamed. Returning an error
        // there would roll back the router under the new visible generation.
        let synced = fs::File::open(dir).and_then(|d| d.sync_all());
        if _journal {
            synced.map_err(|e| write_error(e, "Не удалось синхронизировать каталог журнала RouterOS"))?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    id: String,
    expected: u64,
    max_rtt_ms: f64,
    tolerance: f64,
    interval_seconds: u64,
}

impl Edit {
    fn apply(&self, id: &str, p: &mut Value) -> Checked<()> {
        if self.id != id {
            return Err("Сценарий уже сменился");
        }
        let n = p["candidate_tags"].as_array().map_or(0, Vec::len) as u64;
        if !(1..=n).contains(&self.expected)
            || !(0.0..=10000.).contains(&self.max_rtt_ms)
            || !(0.0..=1.).contains(&self.tolerance)
            || !(10..=86400).contains(&self.interval_seconds)
        {
            return Err("Проверьте размер пула, задержку, долю ошибок и интервал");
        }
        p["expected"] = self.expected.into();
        p["max_rtt_ms"] = self.max_rtt_ms.into();
        p["tolerance"] = self.tolerance.into();
        p["probe"]["interval_seconds"] = self.interval_seconds.into();
        Ok(())
    }
}

fn display_policy(p: &Value) -> Value {
    json!({"expected":p["expected"],"max_rtt_ms":p["max_rtt_ms"],"tolerance":p["tolerance"],
           "interval_seconds":p["probe"]["interval_seconds"]})
}

fn public_dns(dns: &Value) -> Value {
    let mut servers = Vec::new();
    for server in dns["nameserver"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        let s = server.split_once("://").map_or(server, |(_, v)| v);
        let host = s
            .split(['/', '#', '?'])
            .next()
            .unwrap_or("")
            .rsplit('@')
            .next()
            .unwrap_or("");
        if !host.is_empty()
            && host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".:[]-".contains(&c))
        {
            servers.push(host);
        }
    }
    json!({"mode":dns["enhanced-mode"],"upstreams":servers})
}

// Replace the old Python forwarding stub. Keep local authority separate from
// general lookups. A snapshot needing another local DNS process cannot run.
fn fix_dns(dns: &mut Value, zones: &Value) -> Checked<()> {
    let upstreams = dns["default-nameserver"].clone();
    if let Some(policy) = dns["nameserver-policy"].as_object_mut() {
        for (domain, target) in policy {
            if *target == json!(["tcp://127.0.0.1:1054"]) {
                if zones
                    .as_array()
                    .is_some_and(|v| v.iter().any(|z| z == domain))
                {
                    *target = json!([format!("udp://{}:53", crate::veth::current().gateway)]);
                } else if upstreams.as_array().is_some_and(|v| !v.is_empty()) {
                    *target = upstreams.clone();
                }
            }
        }
    }
    if dns.to_string().contains("://127.0.0.1:") {
        return Err("Требуется локальная служба DNS");
    }
    Ok(())
}

fn public_rule(text: &str) -> Option<Value> {
    let (left, target, no_resolve) = crate::scenario::pieces(text).ok()?;
    let (kind, payload) = left.split_once(',').unwrap_or((left, ""));
    Some(json!({"type":kind,"payload":payload,"target":target,"no_resolve":no_resolve}))
}

fn scenario<'a>(catalog: &'a Value, id: &str) -> Checked<&'a Value> {
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Неверный идентификатор");
    }
    catalog["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|s| s["id"] == id)
        .ok_or("Нет такого сценария")
}

fn next_revision(v: &Value) -> Value {
    v["revision"].as_u64().unwrap_or(0).saturating_add(1).into()
}
fn targets(catalog: &Value, config: &Value) -> Value {
    let mut list = json!([
        {"value":"SELECTOR","label":"Через активный профиль"},
        {"value":"DIRECT","label":"Напрямую (DIRECT)"},
        {"value":"REJECT","label":"Заблокировать"}
    ]);
    for node in catalog["nodes"].as_array().into_iter().flatten() {
        let Some(name) = node["name"].as_str().filter(|s| !s.starts_with("profile-") || node["enabled"] == true) else {
            continue;
        };
        let key = format!("CHANNEL-{name}");
        if !key.contains([',', '\n', '\r'])
            && config["proxy-groups"]
                .as_array()
                .is_some_and(|g| g.iter().any(|r| r["name"] == key))
        {
            let label = format!(
                "{} · {}",
                node["subscription"].as_str().unwrap_or("VPN"),
                node["label"].as_str().unwrap_or(name)
            );
            list.as_array_mut()
                .unwrap()
                .push(json!({"value":key,"label":label}));
        }
    }
    list
}

fn customize(id: &str, old: &Value, catalog: &mut Value, config: &mut Value) -> Checked<()> {
    let mut options = targets(catalog, config);
    if let Some(extra) = catalog["extra_targets"].as_array() {
        options
            .as_array_mut()
            .unwrap()
            .extend(extra.iter().cloned());
    }
    let original = crate::scenario::body(config)?;
    catalog["source_rules"] = original;
    catalog["dns_scope"] = crate::network::dns_scope(config, &options);
    crate::vpn::warp_dns_defaults(id, &old["modules"]["vpn"], &mut catalog["dns_scope"], config, &options)?;
    let mut params = match old["overrides"].get(id).or_else(|| {
        catalog["seed_settings"]
            .as_object()
            .map(|_| &catalog["seed_settings"])
    }) {
        Some(saved) => {
            crate::legacy_scenario::apply(config, saved, &options)?;
            saved.clone()
        }
        None => crate::settings::defaults(config)?,
    };
    if config["dns"]["ipv6"] == true {
        crate::settings::enable_aaaa(config);
        params["ipv6"] = true.into();
    }
    catalog.as_object_mut().unwrap().remove("seed_settings");
    for (key, name) in params["geo_refs"].as_object().into_iter().flatten() {
        if catalog["rule_labels"].get(key).is_some() && name.as_str().is_some_and(|s| !s.is_empty())
        {
            catalog["rule_labels"][key] = name.clone();
        }
    }
    catalog["settings"] = params;
    catalog["targets"] = options;
    catalog["draft"] = if old["id"] == id {
        old["view"]["draft"].clone()
    } else {
        Value::Null
    };
    catalog["revision"] = next_revision(&old["view"]);
    Ok(())
}

struct Candidate {
    config: Value,
    state: Value,
    view: Value,
}
// Routing presets do not prescribe an outbound. Select the corresponding
// image before flattening so only one instance of the provider pool exists.
fn transport_source(
    catalog: &mut Value,
    id: &str,
    source: String,
    channel: &Value,
) -> Checked<String> {
    let Some(name) = channel
        .as_str()
        .and_then(|v| v.strip_prefix("CHANNEL-"))
        .filter(|v| v.starts_with("profile-"))
    else {
        return Ok(source);
    };
    let chosen = scenario(catalog, id)?;
    if chosen["profile"] == name || chosen["kind"].as_str().unwrap_or("").is_empty() {
        return Ok(source);
    }
    let rows = catalog["scenarios"]
        .as_array_mut()
        .ok_or("Нет списка сценариев")?;
    let actual = rows
        .iter()
        .find(|r| r["profile"] == name && r["custom"] != true && r["builtin"] != true)
        .and_then(|r| r["id"].as_str())
        .ok_or("Канал подписки недоступен")?
        .to_owned();
    let row = rows
        .iter_mut()
        .find(|r| r["id"] == id)
        .ok_or("Сценарий недоступен")?;
    row["profile"] = name.into();
    Ok(actual)
}

fn build(id: &str, old: &Value) -> Checked<Candidate> {
    crate::system::command::step("Сборка конфигурации");
    build_view(id, old, false)
}

pub(crate) fn apply_policy_edits(edits: &Value, id: &str, model: &mut Value) -> Checked<()> {
    if let Some(edit) = edits.get(id) {
        let edit: Edit =
            serde_json::from_value(edit.clone()).map_err(|_| "Ошибка настроек отбора")?;
        edit.apply(id, &mut model["policy"])?;
    }
    Ok(())
}

// Assemble just one scenario. The caller adds client dispatch, shared rules and
// RouterOS exports exactly once. A personal scenario never compiles its siblings.
fn assemble(id: &str, old: &Value, preview_only: bool, primary: bool) -> Checked<Candidate> {
    let mut catalog = read(CATALOG)?;
    let modules = old
        .get("modules")
        .filter(|v| v.is_object())
        .cloned()
        .unwrap_or_else(blank);
    catalog["active"] = id.into();
    let mut vpn = modules.get("vpn").cloned().unwrap_or_else(blank);
    crate::vpn::catalog(&vpn, &mut catalog)?;
    // A migrated catalogue may predate the neutral profile from the setup wizard.
    // Use the same clean template, without modifying snapshots on the volume.
    let rows = catalog["scenarios"].as_array_mut().ok_or("Нет списка сценариев")?;
    let neutral = !rows.iter().any(|r| r["id"] == crate::bootstrap::BASE);
    if neutral && (id == crate::bootstrap::BASE || modules["library"]["entries"]
        .as_object().into_iter().flatten().any(|(_, r)| r["source"] == crate::bootstrap::BASE)) {
        rows.push(json!({"id":crate::bootstrap::BASE,"profile":"","name":"Без сценария","subscription":""}));
    }
    let source = crate::library::resolve(&modules["library"], id, &mut catalog)?;
    let source = if crate::vpn::channels::enabled(&vpn, &modules["main_channel"]) {
        source
    } else {
        transport_source(&mut catalog, id, source, &modules["main_channel"])?
    };
    if primary {
        crate::personal::attach(&modules["network"], &catalog, &mut vpn)?;
    }
    let source = source.as_str();
    let dynamic = crate::vpn::prepare(&vpn, &mut catalog, source)?;
    let row = scenario(&catalog, source)?;
    let mut image = match dynamic {
        Some(value) => value,
        None if neutral && source == crate::bootstrap::BASE => crate::bootstrap::baseline(),
        None => crate::bootstrap::snapshot(source)?,
    };
    let profile = image["profile"].as_str().ok_or("Нет профиля")?.to_owned();
    let plain = profile.is_empty() && source == crate::bootstrap::BASE;
    let channel = if plain {
        "DIRECT".to_owned()
    } else {
        format!("CHANNEL-{profile}")
    };
    let home = image["home"]
        .as_str()
        .ok_or("Нет каталога пула")?
        .to_owned();
    let pool_path = format!("{home}/pool.json");
    if image["id"] != source
        || image["profile"] != row["profile"]
        || image["channel"] != channel
        || (!plain
            && (!home.starts_with(&format!("/etc/mihomo/profile-runtime/{source}/"))
                || !home
                    .rsplit('/')
                    .next()
                    .is_some_and(|s| s.len() == 16 && s.bytes().all(|c| c.is_ascii_hexdigit()))
                || home.contains("..")
                || image["config"]["managed_pool_file"] != pool_path))
    {
        return Err("Некорректный профиль");
    }
    let mut state = json!({"modules":modules,"id":id,"profile":profile,"channel":channel,"home":home,
        "generation":old["generation"].as_u64().unwrap_or(0).saturating_add(1),
        "model":image["model"].take(),"edits":old["edits"],"overrides":old["overrides"]});
    apply_policy_edits(&old["edits"], id, &mut state["model"])?;
    // Only publish editor fields. An inactive task must not be instantiated
    // just to enumerate it, and shared profile names are scoped by ID.
    let dynamic_models: std::collections::BTreeMap<_, _> = vpn["nodes"]
        .as_array().into_iter().flatten()
        .filter_map(|n| Some((n["dynamic"]["id"].as_str()?, &n["dynamic"]["model"])))
        .collect();
    let mut profiles_meta = json!({});
    for item in catalog["scenarios"].as_array().into_iter().flatten() {
        let Some(k) = item["id"].as_str() else {
            continue;
        };
        if k.len() != 16 || !k.bytes().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let meta = if k == id {
            crate::automation::pool_meta(&state["model"])
        } else if item["custom"] == true || item["builtin"] == true {
            continue;
        } else if let Some(model) = dynamic_models.get(k) {
            crate::automation::pool_meta(model)
        } else if let Ok(other) = read(&format!("{ROOT}/{k}.json")) {
            crate::automation::pool_meta(&other["model"])
        } else {
            continue;
        };
        if meta.is_object() {
            profiles_meta[k] = meta
        }
    }
    catalog["profiles_meta"] = profiles_meta;
    let auto = modules.get("automation").cloned().unwrap_or_else(blank);
    let native_pool = crate::automation::configure_strategy(
        &auto,
        source,
        &mut state["model"],
        &mut image["config"],
    )?;
    if !native_pool {
        crate::automation::configure_pool(&auto, id, &mut state["model"])?;
    }
    catalog["pool_meta"] = crate::automation::pool_meta(&state["model"]);
    let mut config = if plain {
        let mut cfg = image["main"].take();
        let obj = cfg.as_object_mut().ok_or("Нет шаблона")?;
        obj.remove("managed");
        obj.remove("panel_runtime");
        cfg
    } else {
        if !native_pool {
            image["config"]["pool"] = read(&pool_path)?;
        }
        merge::merge(
            image["main"].take(),
            json!({ (profile.clone()):image["config"].take() }),
        )
        .map_err(|_| "Не удалось объединить профиль с ядром")?
    };
    fix_dns(&mut config["dns"], &image["local_zones"])?;
    config["external-controller"] = "127.0.0.1:9090".into();
    config["profile"]["store-selected"] = false.into();
    // The test volume has one active subscription profile. Channels of
    // regular nodes remain available for independent health checks.
    let mut found = false;
    for group in config["proxy-groups"].as_array_mut().ok_or("Нет групп")? {
        if group["name"] == "SELECTOR" {
            let options = group["proxies"].as_array_mut().ok_or("Нет маршрутов")?;
            if !options.iter().any(|v| v == &channel) {
                return Err("Нет канала");
            }
            options.retain(|v| v != &channel);
            options.insert(0, channel.clone().into());
            found = true;
        }
        if !plain && group["name"] == "LOADBALANCE" {
            let options = group["proxies"].as_array_mut().ok_or("Нет пула")?;
            options.retain(|v| {
                !v.as_str()
                    .is_some_and(|v| v.starts_with("CHANNEL-profile-"))
            });
            options.push(channel.clone().into());
        }
    }
    if !found {
        return Err("Нет основной группы");
    }
    catalog["active_profile"] = profile.clone().into();
    if primary {
        state["vpn_endpoints"] = crate::vpn::endpoints::collect(&vpn, &catalog)?;
    }
    crate::vpn::apply(&vpn, &mut config, &mut catalog)?;
    crate::vpn::channels::configure(&vpn, &mut config, &mut state)?;
    crate::automation::apply(&auto, &mut config, &mut catalog)?;
    check_channel(&mut config, &mut state, &mut catalog)?;
    crate::geo::apply(&modules["geo"], &mut config, &mut catalog)?;
    if let Some(settings) = old["overrides"].get(id) {
        crate::library::render(
            &modules["library"],
            id,
            &mut config,
            &mut catalog,
            preview_only,
            Some(settings),
        )?;
    } else if preview_only {
        crate::library::inspect(&modules["library"], id, &mut config, &mut catalog)?;
    } else {
        crate::library::apply(&modules["library"], id, &mut config, &mut catalog)?;
    }
    catalog["rule_labels"] = crate::rule_catalog::labels(&config, &catalog);
    customize(id, old, &mut catalog, &mut config)?;
    crate::rule_ids::scenario(id, &mut config, &mut catalog)?;
    catalog["scenario_geo"] =
        crate::scenario_geo::sources(&config, &catalog, &vpn, &modules["geo"]);
    catalog
        .as_object_mut()
        .ok_or("Нет каталога")?
        .remove("rule_categories");
    let imported = vpn["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|node| node["dynamic"]["id"] == source)
        .and_then(|node| node["dynamic"]["rules"].as_array())
        .map(Vec::len);
    catalog["panel_rules"] = crate::rule_catalog::panel_rules(
        scenario(&catalog, id)?,
        &catalog["source_rules"],
        imported,
    );
    catalog["policy"] = if native_pool {
        Value::Null
    } else {
        display_policy(&state["model"]["policy"])
    };
    Ok(Candidate { config, view: catalog, state })
}

pub(crate) fn personal_config(id: &str, old: &Value) -> Checked<(Value,Value)> {
    let mut input = json!({"modules":old["modules"],"edits":old["edits"],"overrides":old["overrides"]});
    if let Some(modules) = input["modules"].as_object_mut() {
        modules.remove("main_channel");
        modules.remove("network");
    }
    let child = assemble(id, &input, false, false)?;
    Ok((child.config, child.view))
}

fn build_view(id: &str, old: &Value, preview_only: bool) -> Checked<Candidate> {
    let Candidate {mut config, mut state, view:mut catalog} = assemble(id, old, preview_only, true)?;
    let modules = &state["modules"];
    config["uvpnc-scenarios"] = json!({"":id});
    crate::personal::compile(old, &mut config, &mut catalog)?;
    crate::geo::route(&mut config, &mut catalog)?;
    crate::network::apply(
        &modules.get("network").cloned().unwrap_or_else(blank),
        &mut config,
        &mut catalog,
    )?;
    let capture = crate::scenario_capture::configure(&mut config, &mut catalog)?;
    catalog["network"]["scenario_capture"] = capture.into();
    crate::vpn::endpoints::activate_used(&mut state, &config, &catalog)?;
    crate::vpn::endpoints::real_dns(&mut config, &state["vpn_endpoints"])?;
    catalog["network"]["ingress_version"] = 3.into();
    crate::speed::configure(&mut config, &catalog)?;
    crate::corelog::configure(&mut config)?;
    crate::tcp_ingress::configure(&mut config)?;
    crate::rule_ids::verify(&config)?;
    catalog["geo_rule_links"] = crate::geo::rule_links(&config);
    catalog["router_configured"] = crate::router::configured().into();
    let rules: Vec<_> = config["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, line)| {
            let mut shown = public_rule(line.as_str()?)?;
            shown["rule_uid"] = config["uvpnc-rule-ids"][""][i].clone();
            Some(shown)
        })
        .collect();
    catalog
        .as_object_mut()
        .ok_or("Нет каталога")?
        .remove("default");
    catalog["active"] = id.into();
    catalog["rules"] = rules.into();
    catalog["dns"] = public_dns(&config["dns"]);

    Ok(Candidate {
        config,
        state,
        view: catalog,
    })
}

// Rebuilding run.json at boot is not publication of a new transaction.
// Otherwise the journal's "to" would look committed after an interrupted apply.
fn boot_generation(old: &Value) -> u64 {
    old["generation"].as_u64().unwrap_or(1)
}

/// Hot reload sends a payload to the core without writing its startup file.
/// Refresh it under CHANGE before stopping any service, using applied data only.
pub(crate) fn snapshot_run() -> Checked<()> {
    let old = read(ACTIVE)?;
    let id = old["id"].as_str().ok_or("Нет активного сценария")?;
    let candidate = build(id, &old)?;
    save(RUN, &candidate.config)
}

// Until the first apply after a hot update the old view may lack this field.
pub(crate) fn boot_dns_mode(id: &str, route: &str) -> Option<String> {
    let name = crate::personal::branch(route);
    let config = read(RUN).ok()?;
    if config["uvpnc-scenarios"][&name] != id { return None; }
    let row = config[crate::personal::DNS].as_array()?.iter().find(|r| r["name"] == name)?;
    Some(row["dns"]["enhanced-mode"].as_str()?.to_owned())
}

pub fn prepare() -> Checked<()> {
    if !enabled() {
        return Err("Native mode disabled");
    }
    crate::bootstrap::ensure()?;
    let result = prepare_files();
    #[cfg(target_os = "linux")]
    {
        if result == Err(NO_SPACE) && boot_space::release() {
            prepare_files()?;
        } else {
            result?;
        }
        boot_space::provision();
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    result
}

// Falling back to an old run.json after hot reload can resurrect stale rules.
// Only an exact match may stand in for a failed boot-time rewrite.
fn save_boot(path: &str, value: &Value) -> Checked<()> {
    match save(path, value) {
        Err(NO_SPACE) if unchanged_boot_file(path, value) => Ok(()),
        result => result,
    }
}

fn unchanged_boot_file(path: &str, value: &Value) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else { return false };
    if !meta.is_file() || meta.len() > crate::MAX_CONFIG { return false; }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.mode() & 0o077 != 0 { return false; }
    }
    if path == ACTIVE {
        read(path).as_ref() == Ok(value)
    } else {
        crate::read_snapshot(Path::new(path)).is_ok_and(|bytes|
            serde_json::to_vec(value).is_ok_and(|expected| bytes == expected))
    }
}

fn prepare_files() -> Checked<()> {
    let old = if Path::new(ACTIVE)
        .try_exists()
        .map_err(|_| "Не удалось прочитать состояние")?
    {
        read(ACTIVE)?
    } else {
        let catalog = read(CATALOG)?;
        let mut initial = json!({"id":catalog["default"],"edits":{}});
        if let Some(strategies) = catalog["profile_strategies"].as_object() {
            initial["modules"]["automation"]["profile_strategies"] = json!(strategies);
        }
        initial
    };
    let id = old["id"].as_str().ok_or("Нет активного сценария")?;
    let mut candidate = build(id, &old)?;
    candidate.state["generation"] = boot_generation(&old).into();
    // Rebuilding a view on boot cannot change which routes RouterOS owns.
    candidate.state["published_scenario_routes"] = old["published_scenario_routes"].clone();
    candidate.state["published_scenario_capture"] = old["published_scenario_capture"].clone();
    candidate.state["published_vpn_endpoints"] = old["published_vpn_endpoints"].clone();
    if crate::migrate083::pending() {
        crate::migrate083::check_state(&old, &candidate.state)?;
    }
    crate::vpn::channels::seed(&candidate.state)?;
    crate::tcp_ingress::install()?;
    save_boot(RUN, &candidate.config)?;
    candidate.state["view"] = candidate.view;
    if old["staged"].is_object() || !old["view"]["draft"].is_null() {
        candidate.state["staged"] = old["staged"].clone();
        candidate.state["staged_overrides"] = old["staged_overrides"].clone();
        candidate.state["preview"] = old["preview"].clone();
        candidate.state["restore"] = old["restore"].clone();
        candidate.state["planned"] = old["planned"].clone();
        candidate.state["auto_geo"] = old["auto_geo"].clone();
        // Keep the draft and refresh its derived view on startup.
        // An unavailable dependency must not prevent the applied profile from booting.
        if candidate.state["preview"].is_object() {
            let _ = prepare_preview(&mut candidate.state, id);
        }
    }
    save_boot(ACTIVE, &candidate.state)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into()
}
fn core_request_error(path:&str, error:ureq::Error) -> &'static str {
    let endpoint=path.split('?').next().unwrap_or("");
    if endpoint.ends_with("/delay") || endpoint.ends_with("/healthcheck") {
        match error {
            ureq::Error::StatusCode(503) => return "Сервер не ответил",
            ureq::Error::StatusCode(504) => return "Истекло время проверки сервера",
            ureq::Error::StatusCode(404) => return "Сервер не найден в работающем ядре",
            _ => {}
        }
    }
    "Нет ответа от ядра"
}

pub(crate) fn query(path: &str) -> Checked<Value> {
    let mut res = agent()
        .get(format!("{API}{path}"))
        .call()
        .map_err(|err| core_request_error(path,err))?;
    if res.status().as_u16() != 200 {
        return Err("Ошибка ядра");
    }
    serde_json::from_reader(
        res.body_mut()
            .with_config()
            .limit(if matches!(path, "/connections" | "/connections/uvpnc-meter") {
                4 * 1024 * 1024
            } else {
                256 * 1024
            })
            .reader(),
    )
    .map_err(|_| "Нет ответа от ядра")
}

fn ip(args: &[&str]) -> Checked<String> {
    let out = Command::new("/sbin/ip")
        .arg("-4")
        .args(args)
        .output()
        .map_err(|_| "Нет iproute2")?;
    if !out.status.success() {
        return Err("Не удалось настроить маршрут контейнера");
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn route() -> Checked<()> {
    let mut eth = vec![];
    let mut tun = vec![];
    for entry in fs::read_dir("/sys/class/net")
        .map_err(|_| "Нет интерфейсов")?
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.path().join("tun_flags").exists() {
            tun.push(name)
        } else if fs::read_to_string(entry.path().join("type")).is_ok_and(|s| s.trim() == "1") {
            eth.push(name)
        }
    }
    let ([ingress], [tunnel]) = (eth.as_slice(), tun.as_slice()) else {
        return Err("Проверьте Ethernet и TUN");
    };
    ip(&["route", "replace", "table", "206", "default", "dev", tunnel])?;
    let rules = ip(&["rule", "show"])?;
    if let Some(line) = rules.lines().find(|line| line.starts_with("8099:")) {
        if !line.contains(&format!("iif {ingress} lookup 206")) {
            return Err("Конфликт правила 8099");
        }
    } else {
        ip(&[
            "rule", "add", "pref", "8099", "iif", ingress, "lookup", "206",
        ])?;
    }
    crate::tcp_ingress::verify(ingress)
}

fn verify(state: &Value) -> Checked<()> {
    let name = state["channel"].as_str().ok_or("Нет маршрута")?;
    let selected = query("/proxies/SELECTOR")?;
    if selected["now"] != name {
        let res = agent()
            .put(format!("{API}/proxies/SELECTOR"))
            .header("Content-Type", "application/json")
            .send(json!({"name":name}).to_string())
            .map_err(|_| "Не выбран канал")?;
        if res.status().as_u16() != 204 || query("/proxies/SELECTOR")?["now"] != name {
            return Err("Не выбран канал");
        }
    }
    if let Some(profile) = name.strip_prefix("CHANNEL-").filter(|p| p.starts_with("profile-")) {
        if query(&format!("/proxies/{}", pool::encode(name)))?["now"] != profile {
            return Err("Профиль не подключён");
        }
    }
    for info in state["channel_pools"].as_object().into_iter().flatten().map(|(_, v)| v) {
        let profile = info["profile"].as_str().ok_or("Нет профиля")?;
        let channel = format!("CHANNEL-{profile}");
        if channel != name && query(&format!("/proxies/{}", pool::encode(&channel)))?["now"] != profile {
            return Err("Дополнительный канал не подключён");
        }
    }
    route()
}
fn reload(c: &Candidate) -> Checked<()> {
    crate::system::command::step("Проверка совместимости ядра");
    crate::personal::check_core(&c.config)?;
    crate::system::command::step("Загрузка настроек в Mihomo");
    apply::reload(&c.config).map_err(|_| "Ядро отклонило изменения")?;
    crate::system::command::step("Проверка канала и маршрутов Mihomo");
    verify(&c.state)?;
    crate::system::command::step("Активация DNS и сетевых настроек");
    crate::network::activate(
        &c.state["modules"]
            .get("network")
            .cloned()
            .unwrap_or_else(blank),
        &c.config,
        // A rollback keeps its rebuilt view on the candidate. A committed
        // candidate has already moved that view into its persisted state.
        c.view
            .get("settings")
            .unwrap_or(&c.state["view"]["settings"]),
    )
}

fn persist(state: &Value) -> Checked<()> {
    crate::system::command::step("Сохранение настроек панели");
    save(ACTIVE, state)?;
    crate::system::command::record(||format!("Сохранена версия {}",state["view"]["revision"].as_u64().unwrap_or_default()));
    *VIEW.write().unwrap_or_else(|e| e.into_inner()) = published_view(state);
    Ok(())
}
fn publish(state: &Value) -> Checked<()> {
    persist(state)?;
    pool::trigger();
    Ok(())
}

fn commit(next: Candidate, old: &Value) -> Checked<()> {
    commit_confirmed(next, old, true)
}

fn commit_confirmed(next: Candidate, old: &Value, allow_capture: bool) -> Checked<()> {
    commit_mode(next,old,allow_capture,false)
}

fn commit_mode(mut next: Candidate, old: &Value, allow_capture: bool, local_import:bool) -> Checked<()> {
    next.state["view"] = next.view.take();
    // Reconstruct from the actual previous pool, not the boot snapshot.
    let prev = old["id"].as_str().ok_or("Нет активного сценария")?;
    let previous = build(prev, old)?;
    let plan = if local_import {
        for field in ["published_scenario_routes","published_scenario_capture","published_vpn_endpoints"] {
            next.state[field]=old[field].clone();
        }
        // A catalogue edit must never turn a pending journal's "from"
        // generation into its "to" generation.
        if crate::router::recovery::pending() {
            next.state["generation"]=old["generation"].clone();
            for (_,pool) in next.state["channel_pools"].as_object_mut().into_iter().flatten() {
                pool["generation"]=old["generation"].clone();
            }
        }
        None
    } else {
        crate::system::command::step("Планирование изменений RouterOS");
        crate::router::prepare(old,&mut next.state,&next.config,allow_capture)?
    };
    crate::vpn::channels::seed(&next.state)?;
    crate::system::command::step("Подготовка подключений VPN");
    let staging = crate::vpn::stage(&next.state)?;
    let _dns = crate::personal::DNS_CHANGE.write().map_err(|_| "Не удалось переключить DNS клиентов")?;
    if let Err(e) = reload(&next)
        .and_then(|_| crate::router::commit(plan,old, &mut next.state, |state|{
            publish(state)?;
            panel::overview::publish(state,&next.config);
            Ok(())
        }))
    {
        crate::system::command::step("Восстановление предыдущей конфигурации Mihomo");
        if let Err(restore) = reload(&previous) {
            return Err(crate::router::transaction::local_restore_failed(e, restore));
        }
        return Err(e);
    }
    staging.commit();
    crate::system::command::step("Конфигурация применена");
    Ok(())
}

// Fetch missing dependencies before entering the commit section. An edit or
// scheduled handover during the fetch invalidates the entire prepared choice.
fn activate(source: Option<&str>, id: &str, route: &str, request: &Value) -> Checked<Value> {
    let old = read(ACTIVE)?;
    if request.get("revision").is_some() && request["revision"] != old["view"]["revision"] {
        return Err("Список сценариев изменился, откройте редактор повторно.");
    }
    if source.is_some_and(|src| old["id"] != src) {
        return Err("Исходный сценарий уже изменён");
    }
    if source.is_some() || old["id"] != id {
        ensure_clean(&old)?;
        let mut input = old.clone();
        let row = scenario(&old["view"], id)?;
        crate::geo::ensure_scenario(&mut input["modules"], &old["overrides"], row, &old["view"])?;
        if route.is_empty() {
            if let Some(m) = input["modules"].as_object_mut() {
                m.remove("main_channel");
            }
        } else {
            input["modules"]["main_channel"] = route.into();
        }
        let _guard = CHANGE.try_lock().map_err(|_| "Уже выполняется операция")?;
        let current = read(ACTIVE)?;
        if current["generation"] != old["generation"] || current["id"] != old["id"]
            || current["view"]["revision"] != old["view"]["revision"] {
            return Err("Конфигурация изменилась во время загрузки. Повторите выбор");
        }
        ensure_clean(&current)?;
        commit_confirmed(build(id, &input)?, &current, request["allow_capture"] != false)?;
    }
    Ok(json!({"ok":true,"active":id,"message":"Сценарий применён"}))
}

pub(crate) fn transition(source: &str, id: &str, route: &str) -> Checked<Value> {
    activate(Some(source), id, route, &Value::Null)
}

// A scheduled change targets the assignments from one committed revision only.
// The global id, global channel and settings are never changed by this path.
pub(crate) fn personal_transition(view: &Value, owner: &str, target: &str, route: &str) -> Checked<()> {
    let unchanged = |state: &Value| {
        if state["generation"] != view["generation"] || state["view"]["revision"] != view["revision"]
            || state["id"] != view["active"] || !state["view"]["personal"][owner].is_object()
        {
            return Err("Назначения сценария изменились во время выполнения задачи");
        }
        ensure_clean(state)
    };
    let mut input = read(ACTIVE)?;
    unchanged(&input)?;
    scenario(view, target)?;
    crate::personal::retarget(&mut input["modules"], owner, target, route)?;
    crate::personal::validate_client_changes(&view["network"], &input["modules"]["network"], view)?;
    let mut modules = input["modules"].take();
    crate::personal::prepare(&mut modules, &input["overrides"], view)?;
    input["modules"] = modules;
    let _guard = CHANGE.try_lock().map_err(|_| "Идёт смена профиля")?;
    let old = read(ACTIVE)?;
    unchanged(&old)?;
    let candidate = build(old["id"].as_str().ok_or("Нет активного сценария")?, &input)?;
    if candidate.state["channel"] != old["channel"] {
        return Err("Задача группы не может менять основной маршрут");
    }
    commit(candidate, &old)
}

pub(crate) fn switch(id: &str) -> Checked<Value> {
    activate(None, id, "", &Value::Null)
}
pub(crate) fn current_revision(old: &Value, request: &Value) -> Checked<String> {
    let id = old["id"].as_str().ok_or("Нет активного сценария")?;
    if request["id"] != id
        || request["revision"].as_u64().is_none()
        || request["revision"] != old["view"]["revision"]
    {
        return Err("Настройки изменились в другой вкладке. Откройте редактор заново");
    }
    Ok(id.into())
}

fn blank() -> Value {
    json!({})
}
pub(crate) fn applied_module(name: &str) -> Checked<Value> {
    Ok(read(ACTIVE)?["modules"]
        .get(name)
        .cloned()
        .unwrap_or_else(blank))
}

// Build once when publishing, including on a hot panel update. The scenario
// list can include a preview, but usage must reflect the running client policy.
fn published_view(state: &Value) -> Value {
    let mut view = presented(state);
    // A hot panel update can inherit a saved pre-IPv6 view. Re-project the
    // unmodified WARP source, without exposing other provider data or reloading
    // the running core. Explicit scenario overrides still take precedence.
    if view["dns_scope"]["retained"] == 1
        && view["dns_scope"]["groups"].as_array().is_some_and(Vec::is_empty)
    {
        let id = plan_id(state, state["id"].as_str().unwrap_or_default());
        let modules = if state["staged"].is_object() { &state["staged"] } else { &state["modules"] };
        if let Some(node) = modules["vpn"]["nodes"].as_array().into_iter().flatten()
            .find(|n| n["dynamic"]["warp"] == true && n["dynamic"]["id"] == id)
        {
            let cfg = json!({"dns":{"nameserver":node["dynamic"]["dns"]["nameserver"]}});
            let scope = crate::network::dns_scope(&cfg,&view["targets"]);
            if scope["retained"] == 0 && scope["groups"][0].is_object() {
                view["dns_scope"] = scope;
            }
        }
    }
    let network = &state["modules"]["network"];
    let mut groups = std::collections::BTreeMap::<&str, Vec<Value>>::new();
    if let Some(rows) = network["clients"].as_array() {
        if let Ok(effective) = crate::network::assigned_ids(network) {
            for row in rows {
                if !row["id"].as_str().is_some_and(|id| effective.contains(id)) {
                    continue;
                }
                if let Ok((id, _)) = crate::personal::parse(row["route"].as_str().unwrap_or_default()) {
                    groups.entry(id).or_default().push(json!({
                        "address":row["address"],"name":row["name"]
                    }));
                }
            }
        }
    }
    view["scenario_clients"] = json!(groups);
    view
}

fn presented(state: &Value) -> Value {
    let mut v = if state["preview"].is_object() {
        state["preview"].clone()
    } else {
        state["view"].clone()
    };
    // A cached view or draft may predate the running panel binary.
    let mut locked = crate::vpn::assigned_channels(&state["view"]);
    locked.extend(crate::vpn::assigned_channels(&v));
    v["assigned_channels"] = json!(locked);
    v["version"] = PANEL_VERSION.into();
    v["fixpack"] = FIXPACK.into();
    v["revision"] = state["view"]["revision"].clone();
    v["pending"] = (state["staged"].is_object() || !state["view"]["draft"].is_null()).into();
    v["planned"] = state["restore"]
        .get("id")
        .unwrap_or(&state["planned"])
        .clone();
    v["draft"] = state["view"]["draft"].clone();
    v["channel"] = state["channel"].clone();
    v["active"] = state["id"].clone();
    v["applied_policy"] = state["view"]["policy"].clone();
    v["published_scenario_capture"] = (state["published_scenario_capture"] == true).into();
    v["selective_dns"] = crate::network::selective_dns(&v).into();
    if state["restore"].is_object() {
        v["restore_info"] = restore::summary(&state["restore"]);
    }
    if v["pending"] == true {
        v["changes"] = draft::summary(state);
        // The dashboard describes the active scenario. Keep the editable
        // preview intact and expose only the applied modes, not DNS servers.
        let applied = &state["view"];
        v["applied_dns"] = json!({
            "scenario": applied["settings"]["mode"],
            "effective": applied["dns"]["mode"],
            "fake_default": applied["network"]["summary"]["fake_default"],
        });
        v["applied_clients"] = state["view"]["network"]["clients"].clone();
        let routes = &state["view"]["network"]["routes"];
        if v["network"]["routes"] != *routes {
            v["applied_routes"] = routes.clone();
        }
    }
    // Only the applied channels exist in the running core, including during draft edits.
    v["health_nodes"] = Value::Array(
        state["view"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|node| node["enabled"] == true)
            .map(|n| json!({"name":n["name"],"label":n["label"],"subscription":n["subscription"],"channel":n["channel"]}))
            .collect(),
    );
    v
}

fn ensure_clean(state: &Value) -> Checked<()> {
    if state["staged"].is_object() || !state["view"]["draft"].is_null() {
        Err("Сначала примените или отмените общий черновик")
    } else {
        Ok(())
    }
}

fn as_candidate(old: &Value) -> Value {
    let mut candidate = old.clone();
    if old["restore"]["finish_only"] == true {
        clear_draft(&mut candidate);
        return candidate;
    }
    if old["restore"].is_object() {
        for k in ["edits", "overrides"] {
            candidate[k] = old["restore"][k].clone();
        }
    }
    if old["staged"].is_object() {
        candidate["modules"] = old["staged"].clone()
    }
    for (k, v) in old["staged_overrides"].as_object().into_iter().flatten() {
        candidate["overrides"][k] = v.clone();
    }
    candidate["staged_overrides"] = Value::Null;
    if !old["view"]["draft"].is_null() {
        if let Some(id) = old["id"].as_str() {
            candidate["overrides"][plan_id(old, id)] = old["view"]["draft"].clone();
        }
    }
    candidate["staged"] = Value::Null;
    candidate["preview"] = Value::Null;
    candidate["view"]["draft"] = Value::Null;
    candidate
}
fn plan_id<'a>(old: &'a Value, id: &'a str) -> &'a str {
    old["restore"]["id"]
        .as_str()
        .or_else(|| old["planned"].as_str())
        .unwrap_or(id)
}
fn prepare_preview(old: &mut Value, id: &str) -> Checked<()> {
    crate::system::command::step("Проверка изменений общего черновика");
    draft::compact(old, id);
    if ensure_clean(old).is_ok() {
        return Ok(());
    }
    let input = as_candidate(old);
    let c = build_view(plan_id(old, id), &input, crate::bootstrap::quick_setup().is_some())?;
    old["preview"] = c.view;
    Ok(())
}

fn clear_draft(state: &mut Value) {
    state["view"]["draft"] = Value::Null;
    for key in ["staged", "staged_overrides", "restore", "planned", "auto_geo", "preview"] {
        state[key] = Value::Null;
    }
}

fn setup_draft(req: &Value) -> Checked<bool> {
    let Some(token) = req.get("setup_draft") else { return Ok(false) };
    if !token.is_string() || token.as_str() != crate::bootstrap::quick_setup().as_deref() {
        return Err("Обновите страницу быстрой настройки");
    }
    Ok(true)
}

fn modify(path: &str, request: Value) -> Checked<Value> {
    let _guard = CHANGE.try_lock().map_err(|_| "Уже выполняется операция")?;
    let mut old = read(ACTIVE)?;
    let id = current_revision(&old, &request)?;
    let staging = setup_draft(&request)?;
    let message = match path {
        "/api/native/draft" => {
            if old["restore"].is_object() {
                return Err("Сначала примените восстановление или отмените его");
            }
            let key = plan_id(&old, &id);
            if !staging && immediate::subscription(&old["view"], key) {
                return immediate::settings(&old, key, &request["settings"]);
            }
            if !request["settings"].is_object() {
                return Err("Проверьте параметры сценария");
            }
            old["view"]["draft"] = request["settings"].clone();
            prepare_preview(&mut old, &id)?;
            if ensure_clean(&old).is_ok() {
                "Нет неприменённых изменений"
            } else if old["view"]["draft"].is_null() {
                "Настройки сценария совпадают с применёнными. Остальные правки сохранены"
            } else {
                "Настройки сохранены в общем черновике"
            }
        }
        "/api/native/discard" => {
            clear_draft(&mut old);
            "Черновик отменён"
        }
        "/api/native/apply" => {
            let setup=request.get("finish_setup");
            if let Some(value)=setup {
                if !value.is_string() || value.as_str()!=crate::bootstrap::quick_setup().as_deref(){
                    return Err("Обновите страницу быстрой настройки")
                }
            }
            if ensure_clean(&old).is_err() {
                let allow = if setup.is_some() { request["allow_capture"] == true } else { request["allow_capture"] != false };
                if old["restore"]["routeros"]["managed"] == true {
                    restore::apply(&old, &id, allow)?;
                } else {
                    let next = build(plan_id(&old, &id), &as_candidate(&old))?;
                    commit_confirmed(next, &old, allow)?;
                }
            } else if setup.is_none() {
                return Err("Нет сохранённого черновика");
            } else {
                // Even an unchanged selection must be valid before finishing.
                build(&id, &old)?;
            }
            if let Some(key)=setup.and_then(Value::as_str) {
                // Publication succeeded even if dismissal needs to be retried.
                return Ok(match crate::bootstrap::dismiss_setup(key){
                    Ok(())=>json!({"ok":true,"setup_finished":true,"message":"Настройка завершена"}),
                    Err(_)=>json!({"ok":true,"setup_finished":false,"message":"Изменения применены. Повторите завершение мастера."}),
                })
            }
            return Ok(json!({"ok":true,"message":"Изменения применены"}));
        }
        _ => return Err("Неизвестная операция"),
    };
    old["view"]["revision"] = next_revision(&old["view"]);
    persist(&old)?;
    Ok(json!({"ok":true,"message":message}))
}

pub(crate) fn channel(name: &str) -> Checked<Value> {
    subscriptions(&[], name)
}
// Scheduled VPN work must not apply another tab's changes or a stale probe.
pub(crate) fn publish_subscription(before: &Value, db: Value) -> Checked<()> {
    let _guard = CHANGE
        .try_lock()
        .map_err(|_| "Занято применением настроек")?;
    let old = read(ACTIVE)?;
    ensure_clean(&old)?;
    let id = current_revision(
        &old,
        &json!({"id":before["id"], "revision":before["view"]["revision"]}),
    )?;
    if old["generation"] != before["generation"] {
        return Err("Конфигурация изменилась во время проверки подписки");
    }
    let mut next = old.clone();
    next["modules"]["vpn"] = db;
    commit(build(&id, &next)?, &old)
}
pub(crate) fn switch_subscription(src: &str, dst: &str, route: &str) -> Checked<Value> {
    use crate::automation::handover::{decision, Decision};
    let _guard = CHANGE
        .try_lock()
        .map_err(|_| "Занято применением настроек")?;
    let old = read(ACTIVE)?;
    let mut view = old["view"].clone();
    crate::vpn::usage(&mut view);
    let proxies = query("/proxies")?;
    let saved = old["channel"].as_str().ok_or("Нет маршрута")?;
    match decision(&view, &proxies["proxies"], saved, src, dst, route)? {
        Decision::Stay => return Ok(json!({"success":false})),
        Decision::Already => return Ok(json!({"success":true})),
        Decision::Switch => {}
    }
    ensure_clean(&old)?;
    let mut input = old.clone();
    input["modules"]["main_channel"] = route.into();
    let id = old["id"].as_str().ok_or("Нет активного сценария")?;
    commit(build(id, &input)?, &old)?;
    Ok(json!({"success":true}))
}

pub(crate) fn subscriptions(changes: &[(String, bool)], route: &str) -> Checked<Value> {
    let _guard = CHANGE
        .try_lock()
        .map_err(|_| "Занято применением настроек")?;
    let old = read(ACTIVE)?;
    ensure_clean(&old)?;
    let mut input = old.clone();
    let id = old["id"].as_str().ok_or("Нет активного сценария")?;
    if !changes.is_empty() {
        let mut db = old["modules"].get("vpn").cloned().unwrap_or_else(blank);
        for (sub, enabled) in changes {
            crate::vpn::edit(
                &mut db,
                "set_enabled",
                &json!({"subscription":sub,"enabled":enabled}),
                &old["view"],
            )?;
        }
        input["modules"]["vpn"] = db;
    }
    if !route.is_empty() {
        input["modules"]["main_channel"] = route.into()
    }
    commit(build(id, &input)?, &old)?;
    Ok(json!({"ok":true}))
}

// Preview an inactive scenario against the same staged set of modules.
// This compiles a candidate without installing it or changing the running pool.
fn scenario_candidate(base: &Value, key: &str, settings: Option<&Value>) -> Checked<Candidate> {
    let mut trial = as_candidate(base);
    if let Some(value) = settings {
        if !value.is_object() {
            return Err("Проверьте параметры сценария");
        }
        trial["overrides"][key] = value.clone();
    }
    if key != plan_id(base, base["id"].as_str().unwrap_or_default()) {
        if let Some(o) = trial["modules"].as_object_mut() {
            o.remove("main_channel");
        }
    }
    // An inactive template can be edited before its GeoDAT downloads. Only the
    // scenario selected for activation must be runnable (prepare_preview/build).
    build_view(key, &trial, true)
}

fn inspect_scenario(base: &Value, key: &str, settings: Option<&Value>) -> Checked<Value> {
    inspect_rules(base, key, settings, None)
}

// Build and validate an inactive copy first. No intermediate empty copy
// survives a failed conversion, and the planned scenario stays unchanged.
fn import_scenario(base:&Value, view:&Value, args:&Value)->Checked<Value>{
    let mut trial=as_candidate(base);
    if trial["modules"]["library"].is_null(){trial["modules"]["library"]=blank();}
    let id=crate::library::import_entry(&mut trial["modules"]["library"],view,args)?;
    let settings={
        let candidate=scenario_candidate(&trial,&id,None)?;
        let item=scenario(&candidate.view,&id)?;
        let mut converted=crate::legacy_scenario::convert(
            &json!({"document":args["document"],"import":true}),&candidate.view,item)?;
        converted["settings"].take()
    };
    trial["modules"]["library"]["entries"][&id]["settings"]=settings;
    scenario_candidate(&trial,&id,None)?;
    Ok(trial["modules"]["library"].take())
}

fn inspect_rules(base: &Value, key: &str, settings: Option<&Value>, client: Option<&str>) -> Checked<Value> {
    let mut candidate = scenario_candidate(base, key, settings)?;
    let mut preview = candidate.view;
    if let Some(client) = client {
        let table = crate::network::client_table(&candidate.state["modules"]["network"], client, key)?;
        let mut rows = vec![];
        if let Some(table) = table.as_deref() {
            let cfg = &mut candidate.config;
            for (i, line) in cfg["sub-rules"][table].as_array().ok_or("Нет таблицы клиента")?.iter().enumerate() {
                if let Some(mut item) = line.as_str().and_then(public_rule) {
                    item["rule_uid"] = cfg["uvpnc-rule-ids"][table][i].clone();
                    rows.push(item);
                }
            }
        }
        preview["client_effective"] = table.is_some().into();
        preview["rules"] = rows.into();
    }
    let selective = crate::network::selective_dns(&preview);
    Ok(
        json!({"client_effective":preview["client_effective"],"selective_dns":selective,"preferred":preview["preferred"],"domain_providers":preview["network"]["domain_providers"],
        "rule_keys":preview["rule_keys"].take(),"rule_book":preview["rule_book"].take(),
        "source_rules":preview["source_rules"].take(),"settings":preview["settings"].take(),"targets":preview["targets"].take(),
        "rules":preview["rules"].take(),"dns":preview["dns"].take(),"dns_scope":preview["dns_scope"].take(),
        "scenario_geo":preview["scenario_geo"].take(),"panel_rules":preview["panel_rules"].take(),"rule_labels":preview["rule_labels"].take(),"providers":preview["network"]["providers"].take()}),
    )
}

// An explicit disconnect is one transaction. Keep unrelated enabled
// transports, including a scenario's old transport if the main route differs.
fn detach_channel(db: &mut Value, planned: &mut Value, view: &Value, action: &str, args: &Value) -> Checked<()> {
    if args["enabled"] != false || !matches!(action, "profile_channel" | "set_enabled") {
        return Ok(());
    }
    let primary = view["preferred"].as_str().and_then(|v| v.strip_prefix("CHANNEL-"))
        .is_some_and(|name| {
            if action == "profile_channel" {
                args["name"] == name
            } else if args["subscription"].is_string() {
                view["nodes"].as_array().into_iter().flatten().any(|n|
                    n["profile"] != true && n["name"] == name && n["subscription_id"] == args["subscription"])
            } else {
                args["names"].as_array().is_some_and(|names| names.iter().any(|n| n == name))
            }
        });
    let current = action == "profile_channel" && args["name"].is_string()
        && args["name"] == view["active_profile"];
    if !primary && !current {
        return Ok(());
    }
    if args["detach"] != true {
        return Err("Подтвердите отключение основного канала");
    }
    if !view["draft"].is_null() {
        return Err("Сначала примените настройки текущего сценария");
    }
    if primary && !current {
        if let Some(old) = view["active_profile"].as_str().filter(|v| !v.is_empty()) {
            crate::vpn::channels::set_independent(&mut db["vpn"], old, true)?;
        }
    }
    *planned = crate::bootstrap::BASE.into();
    db["main_channel"] = if primary { "DIRECT".into() } else { view["preferred"].clone() };
    Ok(())
}

fn operation(edit: bool, req: Value, log: &mut Option<crate::system::Ticket>) -> Checked<Value> {
    if !edit && req["module"] == "vpn" && req["action"] == "probe" {
        return vpn_probe(&req["args"], Some(&req));
    }
    let base = read(ACTIVE)?;
    let id = current_revision(&base, &req)?;
    crate::system::command::step("Версия настроек подтверждена");
    let module = req["module"].as_str().ok_or("Нет раздела")?;
    let action = req["action"].as_str().ok_or("Нет действия")?;
    let args = &req["args"];
    if !edit && module=="network" && action=="dns" && args["client"].is_string() {
        return crate::network::run(&base["modules"]["network"],action,args,&base["view"]);
    }
    // Traffic belongs to the applied policy even while the user edits a draft.
    if !edit && module == "network" && action == "lookup" && args["applied"] == true {
        return crate::network::run(&base["modules"]["network"], action, args, &base["view"]);
    }
    if !edit && module=="network" && action=="domains" {
        let plan=plan_id(&base,&id);
        let scenario=args["key"].as_str().unwrap_or(plan);
        let client=args["client"].as_str().unwrap_or("*");
        let revision=base["view"]["revision"].as_u64().ok_or("Нет ревизии")?;
        return crate::network::domain_page(args,revision,scenario,client,||{
            let input=as_candidate(&base);
            let net=&input["modules"]["network"];
            let table=if client=="*" {String::new()} else {
                crate::network::client_table(net,client,scenario)?
                    .ok_or("Назначение отключено или полностью перекрыто")?
            };
            let candidate=if client=="*" && scenario!=plan {
                scenario_candidate(&base,scenario,None)?
            } else {
                build_view(plan,&input,true)?
            };
            Ok((candidate.config,candidate.view,table,
                if client=="*" {net.clone()} else {Value::Null}))
        });
    }
    if !edit && module=="network" && action=="routes_page" {
        if let Some(client) = args["client"].as_str().filter(|v| !v.is_empty() && *v!="*") {
            let input = as_candidate(&base);
            let plan = plan_id(&base, &id);
            let net = &input["modules"]["network"];
            let route = net["clients"].as_array().into_iter().flatten()
                .find(|c| c["id"]==client).and_then(|c|c["route"].as_str()).ok_or("Клиент не найден")?;
            let (scenario,_) = crate::personal::parse(route)?;
            let table = crate::network::client_table(net,client,scenario)?
                .ok_or("Назначение отключено или полностью перекрыто")?;
            let candidate = build_view(plan, &input, true)?;
            let mut view = candidate.view;
            let cfg = candidate.config;
            let mut rows = vec![];
            let mut owners = vec![];
            for (i,line) in cfg["sub-rules"][&table].as_array().ok_or("Нет таблицы клиента")?.iter().enumerate() {
                let Some(mut item) = line.as_str().and_then(public_rule) else { continue };
                let uid = &cfg["uvpnc-rule-ids"][&table][i];
                let info = &view["rule_book"][uid.as_str().unwrap_or_default()];
                let sign = match info["origin"].as_str() { Some("route")=>-1, Some("rule")=>1, _=>0 };
                owners.push(sign*(info["index"].as_i64().unwrap_or_default()+1));
                item["rule_uid"] = uid.clone();
                rows.push(item);
            }
            view["rules"] = rows.into();
            view["active"] = scenario.into();
            view["network"]["route_start"] = 0.into();
            view["network"]["route_owners"] = owners.into();
            view["network"]["scenario_exports"] = json!([]);
            view["network"]["personal_table"] = table.into();
            return crate::network::run(net, action,args,&view);
        }
    }
    if !edit && module=="image" {
        if action=="check" {
            ensure_clean(&base)?;
            if base["restore"].is_object() || base["planned"].is_string() {return Err("UPD_DRAFT")}
            if std::path::Path::new("/etc/mihomo/native/router-pending.json").exists() {return Err("UPD_VETH")}
            if crate::queue::busy() || crate::components::component_busy() || crate::system::packages_busy() {
                return Err("UPD_BUSY");
            }
            return crate::router::image_update::check(args);
        }
        if action!="install" {return Err("Нет такой операции с образом");}
        let _guard=CHANGE.try_lock().map_err(|_| "Панель занята")?;
        let latest=read(ACTIVE)?;
        current_revision(&latest,&req)?;
        ensure_clean(&latest)?;
        if latest["restore"].is_object() || latest["planned"].is_string()
            || crate::queue::busy() || crate::upgrade::pending() || crate::veth::moving()
            || crate::components::component_busy() || crate::system::packages_busy()
            || std::path::Path::new("/etc/mihomo/native/router-pending.json").exists() {
            return Err("Дождитесь завершения активных задач");
        }
        return crate::router::image_update::install(args);
    }
    if !edit && module == "speed" {
        return crate::speed::run(action, args, &base);
    }
    if !edit && module=="network" && action=="guard_status" {
        return crate::router::guard::status()
    }
    if edit && module == "network" && matches!(action, "guard_install" | "guard_update") {
        let _guard = CHANGE.try_lock().map_err(|_| "Панель занята")?;
        current_revision(&read(ACTIVE)?, &req)?;
        if crate::router::recovery::pending() || crate::veth::moving()
            || crate::upgrade::pending() || crate::router::image_update::busy()
        {
            return Err("Дождитесь завершения активных задач");
        }
        return if action == "guard_install" {
            crate::router::guard::install(args)
        } else {
            crate::router::guard::update(args)
        };
    }
    if module=="network" && matches!((edit,action),(false,"router_audit")|(true,"router_restore"|"router_disable")) {
        let _guard = CHANGE.try_lock().map_err(|_| "Панель занята")?;
        let current=read(ACTIVE)?;
        current_revision(&current,&req)?;
        if action=="router_disable" {
            return crate::router::disable_conflicts(&current,args);
        }
        let token=if edit {
            Some(args["token"].as_str().ok_or("Сначала проверьте состояние RouterOS")?)
        }else{None};
        return crate::router::audit(&current,token);
    }
    if edit && module == "network" && action == "client_sync" {
        let _guard = CHANGE.lock().map_err(|_| "Занят контроллер")?;
        let old = read(ACTIVE)?;
        current_revision(&old, &req)?;
        return crate::router::sync_clients(&old, persist);
    }
    if !edit && module == "system" && action == "memory-read" {
        return crate::router::limits::action(action, args);
    }
    if !edit && module == "system" && matches!(action,"memory-apply"|"container-restart"|"profile-check"|"profile-prepare"|"profile-result") {
        if action=="profile-result" {
            return crate::router::profile_upgrade::result(args)
        }
        // RouterOS may restart this container immediately. Do not enqueue or replay a write.
        const BUSY: &str = "Дождитесь завершения текущей операции";
        let _guard = CHANGE.try_lock().map_err(|_| BUSY)?;
        current_revision(&read(ACTIVE)?, &req)?;
        if crate::queue::busy() || crate::upgrade::pending() || crate::veth::moving()
            || crate::components::component_busy() || crate::system::packages_busy()
            || std::path::Path::new("/etc/mihomo/native/router-pending.json").exists()
        {
            return Err(BUSY);
        }
        if matches!(action, "profile-check" | "profile-prepare") {
            if crate::router::image_update::busy() || crate::speed::busy() || !crate::veth::managed()
                || base["staged"].is_object() || base["restore"].is_object() || !base["view"]["draft"].is_null()
            {
                return Err("Для обновления компонентов RouterOS нужна штатная установка без черновиков и активных операций");
            }
            return crate::router::profile_upgrade::action(action, args);
        }
        if action=="container-restart" {
            if crate::router::image_update::busy() || crate::speed::busy() {
                return Err(BUSY);
            }
            return crate::router::limits::restart_container(args)
        }
        return crate::router::limits::action(action, args);
    }
    if !edit && module=="system" && matches!(action, "veth-check" | "veth-apply" | "veth-cancel") {
        return crate::veth::action(action, args, &base);
    }
    let staging = setup_draft(&req)?;
    if edit && !staging && module == "vpn" {
        return immediate::vpn(&base, &req, action);
    }
    if edit && !staging && module == "scenario" && action == "settings" {
        if let Some(key) = args["key"].as_str().filter(|key| immediate::subscription(&base["view"], key)) {
            let _guard = CHANGE.lock().map_err(|_| "Занят контроллер")?;
            let old = read(ACTIVE)?;
            current_revision(&old, &req)?;
            return immediate::settings(&old, key, &args["settings"]);
        }
    }
    if !edit && module == "vpn" && action != "delete_preview" {
        let data = if !base["staged"].is_object() {
            &base["modules"]["vpn"]
        } else {
            &base["staged"]["vpn"]
        };
        return crate::vpn::run(data, action, args, &presented(&base));
    }
    let (mut db, mut settings) = {
        let mut candidate = as_candidate(&base);
        (candidate["modules"].take(), candidate["overrides"].take())
    };
    if !db.is_object() {
        db = blank()
    }
    let mut view = presented(&base);
    if let Some(plan) = view["planned"].as_str() {
        view["active"] = plan.to_owned().into()
    }
    let mut part = db.get(module).cloned().unwrap_or_else(blank);
    if !edit {
        return match module {
            "scenario" if action == "lookup" => {
                let key = args["key"].as_str().ok_or("Нет сценария")?;
                let candidate = scenario_candidate(&base, key, None)?;
                crate::rule_lookup::lookup(&candidate.config, args)
            }
            "scenario" if action == "export_file" => {
                let key=args["key"].as_str().ok_or("Нет сценария")?;
                let item=scenario(&view,key)?;
                let preview=inspect_scenario(&base,key,None)?;
                let document=crate::legacy_scenario::exported(&preview["settings"],&preview,item)?;
                Ok(json!({"ok":true,"document":document}))
            }
            "scenario" if action == "legacy" => {
                let key = args["key"].as_str().ok_or("Нет сценария")?;
                let preview = inspect_scenario(&base, key, None)?;
                let out = crate::legacy_scenario::convert(args, &preview, scenario(&view, key)?)?;
                if let Some(settings) = out.get("settings") {
                    inspect_scenario(&base, key, Some(settings))?;
                }
                Ok(out)
            }
            "scenario" if action == "capture" => {
                let capture = if let Some(key) = args["key"].as_str() {
                    ensure_clean(&base)?;
                    let trial = scenario_candidate(&base, key, None)?;
                    crate::router::preview_capture(&base, &trial.state["modules"]["network"], &trial.view)?
                } else {
                    crate::router::preview_capture(&base, &db["network"], &view)?
                };
                Ok(json!({"scenario_capture":capture}))
            }
            "scenario" if action == "inspect" => {
                inspect_rules(&base, args["key"].as_str().ok_or("Нет сценария")?, None, args["client"].as_str())
            }
            "vpn" if action == "delete_preview" => {
                crate::vpn::transfer::prepare(&mut db, &mut settings, &base, &view, args, false)
            }
            "network" => crate::network::run(&part, action, args, &view),
            "automation" => crate::automation::run(&part, action, args, &view),
            "geo" => crate::geo::run(&part, action, args, &view),
            "corelog" => crate::corelog::run(action, args),
            "upgrade" => crate::upgrade::run(action, args, log),
            "components" => crate::components::run(action, args, log),
            "system" => crate::system::run(action, args, &base),
            "router" if action == "inspect" => crate::router::inspect(&base),
            "router" if action == "leases" => crate::router::leases(),
            _ => Err("Неизвестная операция"),
        };
    }
    if base["restore"].is_object() {
        return Err("Сначала примените восстановление или отмените его");
    }
    let mut restore = Value::Null;
    let mut planned = base["planned"].clone();
    let mut auto_geo = base["auto_geo"].clone();
    let mut overrides = base["staged_overrides"].clone();
    // Never hold the generation lock while fetching subscriptions or geodata.
    // Validate the revision again after a slow operation.
    match module {
        "vpn" if staging => {
            if action == "delete" {
                let transfer = crate::vpn::transfer::prepare(&mut db, &mut settings, &base, &view, args, true)?;
                for key in transfer["affected"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    if settings[key].is_object() { overrides[key] = settings[key].clone(); }
                }
                part = db["vpn"].take();
            }
            crate::vpn::edit(&mut part, action, args, &view)?;
            db["vpn"] = part.take();
            detach_channel(&mut db, &mut planned, &view, action, args)?;
        }
        "network" => crate::network::edit(&mut part, action, args, &view)?,
        "automation" => crate::automation::edit(&mut part, action, args, &view)?,
        "geo" => crate::geo::edit(&mut part, action, args, &view)?,
        "library" if action=="import_file" => {
            part=import_scenario(&base,&view,args)?;
        }
        "library" => {
            crate::library::edit(&mut part, action, args, &view, &as_candidate(&base))?;
            if action == "delete" {
                if let (Some(k), Some(map)) = (args["key"].as_str(), overrides.as_object_mut()) {
                    map.remove(k);
                }
            }
        }
        "scenario" if action == "settings" => {
            let key = args["key"].as_str().ok_or("Выберите сценарий")?;
            scenario(&view, key)?;
            if key == plan_id(&base, &id) {
                return Err("Используйте редактор выбранного сценария");
            }
            inspect_scenario(&base, key, Some(&args["settings"]))?;
            overrides[key] = args["settings"].clone();
        }
        "scenario" if action == "select" => {
            let key = args["key"].as_str().ok_or("Выберите сценарий")?;
            let row = scenario(&view, key)?;
            if !staging && !base["view"]["draft"].is_null() {
                return Err("Сначала примените настройки текущего сценария");
            }
            let from = if base["staged"].is_object() { &base["staged"] } else { &base["modules"] };
            crate::geo::ensure_scenario(&mut db, &settings, row, &view)?;
            draft::record_sources(&mut auto_geo, &from["geo"], &db["geo"]);
            planned = key.into();
            if let Some(channel) = args.get("channel") {
                let name = channel
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Укажите канал")?;
                // prepare_preview validates the combined choice against SELECTOR before persisting.
                db["main_channel"] = name.into();
            } else if args["keep_channel"] == true
                && row["kind"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            {
                db["main_channel"] = view["preferred"].clone();
            } else if let Some(obj) = db.as_object_mut() {
                obj.remove("main_channel");
            }
        }
        "channel" if action == "select" => {
            let value = args["name"].as_str().ok_or("Укажите канал")?;
            if let Some(name) = value
                .strip_prefix("CHANNEL-")
                .filter(|n| n.starts_with("profile-") && !crate::vpn::channels::enabled(&db["vpn"], &args["name"]))
            {
                let item = scenario(&view, view["active"].as_str().ok_or("Нет сценария")?)?;
                if item["profile"] != name && item["kind"].as_str().unwrap_or("").is_empty() {
                    let source = view["scenarios"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .find(|r| {
                            r["profile"] == name && r["custom"] != true && r["builtin"] != true
                        })
                        .ok_or("Нет сценария для выбранного соединения")?;
                    if !staging && !base["view"]["draft"].is_null() {
                        return Err("Сначала примените настройки текущего сценария");
                    }
                    planned = source["id"].clone();
                }
            }
            db["main_channel"] = value.into();
        }
        "system" if action == "restore" => {
            ensure_clean(&base)?;
            restore = crate::system::restore(args, &base)?;
            // Only a successful local commit may set this internal phase.
            if let Some(fields) = restore.as_object_mut() { fields.remove("finish_only"); }
            db = restore["modules"].take();
        }
        _ => return Err("Неизвестная операция"),
    }
    if !matches!(module, "system" | "channel" | "scenario" | "vpn") {
        db[module] = part;
    }
    if module == "network" && (matches!(action, "client_change" | "client_lease") || args["kind"] == "clients") {
        let before = db["geo"].clone();
        crate::personal::prepare(&mut db, &settings, &view)?;
        draft::record_sources(&mut auto_geo, &before, &db["geo"]);
    }
    let _guard = CHANGE.lock().map_err(|_| "Занят контроллер")?;
    let mut old = read(ACTIVE)?;
    current_revision(&old, &req)?;
    if staging {
        setup_draft(&req)?; // Skip / finish could have raced a subscription download.
        if old["generation"] != base["generation"] { return Err("Конфигурация изменилась. Обновите страницу"); }
        let previous = plan_id(&base, &id);
        if planned.as_str().unwrap_or(&id) != previous && old["view"]["draft"].is_object() {
            overrides[previous] = old["view"]["draft"].take();
        }
    }
    old["restore"] = restore;
    old["planned"] = planned;
    old["auto_geo"] = auto_geo;
    old["staged_overrides"] = overrides;
    old["staged"] = db;
    prepare_preview(&mut old, &id)?;
    old["view"]["revision"] = next_revision(&old["view"]);
    persist(&old)?;
    let pending = ensure_clean(&old).is_err();
    if staging {
        let mut reply = json!({"ok":true,"pending":pending,"message":"Выбор сохранён в мастере"});
        if module == "vpn" { reply["report"] = old["staged"]["vpn"]["report"].clone(); }
        return Ok(reply);
    }
    Ok(
        json!({"ok":true,"pending":pending,"message":if pending{"Изменения сохранены в общем черновике"}else{"Нет неприменённых изменений"}}),
    )
}

fn check_channel(config: &mut Value, state: &mut Value, catalog: &mut Value) -> Checked<()> {
    let dest = state["modules"]["main_channel"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| state["channel"].as_str())
        .ok_or("Нет канала")?
        .to_owned();
    let active = state["profile"].as_str().ok_or("Нет профиля")?;
    let pools: std::collections::BTreeSet<_> = state["channel_pools"]
        .as_object().into_iter().flatten().filter_map(|(_, info)| info["profile"].as_str()).collect();
    let available = |channel: &str| {
        channel.strip_prefix("CHANNEL-").is_none_or(|key|
            !key.starts_with("profile-") || key == active || pools.contains(key))
    };
    if !available(&dest) {
        return Err("Для другого профиля выберите соответствующий сценарий");
    }
    let groups = config["proxy-groups"].as_array_mut().ok_or("Нет групп")?;
    let selector = groups
        .iter_mut()
        .find(|g| g["name"] == "SELECTOR")
        .ok_or("Нет SELECTOR")?;
    let rows = selector["proxies"].as_array_mut().ok_or("Нет маршрутов")?;
    if !rows.iter().any(|v| v == &dest) {
        return Err("Основной маршрут недоступен. Выберите другой канал");
    }
    rows.retain(|v| v != &dest);
    rows.insert(0, dest.clone().into());
    catalog["channels"] = Value::Array(
        rows.iter()
            .filter(|v| v.as_str().is_some_and(available))
            .cloned()
            .collect(),
    );
    catalog["preferred"] = dest.clone().into();
    state["channel"] = dest.into();
    Ok(())
}
fn edit_policy(data: Value) -> Checked<Value> {
    let edit: Edit =
        serde_json::from_value(data.clone()).map_err(|_| "Проверьте параметры отбора")?;
    let _guard = CHANGE.try_lock().map_err(|_| "Идёт смена профиля")?;
    let mut state = read(ACTIVE)?;
    let id = state["id"].as_str().ok_or("Нет профиля")?.to_owned();
    ensure_clean(&state)?;
    crate::router::recover(&state)?;
    edit.apply(&id, &mut state["model"]["policy"])?;
    state["edits"][&id] = data;
    state["view"]["policy"] = display_policy(&state["model"]["policy"]);
    state["view"]["revision"] = next_revision(&state["view"]);
    state["generation"] = state["generation"]
        .as_u64()
        .unwrap_or(0)
        .saturating_add(1)
        .into();
    publish(&state)?;
    Ok(json!({"ok":true,"message":"Настройки сохранены. Запущена проверка пула"}))
}

pub(crate) fn probe_path(v: &Value, name: &str) -> Checked<String> {
    if name == "DIRECT" {
        return Ok("/proxies/DIRECT/delay".into());
    }
    if let Some(active) = v["health_nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|n| n["name"] == name)
    {
        let channel = active["channel"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("CHANNEL-{name}"));
        return Ok(format!("/proxies/{}/delay", pool::encode(&channel)));
    }
    let node = v["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|n| n["name"] == name)
        .ok_or("Нет соединения")?;
    if node["profile"] == true
        || v["scenarios"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|item| item["profile"] == name)
    {
        return Err("Сначала выберите сценарий");
    }
    Ok(format!(
        "/providers/proxies/USER-MANAGED/{}/healthcheck",
        pool::encode(name)
    ))
}

pub(crate) fn probe(name: &str) -> Checked<Value> {
    let path = probe_path(&VIEW.read().unwrap_or_else(|e| e.into_inner()), name)?;
    let _permit = PROBES.acquire();
    probe_delay(&path)
}

fn vpn_probe(args: &Value, request: Option<&Value>) -> Checked<Value> {
    let _permit = PROBES.acquire();
    // Resolve against the active catalogue one at a time, then drop the
    // entire configuration before waiting on a potentially slow network.
    static RESOLVE: Mutex<()> = Mutex::new(());
    let (path, member) = {
        let _lock = RESOLVE.lock().unwrap_or_else(|e| e.into_inner());
        let base = read(ACTIVE)?;
        if let Some(req) = request {
            current_revision(&base, req)?;
        }
        crate::vpn::probe_target(&base["modules"]["vpn"], args, &presented(&base))?
    };
    let mut reply = probe_delay(&path)?;
    if let Some(tag) = member {
        reply["member"] = tag.into();
    }
    Ok(reply)
}

// Only applied channel/group IDs selected by the panel reach this function.
pub(crate) fn health_delay(channel: &str) -> Checked<u64> {
    let _permit = PROBES.acquire();
    let result = probe_delay(&format!("/proxies/{}/delay", pool::encode(channel)))?;
    result["delay_ms"].as_u64().ok_or("Сервер не ответил")
}

// Use normal compilation and validation without publication, reload or repair.
pub(crate) fn review_config(state: &Value, draft: bool) -> Checked<Value> {
    let id = state["id"].as_str().ok_or("Нет активного сценария")?;
    let candidate = if draft {
        build(plan_id(state, id), &as_candidate(state))?
    } else {
        build(id, state)?
    };
    crate::personal::check_core(&candidate.config)?;
    Ok(candidate.config)
}

fn probe_delay(path: &str) -> Checked<Value> {
    probe_delay_with(path, query)
}

fn probe_delay_with(path: &str, fetch: impl FnOnce(&str) -> Checked<Value>) -> Checked<Value> {
    let answer = fetch(&format!(
        "{path}?url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout=5000&expected=204"
    ))?;
    let ms = answer["delay"]
        .as_u64()
        .filter(|v| *v > 0)
        .ok_or("Сервер не ответил")?;
    Ok(json!({"ok":true,"delay_ms":ms}))
}

pub(crate) fn active_profile() -> String {
    let v = VIEW.read().unwrap_or_else(|e| e.into_inner());
    v["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"] == v["active"])
        .and_then(|r| r["profile"].as_str())
        .unwrap_or_default()
        .to_owned()
}
// Stream only changing public fields. Editors fetch their full configuration
// on initial load and when its revision changes.
pub(crate) fn telemetry(accounting: bool, observer:bool) -> Value {
    let mut data = {
        let v = VIEW.read().unwrap_or_else(|e| e.into_inner());
        let mut data = json!({"revision":v["revision"],"active":v["active"],"pending":v["pending"]});
        if accounting {
            data["subs"] = v["subs"].clone();
        }
        data
    };
    data["uptime"] = uptime_seconds().into();
    data["router_pending"]=crate::router::recovery::actionable().into();
    data["router_retry"]=crate::router::recovery::scheduled().into();
    data["queue"] = if observer{crate::system::observed_summary()}else{crate::system::summary()};
    data["pool"] = current_pool(&data["active"]);
    data["runtime"] = crate::automation::reports();
    if accounting {
        data["traffic"] = crate::meter::snapshot();
        crate::vpn::usage(&mut data);
        data["clients"] = crate::vpn::clients();
    }
    data
}

fn current_pool(active: &Value) -> Value {
    let task = pool::status();
    if task["id"] == *active {
        task
    } else {
        json!({"state":"queued","servers":[],"selected":[]})
    }
}

pub(crate) fn status(observer:bool) -> Value {
    let mut v = VIEW.read().unwrap_or_else(|e| e.into_inner()).clone();
    v["router_pending"]=crate::router::recovery::actionable().into();
    v["router_retry"]=crate::router::recovery::scheduled().into();
    if !observer && v["router_configured"]==true {
        v["container_start"]=crate::router::limits::started().into();
    }
    v["quick_setup_id"] = crate::bootstrap::quick_setup().into();
    if crate::tcp_ingress::enabled() {
        v["tcp_ingress"] = json!({"mode":"redirect","port":19077,"udp":"tun","gso":true});
    }
    v["veth"] = crate::veth::status();
    v["uptime"] = uptime_seconds().into();
    v["queue"] = if observer{crate::system::observed_summary()}else{crate::system::summary()};
    v["traffic"] = crate::meter::snapshot();
    crate::vpn::usage(&mut v);
    if v["vpn"].is_object() {
        v["vpn"]["clients"] = crate::vpn::clients();
    }
    if v["automation"].is_object() {
        v["automation"]["runtime"] = crate::automation::reports();
    }
    v["pool"] = current_pool(&v["active"]);
    v
}

fn dismiss_setup(args:&Value)->Checked<Value>{
    let _guard=CHANGE.try_lock().map_err(|_|"Панель занята")?;
    let old=read(ACTIVE)?;
    current_revision(&old,args)?;
    match args["action"].as_str(){
        Some("later")=>{},
        Some("finish")=>ensure_clean(&old)?,
        _=>return Err("Нет такой операции мастера"),
    }
    let id=args["installation"].as_str().ok_or("Обновите страницу быстрой настройки")?;
    crate::bootstrap::dismiss_setup(id)?;
    Ok(json!({"ok":true}))
}

fn update_read(path:&str, req:&Value) -> bool {
    path=="/api/native/run" && matches!((req["module"].as_str(),req["action"].as_str()),
        (Some("upgrade"),Some("status")) | (Some("system"),Some("components")) |
        (Some("image"),Some("diagnose")))
}

fn update_denied(code:&str)->(&'static str, Value){
    let issue=crate::router::image_update::error_issue(code);
    ("409 Conflict", json!({"ok":false,"message":issue["message"],"issue":issue}))
}

pub fn dispatch(path: &str, post: bool, body: &[u8]) -> (&'static str, Value) {
    dispatch_from(path, post, body, None)
}

pub(crate) fn dispatch_from(path:&str, post:bool, body:&[u8], peer:Option<std::net::IpAddr>) -> (&'static str, Value) {
    crate::router::transaction::reset();
    const BAD: &str = "400 Bad Request";
    let args = if post {
        match serde_json::from_slice::<Value>(body) {
            Ok(v) if v.is_object() => v,
            _ => return (BAD, json!({"ok":false,"message":"Нужен JSON-объект"})),
        }
    } else {
        Value::Null
    };
    let read_only=post && update_read(path,&args);
    if read_only && args["module"]=="image" {
        return ("200 OK",crate::router::image_update::diagnose());
    }
    if post && !read_only && crate::router::image_update::busy() {
        return update_denied("IMG_ACTIVE");
    }
    if post && !read_only && crate::upgrade::pending() {
        return update_denied("UPD_PENDING");
    }
    if post && !read_only && crate::veth::moving()
        && !(path=="/api/native/run" && args["module"]=="system" && args["action"]=="veth-cancel")
        && !(path=="/api/native/run" && args["module"]=="queue"
             && matches!(args["action"].as_str(),Some("events"|"result"|"ack"))) {
        return ("409 Conflict",json!({"ok":false,"message":"Дождитесь завершения смены сети VETH"}));
    }
    if post && path == "/api/native/run" && args["module"] == "queue" {
        return match crate::queue::run(args["action"].as_str().unwrap_or(""), &args["args"]) {
            Ok(v) => ("200 OK", v),
            Err(e) => (BAD, json!({"ok":false,"message":e,"error":e})),
        };
    }
    if post && path == "/api/native/run" && args["module"] == "network"
        && matches!(args["action"].as_str(),Some("setup_probe" | "setup_review" | "setup_connections")) {
        return match setup_probe::run(&args, peer) {
            Ok(value) => ("200 OK",value),
            Err(error) => (BAD,json!({"ok":false,"message":error})),
        };
    }
    if post && path=="/api/native/run" && args["module"]=="speed"
        && matches!(args["action"].as_str(),Some("history"|"record")){
        let result=if args["action"]=="history"{crate::speed::history::list()}
            else{crate::speed::history::record(&args["args"])};
        return match result{
            Ok(data)=>("200 OK",data),
            Err(error)=>(BAD,json!({"ok":false,"message":error})),
        };
    }
    let staging = args.get("setup_draft").is_some();
    if staging {
        let allowed = matches!(path, "/api/native/draft" | "/api/native/discard")
            || (path == "/api/native/edit" && matches!(args["module"].as_str(),
                Some("vpn"|"network"|"geo"|"automation"|"library"|"channel"|"scenario"))
                && !matches!(args["action"].as_str(), Some("client_sync"|"router_restore"|"router_disable"|"guard_install"|"guard_update")));
        if !allowed || setup_draft(&args).is_err() {
            return (BAD,json!({"ok":false,"message":"Обновите страницу быстрой настройки"}));
        }
    }
    // Older clients POST edits directly and expect a synchronous receipt.
    // Send them through the same single consumer as the browser and scheduler.
    if post && !staging && !crate::queue::in_worker() && immediate_request(path, &args) {
        return match crate::queue::synchronous(path, &args) {
            Ok(v) if v["ok"] != false => ("200 OK", v),
            Ok(v) => (BAD, v),
            Err(e) => (BAD, json!({"ok":false,"message":e,"error":e})),
        };
    }
    let update_request=post && path=="/api/native/run" && (args["module"]=="image" ||
        (args["module"]=="upgrade" && matches!(args["action"].as_str(),Some("versions"|"preview"))));
    let mut log = crate::system::track(post && !staging, path, &args);
    let _command = log.as_ref().map(|(key,_)|crate::system::command::begin(*key));
    let result = match (post, path) {
        (true, "/api/native/run") if args["module"] == "diagnostics" => {
            crate::diagnostics::run(&args)
        }
        (false, "/api/dashboard") => {
            let mut view = dashboard::snapshot();
            if view.is_object() {
                view["channels"] = crate::meter::history();
            }
            Ok(view)
        }
        (false, "/api/native/status") => Ok(status(false)),
        (true, "/api/native/quick-setup") => dismiss_setup(&args),
        (true, "/api/native/edit") => operation(true, args, &mut log),
        (true, "/api/native/run") => operation(false, args, &mut log),
        (false, "/api/native/events") => Ok(crate::system::events()),
        (true, "/api/native/switch") => activate(None, args["id"].as_str().unwrap_or(""), "", &args),
        (true, "/api/native/probe") => {
            // The compact toolbar and the full VPN editor must test the same
            // profile, including when its channel has not been enabled.
            let name = args["name"].as_str().unwrap_or("");
            if name.starts_with("profile-") || args["member"].is_string() {
                vpn_probe(&args, None)
            } else {
                probe(name)
            }
        }
        (true, "/api/native/draft" | "/api/native/apply" | "/api/native/discard") => {
            modify(path, args)
        }
        (true, "/api/native/policy") => edit_policy(args),
        (true, "/api/native/pool") => Ok(json!({"ok":true,"queued":pool::manual()})),
        _ => {
            if let Some(ticket) = log {
                crate::system::finish(ticket, Some("Нет такого метода"));
            }
            return (
                "404 Not Found",
                json!({"ok":false,"message":"Нет такого метода"}),
            );
        }
    };
    if let Some(ticket) = log {
        crate::system::finish_result(ticket, result.as_ref().err().copied(), result.as_ref().ok());
    }
    match result {
        Ok(v) => ("200 OK", v),
        Err(e) => {
            let message = crate::router::transaction::message(e);
            let mut response=json!({"ok":false,"message":message,"error":message});
            if update_request {
                let issue=crate::router::image_update::error_issue(e);
                if issue["code"]==e {response["message"]=issue["message"].clone();}
                response["issue"]=issue;
            }
            (BAD, response)
        }
    }
}

// Full boots recompile in native-prepare. A panel-only upgrade can instead
// inherit an old view and a live core without protocol recognition.
fn migrate_live_view(state: &mut Value) -> Checked<()> {
    let previous = &state["view"]["network"]["scenario_capture"];
    let needs_rule_ids = !state["view"]["rule_book"].is_object();
    if !needs_rule_ids && previous.is_boolean() && state["view"]["network"]["ingress_version"] == 3 {
        // Old hot updates may leave run.json behind the live policy. Recreate
        // only the missing catalogue from committed settings, without a reload.
        if !state["view"]["geo_rule_links"].is_object() {
            let id=state["id"].as_str().ok_or("Нет активного сценария")?;
            let mut active=build(id,state)?;
            state["view"]["geo_rule_links"]=active.view["geo_rule_links"].take();
            save(ACTIVE,state)?;
        }
        return Ok(());
    }
    let id = state["id"].as_str().ok_or("Нет активного сценария")?;
    let id = id.to_owned();
    let candidate = build(&id, state)?;
    // On a hot upgrade a previously selective policy may need sniffing
    // and a different ingress. Do not disturb an unchanged running core.
    if needs_rule_ids || !previous.is_boolean() || candidate.view["network"]["scenario_capture"] == true
        || candidate.state["vpn_endpoints"] != state["vpn_endpoints"] {
        reload(&candidate)?;
        save(RUN, &candidate.config)?;
    }
    state["vpn_endpoints"] = candidate.state["vpn_endpoints"].clone();
    state["view"] = candidate.view;
    if state["preview"].is_object() {
        let _ = prepare_preview(state, &id);
    }
    save(ACTIVE, state)
}

// REST can lag behind TUN after RouterOS boots. Leave the local panel
// reachable, and always retry against the latest committed generation.
fn reconcile_ingress(state: &Value) {
    if !crate::router::recovery::pending()
        && (!crate::router::configured() || !crate::router::needs_capture_restore(state)) {
        return;
    }
    std::thread::spawn(|| {
        for delay in [0, 3, 10, 30, 60] {
            std::thread::sleep(Duration::from_secs(delay));
            let Ok(_guard) = CHANGE.lock() else { return };
            if crate::router::recovery::pending() {
                // This is a separate transaction. Do not retry permanent
                // conflicts in the ingress polling loop or publish a draft.
                let ticket=crate::system::track(true,"/api/native/edit",&json!({"module":"network","action":"router_retry"}));
                let _command=ticket.as_ref().map(|(key,_)|crate::system::command::begin(*key));
                let result=read(ACTIVE).and_then(|current|crate::router::recover(&current));
                if let Some(ticket)=ticket {crate::system::finish(ticket,result.err());}
                if result.is_err() {break;}
            }
            let result = read(ACTIVE).and_then(|current| crate::router::restore_capture(&current, persist));
            if crate::router::recovery::pending() {break;}
            let mut view = VIEW.write().unwrap_or_else(|e| e.into_inner());
            match result {
                Ok(()) => {
                    if let Some(fields) = view.as_object_mut() {
                        fields.remove("capture_error");
                    }
                    break;
                }
                Err(message) => view["capture_error"] = crate::router::transaction::message(message).as_ref().into(),
            }
        }
    });
}

pub fn serve() -> Checked<()> {
    if !enabled() {
        return Err("Native mode disabled");
    }
    let start = START.get_or_init(Instant::now);
    let mut state = read(ACTIVE)?;
    // Keep the authenticated recovery UI reachable even if RouterOS is
    // still starting. The recovery worker runs after setup and update gates.
    crate::vpn::stage(&state)?.commit();
    crate::vpn::start();
    loop {
        match verify(&state) {
            Ok(()) => break,
            Err(e) if start.elapsed() > Duration::from_secs(45) => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    migrate_live_view(&mut state)?;
    let config=read(RUN)?;
    crate::personal::check_core(&config)?;
    crate::network::activate(
        &state["modules"]
            .get("network")
            .cloned()
            .unwrap_or_else(blank),
        &config,
        &state["view"]["settings"],
    )?;
    *VIEW.write().map_err(|_| "Ошибка панели")? = published_view(&state);
    panel::overview::publish(&state,&config);
    let start_workers = move || {
        crate::system::start();
        reconcile_ingress(&state);
        drop(state);
        crate::meter::start();
        dashboard::start();
        pool::start();
        crate::automation::start();
        crate::corelog::start();
    };
    if crate::migrate083::pending() || crate::upgrade::pending() {
        // Both the RAM trial and the final candidate must first report healthy.
        // Do not publish routes or start background jobs from a failed trial.
        std::thread::spawn(move || {
            while crate::migrate083::pending() || crate::upgrade::pending() {
                std::thread::sleep(Duration::from_millis(250));
            }
            start_workers();
        });
    } else {
        start_workers();
    }
    panel::serve().map_err(|_| "Ошибка запуска панели")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_arch="aarch64")]
    #[test]
    #[ignore="read-only round trip using installed scenario metadata"]
    fn ax3_scenario_files() -> Checked<()> {
        assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(),Ok("scenario-files"));
        #[allow(deprecated)]
        let _=rustls::crypto::ring::default_provider().install_default();
        let base=read(ACTIVE)?;
        let view=presented(&base);
        let mut count=0;
        for item in view["scenarios"].as_array().unwrap(){
            let key=item["id"].as_str().unwrap();
            let preview=inspect_scenario(&base,key,None)?;
            let doc=crate::legacy_scenario::exported(&preview["settings"],&preview,item)?;
            let name=format!("Roundtrip-{count}");
            let source=item.get("source").and_then(Value::as_str).unwrap_or(key);
            let library=import_scenario(&base,&view,&json!({"key":source,"name":name,"document":doc}))?;
            let (new_id,_)=library["entries"].as_object().unwrap().iter().find(|(_,r)|r["name"]==name).unwrap();
            assert_ne!(new_id,key);
            let mut copy=as_candidate(&base);
            copy["modules"]["library"]=library.clone();
            let check=scenario_candidate(&copy,new_id,None)?;
            let imported=crate::legacy_scenario::exported(&check.view["settings"],&check.view,scenario(&check.view,new_id)?)?;
            for field in ["rules","fallback","dns_groups","ipv6","fake_ip"]{
                assert!(doc[field]==imported[field],"scenario {count} field {field}");
            }
            for field in ["base","dns","fallback","geodata","removed_rules"] {
                assert!(doc["profile"][field]==imported["profile"][field],"scenario {count} profile field {field}");
            }
            count+=1;
            println!("Roundtrip {count} validated");
        }
        assert!(count>0 && read(ACTIVE)?==base);
        Ok(())
    }
    #[test]
    fn full_volume_may_reuse_only_the_current_startup_file() {
        let dir = std::env::temp_dir().join(format!("uvpnc-boot-space-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let run = dir.join("run.json");
        let path = run.to_str().unwrap();
        let config = json!({"rules":["MATCH,DIRECT"],"dns":{"enable":true}});
        assert!(!unchanged_boot_file(path, &config));
        save(path, &config).unwrap();
        assert!(unchanged_boot_file(path, &config));
        assert!(!unchanged_boot_file(path, &json!({"rules":["MATCH,REJECT"]})));
        fs::write(&run, b"{").unwrap();
        assert!(!unchanged_boot_file(path, &config));
        fs::remove_file(run).unwrap();
        fs::remove_dir(dir).unwrap();
        use std::io::ErrorKind;
        for kind in [ErrorKind::StorageFull, ErrorKind::QuotaExceeded] {
            assert_eq!(write_error(kind.into(), "other"), NO_SPACE);
        }
        assert_eq!(write_error(ErrorKind::PermissionDenied.into(), "other"), "other");
    }

    #[test]
    fn probe_limit_releases_a_slot_as_soon_as_one_finishes() {
        let pool = ProbePool::default();
        let mut held: Vec<_> = (0..10).map(|_| pool.acquire()).collect();
        let (ready, waiting) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                ready.send(false).unwrap();
                let _permit = pool.acquire();
                ready.send(true).unwrap();
            });
            assert!(!waiting.recv().unwrap());
            let blocked = waiting.recv_timeout(Duration::from_millis(40)).is_err();
            drop(held.pop());
            assert!(blocked);
            assert!(waiting.recv_timeout(Duration::from_secs(2)).unwrap());
        });
        drop(held);
        assert_eq!(*pool.active.lock().unwrap(), 0);
    }
    #[test]
    fn failed_delay_is_not_a_core_outage() {
        use ureq::Error::StatusCode;
        assert_eq!(core_request_error("/proxies/a/delay?timeout=5000", StatusCode(503)), "Сервер не ответил");
        assert_eq!(core_request_error("/providers/proxies/g/a/healthcheck?url=test", StatusCode(504)), "Истекло время проверки сервера");
        assert_eq!(core_request_error("/connections", StatusCode(503)), "Нет ответа от ядра");
    }
    #[test]
    fn previous_warp_view_recovers_only_public_scenario_dns() {
        let servers = json!(["1.1.1.1","1.0.0.1","2606:4700:4700::1111","2606:4700:4700::1001"]);
        let mut state = json!({"id":"warp","view":{"dns_scope":{"groups":[],"retained":1},
            "network":{"groups":[]},"targets":[]},"modules":{"vpn":{"nodes":[
                {"dynamic":{"warp":true,"id":"warp","dns":{"nameserver":servers},"secret":"hidden"}}]}}});
        let view=published_view(&state);
        assert_eq!(view["dns_scope"]["groups"][0]["addresses"],servers);
        assert_eq!(view["network"]["groups"],json!([]));
        assert!(!view.to_string().contains("hidden"));
        state["modules"]["vpn"]["nodes"][0]["dynamic"]["dns"]["nameserver"][3]="::1".into();
        assert_eq!(published_view(&state)["dns_scope"]["groups"],json!([]));
    }

    #[test]
    fn scenario_clients_follow_applied_policy_even_with_a_draft() {
        let a = "1111111111111111";
        let b = "2222222222222222";
        let row = |id: &str, address: &str, route: &str, enabled: bool| {
            json!({"id":id,"name":id,"address":address,"route":route,"enabled":enabled})
        };
        let live = json!({"clients":[
            row("office","192.168.10.0/24",&format!("SCENARIO:{a}"),true),
            row("except","192.168.10.2","RULES",true),
            row("phone","192.168.11.3",&format!("SCENARIO:{a}:DIRECT"),true),
            row("disabled","192.168.11.4",&format!("SCENARIO:{b}"),false),
            row("covered","192.168.12.0/31",&format!("SCENARIO:{b}"),true),
            row("left","192.168.12.0","BYPASS",true),
            row("right","192.168.12.1","RULES",true)
        ]});
        let draft = json!({"clients":[row("new","192.168.11.3",&format!("SCENARIO:{b}"),true)]});
        let state = json!({"id":b,"modules":{"network":live},"view":{"network":live},
            "staged":{"network":draft},"preview":{"network":draft}});
        let v = published_view(&state);
        assert_eq!(v["scenario_clients"], json!({(a):[
            {"address":"192.168.10.0/24","name":"office"},
            {"address":"192.168.11.3","name":"phone"}
        ]}));
        assert_eq!(v["active"],b);
        assert_eq!(v["network"],draft);
    }

    #[test]
    fn overview_dns_keeps_applied_modes_separate_from_preview() {
        let state = json!({
            "view":{"settings":{"mode":"redir-host","upstreams":["private"]},
                "dns":{"mode":"fake-ip"},"network":{"summary":{"fake_default":false}}},
            "preview":{"settings":{"mode":"fake-ip"},"dns":{"mode":"fake-ip"},
                "network":{"summary":{"fake_default":true}}},
            "staged":{}
        });
        let v = presented(&state);
        assert_eq!(v["applied_dns"], json!({
            "scenario":"redir-host","effective":"fake-ip","fake_default":false
        }));
        assert_eq!(v["settings"]["mode"], "fake-ip");
        assert_eq!(v["network"]["summary"]["fake_default"], true);
        assert!(!v.to_string().contains("private"));
    }

    #[test]
    fn header_uses_live_routes_while_draft_changes_the_profile() {
        let state = json!({
            "view":{"nodes":[{"name":"old","enabled":true,"channel":"CHANNEL-live"},{"name":"off","enabled":false}]},
            "preview":{"version":"stale","nodes":[{"name":"new","profile":true,"enabled":true},{"name":"x","enabled":false}]},
            "staged":{}
        });
        let view = presented(&state);
        assert_eq!(view["version"], PANEL_VERSION);
        assert_eq!(view["health_nodes"].as_array().unwrap().len(), 1);
        assert_eq!(
            probe_path(&view, "old").unwrap(),
            "/proxies/CHANNEL-live/delay"
        );
        assert_eq!(
            probe_path(&view, "DIRECT").unwrap(),
            "/proxies/DIRECT/delay"
        );
        assert_eq!(
            probe_path(&view, "x").unwrap(),
            "/providers/proxies/USER-MANAGED/x/healthcheck"
        );
        assert!(probe_path(&view, "new").is_err());
        assert!(probe_path(&view, "not-a-node").is_err());
    }

    #[test]
    fn private_dns_never_reaches_status() {
        let mut dns = json!({"nameserver":["https://user:token@resolver.test/private?key=secret#PROFILE-POOL"],
         "default-nameserver":["8.8.8.8"],"nameserver-policy":{"router.lan":["tcp://127.0.0.1:1054"],"rule-set:X":["tcp://127.0.0.1:1054"]}});
        fix_dns(&mut dns, &json!(["router.lan"])).unwrap();
        assert_eq!(
            dns["nameserver-policy"]["router.lan"],
            json!([format!("udp://{}:53", crate::veth::current().gateway)])
        );
        assert_eq!(dns["nameserver-policy"]["rule-set:X"], json!(["8.8.8.8"]));
        assert_eq!(public_dns(&dns)["upstreams"], json!(["resolver.test"]));
        dns["nameserver"] = json!(["udp://127.0.0.1:11400"]);
        assert!(fix_dns(&mut dns, &json!([])).is_err());
    }
    #[test]
    fn scoped_policy_preserves_source_fields() {
        let mut p = json!({"candidate_tags":["a","b"],"probe":{"url":"secret"}});
        let mut e = Edit {
            id: "A".into(),
            expected: 2,
            max_rtt_ms: 10.,
            tolerance: 0.5,
            interval_seconds: 10,
        };
        assert!(e.apply("B", &mut p).is_err());
        e.expected = 3;
        assert!(e.apply("A", &mut p).is_err());
        e.expected = 1;
        e.apply("A", &mut p).unwrap();
        assert_eq!(p["probe"]["url"], "secret");
        assert!(!display_policy(&p).to_string().contains("secret"));
        assert_eq!(display_policy(&p)["expected"], 1);
    }
    #[test]
    fn catalog_and_api_are_closed() {
        assert!(scenario(
            &json!({"scenarios":[{"id":"../../etc/passwd"}]}),
            "../../etc/passwd"
        )
        .is_err());
        assert_eq!(
            dispatch("/api/native/switch", false, b"").0,
            "404 Not Found"
        );
        assert_eq!(
            dispatch("/api/native/switch", true, b"[]").0,
            "400 Bad Request"
        );
        assert_eq!(
            dispatch("/api/native/unknown", true, b"{}").0,
            "404 Not Found"
        );
    }
    #[test]
    fn rule_targets_are_not_flags() {
        assert_eq!(
            public_rule("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve").unwrap()["target"],
            "DIRECT"
        );
        assert_eq!(
            public_rule("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve").unwrap()["no_resolve"],
            true
        );
        assert_eq!(public_rule("MATCH,TRANSIT").unwrap()["target"], "TRANSIT");
    }

    #[test]
    fn routing_presets_follow_the_chosen_transport() {
        let id = "1111111111111111";
        let target = "2222222222222222";
        let mut v = json!({"scenarios":[{"id":id,"kind":"all","builtin":true,"profile":"profile-a"},{"id":target,"profile":"profile-b"}]});
        assert_eq!(
            transport_source(
                &mut v,
                id,
                "3333333333333333".into(),
                &json!("CHANNEL-profile-b")
            )
            .unwrap(),
            target
        );
        assert_eq!(v["scenarios"][0]["profile"], "profile-b");
        assert!(transport_source(&mut v, id, "".into(), &json!("CHANNEL-profile-lost")).is_err());
    }
    #[test]
    fn inactive_edits_stay_in_draft_until_commit() {
        let old = json!({"id":"one","overrides":{"one":1,"two":2},"staged_overrides":{"two":3},"view":{"draft":{"mode":"fake-ip"}}});
        let next = as_candidate(&old);
        assert_eq!(next["overrides"]["one"]["mode"], "fake-ip");
        assert_eq!(next["overrides"]["two"], 3);
        assert_eq!(old["overrides"]["two"], 2);
        assert!(next["staged_overrides"].is_null());
    }

    #[test]
    fn stale_editor_cannot_replace_draft() {
        let old = json!({"id":"a","view":{"revision":3}});
        assert_eq!(
            current_revision(&old, &json!({"id":"a","revision":3})).unwrap(),
            "a"
        );
        for bad in [
            json!({"id":"a","revision":2}),
            json!({"id":"b","revision":3}),
            json!({"id":"a"}),
        ] {
            assert!(current_revision(&old, &bad).is_err());
        }
        assert_eq!(next_revision(&old["view"]), 4);
    }
    #[test]
    fn restart_preserves_pending_router_transaction_generation() {
        let old = json!({"generation":216,"staged":{"network":{}}});
        assert_eq!(boot_generation(&old), 216);
        assert_eq!(boot_generation(&json!({"generation":217})), 217);
        assert_eq!(boot_generation(&json!({})), 1);
    }
    #[test]
    fn independent_transport_is_a_main_client_and_network_target() {
        let channel = "CHANNEL-profile-test";
        let mut view = json!({"active":"p", "nodes":[{"name":"profile-test","enabled":true,
            "subscription":"sub","independent":true,"label":"Group"}]});
        let mut cfg = json!({"dns":{"nameserver":["1.1.1.1"]},"rules":["MATCH,DIRECT"],
             "proxy-groups":[{"name":"SELECTOR","proxies":["DIRECT",channel]},{"name":channel}]});
        let mut state = json!({"id":"p","profile":"profile-main","modules":{"main_channel":channel},
            "channel_pools":{"example":{"profile":"profile-test"}}});
        check_channel(&mut cfg,&mut state,&mut view).unwrap();
        assert_eq!(view["channels"][0],channel);
        assert_eq!(view["active"],"p");
        assert_eq!(state["profile"],"profile-main");
        view["targets"] = targets(&view,&cfg);
        let routes = json!({"routes":[{"name":"test","id":"r","network":"192.0.2.0/24","target":channel,
            "metric":100,"enabled":true}],"clients":[{"name":"test","id":"c","address":"10.0.0.35","route":channel,"enabled":true}]});
        crate::network::apply(&routes,&mut cfg,&mut view).unwrap();
        let rules = cfg["rules"].as_array().unwrap();
        assert!(rules.iter().any(|r| r.as_str().unwrap().contains(&format!("192.0.2.0/24,{channel}"))));
        assert!(rules.iter().any(|r| r.as_str().unwrap().contains(&format!("10.0.0.35/32,{channel}"))));
        state["channel_pools"] = Value::Null;
        view["nodes"][0]["enabled"] = false.into();
        view["targets"] = targets(&view,&cfg);
        assert!(check_channel(&mut cfg,&mut state,&mut view).is_err());
        assert!(crate::network::apply(&routes,&mut cfg,&mut view).is_err());
    }

    #[test]
    fn only_known_channels_can_be_selected() {
        let v = json!({"nodes":[{"name":"a"},{"name":"b"},{"name":"profile-c"}]});
        let c = json!({"proxy-groups":[{"name":"CHANNEL-a"},{"name":"CHANNEL-profile-c"}]});
        assert_eq!(targets(&v, &c).as_array().unwrap().len(), 4);
        assert_eq!(targets(&v, &c)[3]["value"], "CHANNEL-a");
    }
}
