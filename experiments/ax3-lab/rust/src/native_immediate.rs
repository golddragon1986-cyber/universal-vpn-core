//! An explicit VPN edit is one transaction. Build from the applied configuration,
//! then rebase unrelated drafts before touching the running core.
use super::*;

const CONFLICT: &str = "Обновление пересекается с правками в черновике. Завершите их и повторите";
const INVALID_DRAFT: &str = "Не удалось проверить черновик после обновления. Настройки не изменены";

pub(super) fn subscription(view: &Value, key: &str) -> bool {
    let Ok(row) = scenario(view, key) else { return false };
    row["custom"] != true && row["builtin"] != true
        && row["profile"].as_str().is_some_and(|p| !p.is_empty())
        && view["nodes"].as_array().into_iter().flatten().any(|n| {
            n["profile"] == true && n["name"] == row["profile"]
                && n["subscription_id"].as_str().is_some_and(|s| !s.is_empty())
        })
}

// Called by the event log while the queue is locked. Do not query status here.
pub(crate) fn immediate_request(path: &str, req: &Value) -> bool {
    if path == "/api/native/edit" && (req["module"] == "vpn"
        || req["module"] == "network" && matches!(req["action"].as_str(),Some("client_sync"|"router_restore"|"router_disable"|"guard_install"|"guard_update"))) {
        return true;
    }
    if path != "/api/native/draft" && !(path == "/api/native/edit" && req["module"] == "scenario" && req["action"] == "settings") {
        return false;
    }
    let view = VIEW.read().unwrap_or_else(|e| e.into_inner());
    let key = if path == "/api/native/draft" {
        view["planned"].as_str().or_else(|| view["active"].as_str())
    } else {
        req["args"]["key"].as_str()
    };
    key.is_some_and(|k| subscription(&view, k))
}

fn reply(state: &Value, changed: bool, reloaded: bool) -> Value {
    let pending = ensure_clean(state).is_err();
    let message = if !changed {
        "Изменений нет"
    } else if pending {
        "Изменения применены. Остальные правки сохранены в черновике"
    } else {
        "Изменения применены"
    };
    json!({"ok":true,"applied":true,"pending":pending,"reloaded":reloaded,"message":message})
}

// The staged module map is a snapshot, not a patch. An unchanged copy must
// follow the new baseline or a subsequent Apply would revert the VPN update.
fn rebase(old: &Value, next: &mut Value, edited: Option<&str>) -> Checked<()> {
    let selected = plan_id(old, old["id"].as_str().ok_or(CONFLICT)?);
    if old["restore"].is_object() || (old["id"] != next["id"]
        && (old["planned"].is_string() || !old["view"]["draft"].is_null())) {
        return Err(CONFLICT);
    }
    next["planned"] = old["planned"].clone();
    next["auto_geo"] = old["auto_geo"].clone();
    let mut snapshot = old["staged"].clone();
    if let Some(staged) = snapshot.as_object_mut() {
        let empty = serde_json::Map::new();
        let before = old["modules"].as_object().unwrap_or(&empty);
        let after = next["modules"].as_object().unwrap_or(&empty);
        for k in before.keys().chain(after.keys().filter(|k| !before.contains_key(*k))) {
            if before.get(k) == after.get(k) { continue; }
            if staged.get(k) != before.get(k) && staged.get(k) != after.get(k) {
                return Err(CONFLICT);
            }
            if let Some(value) = after.get(k) {
                staged.insert(k.clone(), value.clone());
            } else {
                staged.remove(k);
            }
        }
    }
    next["staged"] = snapshot;
    let mut overrides = old["staged_overrides"].clone();
    if let Some(map) = overrides.as_object_mut() {
        if let Some(key) = edited { map.remove(key); }
        if map.keys().any(|k| old["overrides"][k] != next["overrides"][k]) {
            return Err(CONFLICT);
        }
    }
    next["staged_overrides"] = overrides;
    if Some(selected) != edited && !old["view"]["draft"].is_null() {
        if old["overrides"][selected] != next["overrides"][selected] {
            return Err(CONFLICT);
        }
        next["view"]["draft"] = old["view"]["draft"].clone();
    }
    Ok(())
}

fn preserve(old: &Value, next: &mut Value, edited: Option<&str>) -> Checked<()> {
    if ensure_clean(old).is_ok() { return Ok(()); }
    rebase(old, next, edited)?;
    let id = next["id"].as_str().ok_or(CONFLICT)?.to_owned();
    prepare_preview(next, &id).map_err(|_| INVALID_DRAFT)
}

fn install(old: &Value, candidate: Candidate, edited: Option<&str>) -> Checked<Value> {
    install_checked(old,candidate,edited,false)
}

fn install_checked(old:&Value,mut candidate:Candidate,edited:Option<&str>,append:bool)->Checked<Value>{
    let isolated=append
        && ["id","profile","channel","vpn_endpoints"].iter().all(|k|candidate.state[*k]==old[*k])
        && candidate.state["modules"]["network"]==old["modules"]["network"]
        && ["scenario_capture","scenario_exports","check_ipv4"].iter().all(|k|
            candidate.view["network"][*k]==old["view"]["network"][*k]);
    candidate.state["view"] = candidate.view.take();
    preserve(old, &mut candidate.state, edited)?;
    let mut result = reply(&candidate.state, true, true);
    candidate.view = candidate.state["view"].take();
    if isolated {
        commit_mode(candidate,old,true,true)?;
        result["local_import"]=true.into();
        result["message"]="Соединения сохранены без изменения RouterOS".into();
    } else {
        commit(candidate, old)?;
    }
    Ok(result)
}

// Persist metadata and inactive scenario overrides without a reload or a
// generation change. The new revision still invalidates stale editor requests.
fn store_only(old: &Value, mut next: Value, edited: Option<&str>) -> Checked<Value> {
    next["view"]["revision"] = next_revision(&old["view"]);
    preserve(old, &mut next, edited)?;
    persist(&next)?;
    Ok(reply(&next, true, false))
}

fn applied(old: &Value) -> Checked<Value> {
    if old["restore"].is_object() {
        return Err("Сначала примените восстановление или отмените его");
    }
    let mut next = old.clone();
    clear_draft(&mut next);
    Ok(next)
}

pub(super) fn settings(old: &Value, key: &str, value: &Value) -> Checked<Value> {
    if !value.is_object() {
        return Err(crate::system::reject_input("Проверьте параметры сценария"));
    }
    let mut next = applied(old)?;
    if draft::unchanged(&next, key, value) {
        if old["staged_overrides"].get(key).is_some()
            || (!old["view"]["draft"].is_null() && plan_id(old, old["id"].as_str().unwrap_or("")) == key)
        {
            return store_only(old, next, Some(key));
        }
        return Ok(reply(old, false, false));
    }
    next["overrides"][key] = value.clone();
    if old["id"] != key && old["view"]["personal"].get(key).is_some() {
        let id = old["id"].as_str().ok_or("Нет активного сценария")?;
        let candidate = build(id, &next).map_err(crate::system::reject_input)?;
        return install(old, candidate, Some(key));
    }
    if old["id"] != key {
        scenario_candidate(&next, key, None).map_err(crate::system::reject_input)?;
        return store_only(old, next, Some(key));
    }
    let candidate = build(key, &next).map_err(crate::system::reject_input)?;
    install(old, candidate, Some(key))
}

// Downloads happen outside CHANGE. An old queue item is never allowed to
// overwrite a newer revision or another tab's unfinished work.
pub(super) fn vpn(base: &Value, req: &Value, action: &str) -> Checked<Value> {
    let args = &req["args"];
    crate::vpn::guard_disable(&base["preview"],action,args)?;
    let mut input = applied(base)?;
    let view = &base["view"];
    let mut modules = input["modules"].take();
    if !modules.is_object() { modules = blank(); }
    let mut planned = Value::Null;
    let transferred = if action == "delete" {
        crate::vpn::transfer::prepare(&mut modules, &mut input["overrides"], base, view, args, true)?
    } else {
        Value::Null
    };
    let mut db = modules.get("vpn").cloned().unwrap_or_else(blank);
    let edit = crate::vpn::edit(&mut db, action, args, view);
    if matches!(action, "connection" | "import" | "assign_client" | "automation")
        || (action == "subscription" && args["refresh"] != true
            && args["subscription"].as_str().is_some_and(|s|!s.is_empty()))
    {
        edit.map_err(crate::system::reject_input)?;
    } else {
        edit?;
    }
    let append = action=="import" && args["enabled"]!=true
        && crate::vpn::endpoints::defer_import(&base["modules"]["vpn"],&mut db,view)?;
    let report = if action == "profile_channel" { Value::Null } else { db["report"].clone() };
    modules["vpn"] = db;
    detach_channel(&mut modules, &mut planned, view, action, args)?;
    input["modules"] = modules;
    let _guard = CHANGE.lock().map_err(|_| "Занят контроллер")?;
    let old = read(ACTIVE)?;
    let id = current_revision(&old, req)?;
    if old["generation"] != base["generation"] {
        return Err("Конфигурация изменилась во время проверки подписки");
    }
    let selected = planned.as_str().unwrap_or(&id);
    let mut out = if planned.is_null() && transferred.is_null()
        && crate::vpn::observations_only(&old["modules"]["vpn"], &input["modules"]["vpn"])
    {
        if old["modules"]["vpn"] == input["modules"]["vpn"] {
            reply(&old, false, false)
        } else {
            let db = input["modules"]["vpn"].take();
            let mut projected = db.clone();
            crate::personal::attach(&input["modules"]["network"], &input["view"], &mut projected)?;
            crate::vpn::render(&projected, &mut input["view"])?;
            input["modules"]["vpn"] = db;
            store_only(&old, input, None)?
        }
    } else {
        if let Some(edits) = input.get_mut("edits").and_then(Value::as_object_mut) {
            for key in transferred["deleted_scenarios"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                edits.remove(key);
            }
        }
        for key in transferred["affected"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if key != selected { scenario_candidate(&input, key, None)?; }
        }
        let candidate = build(selected, &input)?;
        install_checked(&old, candidate, None,append)?
    };
    out["report"] = report;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "1111111111111111";
    const B: &str = "2222222222222222";

    fn state() -> Value {
        let vpn = json!({"nodes":[{"name":"n","balance":true}],
            "subscriptions":{"s":{"name":"S","url":"https://example.test","updated":1}}});
        json!({"id":A, "generation":3,
            "modules":{"vpn":vpn,"network":{"clients":[{"name":"applied"}]}},
            "view":{"active":A,"revision":7,"settings":{"mode":"real"},
                "scenarios":[{"id":A,"profile":"a"},{"id":B,"profile":"b"},
                    {"id":"3333333333333333","builtin":true,"profile":"a"},
                    {"id":"4444444444444444","custom":true,"profile":"a"},
                    {"id":"5555555555555555","profile":"local"}],
                "nodes":[{"name":"a","subscription_id":"s","profile":true},
                    {"name":"b","subscription_id":"s","profile":true},
                    {"name":"local","subscription_id":"","profile":true}]}})
    }

    #[test]
    fn only_subscription_owned_scenarios_apply_immediately() {
        let v = state();
        let view = &v["view"];
        for key in [A, B] {
            assert!(subscription(view, key));
        }
        for key in ["3333333333333333", "4444444444444444", "5555555555555555", "missing"] {
            assert!(!subscription(view, key));
        }
        for action in ["refresh", "connection", "subscription", "set_enabled", "profile_channel", "usage", "delete"] {
            let req = json!({"module":"vpn","action":action});
            assert!(immediate_request("/api/native/edit", &req));
            assert!(!immediate_request("/api/native/run", &req));
        }
        assert!(!immediate_request("/api/native/edit", &json!({"module":"scenario","action":"select"})));
        let result = settings(&v, A, &v["view"]["settings"]).unwrap();
        assert_eq!(result["applied"], true);
        assert_eq!(result["pending"], false);
        assert_eq!(result["reloaded"], false);
    }

    #[test]
    fn later_draft_apply_cannot_revert_subscription_or_publish_other_edits_early() {
        let mut old = state();
        old["staged"] = old["modules"].clone();
        old["staged"]["network"]["clients"][0]["name"] = "draft".into();
        old["planned"] = B.into();
        old["auto_geo"] = json!({"tmp":{"preset":true}});
        old["view"]["draft"] = json!({"mode":"fake"});
        old["staged_overrides"][A] = json!({"source":"saved"});
        let mut next = applied(&old).unwrap();
        assert!(ensure_clean(&next).is_ok());
        next["modules"]["vpn"]["nodes"][0]["balance"] = false.into();
        rebase(&old, &mut next, None).unwrap();
        assert_eq!(next["id"], A);
        assert_eq!(next["modules"]["network"]["clients"][0]["name"], "applied");
        assert_eq!(next["auto_geo"], old["auto_geo"]);
        assert_eq!(next["planned"], B);
        assert_eq!(reply(&next, true, true)["pending"], true);
        let later = as_candidate(&next);
        assert_eq!(later["modules"]["vpn"]["nodes"][0]["balance"], false);
        assert_eq!(later["modules"]["network"]["clients"][0]["name"], "draft");
        assert_eq!(later["overrides"][A]["source"], "saved");
        assert_eq!(later["overrides"][B]["mode"], "fake");
        assert_eq!(old["modules"]["vpn"]["nodes"][0]["balance"], true);
    }

    #[test]
    fn updating_one_override_leaves_other_editors_and_selection_alone() {
        let mut old = state();
        old["staged"] = old["modules"].clone();
        old["staged_overrides"][B] = json!({"mode":"before"});
        old["view"]["draft"] = json!({"mode":"draft"});
        let mut next = applied(&old).unwrap();
        next["overrides"][B] = json!({"mode":"new"});
        rebase(&old, &mut next, Some(B)).unwrap();
        assert_eq!(next["id"], A);
        assert_eq!(next["view"]["draft"], old["view"]["draft"]);
        assert_eq!(as_candidate(&next)["overrides"][B]["mode"], "new");
        let mut next = applied(&old).unwrap();
        rebase(&old, &mut next, Some(A)).unwrap();
        assert!(next["view"]["draft"].is_null());
        assert_eq!(next["staged_overrides"][B], old["staged_overrides"][B]);
    }

    #[test]
    fn restore_collisions_and_invalidated_choices_stop_before_publish() {
        let mut old = state();
        old["staged"] = old["modules"].clone();
        old["staged"]["vpn"]["subscriptions"]["s"]["name"] = "pending".into();
        let mut next = applied(&old).unwrap();
        next["modules"]["vpn"]["subscriptions"]["s"]["name"] = "new".into();
        assert_eq!(rebase(&old, &mut next, None), Err(CONFLICT));
        old["planned"] = B.into();
        let mut next = applied(&old).unwrap();
        next["id"] = crate::bootstrap::BASE.into();
        assert_eq!(rebase(&old, &mut next, None), Err(CONFLICT));
        old["restore"] = json!({"id":B});
        assert!(applied(&old).is_err());
    }

    #[test]
    fn only_observations_can_skip_reload_and_never_create_a_draft() {
        let mut old = state();
        let vpn = &old["modules"]["vpn"];
        let mut updated = vpn.clone();
        let sub = &mut updated["subscriptions"]["s"];
        sub["updated"] = 2.into();
        sub["usage_updated"] = 2.into();
        sub["usage"] = json!({"download":42});
        sub["provider_info"] = json!({"site":"https://example.test"});
        updated["report"] = json!({"compiled":6});
        assert!(crate::vpn::observations_only(vpn, &updated));
        for (ptr, value) in [
            ("/nodes/0/balance", json!(false)),
            ("/subscriptions/s/name", json!("new")),
            ("/subscriptions/s/url", json!("https://example.test/new")),
            ("/subscriptions", json!({})),
        ] {
            let mut changed = updated.clone();
            *changed.pointer_mut(ptr).unwrap() = value;
            assert!(!crate::vpn::observations_only(vpn, &changed));
        }
        old["staged"] = old["modules"].clone();
        old["staged"]["vpn"] = updated;
        draft::compact(&mut old, A);
        assert!(ensure_clean(&old).is_ok());
    }
}
