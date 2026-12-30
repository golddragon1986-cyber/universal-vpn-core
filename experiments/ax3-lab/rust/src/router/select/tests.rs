use super::*;
use std::cell::Cell;

struct Table(Value, Cell<usize>);
impl Rest for Table {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        assert!(is_print(path, method, body));
        self.1.set(self.1.get() + 1);
        let result = mock_rows(&self.0, body)?;
        assert!(serde_json::to_vec(&result).unwrap().len() < 4 * 1024 * 1024);
        Ok(result)
    }
}

#[test]
fn large_unrelated_list_is_excluded_but_ownership_and_conflicts_survive() {
    let foreign = json!({"list":"third-party","comment":"x".repeat(900)});
    let mut rows = vec![foreign; 5000];
    assert!(serde_json::to_vec(&rows).unwrap().len() > 4 * 1024 * 1024);
    rows.extend([
        json!({".id":"*1","list":"uvpn-rc-123-servers","dynamic":"true"}),
        json!({".id":"*2","list":"other","comment":format!("{CLIENT_TAG}old:7")}),
        json!({".id":"*3","list":"!uvpn-rc-123-vpn","disabled":"true"}),
        json!({".id":"*4","list":"uvpn-rc."}),
        json!({".id":"*5","list":"!foreign"}),
        json!({".id":"*6","list":"moved","comment":CLIENT_TAG}),
        json!({".id":"*7","list":"uvpn-guard-lock","address":"10.0.0.7","comment":"uvpn-guard/v1"}),
    ]);
    let api = Table(Value::Array(rows), Cell::new(0));
    for audit in [false, true] {
        let data = capture_acl(&api, audit).unwrap();
        let ids = list(&data).unwrap().iter().map(|r| s(r, ".id")).collect::<Vec<_>>();
        assert_eq!(ids, ["*1", "*2", "*3", "*6"]);
    }
    let guard = guard_addresses(&api).unwrap();
    assert_eq!(list(&guard).unwrap().len(), 1);
    assert_eq!(guard[0][".id"], "*7");
}

#[test]
fn firewall_keeps_anchors_dependencies_and_extra_managed_matchers() {
    let api = Table(json!([
        {".id":"*1","disabled":"true","chain":"input","comment":"unrelated"},
        {".id":"*2","chain":"forward","comment":format!("{CLIENT_TAG}ab:1"),"tls-host":"extra"},
        {".id":"*3","chain":"forward","dst-address-list":"!uvpn-rc-ab","address-list":"another",
         "routing-mark":"uvpn-rc-ab","action":"accept","bytes":"123"}
    ]), Cell::new(0));
    for audit in [false, true] {
        let data = firewall(&api, FILTER, audit).unwrap();
        assert_eq!(data[0],json!({".id":"*1","disabled":"true","chain":"input"}));
        assert_eq!(data[1]["tls-host"],"extra");
        assert_eq!(data[2]["dst-address-list"],"!uvpn-rc-ab");
        assert_eq!(data[2]["address-list"],"another");
        assert_eq!(data[2]["routing-mark"],"uvpn-rc-ab");
        assert_eq!(data[2]["action"].is_string(),audit);
        assert!(data[2].get("bytes").is_none());
    }
    let names = BTreeSet::from(["uvpn-rc-ab".to_owned(),"another".to_owned()]);
    assert_eq!(used_management(&api, FILTER, &names).unwrap(), names);
}

#[test]
fn inconsistent_split_reads_fail_closed() {
    let index = json!([{".id":"*1","chain":"input"}]);
    for details in [
        json!([{".id":"*1","chain":"output"}]),
        json!([{".id":"*2","chain":"input"}]),
        json!([{".id":"*1","chain":"input"},{".id":"*1","chain":"input"}]),
    ] {
        assert!(merge(index.clone(),details).is_err());
    }
}

#[test]
fn exact_names_are_batched_and_never_treated_as_operators() {
    let special = "#|=тест & ?/!+";
    let api = Table(json!([{"list":special},{"list":"31"},{"list":"32"},{"list":"511"},
        {"list":"foreign"}]),Cell::new(0));
    assert_eq!(one_of(&api, ACL, "list", "list", []).unwrap(),json!([]));
    let names = (0..512).map(|i|i.to_string()).collect::<Vec<_>>();
    let mut result = one_of(&api,ACL,"list","list",
        names.iter().map(String::as_str).chain([special, special])).unwrap();
    result.as_array_mut().unwrap().sort_by_key(|r|s(r,"list").to_owned());
    assert_eq!(result,json!([{"list":special},{"list":"31"},{"list":"32"},{"list":"511"}]));
    assert_eq!(api.1.get(),17);
    assert!(rows(&api, ACL, "", vec![]).is_err());
    assert!(fields(&api,"system/script","name").is_err());
}
