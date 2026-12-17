//! Inspect references on the server and repeat the same walk against the
//! candidate at save time. Only structured outbound fields can be changed.
use super::*;

struct Plan {
    removed: BTreeMap<String, String>,
    references: BTreeSet<String>,
    blocked: BTreeSet<String>,
    destination: String,
    affected: BTreeSet<String>,
}

impl Plan {
    fn reference(&mut self, route: &str, label: &str) -> bool {
        let Some(node) = self.removed.get(route) else {
            return false;
        };
        self.references.insert(format!("{node} → {label}"));
        true
    }
    fn field(&mut self, row: &mut Value, key: &str, label: &str) -> bool {
        if !self.reference(s(&row[key]), label) {
            return false;
        }
        if !self.destination.is_empty() {
            row[key] = json!(self.destination);
        }
        true
    }
    fn rows(&mut self, rows: &mut Value, key: &str, title: &str) -> bool {
        let mut matched = false;
        for (i, row) in rows.as_array_mut().into_iter().flatten().enumerate() {
            let name = ["name", "network", "address"]
                .iter()
                .map(|k| s(&row[*k]))
                .find(|n| !n.is_empty())
                .unwrap_or("");
            let off = if row["enabled"] == false {
                " (выключено)"
            } else {
                ""
            };
            let label = format!("{title} {} · {name}{off}", i + 1);
            matched |= self.field(row, key, label.trim_end_matches(" · "));
        }
        matched
    }
    fn scenario(&mut self, key: &str, item: &mut Value, view: &Value) {
        if !item.is_object() {
            return;
        }
        let title = list(&view["scenarios"])
            .iter()
            .find(|r| r["id"] == key)
            .map(|r| s(&r["name"]))
            .unwrap_or(key);
        let label = format!("Сценарий «{title}»");
        let mut found = self.field(item, "fallback", &label);
        for (path, field, kind) in [
            ("/rules", "target", "правило"),
            ("/dns_groups", "route", "DNS"),
            ("/legacy/document/rules", "target", "правило"),
            ("/legacy/document/dns_groups", "route", "DNS"),
            ("/legacy/document/profile/dns/groups", "route", "DNS"),
        ] {
            if let Some(rows) = item.pointer_mut(path) {
                found |= self.rows(rows, field, &format!("{label} · {kind}"));
            }
        }
        for path in ["/legacy/document", "/legacy/document/profile"] {
            if let Some(doc) = item.pointer_mut(path) {
                found |= self.field(doc, "fallback", &label);
            }
        }
        // The serialized rule list mirrors the enabled rows of the visual
        // document. Do not match values inside domains, regexes or comments.
        let legacy = item["legacy"].is_object();
        for row in item
            .get_mut("routing")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let Ok((expr, target, no_resolve)) = crate::scenario::pieces(s(row)) else {
                continue;
            };
            if !self.removed.contains_key(target) {
                continue;
            }
            if !legacy || !found {
                self.reference(target, &label);
            }
            found = true;
            if !self.destination.is_empty() {
                *row = format!(
                    "{expr},{}{}",
                    self.destination,
                    if no_resolve { ",no-resolve" } else { "" }
                )
                .into();
            }
        }
        if found {
            self.affected.insert(key.to_owned());
        }
    }
    fn locked(&mut self, modules: &Value, sid: &str) {
        let refers = |v: &Value| {
            self.removed.contains_key(s(v))
                || self.removed.contains_key(&format!("CHANNEL-{}", s(v)))
        };
        let subscription = |v: &Value| !sid.is_empty() && v == sid;
        for task in modules["automation"]["tasks"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            if task["enabled"] != true {
                continue;
            }
            for (i, step) in list(&task["steps"]).iter().enumerate() {
                let p = &step["inputs"];
                if ["channel", "route", "target_route"]
                    .iter()
                    .any(|k| refers(&p[*k]))
                    || ["channels", "routes"]
                        .iter()
                        .any(|k| list(&p[*k]).iter().any(refers))
                    || list(&step["conditions"])
                        .iter()
                        .any(|c| refers(&c["reference"]["channel"]))
                    || ["subscription", "source_subscription", "target_subscription"]
                        .iter()
                        .any(|k| subscription(&p[*k]))
                    || list(&p["subscriptions"]).iter().any(subscription)
                {
                    self.blocked.insert(format!(
                        "Планировщик · {} · шаг {}",
                        s(&task["name"]),
                        i + 1
                    ));
                }
            }
        }
        for g in modules["automation"]["balancers"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            if list(&g["members"]).iter().map(s).any(|m| {
                m.strip_prefix("node:")
                    .is_some_and(|n| self.removed.contains_key(&format!("CHANNEL-{n}")))
                    || !sid.is_empty() && m.strip_prefix("sub:") == Some(sid)
            }) {
                self.blocked
                    .insert(format!("Балансировка · {}", s(&g["name"])));
            }
        }
        for (name, row) in modules["geo"].as_object().into_iter().flatten() {
            if self.removed.contains_key(s(&row["target"]))
                || self.removed.contains_key(s(&row["route"]))
            {
                self.blocked.insert(format!("GeoDAT · {name}"));
            }
        }
    }
    fn walk(&mut self, modules: &mut Value, settings: &mut Value, view: &Value, sid: &str) {
        self.locked(modules, sid);
        let main = if modules["main_channel"].is_string() {
            &modules["main_channel"]
        } else {
            &view["preferred"]
        };
        if self.reference(s(main), "Основной маршрут") && !self.destination.is_empty()
        {
            modules["main_channel"] = json!(self.destination);
        }
        if let Some(network) = modules.get_mut("network") {
            for item in list(&network["clients"]) {
                if let Ok((id, channel)) = crate::personal::parse(s(&item["route"])) {
                    let profile = list(&view["scenarios"]).iter().find(|r| r["id"] == id
                        && r["builtin"] != true && s(&r["kind"]).is_empty()).map(|r| s(&r["profile"]));
                    if channel.is_some_and(|c| self.removed.contains_key(c))
                        || profile.is_some_and(|p| self.removed.contains_key(&format!("CHANNEL-{p}"))) {
                        self.blocked.insert(format!("Персональный сценарий клиента {}",s(&item["address"])));
                    }
                }
            }
            for (key, field, title) in [
                ("clients", "route", "Клиент"),
                ("routes", "target", "Маршрут"),
                ("rules", "target", "Правило"),
                ("groups", "route", "Группа DNS"),
            ] {
                if let Some(rows) = network.get_mut(key) {
                    self.rows(rows, field, title);
                }
            }
        }
        for (key, item) in modules
            .pointer_mut("/library/entries")
            .and_then(Value::as_object_mut)
            .into_iter()
            .flatten()
        {
            if let Some(v) = item.get_mut("settings") {
                self.scenario(key, v, view);
            }
        }
        for (key, item) in settings.as_object_mut().into_iter().flatten() {
            self.scenario(key, item, view);
        }
    }
    fn choices(&self, view: &Value) -> Vec<Value> {
        let remains =
            |node: &Value| !self.removed.contains_key(s(&node["channel"])) && node["stale"] != true;
        let nodes = list(&view["nodes"]);
        list(&view["targets"])
            .iter()
            .filter(|item| {
                let key = s(&item["value"]);
                if !list(&view["channels"]).iter().any(|x| x == key)
                    || self.removed.contains_key(key)
                {
                    return false;
                }
                if key == "LOADBALANCE" {
                    return nodes.iter().any(|n| n["enabled"] == true && remains(n));
                }
                if key.starts_with("BAL-") {
                    return list(&view["automation"]["balancers"][key]["effective"])
                        .iter()
                        .any(|name| nodes.iter().any(|n| n["name"] == *name && remains(n)));
                }
                key.starts_with("CHANNEL-")
                    && nodes
                        .iter()
                        .any(|n| n["profile"] != true && n["channel"] == key && remains(n))
            })
            .map(|i| json!({"value":i["value"],"label":i["label"]}))
            .collect()
    }
}

// modules and overrides are private working copies. A failed operation is never
// published. The same revision guard as every other draft edit applies.
pub(crate) fn prepare(
    modules: &mut Value,
    overrides: &mut Value,
    base: &Value,
    view: &Value,
    args: &Value,
    edit: bool,
) -> Checked<Value> {
    let sid = s(&args["subscription"]);
    let mut names: BTreeSet<_> = list(&args["names"]).iter().map(s).collect();
    if sid.is_empty() == names.is_empty() || names.contains("") {
        return Err("Выберите соединения или одну подписку");
    }
    if !sid.is_empty() && !list(&view["subs"]).iter().any(|r| r["id"] == sid) {
        return Err(SUB_MISSING);
    }
    let mut removed = BTreeMap::new();
    let mut retained = 0;
    for n in list(&view["nodes"]) {
        let name = s(&n["name"]);
        if if sid.is_empty() {
            !names.remove(name)
        } else {
            n["subscription_id"] != sid
        } {
            continue;
        }
        if n["profile"] == true || name.starts_with("profile-") {
            if sid.is_empty() {
                return Err(PROFILE_ERR);
            }
            retained += 1;
            continue;
        }
        let label = s(&n["label"]);
        removed.insert(
            format!("CHANNEL-{name}"),
            if label.is_empty() { name } else { label }.to_owned(),
        );
    }
    if !names.is_empty() {
        return Err(NOT_FOUND);
    }
    let mut plan = Plan {
        removed,
        references: BTreeSet::new(),
        blocked: BTreeSet::new(),
        affected: BTreeSet::new(),
        destination: if edit {
            s(&args["destination"]).to_owned()
        } else {
            String::new()
        },
    };
    plan.walk(modules, overrides, view, sid);
    if view["pending"] == true {
        // A staged change may have removed a reference which is still
        // present in the running configuration. Check both versions.
        plan.destination.clear();
        plan.walk(
            &mut base["modules"].clone(),
            &mut base["overrides"].clone(),
            &base["view"],
            sid,
        );
        if !plan.references.is_empty() || !plan.affected.is_empty() {
            plan.blocked
                .insert("Сначала примените или отмените текущий черновик".to_string());
        }
    }
    let choices = plan.choices(view);
    if !edit {
        return Ok(
            json!({"references":plan.references,"blocked":plan.blocked,"choices":choices,"count":plan.removed.len(),"retained":retained}),
        );
    }
    if !plan.blocked.is_empty() {
        return Err(
            "Сначала измените привязки в указанных разделах или завершите текущий черновик",
        );
    }
    if !plan.references.is_empty() || !plan.affected.is_empty() {
        if !choices.iter().any(|c| c["value"] == plan.destination) {
            return Err("Выберите доступный маршрут для переноса привязок");
        }
    } else if !s(&args["destination"]).is_empty() {
        return Err("Привязки изменились. Повторите удаление");
    }
    Ok(json!(plan.affected))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn view() -> Value {
        json!({"active":"p","subs":[{"id":"s"}],"preferred":"CHANNEL-old","pending":false,
          "nodes":[{"name":"old","channel":"CHANNEL-old","label":"A","subscription_id":"s"},{"name":"new","channel":"CHANNEL-new","enabled":true},
                   {"name":"profile-main","profile":true,"subscription_id":"s","channel":"CHANNEL-profile-main"}],
          "channels":["CHANNEL-old","CHANNEL-new","LOADBALANCE","DIRECT","CHANNEL-profile-main","BAL-empty"],
          "targets":[{"value":"CHANNEL-old"},{"value":"CHANNEL-new"},{"value":"LOADBALANCE"},{"value":"DIRECT"},{"value":"CHANNEL-profile-main"},{"value":"BAL-empty"}],
          "scenarios":[{"id":"p","name":"One"},{"id":"other","name":"Two"}]})
    }
    #[test]
    fn preview_and_transfer_only_route_fields() {
        let mut m = json!({"network":{"clients":[{"name":"old","route":"CHANNEL-old"}],
            "groups":[{"enabled":false,"route":"CHANNEL-old"}],
            "rules":[{"name":"CHANNEL-old","target":"CHANNEL-old"}],"routes":[{"target":"CHANNEL-old"}]},
            "library":{"entries":{"p":{"settings":{"fallback":"CHANNEL-old"}}}}});
        let mut overrides = json!({"other":{"rules":[{"target":"CHANNEL-old"}],"routing":["IP-CIDR,1.1.1.1/32,CHANNEL-old,no-resolve","DOMAIN,CHANNEL-old,DIRECT","MATCH,CHANNEL-old"],
              "legacy":{"document":{"rules":[{"target":"CHANNEL-old","enabled":false}],"profile":{"fallback":"CHANNEL-old","dns":{"groups":[{"route":"CHANNEL-old"}]}}}},
              "dns_groups":[{"route":"CHANNEL-old"}]}});
        let before = (m.clone(), overrides.clone());
        let mut args = json!({"subscription":"s"});
        let preview = prepare(&mut m, &mut overrides, &Value::Null, &view(), &args, false).unwrap();
        assert_eq!(preview["retained"], 1);
        assert_eq!(preview["count"], 1);
        assert_eq!(list(&preview["choices"]).len(), 2);
        assert!(preview.to_string().contains("выключено"));
        assert_eq!(before, (m.clone(), overrides.clone()));
        args["destination"] = "CHANNEL-new".into();
        let touched = prepare(&mut m, &mut overrides, &Value::Null, &view(), &args, true).unwrap();
        assert_eq!(touched, json!(["other", "p"]));
        for key in [
            "/network/clients/0/route",
            "/network/groups/0/route",
            "/network/rules/0/target",
            "/network/routes/0/target",
            "/library/entries/p/settings/fallback",
            "/main_channel",
        ] {
            assert_eq!(m.pointer(key).unwrap(), "CHANNEL-new");
        }
        assert_eq!(m["network"]["rules"][0]["name"], "CHANNEL-old");
        let p = &overrides["other"];
        assert_eq!(
            p["routing"],
            json!([
                "IP-CIDR,1.1.1.1/32,CHANNEL-new,no-resolve",
                "DOMAIN,CHANNEL-old,DIRECT",
                "MATCH,CHANNEL-new"
            ])
        );
        assert_eq!(
            p["legacy"]["document"]["profile"]["dns"]["groups"][0]["route"],
            "CHANNEL-new"
        );
        assert_eq!(p["legacy"]["document"]["rules"][0]["target"], "CHANNEL-new");
        assert_eq!(p["legacy"]["document"]["rules"][0]["enabled"], false);
        assert_eq!(p["rules"][0]["target"], "CHANNEL-new");
        assert_eq!(p["dns_groups"][0]["route"], "CHANNEL-new");
    }
    #[test]
    fn transfer_rechecks_selection_owners_and_pending_state() {
        let mut a = json!({"names":["old"]});
        for dest in [
            "",
            "CHANNEL-old",
            "DIRECT",
            "BAL-empty",
            "CHANNEL-profile-main",
            "CHANNEL-missing",
        ] {
            a["destination"] = dest.into();
            assert!(prepare(
                &mut json!({}),
                &mut json!({}),
                &Value::Null,
                &view(),
                &a,
                true
            )
            .is_err());
        }
        a["destination"] = "CHANNEL-new".into();
        let mut v = view();
        v["pending"] = true.into();
        assert!(prepare(&mut json!({}), &mut json!({}), &Value::Null, &v, &a, true).is_err());
        for mut m in [
            json!({"automation":{"tasks":{"x":{"name":"T","enabled":true,"steps":[{"inputs":{"channels":["old"]}}]}}}}),
            json!({"automation":{"balancers":{"x":{"members":["node:old"]}}}}),
            json!({"geo":{"g":{"target":"CHANNEL-old"}}}),
        ] {
            let report = prepare(&mut m, &mut json!({}), &Value::Null, &view(), &a, false).unwrap();
            assert_eq!(list(&report["blocked"]).len(), 1);
            assert!(prepare(&mut m, &mut json!({}), &Value::Null, &view(), &a, true).is_err());
        }
        for args in [
            json!({"subscription":"s","names":["new"]}),
            json!({"names":["profile-main"]}),
            json!({"names":["gone"]}),
        ] {
            assert!(prepare(
                &mut json!({}),
                &mut json!({}),
                &Value::Null,
                &view(),
                &args,
                false
            )
            .is_err());
        }
    }
}
