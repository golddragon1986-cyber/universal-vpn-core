use super::*;
#[test]
fn schemas() {
    assert_eq!(pairs(schema()).count(), 10);
    tasks::validate(&tasks::health(), false).unwrap();
}
fn catalog() -> Value {
    json!({"active":"p","scenarios":[{"id":"p","profile":"profile-x"}],
       "nodes":[{"name":"a","label":"Paris","subscription_id":"s","channel":"CHANNEL-a","enabled":true},
       {"name":"b","label":"Paris bad","subscription_id":"s","channel":"CHANNEL-b","enabled":true},
       {"name":"c","label":"Paris new","subscription_id":"s","channel":"CHANNEL-c","enabled":false}],
       "subs":[{"id":"s","name":"S"}]})
}
fn config() -> Value {
    json!({"proxy-groups":[{"name":"CHANNEL-a"},{"name":"CHANNEL-b"},{"name":"CHANNEL-c"},
        {"name":"SELECTOR","proxies":["DIRECT"]},{"name":SHARED,"strategy":"round-robin","proxies":["CHANNEL-a"]}]})
}
fn group(name: &str) -> Value {
    json!({"name":name,"strategy":"url-test","failure":"REJECT","members":["sub:s"],
      "conditions":{"enabled_only":false,"include":["paris"],"exclude":["BAD"],"interval":60,"timeout":4000}})
}

#[test]
fn subscriptions_and_groups_are_resolved_at_apply() {
    let (mut data, mut cfg, mut v) = (json!({}), config(), catalog());
    edit(
        &mut data,
        "save_balancer",
        &json!({"group":group("East")}),
        &v,
    )
    .unwrap();
    let key = pairs(&data["balancers"]).next().unwrap().0.clone();
    let mut shared = group(SHARED);
    shared["strategy"] = "sticky-sessions".into();
    shared["members"] = json!(["node:c"]);
    edit(
        &mut data,
        "save_balancer",
        &json!({"key":SHARED,"group":shared}),
        &v,
    )
    .unwrap();
    apply(&data, &mut cfg, &mut v).unwrap();
    assert_eq!(
        v["automation"]["balancers"][&key]["effective"],
        json!(["a"])
    );
    assert_eq!(
        v["automation"]["balancers"][SHARED]["effective"],
        json!(["c"])
    );
    let find = |s: &str| iter(&cfg["proxy-groups"]).find(|g| g["name"] == s).unwrap();
    assert_eq!(find(&format!("{key}-POOL"))["type"], "url-test");
    assert_eq!(
        find(&format!("BAL-SUB-{}-{key}", hash("s")))["proxies"],
        json!(["CHANNEL-a"])
    );
    assert_eq!(find(&key)["proxies"][0], "REJECT");
    assert_eq!(find("LOADBALANCE-POOL")["strategy"], "sticky-sessions");
    assert_eq!(
        iter(&cfg["proxy-groups"])
            .filter(|g| g["name"] == SHARED)
            .count(),
        1
    );
    assert!(iter(&find("SELECTOR")["proxies"]).any(|t| t == &key));
    assert!(iter(&v["extra_targets"]).any(|t| t["value"] == key));
    v["nodes"][2]["enabled"] = true.into();
    apply(&data, &mut config(), &mut v).unwrap();
    assert_eq!(
        v["automation"]["balancers"][&key]["effective"],
        json!(["a", "c"])
    );
}
#[test]
fn factory_pool_tracks_independent_profiles_and_keeps_private_routes_out() {
    let mut cfg = config();
    let mut v = catalog();
    let factory = |cfg: &Value| iter(&cfg["proxy-groups"])
        .find(|g| g["name"] == SHARED).unwrap()["proxies"].clone();
    v["nodes"][0]["enabled"] = false.into();
    v["nodes"][1]["enabled"] = false.into();
    for key in ["warp", "warp2", "private", "stale", "off", "missing", "warp"] {
        let name = format!("profile-{key}");
        let channel = format!("CHANNEL-{name}");
        v["nodes"].as_array_mut().unwrap().push(json!({
            "name":name,"profile":true,"independent":true,"channel":channel,
            "warp":true,"enabled":key!="off","personal_only":key=="private","stale":key=="stale"
        }));
        if key != "missing" && !iter(&cfg["proxy-groups"]).any(|g| g["name"] == channel) {
            cfg["proxy-groups"].as_array_mut().unwrap().push(json!({"name":channel}));
        }
    }
    cfg["proxy-groups"].as_array_mut().unwrap().iter_mut()
        .find(|g| g["name"] == SHARED).unwrap()["proxies"] = json!(["REJECT"]);
    apply(&json!({}), &mut cfg, &mut v).unwrap();
    assert_eq!(factory(&cfg), json!(["CHANNEL-profile-warp","CHANNEL-profile-warp2"]));
    assert_eq!(v["automation"]["balancers"][SHARED]["effective"],json!(["profile-warp","profile-warp2"]));
    v["nodes"][0]["enabled"] = true.into();
    v["nodes"][4]["enabled"] = false.into();
    apply(&json!({}), &mut cfg, &mut v).unwrap();
    assert_eq!(factory(&cfg), json!(["CHANNEL-a","CHANNEL-profile-warp"]));
    for node in v["nodes"].as_array_mut().unwrap() {
        node["enabled"] = false.into();
    }
    apply(&json!({}), &mut cfg, &mut v).unwrap();
    assert_eq!(factory(&cfg), json!(["REJECT"]));
    assert_eq!(v["automation"]["balancers"][SHARED]["effective"], json!([]));
}
#[test]
fn independent_profile_is_a_live_balancer_member() {
    let (mut data, mut cfg, mut v) = (json!({}), config(), catalog());
    v["nodes"].as_array_mut().unwrap().push(json!({
        "name":"profile-y","label":"Paris","profile":true,"independent":true,
        "enabled":true,"channel":"CHANNEL-profile-y","subscription_id":"s"
    }));
    cfg["proxy-groups"].as_array_mut().unwrap().push(json!({
        "name":"CHANNEL-profile-y","type":"select","proxies":["profile-y"]
    }));
    let mut group = group("Independent");
    group["failure"] = "DIRECT".into();
    group["members"] = json!(["node:profile-y"]);
    edit(&mut data, "save_balancer", &json!({"group":group}), &v).unwrap();
    let key = pairs(&data["balancers"]).next().unwrap().0.clone();
    let mut live = cfg.clone();
    apply(&data, &mut live, &mut v).unwrap();
    assert_eq!(v["automation"]["balancers"][&key]["effective"], json!(["profile-y"]));
    assert_eq!(v["automation"]["balancers"][SHARED]["effective"], json!(["a","b","profile-y"]));
    let pool = iter(&live["proxy-groups"])
        .find(|g| g["name"] == format!("{key}-POOL"))
        .unwrap();
    assert_eq!(pool["proxies"], json!(["CHANNEL-profile-y"]));
    v["nodes"][3]["enabled"] = false.into();
    apply(&data, &mut cfg, &mut v).unwrap();
    assert_eq!(v["automation"]["balancers"][&key]["effective"], json!([]));
    assert_eq!(v["automation"]["balancers"][SHARED]["effective"], json!(["a","b"]));
}

#[test]
fn fallback_members_do_not_depend_on_shared_pool_save_order() {
    for shared_first in [false, true] {
        let (mut data, mut cfg, mut v) = (json!({}), config(), catalog());
        let mut primary = group("First");
        primary["failure"] = SHARED.into();
        primary["members"] = json!(["node:a"]);
        let mut shared = group(SHARED);
        shared["members"] = json!(["node:c"]);
        let mut entries = vec![json!({"group":primary}), json!({"key":SHARED,"group":shared})];
        if shared_first {
            entries.reverse();
        }
        for args in entries {
            edit(&mut data, "save_balancer", &args, &v).unwrap();
        }
        let key = pairs(&data["balancers"]).find(|(k, _)| *k != SHARED).unwrap().0;
        apply(&data, &mut cfg, &mut v).unwrap();
        assert_eq!(v["automation"]["balancers"][key]["effective"], json!(["a","c"]));
    }
}

#[test]
fn balancer_cycle_and_dangling_route_do_not_change_draft() {
    let (mut data, mut v) = (json!({}), catalog());
    edit(
        &mut data,
        "save_balancer",
        &json!({"group":group("East")}),
        &v,
    )
    .unwrap();
    let key = pairs(&data["balancers"]).next().unwrap().0.clone();
    let mut g = group("East");
    let before = data.clone();
    for target in [&key, "BAD"] {
        g["failure"] = target.into();
        assert!(edit(
            &mut data,
            "save_balancer",
            &json!({"key":key,"group":g}),
            &v
        )
        .is_err());
    }
    v["rules"] = json!([{"target":key}]);
    assert!(edit(&mut data, "delete_balancer", &json!({"key":key}), &v).is_err());
    assert_eq!(before, data);
}

#[test]
fn step_graph_and_types_are_validated_before_save() {
    let mut t = tasks::health();
    t["steps"].as_array_mut().unwrap().push(
        json!({"id":"read","template":"active_scenario","inputs":{},"conditions":[],"next":""}),
    );
    t["steps"][0]["conditions"] =
        json!([{"output":"success","op":"eq","value":false,"next":"read"}]);
    tasks::validate(&t, false).unwrap();
    let mut bad = t.clone();
    bad["steps"][1]["next"] = "check".into();
    assert!(tasks::validate(&bad, false).is_err());
    bad["steps"][1]["next"] = "removed".into();
    assert!(tasks::validate(&bad, false).is_err());
    bad = t.clone();
    bad["steps"][0]["conditions"][0]["value"] = "false".into();
    assert!(tasks::validate(&bad, false).is_err());
    for uri in [
        "http://127.0.0.1/",
        "http://router.lan/private",
        "https://user:pass@google.com/",
        "file:///etc/x",
    ] {
        bad = t.clone();
        bad["steps"][0]["inputs"]["address"] = uri.into();
        assert!(tasks::validate(&bad, false).is_err());
    }
    let mut data = json!({});
    for _ in 0..2 {
        edit(&mut data, "save_task", &json!({"task":t}), &catalog()).unwrap();
    }
    assert_eq!(pairs(&data["tasks"]).count(), 3);
    assert!(run(
        &data,
        "run_task",
        &json!({"key":HEALTH}),
        &json!({"pending":true})
    )
    .is_err());
}
#[test]
fn references_skip_missing_publications_and_match_first() {
    let step = json!({"next":"fallback","conditions":[
        {"reference":{"task":HEALTH,"step":"check","channel":"a"},"output":"time_ms","op":"lt","value":25,"next":"fast"},
        {"output":"success","op":"eq","value":true,"next":"online"}]});
    let latest = json!({HEALTH:{"trace":[{"step":"check","output":{"results":{"a":{"time_ms":5,"success":true}}}}]}});
    let output = json!({"success":true});
    assert_eq!(tasks::transition(&step, &output, &latest), "fast");
    assert_eq!(tasks::transition(&step, &output, &Value::Null), "online");
    assert_eq!(
        tasks::transition(&step, &Value::Null, &Value::Null),
        "fallback"
    );
}

#[test]
fn independent_manual_check_requires_enabled_provider_channel() {
    let mut view = catalog();
    view["scenarios"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"other","profile":"profile-y"}));
    view["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"profile-y","profile":true,"enabled":true,
        "channel":"CHANNEL-profile-y","independent":true}));
    view["profiles_meta"]["other"] = pool_meta(&json!({"policy":{"candidate_tags":["A","B"],
        "balancer_tag":"auto","expected":1,"fallback_tag":"A","probe":{"mode":"simple"}},
        "proxies":{"A":{"name":"node1"},"B":{"name":"node2"}}}));
    let args = json!({"key":PROFILE,"scenario":"other"});
    let mut data = json!({"profile_strategies":{"other":"fallback"}});
    apply(&data, &mut config(), &mut view).unwrap();
    assert!(run(&data, "run_task", &args, &view).is_err());
    data["profile_strategies"] = json!({});
    view["nodes"][3]["enabled"] = false.into();
    apply(&data, &mut config(), &mut view).unwrap();
    assert!(run(&data, "run_task", &args, &view).is_err());
    view["nodes"][3]["enabled"] = true.into();
    apply(&data, &mut config(), &mut view).unwrap();
    assert!(run(&data, "run_task", &args, &view).is_ok());
    assert_eq!(pool::status()["channels"]["other"]["state"], "queued");
    assert!(run(&data, "run_task", &args, &view).is_err());
    assert_eq!(view["active"], "p");
}

#[test]
fn profile_strategy_is_reversible_and_never_replaces_the_task() {
    let model = json!({"policy":{"candidate_tags":["A","B"],"balancer_tag":"auto",
        "expected":1,"max_rtt_ms":0,"fallback_tag":"A","tolerance":0.0,"cost_by_tag":{},"baselines_ms":[],
        "probe":{"mode":"simple","url":"https://provider.com/hidden?key=secret","interval_seconds":120,
        "sampling":1,"timeout_seconds":5}}, "proxies":{"A":{"name":"PROFILE-OUT-1","password":"secret"},
        "B":{"name":"PROFILE-OUT-2"}}});
    let meta = pool_meta(&model);
    let mut view = catalog();
    view["profiles_meta"]["p"] = meta.clone();
    let mut task = tasks::standard(&meta);
    task["steps"][0]["inputs"]["sources"] = json!(["server:A"]);
    let mut data = json!({"profiles":{"p":task}});
    validate_backup(&data).unwrap();
    let change = |mode: &str| json!({"scenario":"p","strategy":mode});
    let old = data.clone();
    assert!(edit(&mut data, "profile_strategy", &change("unknown"), &view).is_err());
    assert_eq!(data, old);
    edit(
        &mut data,
        "profile_strategy",
        &change("sticky-sessions"),
        &view,
    )
    .unwrap();
    let mut restored: Value = serde_json::from_slice(&serde_json::to_vec(&data).unwrap()).unwrap();
    validate_backup(&restored).unwrap();
    apply(&restored, &mut config(), &mut view).unwrap();
    let row = &view["automation"]["profiles"]["p"];
    assert_eq!(row["task"], task);
    assert_eq!(row["balance_strategy"], "sticky-sessions");
    assert_eq!(row["can_choose_strategy"], true);
    assert!(!view.to_string().contains("secret"));
    let mut bad = restored.clone();
    bad["profile_strategies"]["other"] = "custom".into();
    assert!(validate_backup(&bad).is_err());
    bad["profile_strategies"] = json!({"__proto__":"fallback"});
    assert!(validate_backup(&bad).is_err());
    let mut single = model.clone();
    single["policy"]["candidate_tags"] = json!(["A"]);
    assert!(!configure_strategy(&restored, "p", &mut single, &mut json!({})).unwrap());
    assert!(!configure_strategy(&restored, "other", &mut model.clone(), &mut json!({})).unwrap());
    view["profiles_meta"]["p"] = pool_meta(&single);
    assert!(edit(
        &mut restored,
        "profile_strategy",
        &change("fallback"),
        &view
    )
    .is_err());
    apply(&restored, &mut config(), &mut view).unwrap();
    assert_eq!(
        view["automation"]["profiles"]["p"]["suspended_strategy"],
        "sticky-sessions"
    );
    view["profiles_meta"]["p"] = meta;
    edit(
        &mut restored,
        "profile_strategy",
        &change("provider"),
        &view,
    )
    .unwrap();
    assert_eq!(restored["profiles"]["p"], task);
    let mut active = model;
    assert!(!configure_strategy(&restored, "p", &mut active, &mut json!({})).unwrap());
    configure_pool(&restored, "p", &mut active).unwrap();
    assert_eq!(active["policy"]["candidate_tags"], json!(["A"]));
}
#[test]
fn custom_pool_preserves_private_endpoint_and_obeys_transitions() {
    let mut model = json!({"policy":{"candidate_tags":["A","B"],"observe_tags":["A","B"],"balancer_tag":"auto",
        "expected":1,"max_rtt_ms":0,"fallback_tag":"A","tolerance":0.0,"cost_by_tag":{},"baselines_ms":[],
        "probe":{"mode":"simple","url":"https://provider.com/hidden?key=secret","interval_seconds":120,
        "sampling":1,"timeout_seconds":5}}, "proxies":{"A":{"name":"PROFILE-OUT-1","password":"secret"},
        "B":{"name":"PROFILE-OUT-2"}}});
    let meta = pool_meta(&model);
    assert!(!meta.to_string().contains("secret"));
    let mut t = tasks::standard(&meta);
    t["steps"][0]["inputs"]["sources"] = json!(["server:A", "server:A"]);
    t["steps"][0]["next"] = "".into();
    t["steps"][0]["conditions"] =
        json!([{"output":"successful_count","op":"ge","value":1,"next":"rank"}]);
    t["steps"][1]["inputs"]["tolerance"] = json!(34);
    let mut data = json!({});
    edit(
        &mut data,
        "save_task",
        &json!({"key":PROFILE,"task":t}),
        &catalog(),
    )
    .unwrap();
    configure_pool(&data, "p", &mut model).unwrap();
    assert_eq!(
        model["policy"]["probe"]["url"],
        "https://provider.com/hidden?key=secret"
    );
    assert_eq!(model["policy"]["candidate_tags"], json!(["A"]));
    assert_eq!(model["policy"]["tolerance"], json!(0.34));
    assert_eq!(pool_meta(&model)["tags"], json!(["A", "B"]));
    assert!(!rank_after_probe(&model["policy"], &[("A".into(), None)]));
    assert!(rank_after_probe(
        &model["policy"],
        &[("A".into(), Some(25))]
    ));
    t["steps"][1]["inputs"]["fallback"] = "B".into();
    assert!(tasks::configure(&t, &mut model).is_err());
}
