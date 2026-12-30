//! Build named routing groups with isolated health checks. Resolve membership
//! from the post-VPN candidate, so a change of subscription can update groups.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    strategy: String,
    #[serde(default, rename = "hash-key")]
    hash_key: String,
    failure: String,
    members: Vec<String>,
    conditions: Conditions,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Conditions {
    include: Vec<String>,
    exclude: Vec<String>,
    enabled_only: bool,
    interval: u64,
    timeout: u64,
}
impl Conditions {
    fn accepts(&self, node: &Value) -> bool {
        if node["stale"] == true || self.enabled_only && node["enabled"] != true {
            return false;
        }
        let label = format!("{}\n{}", text(&node["name"]), text(&node["label"])).to_lowercase();
        let hits = |terms: &[String]| {
            terms
                .iter()
                .any(|s| label.contains(&s.trim().to_lowercase()))
        };
        (self.include.is_empty() || hits(&self.include)) && !hits(&self.exclude)
    }
}
fn check(raw: &Value, id: &str) -> Checked<Group> {
    let group: Group =
        serde_json::from_value(raw.clone()).map_err(|_| "Заполните настройки балансировщика")?;
    let c = &group.conditions;
    if group.name.trim().is_empty()
        || group.name.chars().count() > 64
        || group.name.chars().any(char::is_control)
        || (id == SHARED) != group.name.eq_ignore_ascii_case(SHARED)
    {
        return Err("Проверьте название балансировщика");
    }
    if id == SHARED && !matches!(group.failure.as_str(), "DIRECT" | "REJECT") {
        return Err("Проверьте резерв общего пула");
    }
    if !group.hash_key.is_empty()
        && (group.hash_key != "in-user"
            || !matches!(
                group.strategy.as_str(),
                "consistent-hashing" | "sticky-sessions"
            ))
    {
        return Err("Для hash-key выберите привязку по пользователю и стратегию с хешированием");
    }
    if !strategy::allowed(&group.strategy) {
        return Err("Проверьте стратегию");
    }
    if group.members.is_empty()
        || group.members.len() > 2048
        || group.members.iter().any(|s| {
            s.len() > 272 || !(s.starts_with("sub:") || s.starts_with("node:") || s == "enabled")
        })
    {
        return Err("Выберите соединение или подписку");
    }
    if !(10..=86400).contains(&c.interval)
        || !(1000..=60000).contains(&c.timeout)
        || c.timeout >= c.interval * 1000
    {
        return Err("Таймаут должен быть меньше интервала");
    }
    if [&c.include, &c.exclude].into_iter().any(|terms| {
        terms.join(",").chars().count() > 256
            || terms
                .iter()
                .any(|s| s.trim().is_empty() || s.chars().any(char::is_control))
    }) {
        return Err("Проверьте фильтры по имени");
    }
    Ok(group)
}

#[test]
fn explicit_hash_key_only_for_hashing_strategies() {
    let mut group = json!({"name":"Example","strategy":"consistent-hashing","hash-key":"in-user","members":["enabled"],"failure":"REJECT",
        "conditions":{"include":[],"exclude":[],"enabled_only":false,"interval":60,"timeout":5000}});
    assert!(check(&group, "test").is_ok());
    group["strategy"] = "round-robin".into();
    assert!(check(&group, "test").is_err());
    group["strategy"] = "sticky-sessions".into();
    group["hash-key"] = "unknown".into();
    assert!(check(&group, "test").is_err());
}

pub(super) fn chain<'a>(all: &'a Value, id: &'a str) -> Checked<(Vec<&'a str>, &'a str)> {
    let mut list = vec![id];
    let mut route = text(&all[id]["failure"]);
    while !matches!(route, "DIRECT" | "REJECT" | SHARED) {
        if list.contains(&route) {
            return Err("Обнаружен цикл резервирования");
        }
        if all.get(route).is_none() {
            return Err("Резервный балансировщик не найден");
        }
        list.push(route);
        route = text(&all[route]["failure"]);
    }
    if id == SHARED && route == SHARED {
        return Err("Обнаружен цикл резервирования");
    }
    Ok((list, route))
}

fn validate(all: &Value) -> Checked<()> {
    let mut names = BTreeSet::new();
    if pairs(all).count() > 64 {
        return Err("Допускается до 64 балансировщиков");
    }
    for (id, raw) in pairs(all) {
        if !key(id) || id != SHARED && !id.starts_with("BAL-") {
            return Err("Неизвестный балансировщик");
        }
        let group = check(raw, id)?;
        if !names.insert(group.name.trim().to_lowercase()) {
            return Err("Это имя уже используется");
        }
        chain(all, id)?;
    }
    Ok(())
}
pub(super) fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    let id = text(&args["key"]);
    match action {
        "save_balancer" => {
            let new = if id.is_empty() {
                new_id("BAL", args)
            } else {
                if id != SHARED && data["balancers"].get(id).is_none() {
                    return Err("Балансировщик уже удалён");
                }
                id.to_owned()
            };
            let row = check(&args["group"], &new)?;
            for member in &row.members {
                let known = member == "enabled"
                    || iter(&view["nodes"]).any(|n| {
                        member.strip_prefix("node:") == n["name"].as_str()
                            && member.starts_with("node:")
                    })
                    || iter(&view["subs"]).any(|s| member.strip_prefix("sub:") == Some(sub_id(s)));
                if !known && !iter(&data["balancers"][&new]["members"]).any(|k| k == member) {
                    return Err("Состав соединений изменился");
                }
            }
            data["balancers"][new] = args["group"].clone();
        }
        "delete_balancer" => {
            if id != SHARED
                && (iter(&view["rules"]).any(|rule| rule["target"] == id)
                    || view["settings"]["fallback"] == id
                    || pairs(&data["tasks"]).any(|(_, t)| {
                        iter(&t["steps"]).any(|s| {
                            s["inputs"]["route"] == id
                                || s["inputs"]["target_route"] == id
                                || iter(&s["inputs"]["routes"]).any(|v| v == id)
                        })
                    }))
            {
                return Err("Балансировщик используется в правилах или задачах");
            }
            data["balancers"]
                .as_object_mut()
                .and_then(|o| o.remove(id))
                .ok_or("Балансировщик не найден")?;
        }
        _ => return Err("Неизвестная операция балансировщика"),
    }
    validate(&data["balancers"])
}

fn group(name: &str, strategy: &str, members: Vec<String>, owner: &str, c: &Conditions) -> Value {
    let mut result = json!({"name":name,"proxies":members,"url":format!("{TEST}#{owner}"),"interval":c.interval,
        "timeout":c.timeout,"lazy":false,"expected-status":204});
    strategy::set_group_type(&mut result, strategy);
    result
}

fn unique<T: PartialEq>(out: &mut Vec<T>, item: T) {
    if !out.contains(&item) {
        out.push(item);
    }
}

pub(super) fn compile(data: &Value, cfg: &mut Value, view: &mut Value) -> Checked<Value> {
    let all = &data["balancers"];
    validate(all)?;
    let mut public = all.clone();
    let mut out = Vec::new();
    let mut targets = Vec::new();
    let mut primary = BTreeMap::new();
    let mut links = BTreeMap::new();
    let groups = cfg["proxy-groups"]
        .as_array()
        .ok_or("Нет групп маршрутизации")?;
    let channels: BTreeSet<_> = groups.iter().filter_map(|g| g["name"].as_str()).collect();
    let default = groups.iter().find(|g| g["name"] == SHARED);
    let mut shared_routes = Vec::new();
    if !all[SHARED].is_object() {
        let strategy = default
            .map(|g| first(&g["strategy"], &g["type"]))
            .unwrap_or("round-robin");
        // Independent profiles are attached after vpn::apply builds the initial
        // pool. Resolve membership against the final set of live channels.
        let mut names = Vec::new();
        let mut seen = BTreeSet::new();
        for node in iter(&view["nodes"]) {
            let route = node_route(node);
            if node["enabled"] == true
                && node["personal_only"] != true
                && node["stale"] != true
                && channels.contains(route.as_str())
                && seen.insert(route.clone())
            {
                shared_routes.push(route);
                names.push(&node["name"]);
            }
        }
        if shared_routes.is_empty() {
            shared_routes.push("REJECT".to_owned());
        }
        public[SHARED] = json!({"name":SHARED,"strategy":strategy,"members":["enabled"],"failure":"REJECT",
            "conditions":{"include":[],"exclude":[],"enabled_only":true,"interval":120,"timeout":5000},
            "effective":names,"default":true});
    }
    for (id, raw) in pairs(all) {
        let g = check(raw, id)?;
        let c = &g.conditions;
        let mut members = Vec::new();
        let mut effective = Vec::new();
        for src in &g.members {
            let sub = src.strip_prefix("sub:");
            let mut rows = Vec::new();
            for node in iter(&view["nodes"]) {
                let route = node_route(node);
                let name = text(&node["name"]);
                if !channels.contains(route.as_str())
                    || !c.accepts(node)
                    // VPN rendering marks both the active transport and independent
                    // channels as enabled. A dormant profile has no live transport.
                    || (node["profile"] == true || name.starts_with("profile-"))
                        && node["enabled"] != true
                {
                    continue;
                }
                let matched = src.strip_prefix("node:") == Some(name)
                    || (src == "enabled" || sub == Some(subscription(node)))
                        && node["personal_only"] != true
                        && node["enabled"] == true;
                if matched {
                    unique(&mut effective, name.to_string());
                    unique(&mut rows, route);
                }
            }
            if let Some(sub) = sub {
                if !rows.is_empty() {
                    let tag = format!("BAL-SUB-{}-{id}", hash(sub));
                    if !members.contains(&tag) {
                        out.push(group(&tag, "round-robin", rows, id, c));
                        members.push(tag);
                    }
                }
            } else {
                for route in rows {
                    unique(&mut members, route);
                }
            }
        }
        links.insert(id.as_str(), effective);
        if !members.is_empty() {
            let tag = format!("{id}-POOL");
            let mut pool = group(&tag, &g.strategy, members, id, c);
            if !g.hash_key.is_empty() {
                pool["hash-key"] = g.hash_key.into();
            }
            out.push(pool);
            primary.insert(id.as_str(), tag);
        }
    }

    for (id, raw) in pairs(all) {
        let g = check(raw, id)?;
        let (chain, terminal) = chain(all, id)?;
        let mut pools = Vec::new();
        let mut effective = Vec::new();
        for k in chain {
            if let Some(tag) = primary.get(k) {
                pools.push(tag.clone());
            }
            for member in links.get(k).into_iter().flatten() {
                unique(&mut effective, member.clone());
            }
        }
        if terminal == SHARED {
            // A custom shared pool may follow this group in the saved document.
            if let Some(shared) = links.get(SHARED) {
                for member in shared {
                    unique(&mut effective, member.clone());
                }
            } else {
                for node in iter(&public[SHARED]["effective"]) {
                    unique(&mut effective, text(node).to_owned());
                }
            }
        }
        public[id]["effective"] = json!(effective);
        // Keep the 0.7.3 wrapper semantics. If all checks fail, Mihomo
        // selects the first entry, which must be REJECT for fail-closed.
        if pools.is_empty() {
            out.push(json!({"name":id,"type":"select","proxies":[terminal]}));
        } else {
            if terminal == "REJECT" {
                pools.insert(0, terminal.into());
            } else {
                pools.push(terminal.into());
            }
            out.push(group(id, "fallback", pools, id, &g.conditions));
        }
        targets.push(json!({"value":id,"label":route_title(id,&g.name)}));
    }
    if !all[SHARED].is_object() && default.is_some() {
        targets.push(json!({"value":SHARED,"label":SHARED_LABEL}));
    }
    let mut seen = BTreeSet::new();
    for row in &out {
        let name = text(&row["name"]);
        if (channels.contains(name) && name != SHARED) || !seen.insert(name) {
            return Err("Имя группы уже занято");
        }
    }
    let groups = cfg["proxy-groups"]
        .as_array_mut()
        .ok_or("Нет групп маршрутизации")?;
    if all[SHARED].is_object() {
        groups.retain(|g| g["name"] != SHARED);
    } else if let Some(shared) = groups.iter_mut().find(|g| g["name"] == SHARED) {
        shared["proxies"] = shared_routes.into();
    }
    for g in groups.iter_mut().filter(|g| g["name"] == "SELECTOR") {
        let options = g["proxies"].as_array_mut().ok_or("Нет списка маршрутов")?;
        for route in &targets {
            unique(options, route["value"].clone());
        }
    }
    groups.extend(out);
    if view["extra_targets"].is_null() {
        view["extra_targets"] = json!([]);
    }
    view["extra_targets"]
        .as_array_mut()
        .ok_or("Нет списка маршрутов")?
        .extend(targets);
    Ok(public)
}
