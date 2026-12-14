//! Opt-in exercise of the real scenario compiler. No router operations, draft
//! writes, pool changes or calls to commit() may occur in this test.
use super::*;

#[test]
#[ignore = "requires an installed ax3 test catalogue"]
fn ax3_in_memory_roundtrip_scenario_exports() {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("draft"));
    let saved = read(ACTIVE).unwrap();
    let mut baseline = saved.clone();
    for field in [
        "staged",
        "staged_overrides",
        "restore",
        "planned",
        "preview",
    ] {
        baseline[field] = Value::Null;
    }
    baseline["view"]["draft"] = Value::Null;
    let active = baseline["id"].as_str().unwrap();
    let view = &baseline["view"];
    let item = scenario(view, active).unwrap();
    let mut doc =
        crate::legacy_scenario::convert(&json!({}), view, item).unwrap()["document"].take();
    let rule = if doc["profile"].is_object() {
        json!({"name":"test","networks":["9.9.9.9"],"enabled":true,"target":"REJECT","routeros_export":true})
    } else {
        json!({"match":"IP-CIDR,9.9.9.9/32","enabled":true,"target":"REJECT","routeros_export":true})
    };
    doc["rules"].as_array_mut().unwrap().push(rule);
    let mut state = baseline.clone();
    let settings = crate::legacy_scenario::convert(&json!({"document":doc}), view, item).unwrap();
    state["view"]["draft"] = settings["settings"].clone();
    prepare_preview(&mut state, active).unwrap();
    let preview = presented(&state);
    assert!(preview["pending"] == true);
    let combined = crate::router::with_scenario(
        &state["modules"]["network"],
        &preview["network"]["scenario_exports"],
    )
    .unwrap();
    assert!(crate::router::exports(&combined).unwrap().get("9.9.9.9/32") == Some(&100));
    state["view"]["draft"] = view["settings"].clone();
    prepare_preview(&mut state, active).unwrap();
    assert!(presented(&state)["pending"] == false);
    assert!(state["preview"].is_null());
    assert!(read(ACTIVE).unwrap() == saved);
    println!("scenario route appears in preview and disappears on revert; no writes");
}
