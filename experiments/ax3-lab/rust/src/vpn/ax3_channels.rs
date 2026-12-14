//! Read-only verification against an installed test catalogue.
use super::*;

#[test]
#[ignore = "requires an installed ax3 test catalogue"]
fn ax3_in_memory_roundtrip_independent_channels() {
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
    let profile = view["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| {
            n["profile"] == true
                && n["is_balanced"] == true
                && n["name"] != baseline["profile"]
                && n["independent"] != true
                && n["stale"] != true
        })
        .unwrap();
    let mut state = baseline.clone();
    state["staged"] = baseline["modules"].clone();
    let mut args = json!({"name":profile["name"],"enabled":true});
    crate::vpn::edit(&mut state["staged"]["vpn"], "profile_channel", &args, view).unwrap();
    prepare_preview(&mut state, active).unwrap();
    let preview = presented(&state);
    assert!(preview["pending"] == true && preview["active"] == active);
    assert!(preview["preferred"] == baseline["channel"]);
    assert!(preview["channels"]
        .as_array()
        .unwrap()
        .contains(&profile["channel"]));
    assert!(preview["network"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["value"] == profile["channel"]));
    let mut routed = state.clone();
    routed["staged"]["network"]["routes"] = json!([{"id":"ax3-channel","name":"test","network":"192.0.2.0/24","target":profile["channel"],"enabled":true,"metric":100}]);
    prepare_preview(&mut routed, active).unwrap();
    assert!(routed["preview"]["network"]["routes"][0]["target"] == profile["channel"]);
    routed["staged"]["main_channel"] = profile["channel"].clone();
    prepare_preview(&mut routed, active).unwrap();
    assert!(routed["preview"]["preferred"] == profile["channel"]);
    assert!(routed["preview"]["active"] == active);
    assert!(routed["preview"]["active_profile"] == baseline["profile"]);
    args["enabled"] = false.into();
    crate::vpn::edit(
        &mut state["staged"]["vpn"],
        "profile_channel",
        &args,
        &preview,
    )
    .unwrap();
    prepare_preview(&mut state, active).unwrap();
    assert!(ensure_clean(&state).is_ok());
    assert!(read(ACTIVE).unwrap() == saved);
    println!("independent transport, route, main selector and draft revert verified");
}

fn check_compiled(candidate: &Candidate) {
    use std::os::unix::fs::OpenOptionsExt;
    let path = format!("{ROOT}/.check-{}.json", std::process::id());
    let mut output = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).unwrap();
    let result = (|| -> std::io::Result<std::process::Output> {
        output.write_all(&serde_json::to_vec(&candidate.config)?)?;
        drop(output);
        Command::new("/mihomo").args(["-t", "-d", "/etc/mihomo", "-f", &path]).output()
    })();
    std::fs::remove_file(path).unwrap();
    let proc = result.unwrap();
    assert!(proc.status.success(), "Mihomo rejected candidate");
}

#[test]
#[ignore = "read-only check of the ax3 profile and main channel"]
fn ax3_in_memory_roundtrip_disconnect() {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("draft"));
    let saved = read(ACTIVE).unwrap();
    let view = &saved["view"];
    let key = saved["profile"].as_str().unwrap();
    assert!(!key.is_empty() && saved["channel"] == format!("CHANNEL-{key}"));
    let args = json!({"name":key,"enabled":false,"detach":true});
    let mut state = saved.clone();
    let mut db = saved["modules"].clone();
    crate::vpn::edit(&mut db["vpn"], "profile_channel", &args, view).unwrap();
    detach_channel(&mut db, &mut state["planned"], view, "profile_channel", &args).unwrap();
    state["staged"] = db;
    prepare_preview(&mut state, saved["id"].as_str().unwrap()).unwrap();
    let draft = presented(&state);
    assert!(draft["pending"] == true && draft["active"] == saved["id"]);
    assert!(draft["preferred"] == "DIRECT" && draft["planned"] == crate::bootstrap::BASE);
    let next = build(crate::bootstrap::BASE, &as_candidate(&state)).unwrap();
    assert!(next.state["profile"] == "" && next.state["channel"] == "DIRECT");
    for old in view["nodes"].as_array().unwrap().iter().filter(|n| n["enabled"] == true) {
        let n = next.view["nodes"].as_array().unwrap().iter().find(|n| n["name"] == old["name"]).unwrap();
        assert_eq!(n["enabled"] == true, n["name"] != key);
    }
    check_compiled(&next);
    assert!(read(ACTIVE).unwrap() == saved);
    println!("confirmed disconnect -> DIRECT without subscription rules, other channels preserved, Mihomo -t passed");
}

#[test]
#[ignore = "requires public GeoDAT sources, ax3 and local Mihomo"]
fn ax3_select_dependencies() {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("geo"));
    let saved = read(ACTIVE).unwrap();
    let view = &saved["view"];
    #[allow(deprecated)] // Same portable provider as main().
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut count = 0;
    for row in view["scenarios"].as_array().unwrap().iter().filter(|r| r["builtin"] == true) {
        let key = row["id"].as_str().unwrap();
        let mut input = saved.clone();
        let start = Instant::now();
        println!("preparing {}", row["kind"]);
        crate::geo::ensure_scenario(&mut input["modules"], &saved["overrides"], row, view).unwrap();
        let cached = input["modules"]["geo"].clone();
        let mut roundtrip = saved.clone();
        draft::record_sources(&mut roundtrip["auto_geo"], &saved["modules"]["geo"], &cached);
        roundtrip["staged"] = input["modules"].clone();
        roundtrip["planned"] = key.into();
        let original = saved["id"].as_str().unwrap();
        prepare_preview(&mut roundtrip, original).unwrap();
        roundtrip["planned"] = saved["id"].clone();
        prepare_preview(&mut roundtrip, original).unwrap();
        assert!(ensure_clean(&roundtrip).is_ok());
        crate::geo::ensure_scenario(&mut input["modules"], &saved["overrides"], row, view).unwrap();
        assert!(input["modules"]["geo"] == cached);
        let candidate = build(key, &input).unwrap();
        check_compiled(&candidate);
        println!("{} ready, reuse + Mihomo -t passed in {} ms", row["kind"], start.elapsed().as_millis());
        count += 1;
    }
    assert_eq!(count, crate::library::PRESETS.len());
    assert!(read(ACTIVE).unwrap() == saved);
}
