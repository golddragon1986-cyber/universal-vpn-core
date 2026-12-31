use super::*;

#[test]
fn profile_names_are_shown_without_repair_proof_or_misleading_rule_success() {
    let rows = router_report(&json!({"checked":0,"profile":{
        "matches":false,"token":"private","rows":[
            {"key":"container","expected":"office","actual":"office","match":true},
            {"key":"bridge","expected":"office-br","actual":"manual-br","match":false}
        ]}}));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["code"], "nameMatch");
    assert_eq!(rows[1]["code"], "nameMismatch");
    assert_eq!(rows[1]["level"], "error");
    assert_eq!(rows[1]["actual"], "manual-br");
    assert!(!json!(rows).to_string().contains("private"));
}

#[test]
fn audit_has_no_repair_token_and_distinguishes_recovery() {
    let report = router_report(&json!({"checked":4,"token":"private","changes":[
        {"problem":"changed","path":"filter","key":"port","fields":["dst-port"]},
        {"problem":"conflict","path":"nat","key":"https://hidden/secret"}
    ]}));
    assert_eq!(report[1]["level"], "error");
    assert_eq!(report[1]["detail"], "dst-port");
    assert_eq!(report[2]["code"], "conflict");
    let public = json!(report).to_string();
    assert!(!public.contains("private") && !public.contains("secret"));
    let pending = router_report(&json!({"recovery":true,"remaining":2}));
    assert_eq!(pending[0]["code"], "recovery");
}

#[test]
fn guard_reports_active_policy_without_edit_token_or_client_addresses() {
    let mut status = json!({"state":"normal","mode":"open","dns":"router","dns_up":true,
        "token":"private","locks":[]});
    let rows = guard_report(&status, |dns| {
        assert_eq!(dns, "router");
        Ok(())
    });
    assert_eq!(rows[0]["code"], "guardNormal");
    assert_eq!(rows[1]["code"], "guardOpen");
    assert_eq!(rows[2]["name"], "RouterOS");
    assert!(rows.iter().all(|row| row["level"] == "pass"));
    assert!(!json!(rows).to_string().contains("private"));

    status["token"] = Value::Null;
    status["mode"] = "individual".into();
    status["locks"] = json!(["10.0.0.8", "192.168.10.0/24"]);
    status["dns"] = "192.0.2.1".into();
    let rows = guard_report(&status, |dns| {
        assert_eq!(dns, "192.0.2.1");
        Err("timeout")
    });
    assert_eq!(rows[0]["code"], "guardUnstable");
    assert_eq!(rows[1]["code"], "guardIndividual");
    assert_eq!(rows[1]["detail"], 2);
    assert!(!json!(rows).to_string().contains("10.0.0.8"));
    assert_eq!(rows[2]["code"], "guardDnsError");
    assert_eq!(rows[2]["level"], "error");
}

#[test]
fn guard_marks_emergency_as_failure_and_skips_untrusted_dns() {
    let rows = guard_report(
        &json!({"state":"emergency","mode":"closed","dns":"router"}),
        |_| Ok(()),
    );
    assert_eq!(rows[0]["code"], "guardEmergency");
    assert_eq!(rows[0]["level"], "error");
    assert_eq!(rows[1]["code"], "guardClosed");
    let no_dns = |_: &str| -> Checked<()> { panic!("unexpected DNS request") };
    let off = guard_report(&json!({"state":"off"}), no_dns);
    assert_eq!(off[0]["code"], "guardOff");
    assert_eq!(off[0]["level"], "warn");
    let damaged = guard_report(&json!({"state":"check","dns":"192.0.2.1"}), no_dns);
    assert_eq!(damaged[0]["code"], "guardDamaged");
    assert_eq!(damaged[0]["level"], "error");
}

#[test]
fn only_proven_dns_mismatches_are_errors() {
    let answers = |fake: bool| Ok(json!({"answers":["192.0.2.1"],"fake_ip":fake,"status":0}));
    let rows = dns(&[None; 3], |server, name| {
        answers(server == "listener" && name == "t.me")
    });
    assert_eq!(rows.last().unwrap()["detail"], "FakeIP");
    let rows = dns(&[None; 3], |_, _| answers(false));
    assert_eq!(rows.last().unwrap()["level"], "skip");
    assert!(!rows.iter().any(|r| r["level"] == "warn"));
    let rows = dns(&[Some(false); 3], |_, name| {
        assert_eq!(name, "example.com");
        answers(false)
    });
    assert!(rows.iter().all(|r| r["level"] == "pass"));
    let rows = dns(&[Some(false); 3], |_, _| answers(true));
    assert_eq!(rows.last().unwrap()["code"], "unexpectedFake");
    let rows = dns(&[Some(false), Some(true), Some(false)], |_, _| answers(false));
    assert_eq!(rows.last().unwrap()["name"], "www.youtube.com");
    assert_eq!(rows.last().unwrap()["code"], "expectedFake");
    assert_eq!(rows.last().unwrap()["level"], "error");
    let rows = dns(&[None; 3], |_, _| Ok(json!({"status":3,"answers":[]})));
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r["level"] == "error"));
}

#[test]
fn unused_empty_groups_are_excluded_before_counting_or_probing() {
    let view=json!({"automation":{"balancers":{
        "BAL-warp":{"name":"Warp","effective":[]},
        "LOADBALANCE":{"name":"LOADBALANCE","effective":[],"default":true}
    }}});
    let (rows,next,total)=probes(&view,Some(&BTreeSet::new()),0).unwrap();
    assert_eq!((next,total),(None,0));
    assert_eq!(rows[0]["code"],"noPools");
    for key in ["LOADBALANCE","BAL-warp"] {
        let used=BTreeSet::from([key.to_string()]);
        let (rows,_,total)=probes(&view,Some(&used),0).unwrap();
        assert_eq!(total,1);
        assert_eq!(rows[0]["code"],"emptyPool");
        assert_eq!(rows[0]["level"],"warn");
    }
}

#[test]
fn probes_never_count_an_empty_or_bypassed_pool_as_healthy() {
    let no_get = |_: &str| -> Checked<Value> { panic!("unexpected controller request") };
    let no_delay = |_: &str| -> Checked<u64> { panic!("unexpected probe") };
    assert_eq!(
        probe_item("g", "x", true, 0, no_get, no_delay)["code"],
        "emptyPool"
    );
    assert_eq!(
        probe_item(
            "g",
            "x",
            true,
            2,
            |_| Ok(json!({"all":["DIRECT"],"now":"DIRECT"})),
            no_delay
        )["code"],
        "fallback"
    );
    assert_eq!(
        probe_item("g", "x", true, 2, |_| Ok(json!({"all":[]})), no_delay)["level"],
        "error"
    );
    assert_eq!(
        probe_item(
            "g",
            "x",
            true,
            2,
            |_| Ok(json!({"all":["CHANNEL-a"]})),
            |_| Ok(26)
        )["detail"],
        26
    );
    assert_eq!(
        probe_item("v", "x", false, 1, no_get, |_| Err("timeout"))["code"],
        "vpnError"
    );
    let rows = probes(&json!({"nodes":[{"enabled":false}]}), None, 0).unwrap();
    assert_eq!(rows.0[0]["code"], "noVpn");
    assert!(probes(&json!({}), None, 1).is_err());
}

#[test]
fn client_assignments_require_the_applied_branch_and_scenario() {
    let id = "0000000000000012";
    let key = format!("SCENARIO:{id}:DIRECT");
    let mut state = json!({"view":{"scenarios":[{"id":id}],"personal":{(id):{"channels":["DIRECT"],"branches":[personal::branch(&key)]}}},
        "modules":{"network":{"clients":[{"name":"lab","id":"c","enabled":true,"address":"10.0.0.8","route":key}]}}});
    assert_eq!(clients(&state).unwrap()[0]["code"], "clients");
    state["view"]["personal"][id]["branches"] = json!([]);
    assert_eq!(clients(&state).unwrap()[0]["code"], "assignment");
    state["modules"]["network"]["clients"][0]["route"] = "CHANNEL-gone".into();
    assert_eq!(clients(&state).unwrap()[0]["code"], "clientChannel");
}

#[test]
fn compare_real_decision_only_with_exact_trace() {
    let state = json!({"channel":"CHANNEL-a"});
    assert_eq!(
        proxy_selection(&state, &json!({"now":"CHANNEL-b"}))["level"],
        "error"
    );
    let labels = Labels::default();
    let mut row = json!({"source":"10.0.0.8","host":"site.example","port":443,"source_port":51001,"network":"tcp",
        "chain":["POOL","node-a"],"path":[{"target":"POOL","kind":"Match"}]});
    let exact = json!({"steps":[{"state":"match","target":"POOL"}]});
    assert_eq!(flow_query(&row).unwrap().host, "site.example");
    assert_eq!(
        compare_flow(&row, &exact, &labels, "").unwrap()["code"],
        "matched"
    );
    assert!(compare_flow(
        &row,
        &json!({"steps":[{"state":"possible","target":"POOL"}]}),
        &labels,
        ""
    )
    .is_none());
    row["path"][0]["target"] = "DIRECT".into();
    assert_eq!(
        compare_flow(&row, &exact, &labels, "").unwrap()["code"],
        "routeMismatch"
    );
    row["path"][0]["target"] = "SELECTOR".into();
    row["chain"] = json!(["SELECTOR", "CHANNEL-a"]);
    let selected = json!({"steps":[{"state":"match","target":"SELECTOR"}]});
    assert_eq!(
        compare_flow(&row, &selected, &labels, "CHANNEL-b").unwrap()["code"],
        "routeMismatch"
    );
    row["path_truncated"] = true.into();
    assert!(flow_query(&row).is_none());
}

#[test]
fn shadowed_rules_are_scoped_to_the_same_participants() {
    let rule = json!({"condition":{"kind":"DOMAIN","value":"test.example"},"enabled":true,"target":"DIRECT","members":["a","b"]});
    let mut view = json!({"network":{"rules":[rule,rule]}});
    let b = &mut view["network"]["rules"][1];
    b["target"] = "SELECTOR".into();
    b["members"] = json!(["b", "a"]);
    assert_eq!(conflicts(&view, true)[0]["detail"], "draft");
    view["network"]["rules"][1]["members"] = json!(["c"]);
    assert!(conflicts(&view, false).is_empty());
}

// Explicitly opt in inside a panel container. Do not send a request through
// the write dispatcher or emit any profile, client address or rule content.
#[test]
#[ignore = "requires a running lab core and a provisioned panel"]
fn live_check() -> Checked<()> {
    assert_eq!(
        std::env::var("UVPNC_LAB_CHECK").as_deref(),
        Ok("config-health")
    );
    let _ = rustls::crypto::ring::default_provider().install_default();
    let base = native::read(native::ACTIVE)?;
    let mut req = json!({"module":"diagnostics","action":"health","id":base["id"],"revision":base["view"]["revision"]});
    let collect = std::env::var("UVPNC_SAVE_REPORT").as_deref() == Ok("1");
    let mut run = Value::Null;
    for stage in STAGES {
        let mut offset = 0;
        loop {
            req["args"] = json!({"stage":stage,"offset":offset,"run":run,"collect":collect && stage=="router"});
            let report = crate::diagnostics::run(&req)?;
            run = report["run"].clone();
            let rows = list(&report["items"]);
            if stage=="router" && rows[0]["code"]=="checked" {
                assert_eq!(rows[0]["detail"],list(&rows[0]["records"]).len());
                println!("router records {}",rows[0]["detail"]);
            }
            assert!(!rows.is_empty());
            println!(
                "{stage} {}",
                rows.iter()
                    .map(|r| format!("{}/{}", text(&r["code"]), text(&r["level"])))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            let Some(next) = report["next"].as_u64() else {
                break;
            };
            assert!(next > offset);
            offset = next;
        }
    }
    if collect {
        req["args"] = json!({"stage":"finish","run":run});
        let saved = crate::diagnostics::run(&req)?;
        let last = last(REPORT)?;
        assert_eq!(saved["at"], last["report"]["at"]);
        println!("saved report at {}", saved["at"]);
    }
    assert!(native::read(native::ACTIVE)? == base);
    Ok(())
}

#[test]
fn report_requires_a_complete_run_and_preserves_previous_result() {
    let file = std::env::temp_dir().join(format!(
        "uvpnc-health-test-{}-{}.json",
        std::process::id(),
        crate::dashboard::timestamp()
    ));
    let file = file.to_str().unwrap();
    let state = json!({"id":"profile","view":{"revision":3},"generation":8});
    assert_eq!(last(file).unwrap()["report"], Value::Null);
    let mut run = Pending::new(&state);
    let token = run.token.clone();
    assert!(run.accepts(&state, &token, "router", 0));
    assert!(!run.accepts(&state, "other", "router", 0));
    assert!(!run.accepts(&state, &token, "finish", 0));
    let mut changed = state.clone();
    changed["view"]["revision"] = 4.into();
    assert!(!run.accepts(&changed, &token, "router", 0));
    for stage in STAGES {
        assert!(run.accepts(&state, &token, stage, 0));
        if stage == "vpn" {
            run.append(&[finding("pass", "vpnOk", "x", 1)], Some(1))
                .unwrap();
            assert!(!run.accepts(&state, &token, stage, 0));
            assert!(run.accepts(&state, &token, stage, 1));
        }
        run.append(&[finding("error", "unavailable", "lab", "")], None)
            .unwrap();
    }
    assert!(run.accepts(&state, &token, "finish", 0));
    let time = run.finish(file, &state).unwrap()["at"].clone();
    assert!(time.as_u64().unwrap() > 0);
    let r = last(file).unwrap();
    assert_eq!(r["report"]["at"], time);
    assert_eq!(r["report"]["revision"], 3);
    assert_eq!(r["report"]["steps"]["vpn"].as_array().unwrap().len(), 2);
    assert!(!r.to_string().contains(&token));
    assert!(Pending::new(&state).finish(file, &state).is_err());
    assert_eq!(last(file).unwrap(), r);
    let mut saved = r["report"].clone();
    saved["steps"].as_object_mut().unwrap().remove("guard");
    native::save(file, &saved).unwrap();
    assert!(last(file).is_err());
    saved.as_object_mut().unwrap().remove("format");
    native::save(file, &saved).unwrap();
    assert_eq!(last(file).unwrap()["report"], saved);
    saved["steps"].as_object_mut().unwrap().remove("dns");
    native::save(file, &saved).unwrap();
    assert!(last(file).is_err());
    std::fs::write(file, b"{}").unwrap();
    assert!(last(file).is_err());
    std::fs::remove_file(file).unwrap();
}
