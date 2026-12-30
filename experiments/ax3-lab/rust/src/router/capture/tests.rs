use super::*;
use std::cell::{Cell, RefCell};

const LEGACY: &str = "uvpn-main: client policy";

#[test]
fn default_route_distinguishes_personal_policy_from_full_lan() {
    let data = json!({"clients":[
        client("vpn","192.168.88.0/24","SCENARIO:020eaf8699eca110"),
        client("wan","10.0.0.35","BYPASS")
    ]});
    for general in [false,true] {
        let mut state = json!({"modules":{"network":data},"published_scenario_capture":general,
            "staged":{"network":{"clients":[]}}});
        let policy=Policy::new(&checked_sources(&data).unwrap(),general, &Servers::new()).unwrap();
        let row=&policy.entries.iter().find(|r| r.path==ROUTE).unwrap().fields;
        let scope=route_scope(&state,row).unwrap();
        assert_eq!(scope["general"],general);
        assert_eq!(scope["clients"],json!(["192.168.88.0/24"]));
        state["published_scenario_capture"]=(!general).into();
        assert!(route_scope(&state,row).is_none());
    }
}

#[test]
fn service_addresses_cannot_become_lan_sources() {
    let net = crate::veth::current();
    for source in [&net.network, &net.ip, &net.gateway] {
        let clients = Sources::from([(source.clone(), false)]);
        assert!(Policy::new(&clients, false, &Servers::new()).is_err());
    }
}

#[test]
fn capture_requires_the_current_router_gateway_and_prefix() {
    let api = Router::new();
    let snap = Snapshot::read(&api).unwrap();
    let clients = Sources::new();
    assert!(snap.prerequisites(&api, &clients, true, &Servers::new(), &Prefixes::new()).is_ok());
    api.db.borrow_mut()["ip/address"][0]["address"] = crate::veth::current().cidr.clone().into();
    assert!(snap.prerequisites(&api, &clients, true, &Servers::new(), &Prefixes::new()).is_err());
    api.db.borrow_mut()["ip/address"][0]["address"] = crate::veth::current().bridge.clone().into();
    api.db.borrow_mut()["ip/address"][0]["disabled"] = true.into();
    assert!(snap.prerequisites(&api, &clients, true, &Servers::new(), &Prefixes::new()).is_err());
}

struct Router {
    db: RefCell<Value>,
    writes: Cell<usize>,
    fail_at: Cell<usize>,
}

impl Router {
    fn new() -> Self {
        Self {
            db: RefCell::new(json!({
                "interface/list/member":[{"list":"LAN","interface":"bridge"}],
                "ip/address":[{"address":crate::veth::current().bridge}],
                (TABLE):[{".id":"*1","comment":LEGACY,"name":"uvpn-main-clients","fib":"true"}],
                (ROUTE):[
                    {".id":"*2","routing-table":BYPASS,"dst-address":"0.0.0.0/0","active":"true"},
                    {".id":"*3","comment":LEGACY,"routing-table":"uvpn-main-clients","dst-address":"0.0.0.0/0","gateway":veth_ip(),"active":"true"}
                ],
                (ACL):[{".id":"*4","list":"uvpn-main-lan","address":"10.0.0.0/24","comment":"uvpn-main: base"}],
                (FILTER):[
                    {".id":"*5","dynamic":"true","chain":"forward","action":"passthrough"},
                    {".id":"*6","chain":"forward","action":"fasttrack-connection"}
                ],
                (NAT):[{".id":"*7","chain":"dstnat","action":"jump","jump-target":"uvpn-main-client-dns","comment":LEGACY}],
                (MANGLE):[
                    {".id":"*8","dynamic":"true","chain":"prerouting","action":"passthrough"},
                    {".id":"*9","chain":"prerouting","action":"jump","jump-target":"uvpn-main-clients","comment":LEGACY}
                ]
            })),
            writes: Cell::new(0),
            fail_at: Cell::new(0),
        }
    }

    fn snapshot(&self) -> Value {
        self.db.borrow().clone()
    }
}

fn owned(r: &Value) -> bool {
    s(r, "comment").starts_with(TAG)
}

impl Rest for Router {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
        let mut db = self.db.borrow_mut();
        if method == "GET" {
            return db.get(path).cloned().ok_or("Unknown path");
        }
        let seq = self.writes.get() + 1;
        self.writes.set(seq);
        if self.fail_at.get() == seq {
            return Err("Interrupted");
        }
        match method {
            "PUT" => {
                let rows = db[path].as_array_mut().unwrap();
                let mut row = body.clone();
                assert!(owned(&row));
                let at = if let Some(anchor) = row.as_object_mut().unwrap().remove("place-before") {
                    let anchor = rows.iter().position(|v| v[".id"] == anchor).unwrap();
                    assert!(!yes(&rows[anchor]["dynamic"]));
                    anchor
                } else {
                    rows.len()
                };
                row[".id"] = format!("*{:X}", 0x100 + seq).into();
                row["disabled"] = "false".into();
                if path == TABLE {
                    row["fib"] = "".into();
                }
                if path == ROUTE {
                    row["active"] = "true".into();
                    if row["gateway"] == format!("{}@main",veth_ip()) {
                        row["gateway"] = veth_ip().into()
                    }
                }
                if path == ACL {
                    let addr = s(&row, "address").trim_end_matches("/32").to_owned();
                    row["address"] = addr.into();
                }
                if row["connection-state"] == "established,related" {
                    row["connection-state"] = "related,established".into()
                }
                rows.insert(at, row.clone());
                Ok(row)
            }
            "PATCH" => {
                let (table, id) = path.rsplit_once('/').unwrap();
                assert_eq!(table, MANGLE);
                assert_eq!(body, &json!({"connection-nat-state":"!dstnat"}));
                let row = db[table].as_array_mut().unwrap().iter_mut()
                    .find(|r| r[".id"] == id).unwrap();
                assert!(owned(row) && row["chain"] == "prerouting" && row["action"] == "jump");
                assert_ne!(row["connection-nat-state"], "!dstnat");
                row["connection-nat-state"] = "!dstnat".into();
                Ok(row.clone())
            }
            "DELETE" => {
                let (table, id) = path.rsplit_once('/').unwrap();
                let rows = db[table].as_array_mut().unwrap();
                let pos = rows.iter().position(|r| r[".id"] == id).unwrap();
                assert!(owned(&rows[pos]), "Removed a foreign rule");
                rows.remove(pos);
                Ok(Value::Null)
            }
            _ => panic!("Unexpected {method} {path}"),
        }
    }
}

fn client(id: &str, address: &str, route: &str) -> Value {
    json!({"id":id,"name":"test","address":address,"route":route,"enabled":true})
}

fn config(route: &str) -> Value {
    json!({"clients":[client("pc","10.0.0.35",route)]})
}

fn apply(api: &Router, old: &Value, next: &Value) {
    let delta = plan(api, old, next).unwrap().unwrap();
    execute(api, &delta, false).unwrap();
    assert!(plan(api, next, next).unwrap().is_none());
}

#[test]
fn guarded_router_keeps_exact_hooks_first_on_replace_and_undo() {
    let api=Router::new();
    let guard_rows=[
        (FILTER,json!({".id":"*C1","action":"jump","chain":"forward","comment":"uvpn-guard/v1 wan",
            "in-interface-list":"LAN","jump-target":"uvpn-guard-wan","out-interface-list":"WAN","src-address-list":LAN_LIST})),
        (NAT,json!({".id":"*C2","action":"jump","chain":"dstnat","comment":"uvpn-guard/v1 dns",
            "in-interface-list":"LAN","jump-target":"uvpn-guard-dns","dst-address-list":"!uvpn-guard-ok","src-address-list":LAN_LIST})),
        (MANGLE,json!({".id":"*C3","action":"accept","chain":"prerouting","comment":"uvpn-guard/v1 route",
            "in-interface-list":"LAN","dst-address-list":"!uvpn-guard-ok","src-address-list":LAN_LIST}))
    ];
    for (path,row) in &guard_rows {
        assert!(guard::head(path,row));
        api.db.borrow_mut()[*path].as_array_mut().unwrap().insert(0,row.clone());
    }
    let vpn=config("SELECTOR");
    apply(&api,&json!({}),&vpn);
    let audit = Snapshot::snapshot(&api, true).unwrap();
    for (path, row) in &guard_rows {
        assert_eq!(&audit.rows(path)[0], row);
    }
    let delta=plan(&api,&vpn,&config("BYPASS")).unwrap().unwrap();
    for undo in [false,true] {
        execute(&api,&delta,undo).unwrap();
        for (path,row) in &guard_rows {
            assert_eq!(api.db.borrow()[*path][0],*row);
        }
    }
    let mut changed=guard_rows[2].1.clone();
    changed["protocol"]="udp".into();
    assert!(!guard::head(MANGLE,&changed));
    api.db.borrow_mut()[MANGLE][0]=changed;
    assert!(plan(&api,&vpn,&vpn).is_err());
}

#[test]
fn endpoints_precede_full_and_personal_marks_and_follow_the_generation() {
    let api = Router::new();
    let old = json!({"scenario_capture":true, "clients":[client("pc","10.0.0.35","SELECTOR")]});
    apply(&api, &json!({}), &old);
    let mut new = old.clone();
    new["vpn_endpoints"] = json!(["9.9.9.9","vpn.example.org","9.9.9.9"]);
    let change = restore(&api,&old,&new).unwrap().unwrap();
    execute(&api,&change,false).unwrap();
    let db = api.snapshot();
    let entries: Vec<_> = list(&db[ACL]).unwrap().iter().filter(|v| owned(v) && s(v,"list").ends_with("-servers")).collect();
    assert_eq!(entries.len(),2);
    let rules = list(&db[MANGLE]).unwrap();
    let marks: Vec<_> = rules.iter().filter(|v| owned(v) && v["action"]=="mark-routing").collect();
    assert_eq!(marks.len(),2);
    let except = rules.iter().position(|v| owned(v) && v["action"]=="return"
        && v["dst-address-list"] == entries[0]["list"]).unwrap();
    assert!(except < rules.iter().position(|v| v["action"]=="mark-routing").unwrap());
    assert!(marks.iter().all(|v| v["new-routing-mark"] != BYPASS));
    assert!(rules.iter().filter(|v| owned(v) && v["action"]=="jump").all(|v|v["connection-nat-state"]=="!dstnat"));
    assert!(plan(&api,&new,&new).unwrap().is_none());
    execute(&api,&change,true).unwrap();
    assert!(plan(&api,&old,&old).unwrap().is_none());
    assert!(list(&api.snapshot()[ACL]).unwrap().iter().all(|r|!s(r,"list").ends_with("-servers")));
}

#[test]
fn endpoint_only_policy_never_intercepts_the_lan() {
    let api = Router::new();
    let empty = json!({});
    let endpoints = json!({"vpn_endpoints":["vpn.example.org"]});
    apply(&api,&empty,&endpoints);
    let snap = api.snapshot();
    let acl = list(&snap[ACL]).unwrap().iter().find(|r|owned(r)).unwrap();
    let jump = list(&snap[MANGLE]).unwrap().iter().find(|r|owned(r)&&r["action"]=="jump").unwrap();
    assert_eq!(jump["dst-address-list"], acl["list"]);
    assert_eq!(jump["src-address-list"], LAN_LIST);
    for path in [TABLE,ROUTE,FILTER,NAT] {
        assert!(list(&snap[path]).unwrap().iter().all(|r|!owned(r)));
    }
    let mut resolved = acl.clone();
    resolved[".id"]="*F1".into();
    resolved["address"]="9.9.9.9".into();
    resolved["dynamic"]="true".into();
    api.db.borrow_mut()[ACL].as_array_mut().unwrap().push(resolved);
    assert!(plan(&api,&endpoints,&endpoints).unwrap().is_none());
    api.db.borrow_mut()[ACL].as_array_mut().unwrap().pop();
    apply(&api,&endpoints,&json!({"vpn_endpoints":["8.8.4.4"]}));
    apply(&api,&json!({"vpn_endpoints":["8.8.4.4"]}),&empty);
    assert!(plan(&api,&empty,&json!({"vpn_endpoints":["0.0.0.0/0"]})).is_err());
}

#[test]
fn endpoint_failure_and_inverse_have_distinct_stages_and_no_private_data() {
    use crate::router::transaction::{self, tests::Memory};
    struct Faults(Router);
    impl Rest for Faults {
        fn status_code(&self) -> Option<u16> { Some(403) }
        fn send(&self,path:&str,method:&str,body:&Value)->Checked<Value>{
            if method == "PUT" && path == MANGLE { return Err("RouterOS отклонил запрос"); }
            if method == "DELETE" { return Err("Проверьте права пользователя RouterOS"); }
            self.0.send(path,method,body)
        }
    }
    let api=Faults(Router::new());
    let data=json!({"vpn_endpoints":["hidden-endpoint.example.org","203.0.113.12"]});
    let delta=plan(&api,&json!({}),&data).unwrap().unwrap();
    let journal=Journal{from:11,to:12,started:0,changes:vec![Change::Clients(delta)]};
    let store=Memory::default();
    let err=transaction::apply(&api,journal,None,&json!({}),|_|panic!("published"),&store).unwrap_err();
    let msg=transaction::message(err);
    assert!(msg.contains("правила перехвата LAN") && msg.contains("добавление правил") && msg.contains("PUT ip/firewall/mangle"),"{msg}");
    assert!(msg.contains("удаление заменённых правил") && msg.contains("DELETE ip/firewall/") && msg.contains("HTTP 403"),"{msg}");
    assert!(!msg.contains("hidden-endpoint") && !msg.contains("203.0.113") && !msg.contains("*1"));
    assert!(!store.value.borrow()["diagnostic"].to_string().contains("hidden-endpoint"));
}

#[test]
fn operator_matcher_added_after_apply_blocks_destructive_rollback() {
    let api = Router::new();
    let delta = plan(&api, &json!({}), &config("SELECTOR")).unwrap().unwrap();
    execute(&api, &delta, false).unwrap();
    {
        let mut db = api.db.borrow_mut();
        let row = db[MANGLE].as_array_mut().unwrap().iter_mut()
            .find(|r| owned(r) && r.get("src-port").is_none()).unwrap();
        row["src-port"] = "443".into();
    }
    let before = api.snapshot();
    let writes = api.writes.get();
    assert!(execute(&api, &delta, true).is_err());
    assert_eq!(api.writes.get(), writes);
    assert_eq!(api.snapshot(), before);
}

#[test]
fn rollback_fills_missing_rows_without_replacing_surviving_identifiers() {
    let api=Router::new();
    let before=json!({"scenario_capture":true,"vpn_endpoints":["one.example.org","two.example.org"]});
    let after=json!({"scenario_capture":true,"vpn_endpoints":["three.example.org"]});
    apply(&api,&json!({}),&before);
    let baseline=api.snapshot();
    let delta=plan(&api,&before,&after).unwrap().unwrap();
    let missing={
        let mut db=api.db.borrow_mut();
        let rows=db[MANGLE].as_array_mut().unwrap();
        let pos=rows.iter().enumerate().filter(|(_,r)|owned(r)).nth(1).unwrap().0;
        rows.remove(pos)
    };
    let writes=api.writes.get();
    execute(&api,&delta,true).unwrap();
    assert_eq!(api.writes.get(),writes+1);
    let now=api.snapshot();
    for path in PATHS {
        for row in list(&baseline[path]).unwrap().iter().filter(|r|owned(r) && **r!=missing) {
            assert!(list(&now[path]).unwrap().contains(row));
        }
    }
    execute(&api,&delta,true).unwrap();
    assert_eq!(api.writes.get(),writes+1);
}

#[test]
fn endpoints_recover_after_an_interrupted_change() {
    let from = json!({"scenario_capture":true});
    let to = json!({"scenario_capture":true, "vpn_endpoints":["9.9.9.9"]});
    for offset in [1,4,9,13,16,19,21] {
        let api = Router::new();
        apply(&api,&json!({}),&from);
        let delta = plan(&api,&from,&to).unwrap().unwrap();
        api.fail_at.set(api.writes.get()+offset);
        let result=execute(&api,&delta,false);
        api.fail_at.set(0);
        assert!(result.is_err());
        let saved=serde_json::to_vec(&delta).unwrap();
        let reloaded=serde_json::from_slice(&saved).unwrap();
        execute(&api,&reloaded,true).unwrap();
        assert!(plan(&api,&from,&from).unwrap().is_none());
    }
}

fn jumps(db: &mut Value) -> impl Iterator<Item = &mut Value> {
    db[MANGLE].as_array_mut().unwrap().iter_mut()
        .filter(|r| owned(r) && r["action"] == "jump")
}

#[test]
fn guarded_jumps_keep_forwarded_replies_out_of_every_lan_scope() {
    let api = Router::new();
    let data = json!({"scenario_capture":true, "clients":[
        client("vpn","10.0.0.35","SELECTOR"), client("wan","10.0.0.36","BYPASS")
    ]});
    apply(&api, &json!({}), &data);
    let original = api.snapshot();
    {
        let mut db = api.db.borrow_mut();
        assert_eq!(jumps(&mut db).count(), 3);
        assert!(jumps(&mut db).all(|r| r["connection-nat-state"] == "!dstnat"));
        let mut rows = jumps(&mut db);
        rows.next().unwrap().as_object_mut().unwrap().remove("connection-nat-state");
        rows.next().unwrap()["connection-nat-state"] = "".into();
    }
    let writes = api.writes.get();
    assert!(plan(&api, &data, &data).unwrap().is_none());
    assert!(plan(&api, &data, &json!({})).unwrap().is_some());
    assert_eq!(api.writes.get(), writes);
    api.fail_at.set(writes + 2);
    assert!(restore(&api, &data, &data).is_err());
    assert!(restore(&api, &data, &data).unwrap().is_none());
    assert!(restore(&api, &data, &data).unwrap().is_none());
    assert_eq!(api.writes.get(), writes + 3);
    assert_eq!(api.snapshot(), original);
}

#[test]
fn restore_repairs_only_existing_explicit_overrides() {
    let api = Router::new();
    let data = config("SELECTOR");
    let mut state = json!({"modules":{"network":config("RULES")}});
    assert!(!needs_capture_restore(&state));
    state["modules"]["network"] = data.clone();
    assert!(needs_capture_restore(&state));
    state["modules"]["network"]["clients"][0]["enabled"] = false.into();
    assert!(!needs_capture_restore(&state));
    assert!(restore(&api, &data, &data).unwrap().is_none());
    assert_eq!(api.writes.get(), 0);
    apply(&api, &json!({}), &data);
    let original = api.snapshot();
    jumps(&mut api.db.borrow_mut()).next().unwrap().as_object_mut().unwrap()
        .remove("connection-nat-state");
    assert!(restore(&api, &data, &data).unwrap().is_none());
    assert_eq!(api.snapshot(), original);
}

#[test]
fn restore_never_patches_conflicting_or_incomplete_policies() {
    let api = Router::new();
    let data = json!({"scenario_capture":true,"clients":[client("vpn","10.0.0.35","SELECTOR")]});
    apply(&api, &json!({}), &data);
    let writes = api.writes.get();
    let mut old = api.snapshot();
    for r in jumps(&mut old) {
        r.as_object_mut().unwrap().remove("connection-nat-state");
    }
    for (field, value) in [("connection-nat-state","dstnat"), ("src-address-list","other"),
                            ("disabled","true"), ("invalid","true"), (".id","bad")] {
        let mut db = old.clone();
        jumps(&mut db).last().unwrap()[field] = value.into();
        api.db.replace(db);
        assert!(restore(&api, &data, &data).is_err());
    }
    old[FILTER].as_array_mut().unwrap().remove(1);
    api.db.replace(old);
    assert!(restore(&api, &data, &data).is_err());
    assert_eq!(api.writes.get(), writes);
}

#[test]
fn legacy_retained_through_vpn_bypass_and_removal() {
    let api = Router::new();
    let original = api.snapshot();
    let empty = json!({});
    let vpn = config("CHANNEL-demo");
    let wan = config("BYPASS");
    let preview = plan(&api, &empty, &vpn).unwrap().unwrap();
    assert_eq!(api.writes.get(), 0);
    assert_eq!(preview.display().len(), 1);
    apply(&api, &empty, &vpn);
    let active = api.snapshot();
    for path in [MANGLE, FILTER, NAT] {
        let rows = list(&active[path]).unwrap();
        let static_rows: Vec<_> = rows.iter().filter(|r| !yes(&r["dynamic"])).collect();
        assert!(static_rows.len() > 1);
        assert!(static_rows[..static_rows.len() - 1]
            .iter()
            .all(|r| owned(r)));
        assert_eq!(
            *static_rows.last().unwrap(),
            list(&original[path]).unwrap().last().unwrap()
        );
    }
    let rules = list(&active[MANGLE]).unwrap();
    let pos = |act: &str| {
        rules
            .iter()
            .position(|r| owned(r) && r["action"] == act)
            .unwrap()
    };
    assert!(pos("return") < pos("mark-routing"));
    assert!(pos("accept") < pos("mark-routing"));
    assert!(pos("mark-routing") < pos("jump"));
    assert_eq!(
        rules[pos("mark-routing")]["new-routing-mark"],
        rules[pos("jump")]["jump-target"]
    );
    for proto in ["tcp", "udp"] {
        assert!(list(&active[NAT]).unwrap().iter().any(|r| owned(r)
            && r["protocol"] == proto
            && r["dst-port"] == "53"
            && r["to-addresses"] == veth_ip()
            && r["to-ports"] == DNS_PORT));
    }
    for key in ["src-address-list", "dst-address-list"] {
        assert!(list(&active[FILTER]).unwrap().iter().any(|r| owned(r)
            && r[key].is_string()
            && r["action"] == "accept"
            && r["connection-state"] == "related,established"));
    }
    assert!(plan(&api, &vpn, &config("CHANNEL-other"))
        .unwrap()
        .is_none());
    apply(&api, &vpn, &wan);
    let bypass = api.snapshot();
    assert_eq!(bypass[TABLE], original[TABLE]);
    assert_eq!(bypass[ROUTE], original[ROUTE]);
    assert!(list(&bypass[MANGLE]).unwrap().iter().all(|r| !owned(r) || r["new-routing-mark"].is_null()));
    assert!(list(&bypass[MANGLE]).unwrap().iter().any(|r| owned(r) && r["action"] == "return"
        && s(r,"src-address-list").ends_with("-wan")));
    assert_eq!(
        list(&bypass[NAT])
            .unwrap()
            .iter()
            .filter(|r| owned(r) && r["action"] == "accept")
            .count(),
        2
    );
    apply(&api, &wan, &empty);
    assert_eq!(api.snapshot(), original);
}

#[test]
fn first_sync_of_local_settings_splits_rule_exceptions() {
    let api = Router::new();
    let cfg = json!({"clients":[
        client("group","10.0.0.32/30","SELECTOR"),
        client("keep","10.0.0.33","RULES"),
        client("bypass","10.0.0.34","BYPASS")
    ]});
    let delta = plan(&api, &cfg, &cfg).unwrap().unwrap();
    assert!(delta.before.is_empty());
    assert_eq!(
        delta.after,
        Sources::from([
            ("10.0.0.32/32".to_owned(), false),
            ("10.0.0.34/32".to_owned(), true),
            ("10.0.0.35/32".to_owned(), false),
        ])
    );
    execute(&api, &delta, false).unwrap();
    assert!(plan(&api, &cfg, &cfg).unwrap().is_none());
}

#[test]
fn interrupted_install_or_retirement_recovers_from_journal() {
    let empty = json!({});
    let vpn = config("SELECTOR");
    let wan = config("BYPASS");
    for during_retirement in [false, true] {
        let api = Router::new();
        let original = api.snapshot();
        apply(&api, &empty, &vpn);
        let changes = super::super::plan(&api, &vpn, &wan, &json!({})).unwrap();
        assert_eq!(changes.len(), 1);
        let install_size = Policy::new(&checked_sources(&wan).unwrap(), false, &Servers::new())
            .unwrap()
            .entries
            .len();
        let fail = if during_retirement {
            install_size + 3
        } else {
            install_size / 2
        };
        api.fail_at.set(api.writes.get() + fail);
        let journal = Journal {
            from: 5,
            to: 6,
            started: 1,
            changes,
        };
        let saved = serde_json::to_vec(&journal).unwrap();
        assert_eq!(
            super::super::execute(&api, &journal.changes[0], false),
            Err("Interrupted")
        );
        let loaded: Journal = serde_json::from_slice(&saved).unwrap();
        rollback(&api, &loaded).unwrap();
        let calls = api.writes.get();
        rollback(&api, &loaded).unwrap();
        assert_eq!(api.writes.get(), calls);
        assert!(plan(&api, &vpn, &vpn).unwrap().is_none());
        apply(&api, &vpn, &empty);
        assert_eq!(api.snapshot(), original);
    }
}

#[test]
fn external_mutation_and_foreign_consumers_block_updates() {
    let api = Router::new();
    let vpn = config("SELECTOR");
    let empty = json!({});
    apply(&api, &empty, &vpn);
    let remove = plan(&api, &vpn, &empty).unwrap().unwrap();
    let original = api.snapshot();
    let calls = api.writes.get();
    let acl = list(&original[ACL])
        .unwrap()
        .iter()
        .find(|r| owned(r))
        .unwrap();
    api.db.borrow_mut()[FILTER]
        .as_array_mut()
        .unwrap()
        .push(json!({
            ".id":"*A","chain":"forward","src-address-list":acl["list"],"action":"accept"
        }));
    assert!(plan(&api, &vpn, &empty).is_err());
    assert!(execute(&api, &remove, false).is_err());
    *api.db.borrow_mut() = original;
    api.db.borrow_mut()[NAT][0]["to-ports"] = "9999".into();
    assert!(execute(&api, &remove, false).is_err());
    assert_eq!(api.writes.get(), calls);
}

#[test]
fn missing_prerequisites_fail_before_writing() {
    let api = Router::new();
    let empty = json!({});
    api.db.borrow_mut()[ROUTE][0]["active"] = "false".into();
    assert!(plan(&api, &empty, &config("BYPASS")).is_ok());
    api.db.borrow_mut()["ip/address"] = json!([]);
    assert!(plan(&api, &empty, &config("SELECTOR")).is_err());
    api.db.borrow_mut()["interface/list/member"][0]["disabled"] = "yes".into();
    assert!(plan(&api, &empty, &config("DIRECT")).is_err());
    assert_eq!(api.writes.get(), 0);
}

#[test]
fn routeros_flag_is_not_missing_fib_and_order_is_checked() {
    let want = json!({"fib":"true"});
    assert!(matches_entry(&want, &json!({"fib":""})));
    assert!(!matches_entry(&want, &json!({})));
    assert!(!matches_entry(&want, &json!({"fib":"false"})));
    let api = Router::new();
    let cfg = config("DIRECT");
    apply(&api, &json!({}), &cfg);
    api.db.borrow_mut()[MANGLE]
        .as_array_mut()
        .unwrap()
        .rotate_right(1);
    assert!(plan(&api, &cfg, &cfg).is_err());
}

#[test]
fn scenario_reuses_lan_bindings_and_leaves_main_untouched() {
    let api = Router::new();
    for (i, proto) in ["udp", "tcp"].into_iter().enumerate() {
        api.db.borrow_mut()[NAT]
            .as_array_mut()
            .unwrap()
            .push(json!({
                ".id":format!("*B{i}"),"chain":"dstnat","action":"dst-nat","protocol":proto,
                "src-address-list":LAN_LIST,"in-interface-list":"LAN","dst-port":"53",
                "to-addresses":veth_ip(),"to-ports":"53","comment":"uvpn-main: routing"
            }));
    }
    let initial = api.snapshot();
    let empty = json!({});
    let scenario = json!({"scenario_capture":true});
    let preview = plan(&api, &empty, &scenario).unwrap().unwrap();
    assert_eq!(api.writes.get(), 0);
    assert_eq!(preview.display()[0]["key"], LAN_LIST);
    assert_eq!(preview.summary()["to"], 1);
    apply(&api, &empty, &scenario);
    let active = api.snapshot();
    assert_eq!(active[ACL], initial[ACL]);
    assert_eq!(active[NAT], initial[NAT]);
    let route = list(&active[ROUTE])
        .unwrap()
        .iter()
        .find(|r| owned(r))
        .unwrap();
    let name = s(route, "routing-table");
    assert!(name.starts_with("uvpn-rc-"));
    assert_eq!(route["gateway"], veth_ip());
    assert_eq!(route["dst-address"], "0.0.0.0/0");
    assert!(list(&active[TABLE])
        .unwrap()
        .iter()
        .any(|r| owned(r) && r["name"] == name));
    let mangle = list(&active[MANGLE]).unwrap();
    let mark = mangle
        .iter()
        .position(|r| owned(r) && r["action"] == "mark-routing")
        .unwrap();
    assert_eq!(mangle[mark]["src-address-list"], LAN_LIST);
    assert_eq!(mangle[mark]["new-routing-mark"], name);
    assert!(mangle[..mark].iter().any(|r| r["chain"] == name
        && r["action"] == "return"
        && r["dst-address-type"] == "local"));
    for network in ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"] {
        assert!(mangle[..mark]
            .iter()
            .any(|r| r["chain"] == name && r["action"] == "return" && r["dst-address"] == network));
    }
    for proto in ["tcp", "udp"] {
        assert!(mangle[..mark].iter().any(|r| r["chain"] == name
            && r["src-address-list"] == LAN_LIST
            && r["action"] == "accept"
            && r["protocol"] == proto
            && r["dst-port"] == "53"));
    }
    assert!(mangle.iter().any(|r| r["chain"] == "prerouting"
        && r["action"] == "jump"
        && r["jump-target"] == name
        && r["in-interface-list"] == "LAN"
        && r["src-address-list"] == LAN_LIST));
    let filters = list(&active[FILTER]).unwrap();
    let ft = filters
        .iter()
        .position(|r| r["action"] == "fasttrack-connection")
        .unwrap();
    for (key, iface) in [
        ("src-address-list", "in-interface-list"),
        ("dst-address-list", "out-interface-list"),
    ] {
        assert!(filters[..ft].iter().any(|r| owned(r)
            && r["chain"] == "forward"
            && r["action"] == "accept"
            && r[key] == LAN_LIST
            && r[iface] == "LAN"
            && r["connection-state"] == "related,established"
            && r.get("out-interface").is_none()));
    }
    apply(&api, &scenario, &empty);
    assert_eq!(api.snapshot(), initial);
}

#[test]
fn scenario_changes_keep_explicit_policies_first_and_recover_older_journals() {
    let api = Router::new();
    let init = api.snapshot();
    let empty = json!({});
    let explicit = json!({"clients":[
        client("vpn","10.0.0.35","CHANNEL-A"),
        client("wan","10.0.0.36","BYPASS")
    ]});
    let mut both = explicit.clone();
    both["scenario_capture"] = true.into();
    // Simulate the original on-disk Delta without the new mode flags.
    let old: Delta =
        serde_json::from_value(json!({"before":{},"after":checked_sources(&explicit).unwrap()}))
            .unwrap();
    execute(&api, &old, false).unwrap();
    let migration = restore(&api,&explicit,&explicit).unwrap().unwrap();
    execute(&api,&migration,false).unwrap();
    assert!(plan(&api, &explicit, &explicit).unwrap().is_none());
    let change = plan(&api, &explicit, &both).unwrap().unwrap();
    assert_eq!(change.display().len(), 1);
    let journal: Delta = serde_json::from_slice(&serde_json::to_vec(&change).unwrap()).unwrap();
    execute(&api, &journal, false).unwrap();
    let state = api.snapshot();
    let rules = list(&state[MANGLE]).unwrap();
    let index = |action: &str, acl: &str| {
        rules
            .iter()
            .position(|r| owned(r) && r["action"] == action && r["src-address-list"] == acl)
            .unwrap()
    };
    for (addr, wan) in [("10.0.0.35", false), ("10.0.0.36", true)] {
        let row = list(&state[ACL])
            .unwrap()
            .iter()
            .find(|r| owned(r) && r["address"] == addr)
            .unwrap();
        let acl = s(row, "list");
        let mark = index(if wan {"return"} else {"mark-routing"}, acl);
        assert!(mark < index("mark-routing", LAN_LIST));
        assert!(index("jump", acl) < index("jump", LAN_LIST));
        if wan {
            assert!(rules[mark]["new-routing-mark"].is_null());
        } else {
            assert_eq!(rules[mark]["new-routing-mark"],rules[index("mark-routing",LAN_LIST)]["new-routing-mark"]);
        }
        for proto in ["tcp", "udp"] {
            let rule = list(&state[NAT])
                .unwrap()
                .iter()
                .find(|r| owned(r) && r["src-address-list"] == acl && r["protocol"] == proto)
                .unwrap();
            assert_eq!(rule["action"], if wan { "accept" } else { "dst-nat" });
            if !wan {
                assert_eq!(rule["to-ports"], DNS_PORT);
            }
        }
    }
    execute(&api, &journal, true).unwrap();
    assert!(plan(&api, &explicit, &explicit).unwrap().is_none());
    apply(&api, &explicit, &both);
    apply(&api, &both, &explicit);
    apply(&api, &explicit, &empty);
    assert_eq!(api.snapshot(), init);
}

#[test]
fn scenario_first_sync_validates_gateway_and_reverts_interrupted_apply() {
    let api = Router::new();
    let initial = api.snapshot();
    let cfg = json!({"scenario_capture":true});
    api.db.borrow_mut()["ip/address"] = json!([]);
    assert!(plan(&api, &cfg, &cfg).is_err());
    assert_eq!(api.writes.get(), 0);
    *api.db.borrow_mut() = initial.clone();
    let change = plan(&api, &cfg, &cfg).unwrap().unwrap();
    assert!(!change.before_scenario && change.after_scenario);
    api.fail_at.set(5);
    assert_eq!(execute(&api, &change, false), Err("Interrupted"));
    execute(&api, &change, true).unwrap();
    execute(&api, &change, true).unwrap();
    assert_eq!(api.snapshot(), initial);
}

#[test]
fn scoped_exports_need_no_provider_table_and_return_before_catch_all() {
    let api = Router::new();
    api.db.borrow_mut()[ROUTE].as_array_mut().unwrap().remove(0);
    let start = api.snapshot();
    let data = json!({"routes":[{"network":"91.108.4.0/22","metric":42,"enabled":true,"export":true}],
        "vpn_endpoints":["91.108.4.12"],"clients":[client("wan","10.0.0.35","BYPASS")]});
    apply(&api,&json!({}),&data);
    verified(&api,&data).unwrap();
    let db=api.snapshot();
    let routes:Vec<_>=list(&db[ROUTE]).unwrap().iter().filter(|r|owned(r)).collect();
    assert_eq!(routes.len(),1);
    let table=&routes[0]["routing-table"];
    assert_ne!(table,"main");
    assert_eq!(routes[0]["gateway"],veth_ip());
    assert_eq!(routes[0]["distance"],"42");
    let rules=list(&db[MANGLE]).unwrap();
    let mark=rules.iter().position(|r|owned(r)&&r["new-routing-mark"]==*table).unwrap();
    assert_eq!(rules[mark]["src-address-list"],LAN_LIST);
    assert!(s(&rules[mark],"dst-address-list").ends_with("-prefixes"));
    for field in ["src-address-list","dst-address-list"] {
        assert!(rules[..mark].iter().any(|r| owned(r)&&r["action"]=="return"&&!s(r,field).is_empty()));
    }
    assert!(rules.iter().all(|r|!owned(r)||r["new-routing-mark"]!=BYPASS));
    assert!(rules.iter().filter(|r|owned(r)&&r["action"]=="jump")
        .all(|r|r["in-interface-list"]=="LAN" && r["connection-nat-state"]=="!dstnat"));
    assert!(list(&db[FILTER]).unwrap().iter().filter(|r|owned(r))
        .all(|r|r["src-address-list"].is_string() && r["dst-address-list"].is_string()));
    api.db.borrow_mut()[ROUTE].as_array_mut().unwrap().push(json!({
        "dst-address":"0.0.0.0/0","routing-table":"main","gateway":"backup","active":true}));
    assert!(plan(&api,&data,&data).unwrap().is_none());
    api.db.borrow_mut()[ROUTE].as_array_mut().unwrap().pop();
    apply(&api,&data,&json!({}));
    assert_eq!(api.snapshot(),start);
}

pub(super) fn isolated_chr(expected: &str) -> Checked<Session> {
    let port: u16 = std::env::var("UVPNC_CHR_TEST_PORT").unwrap().parse().unwrap();
    let pass = std::env::var("UVPNC_CHR_TEST_PASSWORD").unwrap();
    assert!(port > 1024 && !pass.is_empty());
    let user = if expected == "uvpnc-guard-lab" { "guard-lab" } else { "admin" };
    let api = Session {
        base: format!("http://127.0.0.1:{port}/rest"),
        auth: format!("Basic {}", STANDARD.encode(format!("{user}:{pass}"))),
        user: user.into(),
        agent: ureq::Agent::config_builder().proxy(None).max_redirects(0)
            .timeout_global(Some(Duration::from_secs(8))).build().new_agent(),
        status: std::cell::Cell::new(None),
    };
    let identity = api.get("system/identity")?;
    let identity = identity.as_array().and_then(|v|v.first()).unwrap_or(&identity);
    assert_eq!(identity["name"], expected);
    assert_eq!(veth_ip(), "172.31.41.2");
    Ok(api)
}

// Only for a throwaway CHR snapshot with a host-only REST port. A stock
// router, or a panel pointed at its usual gateway, cannot opt into this test.
#[test]
#[ignore = "requires an isolated CHR with the large-list fixture"]
fn chr_selective_apply_and_undo() -> Checked<()> {
    let api = isolated_chr("uvpnc-query-lab")?;
    let single = select::one_of(&api, ACL, select::ACL_FIELDS, "list", ["uvpn-main-lan"])?;
    assert_eq!(list(&single)?.len(),1);
    assert!(clients::group_count(&api)? > 0);
    diagnose::inspect_flow(&api, "192.168.53.3", "203.0.113.1", 443, "tcp")?;
    let initial = Snapshot::snapshot(&api,true)?;
    assert!(initial.rows(ACL).iter().all(|r| r["list"]!="bulk-other"));
    let old = json!({});
    let next = config("SELECTOR");
    let delta = plan(&api, &old, &next)?.ok_or(CONFLICT)?;
    let journal = Journal{from:1,to:2,started:1,changes:vec![Change::Clients(delta.clone())]};
    let result = (|| -> Checked<()> {
        execute(&api, &delta, false)?;
        verified(&api, &next)?;
        assert!(plan(&api,&next,&next)?.is_none());
        let installed = Snapshot::snapshot(&api,true)?;
        assert!(installed.rows(ACL).iter().any(|r|s(r,"comment").starts_with(TAG)));
        Ok(())
    })();
    let rollback = transaction::undo(&api,&journal);
    assert!(rollback.is_ok(),"{rollback:?}");
    result?;
    let restored = Snapshot::snapshot(&api,true)?;
    for table in PATHS {
        let ids = |s: &Snapshot| s.rows(table).iter().map(|r|r[".id"].clone()).collect::<Vec<_>>();
        assert_eq!(ids(&initial),ids(&restored),"changed rows in {table}");
    }
    Ok(())
}

// Driven by test_chr_compat.py. Use the same planner, order checks and
// mutations as the panel. No CLI copy of the generated rules in the fixture.
#[test]
#[ignore = "only for the isolated multi-WAN CHR fixture"]
fn chr_compat_policy() -> Checked<()> {
    let api = isolated_chr("uvpnc-matrix-lab")?;
    let empty = json!({});
    let policy = json!({
        "clients":[
            client("vpn","10.77.10.0/24","SELECTOR"),
            client("wan","10.77.20.0/24","BYPASS")
        ],
        "vpn_endpoints":["203.0.113.90"]
    });
    let (old, next) = match std::env::var("UVPNC_CHR_PHASE").as_deref() {
        Ok("install") => (&empty, &policy),
        Ok("remove") => {
            verified(&api, &policy)?;
            (&policy, &empty)
        }
        _ => return Err("Invalid CHR test phase"),
    };
    let delta = plan(&api, old, next)?.ok_or(CONFLICT)?;
    execute(&api, &delta, false)?;
    verified(&api, next)?;
    assert!(plan(&api,next,next)?.is_none());
    Ok(())
}

// Requires a disposable VM with a guard-lab account in the panel REST group.
// DNS is supplied by the isolated guest. The host cannot reach the VETH.
#[test]
#[ignore = "only for the isolated RouterOS guard fixture"]
fn chr_guard_policy() -> Checked<()> {
    let api = isolated_chr("uvpnc-guard-lab")?;
    let hooks = || -> Checked<Vec<Value>> {
        let mut ids = Vec::new();
        for path in [select::RAW, select::NAT, select::FILTER, select::MANGLE] {
            let rows = select::guard_firewall(&api, path)?;
            ids.push(list(&rows)?.iter().find(|r| guard::head(path, r)).ok_or(CONFLICT)?[".id"].clone());
        }
        let watch = api.get("tool/netwatch?name=uvpn-guard&.proplist=.id")?;
        ids.push(list(&watch)?[0][".id"].clone());
        Ok(ids)
    };
    let before = hooks()?;
    let mut status = guard::inspect(&api)?;
    assert_eq!(status["state"], "normal", "{status}");
    assert_eq!(status["mode"], "open");
    assert_eq!(status["dns"], "router");
    assert!(status["token"].is_string());
    for (mode, dns, locks) in [
        ("individual", "192.168.53.1", json!(["192.168.53.7", "192.168.53.64/26"])),
        ("closed", "router", json!([])),
        ("open", "router", json!([])),
    ] {
        let edit = json!({"confirm":true, "token":status["token"], "mode":mode, "dns":dns, "locks":locks});
        let expected = if dns == "router" { "172.31.41.1" } else { dns };
        status = guard::update_with(&api, &edit, |address| {
            assert_eq!(address.to_string(), expected);
            Ok(())
        })?;
        assert_eq!(status["mode"], mode);
        assert_eq!(status["dns"], dns);
        assert_ne!(status["token"], edit["token"]);
        assert!(guard::update_with(&api, &edit, |_| panic!("stale edit")).is_err());
        assert_eq!(hooks()?, before);
    }
    Ok(())
}

// A fresh throwaway VM with only the service account's usual REST rights.
// This test runs the exact embedded template. Never submit the same install
// again, even if the status is transient during the first Netwatch interval.
#[test]
#[ignore = "only for the isolated RouterOS guard fixture without a monitor"]
fn chr_guard_install() -> Checked<()> {
    let api = isolated_chr("uvpnc-guard-lab")?;
    let request = json!({"confirm":true,"mode":"open","locks":[],"dns":"router"});
    assert_eq!(guard::inspect(&api)?["state"], "off");
    let mut result = guard::install_with(&api, &request, |address| {
        assert_eq!(address.to_string(), "172.31.41.1");
        Ok(())
    })?;
    for _ in 0..15 {
        if result["token"].is_string() { break; }
        std::thread::sleep(Duration::from_secs(1));
        result = guard::inspect(&api)?;
    }
    assert_eq!(result["state"], "normal", "{result}");
    assert!(result["token"].is_string());
    assert!(guard::install_with(&api, &request, |_| panic!("already installed")).is_err());
    assert_eq!(guard::inspect(&api)?["token"], result["token"]);
    Ok(())
}
