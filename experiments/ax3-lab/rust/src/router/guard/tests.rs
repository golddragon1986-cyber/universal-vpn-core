use super::*;
use std::cell::{Cell, RefCell};

struct Fake {
    rows: RefCell<Value>,
    writes: RefCell<Vec<(String, String, Value)>>,
    reject: Cell<bool>,
    fail: Cell<usize>,
    ignore: Cell<usize>,
}

impl Rest for Fake {
    fn check_write(&self) -> Checked<()> {
        if self.reject.get() {
            Err("read only")
        } else {
            Ok(())
        }
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if select::is_print(path, method, body) {
            return select::mock_print(self, path, body);
        }
        let key = path.split('?').next().unwrap();
        if method == "GET" {
            return Ok(self
                .rows
                .borrow()
                .get(key)
                .cloned()
                .unwrap_or_else(|| json!([])));
        }
        let mut writes = self.writes.borrow_mut();
        writes.push((method.into(), path.into(), body.clone()));
        let mut rows = self.rows.borrow_mut();
        let n = writes.len();
        if n == self.fail.get() {
            return Err("interrupted");
        }
        if n == self.ignore.get() {
            return Ok(Value::Null);
        }
        match method {
            "PUT" => {
                let mut row = body.clone();
                assert_eq!(row["comment"], OWNER);
                row[".id"] = format!("*{:X}", 0xF00 + n).into();
                let table = rows[path].as_array_mut().unwrap();
                if path == ACL {
                    assert_eq!(row["list"], LOCK);
                    table.push(row);
                } else {
                    assert_eq!(path, NAT);
                    assert_eq!(row["chain"], rules::CHAIN);
                    let pos = table
                        .iter()
                        .position(|v| v[".id"] == row["place-before"])
                        .unwrap();
                    row.as_object_mut().unwrap().remove("place-before");
                    table.insert(pos, row);
                }
            }
            "DELETE" => {
                let (table, id) = path.rsplit_once('/').unwrap();
                assert!(matches!(table, ACL | NAT));
                let rows = rows[table].as_array_mut().unwrap();
                let index = rows.iter().position(|v| v[".id"] == id).unwrap();
                let row = rows.remove(index);
                assert_eq!(row["comment"], OWNER);
                assert!(
                    row["list"] == LOCK
                        || row["chain"] == rules::CHAIN && row["action"] != "return"
                );
            }
            _ => panic!("unexpected {method} {path}"),
        }
        Ok(Value::Null)
    }
}

fn fixture() -> Fake {
    let net = crate::veth::current();
    let mut rows = json!({
        "interface/veth":[{"name":"uvpn-main-veth","address":net.cidr,"gateway":net.gateway}],
        "container":[{".id":"*1","name":"universal-vpn-core","interface":"uvpn-main-veth","running":"true"}],
        "interface/list/member":[{"list":"LAN","interface":"bridge"},{"list":"WAN","interface":"ether1"}],
        "system/device-mode":{"fetch":"true"},
        "ip/dns":{"allow-remote-requests":"true","servers":"8.8.8.8"},
        "tool/netwatch":[{".id":"*3","name":"uvpn-guard","type":"dns","comment":OWNER,
            "host":"example.org","record-type":"A","interval":"5s","timeout":"2s",
            "test-script":monitor_body().replace('\n',"\r\n"),
            "status":"up","dns-server":veth_ip(),"src-address":net.gateway}],
    });
    rows[ACL] = json!([
        {".id":"*1","list":"uvpn-guard-meta","disabled":true,"address":"127.0.0.1","comment":"uvpn-guard/v1 scope none-false"},
        {".id":"*2","list":"uvpn-guard-drive","disabled":true,"address":"127.0.0.12","comment":"uvpn-guard/v1 disk,private-id,usb1-part1"},
        {".id":"*3","list":LOCK,"address":"10.77.0.2","comment":OWNER},
        {".id":"*4","list":SCOPE,"address":"10.77.0.0/24","comment":"uvpn-main: base"},
        {".id":"*5","list":"uvpn-guard-ok","address":ALL,"dynamic":true,"comment":OWNER}
    ]);
    for (path, chain, tag, target) in [
        (MANGLE, "prerouting", "route", ""),
        (NAT, "dstnat", "dns", "uvpn-guard-dns"),
        (RAW, "prerouting", "raw", "uvpn-guard-down"),
        (FILTER, "forward", "wan", "uvpn-guard-wan"),
    ] {
        let mut head = json!({".id":"*1","chain":chain,"in-interface-list":"LAN","src-address-list":SCOPE,"comment":format!("{OWNER} {tag}"),
            "action":if target.is_empty(){"accept"}else{"jump"},"jump-target":target});
        if path == FILTER {
            head["out-interface-list"] = "WAN".into()
        } else {
            head["dst-address-list"] = LIVE.into()
        }
        let mut table = vec![head];
        for mut child in rules::fixture(path) {
            child[".id"] = format!("*{:X}", table.len() + 1).into();
            table.push(child);
        }
        rows[path] = table.into();
    }
    for protocol in ["tcp", "udp"] {
        rows[NAT].as_array_mut().unwrap().push(json!({
            ".id":if protocol=="tcp"{"*6"}else{"*7"},"comment":"uvpn-main: routing","chain":"dstnat",
            "action":"dst-nat","in-interface-list":"LAN","src-address-list":SCOPE,"protocol":protocol,
            "to-addresses":veth_ip(),"dst-port":"53","to-ports":"53"
        }));
    }
    Fake {
        rows: RefCell::new(rows),
        writes: RefCell::default(),
        reject: Cell::default(),
        fail: Cell::default(),
        ignore: Cell::default(),
    }
}

fn edit(api: &Fake, mode: &str, locks: &[&str], dns: &str) -> Value {
    json!({"confirm":true,"token":inspect(api).unwrap()["token"],"mode":mode,"locks":locks,"dns":dns})
}

#[test]
fn observed_mode_requires_matching_hooks_and_never_exports_volume_ids() {
    let api = fixture();
    let status = inspect(&api).unwrap();
    assert!(monitor_body().contains("/api/native/upgrade-check"));
    assert!(!status.to_string().contains("test-script"));
    assert_eq!(status["state"], "normal");
    assert_eq!(status["mode"], "individual");
    assert_eq!(status["volumes"], 1);
    assert_eq!(status["dns"], "router");
    assert!(status["token"].is_string());
    assert!(!status.to_string().contains("private-id"));
    api.rows.borrow_mut()[RAW]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({".id":"*FE","dynamic":true,"comment":"counter"}));
    assert_eq!(inspect(&api).unwrap(), status);
    api.rows.borrow_mut()[RAW][0]["dynamic"] = false.into();
    assert_eq!(inspect(&api).unwrap()["state"], "check");
    api.rows.borrow_mut()[RAW].as_array_mut().unwrap().remove(0);
    api.rows.borrow_mut()[ACL].as_array_mut().unwrap().pop();
    assert_eq!(inspect(&api).unwrap()["state"], "emergency");
    api.rows.borrow_mut()[NAT][0]["disabled"] = true.into();
    assert_eq!(inspect(&api).unwrap()["state"], "check");
    *api.rows.borrow_mut() = json!({});
    assert_eq!(inspect(&api).unwrap()["state"], "off");
}

#[test]
fn restore_preflight_allows_missing_base_rules_but_verification_requires_fresh_scope() {
    let api = fixture();
    let mut before = api.rows.borrow().clone();
    let current = "uvpn-guard/v1 scope none-false";
    let target = "uvpn-guard/v1 scope uvpn-rc-123456abcdef-true";
    assert!(restored_status(&api, current).unwrap()["token"].is_string());
    assert!(restored_status(&api, target).unwrap()["token"].is_null());
    api.rows.borrow_mut()[ACL][0]["comment"] = target.into();
    assert!(restored_status(&api, target).unwrap()["token"].is_string());

    before[NAT].as_array_mut().unwrap().truncate(4);
    before[ACL].as_array_mut().unwrap().remove(3);
    *api.rows.borrow_mut() = before;
    backup_target(&api, "individual", "router").unwrap();
    assert!(backup_status(&api).unwrap()["token"].is_string());
    assert!(inspect(&api).unwrap()["token"].is_null());
    api.rows.borrow_mut()["interface/list/member"][1]["disabled"] = true.into();
    assert!(backup_target(&api, "individual", "router").is_err());
    assert!(api.writes.borrow().is_empty());
}

#[test]
fn only_owned_parameters_change_with_verified_add_before_retire() {
    let api = fixture();
    let original = api.rows.borrow().clone();
    let args = edit(&api, "closed", &[], "9.9.9.9");
    let status = update_with(&api, &args, |ip| {
        assert_eq!(ip.to_string(), "9.9.9.9");
        Ok(())
    })
    .unwrap();
    assert_eq!(status["locks"], json!([ALL]));
    assert_eq!(status["mode"], "closed");
    assert_eq!(status["dns"], "9.9.9.9");
    let writes = api.writes.borrow().clone();
    assert_eq!(
        writes.iter().map(|w| w.0.as_str()).collect::<Vec<_>>(),
        ["PUT", "PUT", "DELETE", "DELETE", "PUT", "DELETE"]
    );
    assert_eq!(writes[4].1, ACL);
    assert_eq!(writes[4].2["address"], ALL);
    assert_eq!(writes[5].1, format!("{ACL}/*3"));
    assert!(update_with(&api, &args, |_| panic!()).is_err());
    let same = edit(&api, "closed", &[], "9.9.9.9");
    assert_eq!(update_with(&api, &same, |_| panic!()).unwrap(), status);
    assert_eq!(api.writes.borrow().len(), 6);
    let args = edit(
        &api,
        "individual",
        &["10.1.1.0/24", "192.168.1.2/32"],
        "router",
    );
    let status = update_with(&api, &args, |ip| {
        assert_eq!(ip.to_string(), crate::veth::current().gateway);
        Ok(())
    })
    .unwrap();
    assert_eq!(status["locks"], json!(["10.1.1.0/24", "192.168.1.2"]));
    assert_eq!(status["dns"], "router");
    let args = edit(&api, "open", &[], "router");
    assert_eq!(
        update_with(&api, &args, |_| Ok(())).unwrap()["mode"],
        "open"
    );
    for key in [
        MANGLE,
        FILTER,
        RAW,
        "tool/netwatch",
        "container",
        "interface/veth",
    ] {
        assert_eq!(api.rows.borrow()[key], original[key]);
    }
}
#[test]
fn legacy_empty_raw_table_has_only_the_complete_child_chain_before_the_hook() {
    let api = fixture();
    api.rows.borrow_mut()[RAW]
        .as_array_mut()
        .unwrap()
        .rotate_left(1);
    assert_eq!(inspect(&api).unwrap()["state"], "normal");
    api.rows.borrow_mut()[RAW]
        .as_array_mut()
        .unwrap()
        .insert(3, json!({".id":"*F0","dynamic":true}));
    assert_eq!(inspect(&api).unwrap()["state"], "normal");
    api.rows.borrow_mut()[RAW][3]["dynamic"] = false.into();
    assert_eq!(inspect(&api).unwrap()["state"], "check");
    api.rows.borrow_mut()[RAW].as_array_mut().unwrap().remove(3);
    api.rows.borrow_mut()[RAW]
        .as_array_mut()
        .unwrap()
        .swap(12, 13);
    assert_eq!(inspect(&api).unwrap()["state"], "check");
}

#[test]
fn rejects_ambiguous_namespaces_and_stale_edits_before_dns() {
    let cases: &[fn(&mut Value)] = &[
        |v| v[NAT][1]["comment"] = "other".into(),
        |v| v[NAT][2]["protocol"] = "tcp".into(),
        |v| v[NAT][2]["to-addresses"] = "9.9.9.9".into(),
        |v| v[NAT][1]["src-address"] = "10.77.0.4".into(),
        |v| v[NAT][1][".id"] = "*/other".into(),
        |v| v[FILTER][1]["action"] = "accept".into(),
        |v| v[RAW][2]["invalid"] = true.into(),
        |v| v[RAW].as_array_mut().unwrap().swap(2, 3),
        |v| {
            v[RAW]
                .as_array_mut()
                .unwrap()
                .push(json!({".id":"*F1","chain":"uvpn-guard-down","action":"accept"}))
        },
        |v| {
            v[NAT].as_array_mut().unwrap().push(
                json!({".id":"*F1","chain":"dstnat","jump-target":rules::CHAIN,"action":"jump"}),
            )
        },
        |v| v["tool/netwatch"][0]["comment"] = "other".into(),
        |v| v["tool/netwatch"][0]["test-script"] = "".into(),
        |v| v["tool/netwatch"][0]["interval"] = "1h".into(),
        |v| v["tool/netwatch"][0]["host"] = "other.example".into(),
        |v| v["tool/netwatch"][0]["status"] = "down".into(),
        |v| v[ACL][2]["comment"] = "other".into(),
        |v| v[ACL][2]["dynamic"] = true.into(),
        |v| v[ACL][2]["timeout"] = "2h".into(),
        |v| v[ACL][2]["address"] = "10.77.0.9".into(),
        |v| v[ACL][2][".id"] = "*99".into(),
        |v| v[ACL][0]["comment"] = "uvpn-guard/v1 scope initial".into(),
        |v| {
            v[ACL]
                .as_array_mut()
                .unwrap()
                .push(json!({".id":"*44","list":LOCK,"address":ALL,"comment":OWNER}))
        },
        |v| {
            v[ACL]
                .as_array_mut()
                .unwrap()
                .push(json!({".id":"*44","list":LOCK,"address":"10.77.0.2/32","comment":OWNER}))
        },
        |v| {
            v[ACL].as_array_mut().unwrap().pop();
        },
    ];
    for (i, change) in cases.iter().enumerate() {
        let api = fixture();
        let args = edit(&api, "open", &[], "router");
        change(&mut api.rows.borrow_mut());
        assert!(
            update_with(&api, &args, |_| panic!("probe {i}")).is_err(),
            "case {i}"
        );
        assert!(api.writes.borrow().is_empty());
    }
}

#[test]
fn client_and_dns_inputs_are_values_only() {
    let api = fixture();
    for dns in [
        "",
        veth_ip(),
        &crate::veth::current().gateway,
        "https://8.8.8.8",
        "198.18.2.3",
        "198.19.1.1",
        "127.0.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "169.254.1.1",
        "1.1.1.1/32",
        "1.1.1.1;run",
        "::1",
    ] {
        assert!(policy::resolver(dns).is_err(), "{dns}");
    }
    for (mode, locks) in [
        ("open", vec!["10.1.1.1"]),
        ("closed", vec!["10.1.1.1"]),
        ("individual", vec![]),
        ("individual", vec!["10.1.1.2/24"]),
        ("individual", vec!["10.1.0.0/23"]),
        ("individual", vec!["10.1.1.1", "10.1.1.1/32"]),
        ("individual", vec!["8.8.8.8"]),
        ("individual", vec!["10.1.1.0/024"]),
        ("individual", vec!["10.1.1.1"; 129]),
        ("individual", vec![ALL]),
        ("bad", vec![]),
    ] {
        let args = edit(&api, mode, &locks, "router");
        assert!(update_with(&api, &args, |_| panic!()).is_err());
    }
    for (field, val) in [
        ("confirm", json!(false)),
        ("token", json!("stale")),
        ("script", json!("other")),
    ] {
        let mut args = edit(&api, "open", &[], "router");
        args[field] = val;
        assert!(update_with(&api, &args, |_| panic!()).is_err());
    }
    assert!(api.writes.borrow().is_empty());
}

#[test]
fn prerequisites_and_offline_dns_block_every_write() {
    let cases: &[fn(&mut Value)] = &[
        |v| v["system/device-mode"]["fetch"] = "false".into(),
        |v| v["interface/list/member"][1]["disabled"] = "true".into(),
        |v| v["interface/veth"][0]["gateway"] = "1.2.3.4".into(),
        |v| v["container"][0]["running"] = false.into(),
        |v| v[ACL][3]["disabled"] = true.into(),
        |v| v[NAT][4]["disabled"] = true.into(),
        |v| v[NAT][5]["protocol"] = "tcp".into(),
        |v| v["ipv6/route"] = json!([{"dst-address":"::/0","active":"true"}]),
        |v| v["ip/dns"]["allow-remote-requests"] = "false".into(),
        |v| v["ip/dns"]["dynamic-servers"] = json!([veth_ip()]),
        |v| v["ip/dns"]["servers"] = format!("9.9.9.9,{}@main", veth_ip()).into(),
        |v| v["ip/dns"]["use-doh-server"] = format!("https://{}/dns-query", veth_ip()).into(),
    ];
    for (i, change) in cases.iter().enumerate() {
        let api = fixture();
        let args = edit(&api, "closed", &[], "router");
        change(&mut api.rows.borrow_mut());
        assert!(
            update_with(&api, &args, |_| panic!("probe {i}")).is_err(),
            "case {i}"
        );
        assert!(api.writes.borrow().is_empty());
    }
    let api = fixture();
    let args = edit(&api, "closed", &[], "9.9.9.9");
    api.reject.set(true);
    assert!(update_with(&api, &args, |_| panic!()).is_err());
    api.reject.set(false);
    assert_eq!(
        update_with(&api, &args, |_| Err("dns failed")),
        Err("dns failed")
    );
    assert!(update_with(&api, &args, |_| {
        api.rows.borrow_mut()[ACL][2]["address"] = "10.77.0.3".into();
        Ok(())
    })
    .is_err());
    assert!(api.writes.borrow().is_empty());
}

#[test]
fn interrupted_writes_never_release_old_protection_early() {
    for step in 1..=6 {
        for silently_ignore in [false, true] {
            let api = fixture();
            if silently_ignore {
                api.ignore.set(step)
            } else {
                api.fail.set(step)
            }
            let args = edit(&api, "closed", &[], "9.9.9.9");
            assert!(update_with(&api, &args, |_| Ok(())).is_err(), "step {step}");
            let rows = api.rows.borrow();
            assert!(list(&rows[ACL])
                .unwrap()
                .iter()
                .any(|r| r[".id"] == "*3" && r["address"] == "10.77.0.2"));
            if step <= 4 {
                assert!(api.writes.borrow().iter().all(|w| w.1.starts_with(NAT)));
                if step <= 3 {
                    // Both old targets are still present. A verified prefix of
                    // newly inserted records is retired on failure.
                    let status = inspect(&api).unwrap();
                    assert_eq!(status["dns"], "router");
                    assert_eq!(status["token"], args["token"]);
                }
            }
        }
    }
}

#[test]
fn one_time_install_checks_prerequisites_and_does_not_retry_lost_replies() {
    let api = fixture();
    let request = json!({"confirm":true,"mode":"open","locks":[],"dns":"router"});
    assert!(install_with(&api, &request, |_| panic!("already installed")).is_err());
    {
        let mut rows = api.rows.borrow_mut();
        for path in [MANGLE, RAW, FILTER, "tool/netwatch"] {
            rows[path] = json!([]);
        }
        rows[NAT].as_array_mut().unwrap().retain(|r| r["comment"] == "uvpn-main: routing");
        rows[ACL].as_array_mut().unwrap().retain(|r| r["list"] == SCOPE);
    }
    api.reject.set(true);
    assert!(install_with(&api, &request, |_| panic!("no write access")).is_err());
    api.reject.set(false);
    api.rows.borrow_mut()["ip/dns"]["allow-remote-requests"] = false.into();
    assert!(install_with(&api, &request, |_| panic!("disabled DNS")).is_err());
    api.rows.borrow_mut()["ip/dns"]["allow-remote-requests"] = true.into();
    assert_eq!(install_with(&api, &request, |_| Err("probe failed")), Err("probe failed"));
    assert!(api.writes.borrow().is_empty());
    api.fail.set(1);
    assert!(install_with(&api, &request, |_| Ok(())).is_err());
    let writes = api.writes.borrow();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].0, "POST");
    assert_eq!(writes[0].1, "execute");
    assert!(writes[0].2["script"].as_str().unwrap().contains(monitor_body()));
}
