use super::*;
use std::cell::{Cell, RefCell};

#[test]
fn managed_tls_name_has_one_pinned_destination_and_legacy_keeps_ip() {
    let managed = RouterEndpoint::new("172.30.77.1", true).unwrap();
    let host = "https://uvpn-main-router.invalid:8443/rest";
    assert_eq!(managed.base(), host);
    let resolve = |s: &str| managed.destination(&s.parse().unwrap());
    assert_eq!(resolve(host).unwrap(), "172.30.77.1:8443".parse::<SocketAddr>().unwrap());
    for bad in [
        "http://uvpn-main-router.invalid:8443/rest",
        "https://uvpn-main-router.invalid/rest",
        "https://uvpn-main-router.invalid:443/rest",
        "https://uvpn-main-router.invalid.example:8443/rest",
        "https://other.invalid:8443/rest",
        "https://172.30.77.1:8443/rest",
    ] {
        assert!(resolve(bad).is_err(), "{bad}");
    }
    let legacy = RouterEndpoint::new("172.30.77.1", false).unwrap();
    assert_eq!(legacy.base(), "https://172.30.77.1:8443/rest");
    assert_eq!(legacy.destination(&legacy.base().parse().unwrap()).unwrap(), managed.socket);
    assert!(legacy.destination(&host.parse().unwrap()).is_err());
    assert!(RouterEndpoint::new("router.lan", false).is_err());
}

#[test]
fn status_cannot_select_accounts_or_scheduler_script() {
    for path in ["user", "user/group", "system/script/run", "system/script/*1", "system/script?name=other", "system/scheduler/*9",
                 "ip/address?disabled=false", "ip/../user", "/ip/address"] {
        assert!(veth_resource(path).is_err(), "{path}");
    }
    for path in ["ip/address", ROUTE, "interface/veth", ACL, LEASE, "ip/arp",
                 "ip/dns", "ip/pool", "interface/bridge/port"] {
        assert_eq!(veth_resource(path).unwrap(), path);
    }
    let scheduler = veth_resource("system/scheduler").unwrap();
    assert_eq!(veth_resource("system/script").unwrap(),
               "system/script?name=uvpn-main-veth-change&.proplist=.id,name,comment");
    assert!(scheduler.contains("name=uvpn-main-veth-change"));
    assert!(scheduler.contains(".proplist=") && !scheduler.contains("on-event"));
}

struct Slot {
    rows: RefCell<Value>,
    reads: Cell<usize>,
    writes: Cell<usize>,
}

impl Slot {
    fn new(comment: &str) -> Self {
        Self {
            rows: RefCell::new(json!([{
                ".id":"*1A", "list": VETH_REQUEST, "address":"127.0.0.1",
                "disabled":"yes", "dynamic":false, "comment":comment
            }])),
            reads: Cell::new(0),
            writes: Cell::new(0),
        }
    }
}

impl Rest for Slot {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        match method {
            "GET" => {
                assert!(path.starts_with("ip/firewall/address-list?list=uvpn-main-veth-request&.proplist="));
                self.reads.set(self.reads.get() + 1);
                Ok(self.rows.borrow().clone())
            }
            "PATCH" => {
                assert_eq!(path, "ip/firewall/address-list/*1A");
                assert_eq!(body.as_object().unwrap().len(), 1);
                assert!(s(body, "comment").starts_with("pending,"));
                self.rows.borrow_mut()[0]["comment"] = body["comment"].clone();
                self.writes.set(self.writes.get() + 1);
                Ok(Value::Null)
            }
            _ => panic!("unexpected write method {method}"),
        }
    }
}

fn request() -> String {
    let old = crate::veth::current();
    format!("pending,0123456789abcdef,172.30.77.2/24,172.30.77.1,{},{}", old.cidr, old.gateway)
}

#[test]
fn only_an_idle_or_completed_slot_accepts_one_request() {
    for state in ["idle", "applied,0123456789abcdef", "failed,0123456789abcdef,timeout"] {
        let api = Slot::new(state);
        let value = request();
        enqueue_veth(&api, &value).unwrap();
        assert_eq!(veth_slot(&api).unwrap().1, value);
        assert_eq!(enqueue_veth(&api, &value), Err(VETH_BUSY));
        assert_eq!(api.writes.get(), 1);
    }
    for state in ["running,0123456789abcdef", "pending,other", "unknown", ""] {
        let api = Slot::new(state);
        assert_eq!(enqueue_veth(&api, &request()), Err(VETH_BUSY));
        assert_eq!(api.writes.get(), 0);
    }
}

#[test]
fn veth_request_denies_non_unique_active_dynamic_and_foreign_rows() {
    let api = Slot::new("idle");
    let row = api.rows.borrow()[0].clone();
    for invalid in [json!([]), json!([row,row]), json!({})] {
        api.rows.replace(invalid);
        assert!(enqueue_veth(&api, &request()).is_err());
    }
    for (key, value) in [
        ("list", json!("uvpn-main-lan")), ("address", json!("127.0.0.2")),
        (".id", json!("*1/../*2")), ("dynamic", json!("true")),
        ("disabled", json!(false)), ("disabled", Value::Null), ("comment", Value::Null)
    ] {
        let mut changed = row.clone();
        changed[key] = value;
        api.rows.replace(json!([changed]));
        assert!(enqueue_veth(&api, &request()).is_err(), "{key}");
    }
    assert_eq!(api.writes.get(), 0);
}

#[test]
fn invalid_or_stale_veth_requests_never_touch_the_router() {
    let api = Slot::new("idle");
    let good = request();
    for bad in [
        good.replace("pending", "running"),
        good.replace("0123456789abcdef", "0123456789ABCDEF"),
        good.replace("0123456789abcdef", "1234"),
        good.replace("172.30.77.1,", "172.30.77.2,"),
        good.replace("172.30.77.2/24", "invalid"),
        format!("{good},suffix"),
        format!("{good}\n"),
        format!("{},10.8.8.1", good.rsplit_once(',').unwrap().0),
    ] {
        assert!(enqueue_veth(&api, &bad).is_err(), "{bad}");
    }
    assert_eq!(api.reads.get(), 0);
    assert_eq!(api.writes.get(), 0);
}

#[test]
fn native_return_accepts_only_the_current_veth_host() {
    let rule = |src: &str| json!([{
        ".id":"*D", "src-address":src, "dst-address":"9.9.9.9/32",
        "comment":RETURN_TAG, "action":"lookup-only-in-table", "table":BYPASS
    }]);
    for src in [veth_ip().to_owned(),format!("{}/32",veth_ip())] {
        assert_eq!(current_return(&rule(&src), "9.9.9.9/32").unwrap().as_deref(),Some("*D"));
    }
    for src in [&crate::veth::current().gateway, &format!("{}/24", veth_ip())] {
        assert!(current_return(&rule(src), "9.9.9.9/32").unwrap().is_none());
    }
}
