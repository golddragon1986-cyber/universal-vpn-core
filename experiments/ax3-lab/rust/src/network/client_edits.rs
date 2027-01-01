//! Stage an address-list edit and its routing policy as a single draft update.
//! No RouterOS mutation is performed here. The commit journal rechecks identities.
use super::*;

const GONE: &str = "Данные клиента изменились. Обновите список и повторите действие";
fn rows<'a>(v: &'a mut Value, key: &str) -> Checked<&'a mut Vec<Value>> {
    if v[key].is_null() {
        v[key] = json!([])
    }
    v[key].as_array_mut().ok_or("Неверная таблица клиентов")
}

fn client(next: &mut Value, args: &Value) -> Checked<()> {
    let list = rows(next, "clients")?;
    let key = args["key"].as_str().filter(|v| !v.is_empty()).ok_or(GONE)?;
    let position = list.iter().position(|v| v["id"] == key);
    if let Some(i) = position {
        if linked(&list[i]) {
            return Err("Адрес клиента привязан к аренде DHCP");
        }
    }
    if let Some(row) = args.get("row").filter(|r| !r.is_null()) {
        if row["id"] != key || linked(row) {
            return Err(GONE);
        }
        if let Some(i) = position {
            list[i] = row.clone()
        } else {
            list.push(row.clone())
        }
    } else if let Some(i) = position {
        list.remove(i);
    } else if args.get("capture").is_none() {
        return Err(GONE);
    }
    if let Some(op) = args.get("capture").filter(|c| !c.is_null()) {
        let changes = rows(next, "captured")?;
        let i = changes.iter().position(|v| v["id"] == op["id"]);
        if op["action"] == "cancel" {
            changes.remove(i.ok_or(GONE)?);
        } else if let Some(i) = i {
            changes[i] = op.clone();
        } else {
            changes.push(op.clone());
        }
    }
    Ok(())
}
fn linked(row: &Value) -> bool {
    row["dhcp_owner"].as_str().is_some_and(|s| !s.is_empty())
}

fn exact_host(row: &Value, address: &str) -> bool {
    let value = row["address"].as_str().unwrap_or_default();
    value.strip_suffix("/32").unwrap_or(value) == address
        || value
            .split_once('-')
            .is_some_and(|(a, b)| a.trim() == address && b.trim() == address)
}

// Adding a lease must preserve the effective policy, including narrower
// exceptions inside personal scenarios. Never accept a browser-supplied route.
fn inherited_route(next: &Value, args: &Value, item: &Value, live: &Value) -> Checked<String> {
    let address = item["address"].as_str().ok_or(GONE)?;
    if args["owner"] != item["owner"] || args["address"] != address || !args["route"].is_null() {
        return Err(GONE);
    }
    let matches = |r: &Value| r["id"] == item["id"] || r["address"] == address;
    if live["leases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| matches(r) || r["owner"] == item["owner"])
        .count()
        != 1
        || next["dhcp"].as_array().into_iter().flatten().any(matches)
    {
        return Err("Проверьте аренду DHCP и ожидающие действия для этого адреса");
    }
    if next["clients"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|r| r["dhcp_owner"] == item["owner"] || exact_host(r, address))
    {
        return Err("Клиент с этим адресом уже добавлен");
    }
    let current = policy::lookup(&read(next)?, address)?;
    Ok(current["client"]["route"]
        .as_str()
        .unwrap_or("RULES")
        .to_owned())
}

fn lease(next: &mut Value, args: &Value, applied: &Value, live: &Value) -> Checked<()> {
    let id = args["id"].as_str().ok_or(GONE)?;
    let op = args["action"].as_str().ok_or(GONE)?;
    let item = live["leases"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"] == id)
        .ok_or(GONE)?;
    let owner = item["owner"]
        .as_str()
        .filter(|v| v.len() == 64)
        .ok_or(GONE)?;
    let address = item["address"].as_str().ok_or(GONE)?;
    let dynamic = item["dynamic"] == true;
    if args.get("owner").is_some_and(|v| v != owner)
        || args.get("address").is_some_and(|v| v != address)
    {
        return Err(GONE);
    }
    let inherited = if op == "add" {
        Some(inherited_route(next, args, item, live)?)
    } else {
        None
    };
    let static_route = !dynamic
        && next["clients"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|r| r["dhcp_owner"] == owner);
    let pending = rows(next, "dhcp")?;
    let prev = pending
        .iter()
        .position(|v| v["id"] == id)
        .map(|i| pending.remove(i));
    let disabled = match prev.as_ref().and_then(|v| v["action"].as_str()) {
        Some("enable") => false,
        Some("disable" | "unpin") => true,
        _ => item["disabled"] == true,
    };
    if op != "cancel" && dynamic && item["active"] != true {
        return Err("Для закрепления нужна активная аренда DHCP");
    }
    let request = match op {
        "pin" if dynamic => "pin",
        "unpin" if !dynamic => "unpin",
        "disable" if !disabled => "disable",
        "enable" if disabled && !dynamic => "enable",
        "add" | "route" if !disabled && dynamic => "pin",
        "add" | "route" if !disabled => prev
            .as_ref()
            .and_then(|v| v["action"].as_str())
            .unwrap_or(""),
        "cancel" if prev.is_some() || static_route => "",
        _ => return Err("Проверьте состояние аренды DHCP"),
    };
    if !request.is_empty() {
        pending.push(json!({"id":id,"action":request,"address":address,"mac":item["mac"]}));
    }
    let clients = rows(next, "clients")?;
    let pos = clients.iter().position(|r| r["dhcp_owner"] == owner);
    match op {
        "add" | "route" => {
            let route = inherited
                .as_deref()
                .or_else(|| args["route"].as_str())
                .filter(|v| !v.is_empty())
                .ok_or("Выберите маршрут")?;
            if let Some(i) = pos {
                clients[i]["route"] = route.into();
            } else {
                clients.push(json!({"id":format!("lease-{owner}"),"dhcp_owner":owner,"list":"DHCP","address":address,
                    "enabled":true,"route":route,"name":format!("Контейнер · {address}")}));
            }
        }
        "disable" | "enable" => {
            if let Some(i) = pos {
                clients[i]["enabled"] = (op == "enable").into()
            }
        }
        "cancel" | "unpin" => {
            if let Some(i) = pos {
                clients.remove(i);
            }
            if op == "cancel" {
                if let Some(old) = applied
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|r| r["dhcp_owner"] == owner)
                {
                    clients.push(old.clone());
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    let mut next = if data.is_null() {
        json!({})
    } else {
        data.clone()
    };
    if !next.is_object() {
        return Err("Некорректный черновик сети");
    }
    match action {
        "client_change" if args.get("items").is_some() => {
            let items = args["items"]
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= 512)
                .ok_or("Проверьте количество клиентов")?;
            let mut addresses = std::collections::BTreeSet::new();
            for item in items {
                let row = &item["row"];
                if !row.is_object()
                    || rows(&mut next, "clients")?
                        .iter()
                        .any(|r| r["id"] == item["key"])
                    || !addresses.insert((row["list"].as_str(), row["address"].as_str()))
                    || item.get("capture").is_some() && item["capture"]["action"] != "add"
                {
                    return Err("Проверьте повторяющиеся адреса и идентификаторы");
                }
                client(&mut next, item)?;
            }
        }
        "client_change" => client(&mut next, args)?,
        "client_lease" => lease(
            &mut next,
            args,
            &view["applied_clients"],
            &crate::router::leases()?,
        )?,
        _ => return Err("Неизвестная операция с клиентами"),
    }
    let net = read(&next)?;
    policy::client_policies(&net)?;
    crate::personal::validate_client_changes(data,&next,view)?;
    *data = next;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn live(dynamic: bool) -> Value {
        json!({"leases":[{"id":"a".repeat(64),"owner":"b".repeat(64),"address":"10.0.0.22","host":"test",
            "active":true,"dynamic":dynamic,"mac":"00:00:00:AA:BB:CC"}]})
    }
    fn args(op: &str) -> Value {
        json!({"id":"a".repeat(64),"action":op,"route":"SELECTOR"})
    }
    fn add() -> Value {
        json!({"id":"a".repeat(64),"owner":"b".repeat(64),"address":"10.0.0.22","action":"add"})
    }

    #[test]
    fn add_dynamic_inherits_most_specific_policy_and_cancel_drops_pin() {
        let route = "SCENARIO:1111111111111111:DIRECT";
        let mut data = json!({"clients":[
            {"id":"broad","name":"LAN","address":"10.0.0.0/24","enabled":true,"route":"BYPASS"},
            {"id":"narrow","name":"group","address":"10.0.0.16/28","enabled":true,"route":route}
        ]});
        let saved = data["clients"].clone();
        lease(&mut data, &add(), &saved, &live(true)).unwrap();
        assert_eq!(data["dhcp"].as_array().unwrap().len(), 1);
        assert_eq!(data["dhcp"][0]["action"], "pin");
        assert_eq!(data["clients"][2]["route"], route);
        assert_eq!(data["clients"][2]["name"], "Контейнер · 10.0.0.22");
        assert_eq!(data["clients"][2]["dhcp_owner"], add()["owner"]);
        assert!(policy::client_policies(&read(&data).unwrap()).is_ok());
        lease(&mut data, &args("cancel"), &saved, &live(true)).unwrap();
        assert_eq!(data["clients"], saved);
        assert_eq!(data["dhcp"], json!([]));
    }

    #[test]
    fn add_offline_static_and_edit_or_remove_policy_leaves_lease_alone() {
        let mut row = live(false);
        row["leases"][0]["active"] = false.into();
        let mut data = json!({});
        lease(&mut data, &add(), &Value::Null, &row).unwrap();
        assert_eq!(data["clients"][0]["route"], "RULES");
        assert_eq!(data["dhcp"], json!([]));
        let saved = data["clients"].clone();
        let key = json!({"kind":"clients","key":saved[0]["id"]});
        super::super::edit(&mut data, "toggle", &key, &Value::Null).unwrap();
        lease(&mut data, &args("route"), &saved, &row).unwrap();
        assert_eq!(data["clients"][0]["enabled"], false);
        assert_eq!(data["clients"][0]["route"], "SELECTOR");
        assert_eq!(data["clients"][0]["dhcp_owner"], saved[0]["dhcp_owner"]);
        super::super::edit(&mut data, "remove", &key, &Value::Null).unwrap();
        assert_eq!(data["clients"], json!([]));
        assert_eq!(data["dhcp"], json!([]));
    }

    #[test]
    fn add_rejects_repeated_ambiguous_stale_or_already_pending_lease() {
        let reject = |mut data: Value, req: Value, snapshot: Value| {
            let before = data.clone();
            assert!(lease(&mut data, &req, &Value::Null, &snapshot).is_err());
            assert_eq!(data, before);
        };
        for field in ["id", "owner", "address", "route"] {
            let mut req = add();
            req[field] = "changed".into();
            reject(json!({}), req, live(true));
        }
        let mut duplicate = live(true);
        let mut second = duplicate["leases"][0].clone();
        second["id"] = "c".repeat(64).into();
        second["owner"] = "d".repeat(64).into();
        duplicate["leases"].as_array_mut().unwrap().push(second);
        reject(json!({}), add(), duplicate);
        for address in ["10.0.0.22", "10.0.0.22/32", "10.0.0.22-10.0.0.22"] {
            let data = json!({"clients":[{"id":"pc","address":address,"name":"old","enabled":false,"route":"DIRECT"}]});
            reject(data, add(), live(false));
        }
        let mut data = json!({});
        lease(&mut data, &args("pin"), &Value::Null, &live(true)).unwrap();
        reject(data, add(), live(true));
        let mut data = json!({});
        lease(&mut data, &add(), &Value::Null, &live(false)).unwrap();
        reject(data, add(), live(false));
    }

    #[test]
    fn add_requires_an_enabled_lease_and_active_dynamic_address() {
        let mut inactive = live(true);
        inactive["leases"][0]["active"] = false.into();
        let mut disabled = live(false);
        disabled["leases"][0]["disabled"] = true.into();
        for source in [inactive, disabled] {
            assert!(lease(&mut json!({}), &add(), &Value::Null, &source).is_err());
        }
    }

    #[test]
    fn dynamic_route_pins_and_cancel_removes_only_the_associated_row() {
        let mut data = json!({"clients":[{"id":"other","address":"10.0.0.0/24","name":"LAN","enabled":true,"route":"RULES"}]});
        lease(&mut data, &args("route"), &Value::Null, &live(true)).unwrap();
        assert_eq!(data["dhcp"][0]["action"], "pin");
        assert_eq!(data["clients"][1]["route"], "SELECTOR");
        assert_eq!(read(&data).unwrap().clients.len(), 2);
        lease(&mut data, &args("cancel"), &Value::Null, &live(true)).unwrap();
        assert_eq!(data["dhcp"], json!([]));
        assert_eq!(data["clients"].as_array().unwrap().len(), 1);
    }
    #[test]
    fn static_toggle_and_unpin_restore_the_applied_policy() {
        let mut data = json!({});
        lease(&mut data, &args("route"), &Value::Null, &live(false)).unwrap();
        let base = data["clients"].clone();
        assert_eq!(data["dhcp"], json!([]));
        for (op, state) in [("disable", json!(false)), ("unpin", Value::Null)] {
            lease(&mut data, &args(op), &base, &live(false)).unwrap();
            assert_eq!(data["clients"][0]["enabled"], state);
            lease(&mut data, &args("cancel"), &base, &live(false)).unwrap();
            assert_eq!(data["clients"], base);
        }
        let mut moved = live(false);
        moved["leases"][0]["id"] = "e".repeat(64).into();
        assert!(lease(&mut data, &args("disable"), &base, &moved).is_err());
    }
    #[test]
    fn static_route_undo_preserves_the_original_and_never_touches_dhcp() {
        let mut data = json!({});
        lease(&mut data, &args("route"), &Value::Null, &live(false)).unwrap();
        let base = data["clients"].clone();
        let mut other = args("route");
        other["route"] = "DIRECT".into();
        lease(&mut data, &other, &base, &live(false)).unwrap();
        lease(&mut data, &args("cancel"), &base, &live(false)).unwrap();
        assert_eq!(data["clients"], base);
        lease(&mut data, &args("cancel"), &json!([]), &live(false)).unwrap();
        assert_eq!(data, json!({"clients":[],"dhcp":[]}));
    }
    #[test]
    fn disabled_target_rejects_the_entire_client_edit() {
        let view=json!({"nodes":[{"name":"off","enabled":false}]});
        let one=json!({"id":"a","address":"10.0.0.8","name":"A","enabled":true,"route":"DIRECT"});
        let bad=json!({"id":"b","address":"10.0.0.9","name":"B","enabled":true,"route":"CHANNEL-off"});
        let mut data=json!({});
        let batch=json!({"items":[{"key":"a","row":one},{"key":"b","row":bad}]});
        assert!(edit(&mut data,"client_change",&batch,&view).is_err());
        assert!(super::super::edit(&mut data,"upsert",&json!({"kind":"clients","row":bad}),&view).is_err());
        assert!(super::super::edit(&mut data,"replace",&json!({"kind":"clients","rows":[one,bad]}),&view).is_err());
        assert_eq!(data,json!({}));
        let mut route=args("route");
        route["route"]="CHANNEL-off".into();
        lease(&mut data,&route,&Value::Null,&live(false)).unwrap();
        assert!(crate::personal::validate_client_changes(&json!({}),&data,&view).is_err());
    }
    #[test]
    fn client_batch_rejects_duplicate_rows_without_partial_updates() {
        let mut data = json!({});
        let item = |id: &str, ip: &str| json!({"key":id,"row":{"id":id,"list":"lan","enabled":true,"route":"RULES","name":"client","address":ip}});
        let mut batch = json!({"items":[item("a","10.0.0.1"),item("b","10.0.0.1")]});
        assert!(edit(&mut data, "client_change", &batch, &Value::Null).is_err());
        assert_eq!(data, json!({}));
        batch["items"][1] = item("b", "10.0.0.2");
        edit(&mut data, "client_change", &batch, &Value::Null).unwrap();
        assert_eq!(data["clients"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn manual_host_conflicts_are_atomic_and_ranges_survive() {
        let mut data = json!({});
        lease(&mut data, &args("route"), &Value::Null, &live(false)).unwrap();
        let saved = data.clone();
        let mut action = json!({"key":"x","row":{"id":"x","name":"","address":"10.0.0.22/32","route":"RULES","enabled":true}});
        assert!(edit(&mut data, "client_change", &action, &Value::Null).is_err());
        assert_eq!(data, saved);
        action["row"]["address"] = "10.0.0.0/24".into();
        edit(&mut data, "client_change", &action, &Value::Null).unwrap();
    }
}
