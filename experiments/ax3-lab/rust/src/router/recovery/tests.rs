use super::*;
use crate::router::transaction::{self, tests::Memory, Store};

struct TestRouter {
    routes: RefCell<Vec<Value>>,
    writes: Cell<usize>,
    checks: Cell<usize>,
    policy: Cell<&'static str>,
    timeout: Cell<bool>,
}

fn fixture() -> (TestRouter, Journal, Value) {
    let rows = vec![
        json!({".id":"*2","dst-address":"192.0.2.2/32","comment":ROUTE_TAG,
        "gateway":veth_ip(),"distance":"100","routing-table":"main"}),
    ];
    let api = TestRouter {
        routes: RefCell::new(rows),
        writes: Cell::new(0),
        checks: Cell::new(0),
        policy: Cell::new("read,write,api,rest-api"),
        timeout: Cell::new(false),
    };
    let changes = (1..=2)
        .map(|i| Change::Route {
            network: format!("192.0.2.{i}/32"),
            before: None,
            after: Some(100),
        })
        .collect();
    (
        api,
        Journal {
            from: 4,
            to: 5,
            started: 2,
            changes,
        },
        json!({"generation":4,"view":{"revision":8}}),
    )
}

impl Rest for TestRouter {
    fn check_write(&self) -> Checked<()> {
        self.checks.set(self.checks.get() + 1);
        check_policy(self, "demo")
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
        match (method, path) {
            ("GET", "user?name=demo&.proplist=name,group,disabled") => {
                Ok(json!([{"name":"demo","group":"ops"}]))
            }
            ("GET", "user/group?name=ops&.proplist=name,policy") => {
                Ok(json!([{"name":"ops","policy":self.policy.get()}]))
            }
            ("GET", ROUTE) => Ok(json!(*self.routes.borrow())),
            ("DELETE", "ip/route/*2") => {
                self.writes.set(self.writes.get() + 1);
                self.routes.borrow_mut().clear();
                if self.timeout.replace(false) {
                    return Err("Истекло время ожидания RouterOS");
                }
                Ok(Value::Null)
            }
            _ => panic!("unexpected {method} {path}"),
        }
    }
}

#[test]
fn preview_does_not_write_and_changed_state_invalidates_confirmation() {
    let (api, journal, state) = fixture();
    let first = preview(&state, &journal, Some(&api)).unwrap();
    assert_eq!(first["remaining"], 1);
    assert_eq!(first["can_restore"], true);
    assert_eq!(first["changes"][0]["problem"], "undo");
    assert_eq!(first["changes"][1]["problem"], "restored");
    assert!(!first.to_string().contains("192.0.2"));
    api.routes.borrow_mut()[0]["bytes"] = 4096.into();
    assert_eq!(
        first["token"],
        preview(&state, &journal, Some(&api)).unwrap()["token"]
    );
    api.routes.borrow_mut()[0][".id"] = "*3".into();
    assert_ne!(
        first["token"],
        preview(&state, &journal, Some(&api)).unwrap()["token"]
    );
    api.routes.borrow_mut()[0]["comment"] = "different owner".into();
    let second = preview(&state, &journal, Some(&api)).unwrap();
    assert_eq!(second["can_restore"], false);
    assert_ne!(first["token"], second["token"]);
    assert_eq!(api.writes.get(), 0);
    assert!(preview(&json!({"generation":6}), &journal, Some(&api)).is_err());
}

#[test]
fn denied_write_keeps_inverse_and_never_touches_router() {
    let (api, journal, state) = fixture();
    api.policy.set("read,!write,api,rest-api");
    assert!(api.check_write().is_err());
    let report = preview(&state, &journal, Some(&api)).unwrap();
    assert_eq!(report["can_restore"], false);
    let auth = Authorized::new(api);
    assert!(transaction::undo(&auth, &journal).is_err());
    assert_eq!(auth.inner.writes.get(), 0);
    assert!(!transaction::retryable());
}

#[test]
fn lost_response_is_reconciled_without_repeating_the_delete() {
    let (api, journal, state) = fixture();
    api.timeout.set(true);
    let store = Memory::default();
    store.write(&json!(journal)).unwrap();
    assert!(transaction::recover(&state, || Ok(Authorized::new(&api)), &store).is_err());
    assert!(transaction::retryable());
    assert_eq!(api.writes.get(), 1);
    let report = preview(&state, &journal, Some(&api)).unwrap();
    assert_eq!(report["remaining"], 0);
    api.policy.set("!write,read,rest-api");
    transaction::recover(&state, || Ok(Authorized::new(&api)), &store).unwrap();
    assert_eq!(api.writes.get(), 1);
    assert_eq!(api.checks.get(), 1);
    assert!(store.read().unwrap().is_null());
}
impl Rest for &TestRouter {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        TestRouter::send(*self, path, method, body)
    }
    fn check_write(&self) -> Checked<()> {
        TestRouter::check_write(*self)
    }
}

#[test]
fn background_retry_only_for_transient_failures() {
    for code in [408, 429, 500, 502, 503, 504] {
        assert!(temporary("error", Some(code)));
    }
    for code in [400, 401, 403, 404, 409, 422] {
        assert!(!temporary("error", Some(code)));
    }
    assert!(temporary("Истекло время ожидания RouterOS", None));
    assert!(!temporary("Ошибка TLS при подключении к RouterOS", None));
    assert!(!temporary("Маршрут изменился во время применения", None));
}

#[test]
fn preview_separates_print_filters_and_projections_and_blocks_file_output() {
    let (api, _, _) = fixture();
    let check = Inspect { api: &api, cache: RefCell::new(BTreeMap::new()), intent: Cell::new(None) };
    let read = |key, fields| select::rows(&check, ROUTE, fields, select::eq("dst-address",key)).unwrap();
    assert_eq!(read("192.0.2.1/32",".id"),json!([]));
    assert_eq!(read("192.0.2.2/32",".id"),json!([{".id":"*2"}]));
    assert_eq!(read("192.0.2.2/32","distance"),json!([{"distance":"100"}]));
    assert_eq!(read("192.0.2.2/32",".id"),json!([{".id":"*2"}]));
    assert_eq!(check.cache.borrow().len(),3);
    assert!(check.intent.get().is_none());
    assert!(check.send("ip/route/print","POST",&json!({".proplist":".id","file":"out"})).is_err());
    assert!(check.intent.get().is_some());
    assert_eq!((api.checks.get(), api.writes.get()),(0,0));
}
