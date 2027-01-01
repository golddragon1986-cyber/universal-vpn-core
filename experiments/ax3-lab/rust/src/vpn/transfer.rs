//! Inspect references on the server and repeat the same walk against the
//! candidate at save time. Only structured outbound fields can be changed.
use super::*;

struct Plan {
    removed: BTreeMap<String, String>,
    scenarios: BTreeSet<String>,
    references: BTreeSet<String>,
    blocked: BTreeSet<String>,
    destination: String,
    affected: BTreeSet<String>,
    reassigns_clients: bool,
}

impl Plan {
    fn owns(&self, id: &Value) -> bool {
        self.scenarios.contains(s(id))
    }

    fn cleanup(&self, modules: &mut Value, overrides: &mut Value) {
        if let Some(map) = overrides.as_object_mut() {
            map.retain(|id, _| !self.scenarios.contains(id));
        }
        let Some(automation) = modules.get_mut("automation") else { return };
        for key in ["profiles", "profile_strategies"] {
            if let Some(map) = automation.get_mut(key).and_then(Value::as_object_mut) {
                map.retain(|id, _| !self.scenarios.contains(id));
            }
        }
        if let Some(map) = automation.get_mut("tasks").and_then(Value::as_object_mut) {
            map.retain(|_, task| !self.owns(&task["owner_scenario"]));
        }
        if let Some(map) = automation.get_mut("balancers").and_then(Value::as_object_mut) {
            map.retain(|key, _| !self.removed.contains_key(key));
        }
    }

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
            if self.owns(&task["owner_scenario"]) {
                continue;
            }
            for (i, step) in list(&task["steps"]).iter().enumerate() {
                let p = &step["inputs"];
                if self.owns(&p["scenario"])
                    || list(&p["sources"]).iter().filter_map(|v| s(v).strip_prefix("node:"))
                        .any(|name| self.removed.contains_key(&format!("CHANNEL-{name}")))
                    || ["channel", "route", "target_route", "profile"]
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
        for (key, g) in modules["automation"]["balancers"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if self.removed.contains_key(key) {
                continue;
            }
            if self.removed.contains_key(s(&g["failure"])) || list(&g["members"]).iter().map(s).any(|m| {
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
                    if self.scenarios.contains(id)
                        || channel.is_some_and(|c| self.removed.contains_key(c))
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
                    if self.rows(rows, field, title) && key=="clients" {
                        self.reassigns_clients=true;
                    }
                }
            }
        }
        for (key, item) in modules
            .pointer_mut("/library/entries")
            .and_then(Value::as_object_mut)
            .into_iter()
            .flatten()
        {
            if self.owns(&item["source"]) {
                self.blocked.insert(format!("Сценарий «{}»", s(&item["name"])));
            }
            if let Some(v) = item.get_mut("settings") {
                self.scenario(key, v, view);
            }
        }
        for (key, item) in settings.as_object_mut().into_iter().flatten() {
            if !self.scenarios.contains(key) {
                self.scenario(key, item, view);
            }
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
                        .any(|n| n["profile"] != true && n["channel"] == key && remains(n)
                            && (!self.reassigns_clients || n["enabled"]==true))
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
    let mut profiles = BTreeSet::new();
    let mut balancers = 0;
    let mut blocked = BTreeSet::new();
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
            if sid.is_empty() && (!s(&n["subscription_id"]).is_empty() || n["dynamic"] != true) {
                return Err(PROFILE_ERR);
            }
            profiles.insert(name);
            if n["is_balanced"] == true {
                balancers += 1;
            }
            if n["active_profile"] == true || view["active_profile"] == name {
                blocked.insert("Сначала переключите активный профиль".to_owned());
            }
            if n["assigned"] == true {
                blocked.insert("Сначала измените назначения клиентов".to_owned());
            }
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
    let count = removed.len() - profiles.len();
    // Built-ins and user copies can borrow a transport. Only the provider's
    // own scenario belongs to the deleted profile.
    let scenarios: BTreeSet<String> = list(&view["scenarios"]).iter()
        .filter(|r| r["custom"] != true && r["builtin"] != true
            && profiles.contains(s(&r["profile"])) && !s(&r["id"]).is_empty())
        .map(|r| s(&r["id"]).to_owned()).collect();
    if [&view["active"], &base["id"], &base["planned"]]
        .iter().any(|id| scenarios.contains(s(id))) {
        blocked.insert("Сначала выберите другой сценарий".to_owned());
    }
    if scenarios.iter().any(|id| base["staged_overrides"].get(id).is_some()) {
        blocked.insert("Сначала примените или отмените текущий черновик".to_owned());
    }
    // Only named groups whose entire chain belongs to this subscription
    // have an owner in the compiled view. Never remove the shared pool.
    for (key, group) in view["automation"]["balancers"].as_object().into_iter().flatten() {
        if !sid.is_empty() && key.starts_with("BAL-") && group["subscription_id"] == sid {
            removed.insert(key.clone(),s(&group["name"]).to_owned());
            balancers += 1;
        }
    }
    let mut plan = Plan {
        removed,
        scenarios,
        references: BTreeSet::new(),
        blocked,
        affected: BTreeSet::new(),
        reassigns_clients: false,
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
        let tasks = modules["automation"]["tasks"].as_object().into_iter().flatten()
            .filter(|(_, task)| plan.owns(&task["owner_scenario"])).count();
        return Ok(
            json!({"references":plan.references,"blocked":plan.blocked,"choices":choices,
                   "count":count,"scenarios":plan.scenarios.len(),"balancers":balancers,"tasks":tasks}),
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
    plan.cleanup(modules, overrides);
    Ok(json!({"affected":plan.affected,"deleted_scenarios":plan.scenarios}))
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
          "scenarios":[{"id":"p","name":"One"},{"id":"other","name":"Two"},{"id":"provider","profile":"profile-main"}]})
    }
    #[test]
    fn disabled_node_is_not_a_client_transfer_destination() {
        let mut v=view();
        v["nodes"][1]["enabled"]=false.into();
        let mut modules=json!({"network":{"clients":[{"route":"CHANNEL-old","enabled":true}]}});
        let mut overrides=json!({});
        let args=json!({"subscription":"s","destination":"CHANNEL-new"});
        let preview=prepare(&mut modules,&mut overrides,&Value::Null,&v,&args,false).unwrap();
        assert!(!list(&preview["choices"]).iter().any(|r|r["value"]=="CHANNEL-new"));
        assert!(prepare(&mut modules,&mut overrides,&Value::Null,&v,&args,true).is_err());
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
        assert_eq!(preview["scenarios"], 1);
        assert_eq!(preview["count"], 1);
        assert_eq!(list(&preview["choices"]).len(), 2);
        assert!(preview.to_string().contains("выключено"));
        assert_eq!(before, (m.clone(), overrides.clone()));
        args["destination"] = "CHANNEL-new".into();
        let touched = prepare(&mut m, &mut overrides, &Value::Null, &view(), &args, true).unwrap();
        assert_eq!(touched["affected"], json!(["other", "p"]));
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
    fn subscription_delete_removes_only_owned_scenarios_and_groups() {
        let mut v = view();
        v["nodes"][2]["is_balanced"] = true.into();
        v["nodes"][2]["label"] = "Same".into();
        v["nodes"].as_array_mut().unwrap().push(json!({
            "profile":true,"name":"profile-other","subscription_id":"other","label":"Same"
        }));
        v["scenarios"].as_array_mut().unwrap().extend([
            json!({"id":"builtin","builtin":true,"profile":"profile-main"}),
            json!({"id":"sibling","profile":"profile-other","name":"Same"}),
        ]);
        v["automation"]["balancers"] = json!({
            "LOADBALANCE":{"name":"Shared"},
            "BAL-sub":{"name":"Private","subscription_id":"s"},
            "BAL-sibling":{"name":"Sibling","subscription_id":"other"}
        });
        let mut modules = json!({"automation":{
            "tasks":{"keep":{"owner_scenario":"sibling"},"remove":{"owner_scenario":"provider"}},
            "profiles":{"provider":{},"sibling":{},"builtin":{}},
            "profile_strategies":{"provider":"fallback","sibling":"fallback"},
            "balancers":{"BAL-sub":{"members":["sub:s"]},"BAL-sibling":{"members":["sub:other"]}}
        }});
        let mut settings = json!({"provider":{"fallback":"CHANNEL-old"},"sibling":{"fallback":"DIRECT"}});
        let before = (modules.clone(),settings.clone());
        let args = json!({"subscription":"s","destination":"CHANNEL-new"});
        let report = prepare(&mut modules,&mut settings,&Value::Null,&v,&args,false).unwrap();
        assert_eq!(report["count"],1);
        assert_eq!(report["scenarios"],1);
        assert_eq!(report["balancers"],2);
        assert_eq!(report["tasks"],1);
        assert_eq!(report["blocked"],json!([]));
        assert_eq!(report["references"].as_array().unwrap().len(),1);
        assert_eq!((modules.clone(),settings.clone()),before);
        let change = prepare(&mut modules,&mut settings,&Value::Null,&v,&args,true).unwrap();
        assert_eq!(change["deleted_scenarios"],json!(["provider"]));
        let auto = &modules["automation"];
        assert_eq!(auto["profiles"],json!({"sibling":{},"builtin":{}}));
        assert_eq!(auto["profile_strategies"],json!({"sibling":"fallback"}));
        assert_eq!(auto["tasks"],json!({"keep":{"owner_scenario":"sibling"}}));
        assert_eq!(auto["balancers"],json!({"BAL-sibling":{"members":["sub:other"]}}));
        assert_eq!(settings,json!({"sibling":{"fallback":"DIRECT"}}));
        assert_eq!(modules["main_channel"],"CHANNEL-new");
    }

    #[test]
    fn detached_profile_by_id_is_guarded_on_preview_and_commit() {
        let mut v=view();
        v["nodes"][2]["dynamic"]=true.into();
        let args=json!({"names":["profile-main"]});
        assert!(prepare(&mut json!({}),&mut json!({}),&Value::Null,&v,&args,false).is_err());
        v["nodes"][2]["subscription_id"]="".into();
        let mut db=json!({"subscriptions":{},"nodes":[
          {"proxy":{"name":"profile-main"},"subscription":null,"dynamic":{"id":"provider"}},
          {"proxy":{"name":"profile-other"},"subscription":"other","dynamic":{"id":"sibling"}}
        ]});
        assert_eq!(prepare(&mut json!({}),&mut json!({}),&Value::Null,&v,&args,false).unwrap()["scenarios"],1);
        change_selection(&mut db,&args,true).unwrap();
        assert_eq!(db["nodes"].as_array().unwrap().len(),1);
        assert_eq!(db["nodes"][0]["proxy"]["name"],"profile-other");
        for mut m in [
            json!({"library":{"entries":{"copy":{"source":"provider","name":"Custom"}}}}),
            json!({"automation":{"tasks":{"outside":{"steps":[{"inputs":{"scenario":"provider"}}]}}}}),
            json!({"automation":{"balancers":{"BAL-mixed":{"members":["node:profile-main","sub:other"]}}}}),
        ] {
            let report=prepare(&mut m,&mut json!({}),&Value::Null,&v,&args,false).unwrap();
            assert!(!list(&report["blocked"]).is_empty());
            assert!(prepare(&mut m,&mut json!({}),&Value::Null,&v,&args,true).is_err());
        }
        v["active"]="provider".into();
        assert!(prepare(&mut json!({}),&mut json!({}),&Value::Null,&v,&args,true).is_err());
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
