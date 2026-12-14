//! Drop only edits that actually returned to the applied state. A preview is
//! derived data. Runtime measurements and the revision are never a baseline.
use super::*;

fn document(settings: &Value, applied: &Value, row: &Value) -> Option<Value> {
    let mut result = crate::legacy_scenario::convert(
        &json!({"settings":settings,"internal":true}),
        applied,
        row,
    )
    .ok()?;
    let doc = result["document"].as_object_mut()?;
    // The exported revision and list of available destinations are regenerated.
    doc.remove("revision");
    doc.remove("references");
    Some(result["document"].take())
}

fn equivalent(settings: &Value, applied: &Value, row: &Value) -> bool {
    let original = &applied["settings"];
    if settings == original {
        return true;
    }
    let mut left = settings.clone();
    let mut right = original.clone();
    for cfg in [&mut left, &mut right] {
        let Some(obj) = cfg.as_object_mut() else {
            return false;
        };
        if obj.get("ipv6") == Some(&Value::Bool(false)) && original.get("ipv6").is_none() {
            obj.remove("ipv6");
        }
        if obj.get("routing") == applied.get("source_rules") {
            obj.remove("routing");
        }
        if obj
            .get("geo_refs")
            .is_some_and(|v| v.as_object().is_some_and(|m| m.is_empty()))
        {
            obj.remove("geo_refs");
        }
        if original.get("dns_groups").is_none()
            && cfg["dns_groups"].is_array()
            && cfg["dns_groups"] == applied["dns_scope"]["groups"]
        {
            cfg.as_object_mut().unwrap().remove("dns_groups");
        }
        if let Some(meta) = cfg.get_mut("legacy").and_then(Value::as_object_mut) {
            if let Some(doc) = meta.get_mut("document").and_then(Value::as_object_mut) {
                doc.remove("revision");
                doc.remove("references");
            }
        }
    }
    if left == right {
        return true;
    }
    // Toggling a rule materializes an editable 0.7.3 document. Compare the
    // full exports too, including disabled rows, DNS, names and removed rules.
    if left.get("legacy").is_none() && right.get("legacy").is_none() {
        return false;
    }
    for cfg in [&mut left, &mut right] {
        cfg.as_object_mut().unwrap().remove("legacy");
    }
    if left != right {
        return false;
    }
    let Some(a) = document(original, applied, row) else {
        return false;
    };
    document(settings, applied, row).is_some_and(|b| a == b)
}

pub(super) fn unchanged(state: &Value, key: &str, value: &Value) -> bool {
    if value.is_null() {
        return false;
    }
    if key == state["id"] {
        let view = &state["view"];
        return equivalent(value, view, scenario(view, key).unwrap_or(&Value::Null));
    }
    if state["overrides"].get(key) == Some(value) {
        return true;
    }
    // Inactive scenario editors use a separate set of overrides. Rebuild the
    // baseline for this one key without dropping the other candidate modules.
    let mut base = state.clone();
    base["view"]["draft"] = Value::Null;
    if let Some(m) = base["staged_overrides"].as_object_mut() {
        m.remove(key);
    }
    let Ok(candidate) = scenario_candidate(&base, key, None) else {
        return false;
    };
    equivalent(
        value,
        &candidate.view,
        scenario(&candidate.view, key).unwrap_or(&Value::Null),
    )
}

fn same_section(key: &str, a: &Value, b: &Value, view: &Value) -> bool {
    if a == b {
        return true;
    }
    match key {
        "automation" => crate::automation::same_settings(a, b),
        "network" => crate::network::same_settings(a, b),
        "vpn" => {
            if !b["nodes"].is_array() {
                return false;
            }
            let initial;
            let source = if a["nodes"].is_array() {
                a
            } else {
                let Ok(db) = crate::vpn::load(a, view) else {
                    return false;
                };
                initial = db;
                &initial
            };
            crate::vpn::observations_only(source, b)
        }
        "library" | "geo" => {
            let empty = |v: &Value| {
                v.is_null()
                    || v.as_object().is_some_and(|m| {
                        m.is_empty()
                            || (key == "library"
                                && m.len() == 1
                                && v["entries"].as_object().is_some_and(|e| e.is_empty()))
                    })
            };
            empty(a) && empty(b)
        }
        _ => false,
    }
}

// Files are content-addressed. Only the draft's references are provisional.
// Keep previously configured sources and any explicit edits made after selection.
pub(super) fn record_sources(auto: &mut Value, before: &Value, after: &Value) {
    for (key, row) in after.as_object().into_iter().flatten() {
        if row["preset"] == true && before.get(key).is_none() {
            auto[key] = row.clone();
        }
    }
}

fn sections(state: &mut Value, id: &str) {
    if state["planned"] == id {
        state["planned"] = Value::Null;
    }
    let current = state["planned"].is_null();
    let mut staged = state["staged"].take();
    let original = &state["modules"];
    if let Some(map) = staged.as_object_mut() {
        if current
            && original.get("main_channel").is_none()
            && map.get("main_channel") == Some(&state["channel"])
        {
            map.remove("main_channel");
        }
        // Returning to the applied choice should not leave a GeoDAT-only draft.
        // A newly edited rule, DNS group or clone may now use those providers.
        if current && state["auto_geo"].is_object()
            && state["view"]["draft"].is_null() && state["staged_overrides"].is_null()
            && ["network", "library"].iter().all(|key| map.get(*key) == original.get(*key))
        {
            if let Some(rows) = map.get_mut("geo").and_then(Value::as_object_mut) {
                rows.retain(|name, row| state["auto_geo"].get(name) != Some(row));
            }
        }
        // Replace reverted sections with their exact persisted representation
        // so an unrelated edit cannot pin inherited defaults or stale reports.
        let mut changed = false;
        for key in ["automation", "network", "vpn", "library", "geo"] {
            let Some(data) = map.get(key) else { continue };
            if data == &original[key] {
                continue;
            }
            if same_section(key, &original[key], data, &state["view"]) {
                if let Some(old) = original.get(key) {
                    map.insert(key.into(), old.clone());
                } else {
                    map.remove(key);
                }
            } else {
                changed = true;
            }
        }
        if !changed
            && current
            && state["staged_overrides"].is_null()
            && (original.as_object() == Some(map) || (original.is_null() && map.is_empty()))
        {
            staged = Value::Null;
        }
    }
    state["staged"] = staged;
}

// Share only known section names and public scenario IDs. Comparing fields of
// the private modules in the browser would require exposing subscription data.
pub(super) fn summary(state: &Value) -> Value {
    if state["restore"].is_object() {
        return json!({"sections":["restore"], "scenarios":[]});
    }
    let mut sections = Vec::new();
    let mut scenarios = Vec::new();
    if state["view"]["draft"].is_object() || state["planned"].is_string() {
        if let Some(key) = state["planned"].as_str().or_else(|| state["id"].as_str()) {
            scenarios.push(key);
        }
    }
    for key in state["staged_overrides"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
    {
        if scenarios.first().copied() != Some(key.as_str()) {
            scenarios.push(key.as_str());
        }
    }
    if state["staged"].is_object() {
        let old = &state["modules"];
        let new = &state["staged"];
        for key in [
            "main_channel",
            "vpn",
            "library",
            "geo",
            "automation",
            "network",
        ] {
            if old[key] != new[key] {
                sections.push(key);
            }
        }
    }
    json!({"sections":sections, "scenarios":scenarios})
}

pub(super) fn compact(state: &mut Value, id: &str) {
    // A restore has its own manifest, including private credentials and active ID.
    if state["restore"].is_object() {
        return;
    }
    let selected = plan_id(state, id).to_owned();
    if let Some(value) = state["view"].get("draft").filter(|v| v.is_object()) {
        // The active editor supersedes a previously staged inactive edit.
        let reverted = unchanged(state, &selected, value);
        if let Some(m) = state["staged_overrides"].as_object_mut() {
            m.remove(&selected);
        }
        if reverted {
            state["view"]["draft"] = Value::Null;
        }
    }
    let reverted: Vec<String> = state["staged_overrides"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, v)| unchanged(state, k, v))
        .map(|(k, _)| k.clone())
        .collect();
    if let Some(m) = state["staged_overrides"].as_object_mut() {
        for key in reverted {
            m.remove(&key);
        }
        if m.is_empty() {
            state["staged_overrides"] = Value::Null;
        }
    }
    sections(state, id);
    if ensure_clean(state).is_ok() {
        state["auto_geo"] = Value::Null;
        state["preview"] = Value::Null;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn applied() -> Value {
        json!({"id":"1111111111111111","channel":"CHANNEL-profile-a","modules":{},
         "view":{"revision":3,"scenarios":[{"id":"1111111111111111","name":"S"}],
         "settings":{"mode":"redir-host","upstreams":["1.1.1.1"],"rules":[],"fallback":"inherit"},
         "source_rules":["DOMAIN,example.org,DIRECT","MATCH,SELECTOR"],"targets":[],"dns_scope":{"groups":[]}},
         "preview":{"revision":4}})
    }
    fn reduce(v: &mut Value) {
        compact(v, "1111111111111111")
    }
    #[test]
    fn summary_identifies_only_the_remaining_private_section_and_scenario_ids() {
        let mut v = applied();
        v["modules"]["vpn"] = json!({"nodes":[{"key":"v1"}]});
        v["staged"] = json!({"vpn":{"nodes":[{"key":"v2"}]}});
        v["view"]["draft"] = v["view"]["settings"].clone();
        reduce(&mut v);
        assert_eq!(
            presented(&v)["changes"],
            json!({"sections":["vpn"],"scenarios":[]})
        );
        v["staged_overrides"] = json!({"other":{"mode":"fake-ip"}});
        assert_eq!(summary(&v)["scenarios"], json!(["other"]));
        v["restore"] = json!({"id":"other"});
        assert_eq!(summary(&v)["sections"], json!(["restore"]));
        assert!(presented(&applied()).get("changes").is_none());
    }
    #[test]
    fn reverting_a_selection_keeps_only_explicit_geo_changes() {
        let mut v = applied();
        let initial = json!({"existing":{"preset":true,"path":"a"}});
        v["modules"]["geo"] = initial.clone();
        let mut next = initial.clone();
        next["temporary"] = json!({"preset":true,"path":"b"});
        record_sources(&mut v["auto_geo"], &initial, &next);
        v["staged"] = json!({"geo":next});
        v["planned"] = "2222222222222222".into();
        reduce(&mut v);
        assert!(v["staged"]["geo"]["temporary"].is_object());
        v["planned"] = v["id"].clone();
        let mut edited = v.clone();
        edited["staged"]["geo"]["temporary"]["download_route"] = "SELECTOR".into();
        reduce(&mut edited);
        assert!(ensure_clean(&edited).is_err());
        assert_eq!(edited["staged"]["geo"]["temporary"]["download_route"], "SELECTOR");
        reduce(&mut v);
        assert!(ensure_clean(&v).is_ok());
        assert_eq!(v["modules"]["geo"], initial);
    }
    #[test]
    fn return_to_current_scenario_and_channel_clears_only_reverted_changes() {
        let mut v = applied();
        v["planned"] = "2222222222222222".into();
        v["staged"] = json!({"main_channel":"CHANNEL-profile-b"});
        reduce(&mut v);
        assert!(ensure_clean(&v).is_err());
        v["planned"] = v["id"].clone();
        v["staged"]["main_channel"] = v["channel"].clone();
        reduce(&mut v);
        assert!(ensure_clean(&v).is_ok());
        assert_eq!(presented(&v)["pending"], false);
        assert!(v["preview"].is_null());
        v["staged"] = json!({"main_channel":"LOADBALANCE"});
        reduce(&mut v);
        assert!(ensure_clean(&v).is_err());
    }
    #[test]
    fn materialized_source_rules_and_editor_metadata_are_not_edits() {
        let mut v = applied();
        let mut cfg = v["view"]["settings"].clone();
        cfg["routing"] = v["view"]["source_rules"].clone();
        let mut doc = document(&cfg, &v["view"], &v["view"]["scenarios"][0]).unwrap();
        doc["revision"] = "generated".into();
        doc["references"] = json!({"targets":[],"geodata":[]});
        cfg["legacy"] = json!({"upstreams":["1.1.1.1"],"document":doc});
        v["view"]["draft"] = cfg.clone();
        reduce(&mut v);
        assert!(ensure_clean(&v).is_ok());
        cfg["legacy"]["document"]["rules"][0]["enabled"] = false.into();
        cfg["routing"] = json!(["MATCH,SELECTOR"]);
        v["view"]["draft"] = cfg;
        reduce(&mut v);
        assert!(ensure_clean(&v).is_err());
        v["view"]["draft"] = v["view"]["settings"].clone();
        v["view"]["draft"]["mode"] = "fake-ip".into();
        reduce(&mut v);
        assert!(ensure_clean(&v).is_err());
    }
    #[test]
    fn reverting_one_section_preserves_private_edits_and_inactive_settings() {
        let mut v = applied();
        v["modules"]["vpn"] = json!({"nodes":[{"key":"v1"}]});
        v["staged"] = json!({"vpn":{"nodes":[{"key":"v2"}]},"network":{"routes":[]},"automation":{"profile_strategies":{}}});
        v["view"]["draft"] = v["view"]["settings"].clone();
        reduce(&mut v);
        assert!(v["view"]["draft"].is_null());
        assert_eq!(v["staged"], json!({"vpn":{"nodes":[{"key":"v2"}]}}));
        assert!(ensure_clean(&v).is_err());
        v["staged"] = v["modules"].clone();
        v["staged_overrides"] = json!({"2222222222222222":{"mode":"fake-ip"}});
        reduce(&mut v);
        assert!(ensure_clean(&v).is_err());
        v["overrides"] = v["staged_overrides"].clone();
        reduce(&mut v);
        assert!(ensure_clean(&v).is_ok());
        v["restore"] = json!({"id":"1111111111111111"});
        v["staged"] = v["modules"].clone();
        reduce(&mut v);
        assert!(ensure_clean(&v).is_err());
    }
}

// Explicit opt-in integration test for the lab container. Exercise the same
// candidate builder against local profiles without staging or publishing to disk.
#[cfg(all(test, target_arch = "aarch64"))]
#[test]
#[ignore = "requires an installed ax3 test catalogue"]
fn ax3_in_memory_roundtrip() {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("draft"));
    let saved = read(ACTIVE).unwrap();
    let mut baseline = saved.clone();
    for k in [
        "staged",
        "staged_overrides",
        "restore",
        "planned",
        "preview",
    ] {
        baseline[k] = Value::Null;
    }
    baseline["view"]["draft"] = Value::Null;
    let active = baseline["id"].as_str().unwrap().to_owned();
    let mut state = baseline.clone();
    let settings = state["view"]["settings"].clone();
    let reverse = |cfg: &mut Value| {
        cfg["mode"] = if cfg["mode"] == "fake-ip" {
            "redir-host"
        } else {
            "fake-ip"
        }
        .into();
    };
    let mut changed = settings.clone();
    reverse(&mut changed);
    state["view"]["draft"] = changed;
    prepare_preview(&mut state, &active).unwrap();
    assert!(presented(&state)["pending"] == true);
    state["view"]["draft"] = settings.clone();
    prepare_preview(&mut state, &active).unwrap();
    assert!(presented(&state)["pending"] == false);
    println!("active settings reverted");
    let profiles = baseline["view"]["scenarios"].as_array().unwrap().clone();
    let mut verified = 0;
    for item in &profiles {
        let key = item["id"].as_str().unwrap();
        if key == active {
            continue;
        }
        let source = scenario_candidate(&baseline, key, None).unwrap().view;
        let mut val = source["settings"].clone();
        reverse(&mut val);
        state["staged"] = state["modules"].clone();
        state["staged_overrides"][key] = val;
        prepare_preview(&mut state, &active).unwrap();
        assert!(presented(&state)["pending"] == true);
        state["staged_overrides"][key] = source["settings"].clone();
        prepare_preview(&mut state, &active).unwrap();
        assert!(presented(&state)["pending"] == false);
        if source["settings"].get("legacy").is_none() {
            if let Ok(doc) =
                crate::legacy_scenario::convert(&json!({"internal":true}), &source, item)
            {
                let mut materialized = source["settings"].clone();
                if materialized.get("routing").is_none() {
                    materialized["routing"] = source["source_rules"].clone();
                }
                materialized["legacy"] =
                    json!({"document":doc["document"],"upstreams":source["settings"]["upstreams"]});
                assert!(equivalent(&materialized, &source, item));
            }
        }
        verified += 1;
    }
    println!("inactive settings reverted: {verified}");
    state = baseline.clone();
    state["staged"] = state["modules"].clone();
    state["planned"] = state["id"].clone();
    state["staged"]["main_channel"] = state["channel"].clone();
    prepare_preview(&mut state, &active).unwrap();
    assert!(ensure_clean(&state).is_ok());
    println!("current pair has no changes");
    // Run deletion and route transfer on an in-memory copy only.
    let mut modules = baseline["modules"].clone();
    let mut overrides = baseline["overrides"].clone();
    let mut nodes = baseline["view"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["profile"] != true && n["stale"] != true);
    let node = nodes.next().unwrap();
    let other = nodes.next().unwrap();
    let args = json!({"names":[node["name"]],"destination":other["channel"]});
    modules["network"]["routes"] = json!([{"id":"ax3-test","name":"test","network":"192.0.2.0/24","target":node["channel"],"enabled":true,"metric":100}]);
    let view = presented(&baseline);
    let report =
        crate::vpn::transfer::prepare(&mut modules, &mut overrides, &baseline, &view, &args, false)
            .unwrap();
    assert!(!report["references"].as_array().unwrap().is_empty());
    crate::vpn::transfer::prepare(&mut modules, &mut overrides, &baseline, &view, &args, true)
        .unwrap();
    crate::vpn::edit(&mut modules["vpn"], "delete", &args, &view).unwrap();
    state["staged"] = modules;
    prepare_preview(&mut state, &active).unwrap();
    assert!(state["preview"]["network"]["routes"][0]["target"] == other["channel"]);
    assert!(
        state["preview"]["nodes"].as_array().unwrap().len() + 1
            == view["nodes"].as_array().unwrap().len()
    );
    println!("connection deletion and dependent route moved together");
    // Also cover the user's current independent draft, if one is present.
    if saved["staged"].is_object() && saved["planned"].is_null() && saved["view"]["draft"].is_null()
    {
        let mut state = saved.clone();
        state["view"]["draft"] = settings.clone();
        reverse(&mut state["view"]["draft"]);
        prepare_preview(&mut state, &active).unwrap();
        state["view"]["draft"] = settings;
        prepare_preview(&mut state, &active).unwrap();
        assert!(state["staged"] == saved["staged"] && state["view"]["draft"].is_null());
        println!("unrelated pending changes preserved");
    }
    assert!(read(ACTIVE).unwrap() == saved);
}
