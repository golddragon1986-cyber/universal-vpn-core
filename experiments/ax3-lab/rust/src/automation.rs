//! Native task and balancer editor. Configuration belongs to the common
//! candidate transaction. Timers, observations and results are process local.
use crate::{native, pool, rank};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod groups;
pub(crate) mod handover;
mod runtime;
mod strategy;
pub use strategy::configure_strategy;
mod tasks;
mod templates;
pub use runtime::{reports, start};
use templates::schema;
type Checked<T> = Result<T, &'static str>;
type Object = Map<String, Value>;
const TEST: &str = "https://www.gstatic.com/generate_204";
const SHARED: &str = "LOADBALANCE";
pub(crate) const SHARED_LABEL: &str = "Общий пул";

// Keep the reserved name in saved groups and in requests to Mihomo.
pub(crate) fn route_title<'a>(id: &str, fallback: &'a str) -> &'a str {
    if id == SHARED { SHARED_LABEL } else { fallback }
}
const HEALTH: &str = "vpn-health";
const PROFILE: &str = "profile";
// Manual and automatic profile checks use a separate wake-up mechanism
// but share the scheduler's execution slot. Never take it while holding
// CHANGE, QUEUE or the scheduler state lock.
pub(crate) fn execution_slot() -> std::sync::MutexGuard<'static, ()> {
    static SLOT: Mutex<()> = Mutex::new(());
    SLOT.lock().unwrap_or_else(|e| e.into_inner())
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn iter(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn pairs(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn first<'a>(v: &'a Value, alt: &'a Value) -> &'a str {
    v.as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| text(alt))
}
fn name(v: &Value) -> Checked<&str> {
    let s = text(v);
    if s.trim().is_empty() || s.len() > 256 || s.chars().any(char::is_control) {
        Err("Проверьте название")
    } else {
        Ok(s)
    }
}
fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        && !matches!(s, "__proto__" | "prototype" | "constructor")
}
fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))[..16].to_owned()
}
fn new_id(prefix: &str, args: &Value) -> String {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{prefix}-{}", hash(&format!("{nonce}/{args}")))
}
fn subscription(v: &Value) -> &str {
    first(&v["subscription_id"], &v["subscription"])
}
fn sub_id(v: &Value) -> &str {
    first(&v["id"], &v["name"])
}
fn node_route(node: &Value) -> String {
    node["channel"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| format!("CHANNEL-{}", text(&node["name"])))
}
fn ensure_shape(data: &mut Value) -> Checked<()> {
    if data.is_null() {
        *data = json!({});
    }
    let obj = data
        .as_object_mut()
        .ok_or("Повреждены настройки расписания")?;
    for k in ["tasks", "balancers", "profiles"] {
        if !obj.entry(k).or_insert_with(|| json!({})).is_object() {
            return Err("Проверьте формат настроек расписания");
        }
    }
    strategy::validate(data)?;
    if data["tasks"].get(HEALTH).is_none() {
        data["tasks"][HEALTH] = tasks::health();
    }
    Ok(())
}
pub(crate) fn same_settings(left: &Value, right: &Value) -> bool {
    let normalize = |v: &Value| -> Checked<Value> {
        let mut data = v.clone();
        ensure_shape(&mut data)?;
        if data["profile_strategies"]
            .as_object()
            .is_some_and(|s| s.is_empty())
        {
            data.as_object_mut().unwrap().remove("profile_strategies");
        }
        Ok(data)
    };
    matches!((normalize(left),normalize(right)),(Ok(a),Ok(b)) if a==b)
}

/// Validate deferred tasks as well as the active profile before restoring a
/// draft. The destination pool membership is checked later at preview time.
pub(crate) fn validate_backup(data: &Value) -> Checked<()> {
    if data.is_null() {
        return Ok(());
    }
    let mut snapshot = data.clone();
    ensure_shape(&mut snapshot)?;
    for (profile, kind) in [(false, "tasks"), (true, "profiles")] {
        if pairs(&snapshot[kind]).count() > 1024 {
            return Err("Слишком много задач в резервной копии");
        }
        for (id, task) in pairs(&snapshot[kind]) {
            if !key(id) || id == PROFILE || profile && id == HEALTH {
                return Err("Недопустимый идентификатор задачи");
            }
            tasks::validate(task, profile)?;
            if id == HEALTH {
                let step = &task["steps"][0];
                if iter(&task["steps"]).count() != 1
                    || step["template"] != "check"
                    || step["inputs"]["all_connections"] != true
                    || step["inputs"]["connection_status"] != "active"
                {
                    return Err("Не удалось восстановить проверку активных соединений");
                }
            }
        }
    }
    // groups::compile validates the complete balancer graph during preview.
    Ok(())
}
#[cfg(test)]
#[test]
fn restored_tasks_validate_inactive_graphs() {
    let mut cfg = json!({"tasks":{(HEALTH):tasks::health()}});
    validate_backup(&cfg).unwrap();
    cfg["profiles"]["another"] = tasks::health();
    assert!(validate_backup(&cfg).is_err());
    cfg["profiles"] = json!({});
    cfg["tasks"]["bad"] = tasks::health();
    cfg["tasks"]["bad"]["steps"][0]["next"] = "check".into();
    assert!(validate_backup(&cfg).is_err());
}
pub fn pool_meta(model: &Value) -> Value {
    tasks::meta(model)
}
pub fn configure_pool(data: &Value, id: &str, model: &mut Value) -> Checked<()> {
    if let Some(task) = data["profiles"].get(id) {
        tasks::configure(task, model)?;
    }
    Ok(())
}
pub fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    let mut next = data.clone();
    ensure_shape(&mut next)?;
    if action == "profile_strategy" {
        strategy::edit(&mut next, args, view)?;
    } else if action.ends_with("_balancer") {
        groups::edit(&mut next, action, args, view)?;
    } else {
        tasks::edit(&mut next, action, args, view)?;
    }
    *data = next;
    Ok(())
}
pub fn apply(data: &Value, cfg: &mut Value, view: &mut Value) -> Checked<()> {
    let mut snapshot = data.clone();
    ensure_shape(&mut snapshot)?;
    let mut groups = groups::compile(&snapshot, cfg, view)?;
    handover::mark_owners(&mut groups, view);
    let active = text(&view["active"]);
    let mut profiles = json!({});
    for row in iter(&view["scenarios"]) {
        let id = text(&row["id"]);
        let Ok(meta) = tasks::profile_meta(view, id) else {
            continue;
        };
        let custom = snapshot["profiles"].get(id);
        let task = custom.cloned().unwrap_or_else(|| tasks::standard(meta));
        // A provider can remove an inactive member in a subscription update.
        // Show stale tasks so the operator can repair or reset them without
        // executing them, and validate again before their first activation.
        let issue = tasks::selection(&task, meta).err();
        let original = row["custom"] != true && row["builtin"] != true;
        let owner = if original {
            id
        } else {
            iter(&view["scenarios"])
                .find(|r| {
                    r["custom"] != true && r["builtin"] != true && r["profile"] == row["profile"]
                })
                .map(|r| text(&r["id"]))
                .unwrap_or_default()
        };
        let saved = snapshot["profile_strategies"].get(owner);
        let manual = strategy::available(meta) && saved.is_some();
        let independent = original
            && iter(&view["nodes"]).any(|n| {
                n["name"] == row["profile"]
                    && n["independent"] == true
                    && n["active_profile"] != true
                    && n["enabled"] == true
            });
        profiles[id] = json!({"task":task,"modified":custom.is_some(),"issue":issue,"independent":independent,
            "balance_strategy":if manual {text(&snapshot["profile_strategies"][owner])} else {"provider"},
            "strategy_owner":owner,"can_choose_strategy":original && strategy::available(meta),
            "suspended_strategy":if manual {None} else {saved}});
    }
    let profile = &profiles[active]["task"];
    let public = json!({"tasks":snapshot["tasks"],"balancers":groups,"templates":schema(),"profile":profile,"profiles":profiles});
    view["automation"] = public;
    Ok(())
}

pub fn run(data: &Value, action: &str, args: &Value, view: &Value) -> Checked<Value> {
    let mut snapshot = data.clone();
    ensure_shape(&mut snapshot)?;
    match action {
        "run_task" => {
            if view["pending"] == true {
                return Err("Сначала примените или отмените общий черновик");
            }
            let id = name(&args["key"])?;
            if id == PROFILE {
                let scenario = name(args.get("scenario").unwrap_or(&view["active"]))?;
                let profile = &view["automation"]["profiles"][scenario];
                if profile["balance_strategy"]
                    .as_str()
                    .is_some_and(|s| s != "provider")
                {
                    return Err("Проверку этой группы выполняет Mihomo");
                }
                let queued = if view["active"] == scenario {
                    if view["pool_meta"].is_null() {
                        return Err("В этом профиле нет отбора серверов");
                    }
                    pool::manual()
                } else if profile["independent"] == true {
                    pool::manual_channel(scenario)
                } else {
                    return Err("Сначала включите канал или выберите его сценарий");
                };
                if !queued {
                    return Err("Проверка уже в очереди");
                }
            } else {
                if snapshot["tasks"].get(id).is_none() {
                    return Err("Сначала примените задачу");
                }
                runtime::enqueue(id, &snapshot["tasks"][id], view)?;
            }
            Ok(json!({"ok":true,"queued":true}))
        }
        "reports" => Ok(reports()),
        _ => Err("Неизвестная операция планировщика"),
    }
}

pub(crate) fn rank_after_probe(policy: &Value, samples: &[(String, Option<u64>)]) -> bool {
    let Some(step) = policy.get("native_probe_flow") else {
        return true;
    };
    let rows = samples
        .iter()
        .map(|(key, delay)| (key.clone(), runtime::sample(*delay)))
        .collect();
    tasks::transition(step, &runtime::aggregate(rows, 0), &reports()["latest"]) == "rank"
}

#[cfg(test)]
mod tests;
