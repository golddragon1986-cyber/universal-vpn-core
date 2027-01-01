//! Network edits are data in the shared draft. No RouterOS mutations or shell calls.
//! Compile against a fresh scenario on each preview, apply and boot.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

mod client_dns;
mod client_edits;
mod dns;
pub(crate) use dns::{dns_scope, domain as local_domain, remove_inherited};
mod domain;
pub(crate) use domain::search as domain_page;
mod policy;
pub(crate) use policy::{assigned_ids, client_table, router_clients, rule_exports, scenario_sources};
mod probe;
pub(crate) use probe::guard_dns_test;
mod routes;
pub(crate) use routes::provider_ipv4;

type Checked<T> = Result<T, &'static str>;
const KINDS: [&str; 7] = [
    "clients", "routes", "rules", "groups", "hosts", "zones", "dhcp",
];

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Network {
    clients: Vec<policy::Client>,
    routes: Vec<policy::Route>,
    rules: Vec<policy::Rule>,
    #[serde(skip)]
    participants: std::collections::BTreeMap<String, Vec<String>>,
    groups: Vec<dns::Group>,
    // Number of local groups above the read-only RouterOS row. Its addresses
    // are live data, never part of a draft, backup or serial listener index.
    router_dns_position: usize,
    // Derived only from the selected scenario. Never accept these from the
    // shared network editor or serialize them into a shared network draft.
    #[serde(skip)]
    scenario_serial: Vec<(u16, Vec<dns::Endpoint>)>,
    hosts: Vec<dns::Host>,
    zones: Vec<dns::Zone>,
    dhcp: Vec<crate::router::Dhcp>,
    captured: Vec<crate::router::Captured>,
    #[serde(skip_serializing)]
    domains: Option<domain::Domains>,
}

fn read(data: &Value) -> Checked<Network> {
    if data.is_null() {
        return Ok(Network::default());
    }
    let mut network = Network::deserialize(data)
        .map_err(|_| "Проверьте поля и типы значений сетевых настроек")?;
    if network.router_dns_position > network.groups.len() {
        return Err("Проверьте порядок DNS-групп");
    }
    for (kind, max) in [
        ("clients", 512),
        ("routes", 4096),
        ("rules", 512),
        ("groups", 200),
        ("hosts", 1024),
        ("zones", 256),
        ("dhcp", 64),
        ("captured", 512),
    ] {
        let Some(rows) = data.get(kind).and_then(Value::as_array) else {
            continue;
        };
        if rows.len() > max {
            return Err("Слишком много записей в сетевой таблице");
        }
        let mut ids = BTreeSet::new();
        for row in rows {
            let id = row["id"].as_str().ok_or("Нет идентификатора записи")?;
            if !(1..=80).contains(&id.len())
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                || !ids.insert(id)
            {
                return Err("Идентификаторы записей должны быть уникальными");
            }
            if let Some(name) = row.get("name").and_then(Value::as_str) {
                if name.chars().count() > (if kind == "zones" { 253 } else { 100 })
                    || name.chars().any(char::is_control)
                    || (matches!(kind, "rules" | "groups") && name.trim().is_empty())
                {
                    return Err("Проверьте название записи, до 100 символов");
                }
            }
        }
    }
    policy::index_members(&mut network)?;
    // Validate the combined limit, duplicates and reserved destinations in
    // the draft, without contacting RouterOS or changing legacy route edits.
    if data["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|r| r["enabled"] == true && r["export"] == true)
    {
        crate::router::exports(data)?;
    }
    crate::router::validate(&network.dhcp)?;
    crate::router::validate_captured(&network.captured)?;
    Ok(network)
}

pub(crate) fn applied_policies(data:&Value)->Checked<Vec<(u32,u32,String)>> {
    policy::client_policies(&read(data)?)
}

pub(crate) use policy::source_contains;

pub(crate) fn same_settings(left: &Value, right: &Value) -> bool {
    // Network omits the private domain list when serializing for display.
    if left.get("domains") != right.get("domains") {
        return false;
    }
    let normalized = |v: &Value| read(v).ok().and_then(|n| serde_json::to_value(n).ok());
    matches!((normalized(left),normalized(right)),(Some(a),Some(b)) if a==b)
}

// A selective preset can still require live verification of Telegram routes.
// In that case the compiler's provisional capture flag is deliberately true.
pub(crate) fn selective_dns(view: &Value) -> bool {
    let net = &view["network"];
    view["settings"]["mode"] == "fake-ip"
        && (net["scenario_capture"] == false || net["check_ipv4"].is_array())
}

fn default_rule_dns(row: &mut Value, view: &Value) {
    if row.get("dns_answer").is_some() || !selective_dns(view)
        || row["members"].as_array().is_some_and(|ids| !ids.iter().any(|id| id == "*")) {
        return;
    }
    let dest = match row["target"].as_str() {
        Some("SELECTOR") => view["preferred"].as_str(),
        other => other,
    };
    if matches!(dest, None | Some("" | "DIRECT" | "REJECT" | "TRANSIT" | "PASS" | "BYPASS")) {
        return;
    }
    if policy::has_domain_destination(&row["condition"], &view["network"]["domain_providers"]) {
        row["dns_answer"] = "fake-ip".into();
    }
}

pub fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    if matches!(action, "client_change" | "client_lease") {
        return client_edits::edit(data, action, args, view);
    }
    if let Some(op) = action.strip_prefix("domain_") {
        return domain::edit(data, op, args);
    }
    let kind = args["kind"]
        .as_str()
        .filter(|v| KINDS.contains(v))
        .ok_or("Нет такой сетевой таблицы")?;
    let mut next = if data.is_null() {
        json!({})
    } else {
        data.clone()
    };
    if !next.is_object() {
        return Err("Некорректный черновик сети");
    }
    if next[kind].is_null() {
        next[kind] = json!([]);
    }
    let mut router_pos = next["router_dns_position"].as_u64().unwrap_or(0) as usize;
    let rows = next[kind].as_array_mut().ok_or("Неверная таблица сети")?;
    let key = if action == "upsert" {
        &args["row"]["id"]
    } else {
        &args["key"]
    };
    let position = rows.iter().position(|row| row["id"] == *key);
    match action {
        "upsert" => match position {
            Some(i) => rows[i] = args["row"].clone(),
            None => rows.push(args["row"].clone()),
        },
        "replace" => {
            *rows = args["rows"]
                .as_array()
                .ok_or("Требуется список записей")?
                .clone();
            if kind == "groups" && router_pos != 0 {
                // A new group must never acquire priority from a deleted row.
                let above: BTreeSet<_> = data["groups"].as_array().into_iter().flatten()
                    .take(router_pos).filter_map(|r| r["id"].as_str()).collect();
                router_pos = rows.iter().take_while(|r| {
                    r["id"].as_str().is_some_and(|id| above.contains(id))
                }).count();
            }
        }
        "reset" if kind == "routes" => routes::restore(rows, key, view)?,
        "remove" | "toggle" | "up" | "down" => {
            let i = position.ok_or("Запись изменилась, обновите таблицу")?;
            match action {
                "remove" => {
                    rows.remove(i);
                    if kind == "groups" && i < router_pos {
                        router_pos -= 1;
                    }
                }
                "toggle" => {
                    rows[i]["enabled"] = (!rows[i]["enabled"].as_bool().unwrap_or(false)).into()
                }
                "up" if kind == "groups" && i == router_pos => router_pos += 1,
                "down" if kind == "groups" && i + 1 == router_pos => router_pos -= 1,
                "up" if i > 0 => rows.swap(i, i - 1),
                "down" if i + 1 < rows.len() => rows.swap(i, i + 1),
                _ => return Err("Нет соседней записи"),
            }
        }
        _ => return Err("Неизвестная операция с таблицей"),
    }
    if kind == "rules" && matches!(action, "upsert" | "replace") && args["inherit_dns"] != true {
        let prior: std::collections::BTreeSet<_> = data["rules"].as_array().into_iter()
            .flatten().filter_map(|row| row["id"].as_str()).collect();
        for row in rows.iter_mut() {
            if row["id"].as_str().is_some_and(|id| !prior.contains(id)) {
                default_rule_dns(row, view);
            }
        }
    }
    if kind == "groups" {
        if router_pos == 0 {
            next.as_object_mut().unwrap().remove("router_dns_position");
        } else {
            next["router_dns_position"] = router_pos.into();
        }
    }
    read(&next)?;
    if kind=="clients" {
        crate::personal::validate_client_changes(data,&next,view)?;
    }
    *data = next;
    Ok(())
}

fn choices(cfg: &Value, view: &Value) -> Vec<Value> {
    let mut list = vec![
        json!({"value":"SELECTOR","label":"Основной маршрут"}),
        json!({"value":"DIRECT","label":"Напрямую"}),
        json!({"value":"REJECT","label":"Заблокировать"}),
    ];
    for group in cfg["proxy-groups"].as_array().into_iter().flatten() {
        let Some(name) = group["name"].as_str() else {
            continue;
        };
        if name.is_empty()
            || name.len() > 256
            || name.contains([',', '(', ')', '#', '&'])
            || name.chars().any(char::is_control)
            || list.iter().any(|v| v["value"] == name)
        {
            continue;
        }
        let matched = view["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["value"] == name);
        let label = match name {
            "LOADBALANCE" => crate::automation::SHARED_LABEL,
            "TRANSIT" => "Через роутер",
            _ => match matched {
                Some(r) => r["label"].as_str().unwrap_or(name),
                None => continue,
            },
        };
        list.push(json!({"value":name,"label":label}));
    }
    list
}

fn target(name: &str, available: &[Value]) -> Checked<()> {
    if available.iter().any(|v| v["value"] == name) {
        Ok(())
    } else {
        Err("Маршрут недоступен в этом сценарии")
    }
}

// Imported profiles may contain logical groups larger than the visual editor
// accepts. Check whole predicates in the compiled expression without building a tree.
fn uses_bittorrent(rule: &str) -> bool {
    let Ok((expr, _, _)) = crate::scenario::pieces(rule) else {
        return false;
    };
    const PREDICATE: &str = "PROTOCOL,bittorrent";
    match expr.split_once(',') {
        Some(("AND" | "OR" | "NOT", group)) => group
            .split(['(', ')'])
            .any(|leaf| leaf.eq_ignore_ascii_case(PREDICATE)),
        _ => expr.eq_ignore_ascii_case(PREDICATE),
    }
}

// Compile just the selected manual rows, using this scenario's providers and
// DNS defaults. Source dispatch, shared routes and exports stay at the root.
pub(crate) fn personal_rules(
    network: &Value,
    suffix: &str,
    child: &Value,
    local: &Value,
    core: &mut Value,
    view: &Value,
    table: &str,
    channel: &str,
) -> Checked<Value> {
    if suffix.is_empty() {
        return Ok(child["dns"].clone());
    }
    let ids: BTreeSet<_> = suffix.split(',').collect();
    let mut data = json!({"routes":[],"rules":[]});
    let mut count = 0;
    for (kind, prefix) in [("rules",""), ("routes","route:")] {
        for row in network[kind].as_array().into_iter().flatten() {
            if row["id"].as_str().is_some_and(|id| ids.contains(format!("{prefix}{id}").as_str())) {
                let mut item = row.clone();
                let fields = item.as_object_mut().ok_or("Нет правила клиента")?;
                fields.remove("members");
                fields.remove("export");
                data[kind].as_array_mut().unwrap().push(item);
                count += 1;
            }
        }
    }
    if count != ids.len() {
        return Err("Не удалось определить правила клиента");
    }
    let net = read(&data)?;
    let mut owners = vec![];
    let mut extra = policy::compile(&net, child, &choices(core, view), &mut owners, &mut vec![])?;
    let mut uids = Vec::with_capacity(extra.len());
    for (line, owner) in extra.iter_mut().zip(owners) {
        let (kind,origin) = if owner < 0 { ("routes","route") } else { ("rules","rule") };
        let row = &data[kind][(owner.unsigned_abs() - 1) as usize];
        if row["target"] == "SELECTOR" {
            let (expr, _, nr) = crate::scenario::pieces(line.as_str().ok_or("Нет условия")?)?;
            *line = format!("{expr},{channel}{}", if nr { ",no-resolve" } else { "" }).into();
        }
        let uid = crate::rule_ids::network_uid(origin, row["id"].as_str().ok_or("Нет идентификатора правила")?);
        uids.push(Value::String(uid));
    }
    let mut dns_cfg = json!({"dns":child["dns"],"rule-providers":child["rule-providers"]});
    dns::compile(&net, &mut dns_cfg, &[], &mut json!({}), Some(local["settings"]["mode"] == "fake-ip"))?;
    core["sub-rules"][table].as_array_mut().ok_or("Нет таблицы клиента")?.splice(0..0, extra);
    core["uvpnc-rule-ids"][table].as_array_mut().ok_or("Нет ID правил клиента")?.splice(0..0, uids);
    Ok(dns_cfg["dns"].take())
}

pub fn apply(data: &Value, cfg: &mut Value, view: &mut Value) -> Checked<()> {
    let mut net = read(data)?;
    let available = choices(cfg, view);

    let mut shown =
        serde_json::to_value(&net).map_err(|_| "Не удалось отобразить сетевые настройки")?;
    net.scenario_serial = serial(cfg, &view["settings"])?;
    dns::local_zones(&mut net, cfg, &mut shown)?;
    // The DNS tab edits settings.mode. The engine can already be in FakeIP
    // mode just to serve a few scenario exceptions, even under RealIP.
    let auto_fake = view["settings"]["mode"] == "fake-ip";
    dns::compile(&net, cfg, &available, &mut shown, Some(auto_fake))?;
    if shown["serial"].is_null() {
        shown["serial"] = net.scenario_serial.len().into();
    }
    shown["blocked_ready"] = crate::library::blocked_ready(cfg).into();
    let blocked = view["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| s["id"] == view["active"] && s["kind"] == "blocked");
    if let Some(domains) = &net.domains {
        domain::apply(domains, cfg, blocked, view)?;
        use sha2::{Digest, Sha256};
        shown["domains"] = format!("{:x}", Sha256::digest(data["domains"].to_string())).into();
    }
    let mut owners = Vec::new();
    let mut client_owners = Vec::new();
    let additional = policy::compile(&net, cfg, &available, &mut owners, &mut client_owners)?;
    shown["route_owners"] = owners.into();
    shown["route_start"] = cfg["rules"]
        .as_array()
        .map_or(0, |r| crate::settings::protected_prefix(r))
        .into();
    crate::rule_ids::policy(cfg, view, &shown, &client_owners)?;
    shown["route_sets"] = routes::providers(cfg);
    let exported = routes::scenario_exports(cfg, &view["settings"])?;
    if exported.as_array().is_some_and(|nets| !nets.is_empty()) {
        crate::router::exports(&crate::router::with_scenario(data, &exported)?)?;
        shown["scenario_exports"] = exported;
    }
    client_dns::compile(&net, cfg)?;
    shown["targets"] = available.clone().into();
    shown["count"] = additional.len().into();
    shown["domain_providers"] = Value::Array(cfg["rule-providers"].as_object().into_iter()
        .flatten().filter(|(_,r)| matches!(r["behavior"].as_str(),Some("domain"|"classical")))
        .map(|(key,_)| Value::from(key.as_str())).collect());
    shown["providers"] = cfg["rule-providers"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.keys())
        .filter(|n| {
            !n.contains([',', '(', ')']) && n.len() <= 256 && !n.chars().any(char::is_control)
        })
        .map(|n| Value::from(n.as_str()))
        .collect();
    if !additional.is_empty() && !cfg["rules"].is_array() {
        return Err("В профиле нет списка правил");
    }
    if !additional.is_empty() {
        let rules = cfg["rules"].as_array_mut().ok_or("Нет правил")?;
        // Never place user rules before the original private-network bypass.
        let offset = crate::settings::protected_prefix(rules);
        rules.splice(offset..offset, additional);
    }
    // Use only the final rules. Each build starts from the original profile,
    // so disabling the last rule also restores its original sniffer settings.
    if cfg["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(cfg["sub-rules"].as_object().into_iter().flatten().flat_map(|(_, rows)| rows.as_array().into_iter().flatten()))
        .filter_map(Value::as_str)
        .any(uses_bittorrent)
    {
        if !cfg["sniffer"].is_null() && !cfg["sniffer"].is_object() {
            return Err("Проверьте параметры распознавания протоколов Mihomo");
        }
        cfg["sniffer"]["bittorrent"] = true.into();
    }
    if cfg["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(
            cfg["sub-rules"]
                .as_object()
                .into_iter()
                .flatten()
                .flat_map(|(_, rows)| rows.as_array().into_iter().flatten()),
        )
        .filter_map(Value::as_str)
        .any(|rule| {
            rule.split('(')
                .any(|s| s.starts_with("PROCESS-") || s.starts_with("UID,"))
        })
        && matches!(cfg["find-process-mode"].as_str(), None | Some("off"))
    {
        cfg["find-process-mode"] = "strict".into();
    }
    let mut fake_names = 0;
    let mut fake_catch = false;
    let mut fake_sets = Vec::new();
    if cfg["dns"]["enhanced-mode"] == "fake-ip" {
        for rule in cfg["dns"]["fake-ip-filter"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            match rule.rsplit_once(',') {
                Some(("MATCH", "fake-ip")) => fake_catch = true,
                Some((expr, "fake-ip")) => match expr.split_once(',') {
                    Some((
                        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-WILDCARD" | "DOMAIN-REGEX"
                        | "DOMAIN-KEYWORD",
                        _,
                    )) => fake_names += 1,
                    Some(("RULE-SET", name)) if cfg["rule-providers"].get(name).is_some() => {
                        fake_sets.push(name)
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if cfg["dns"]["fake-ip-filter-mode"] != "rule" {
            fake_catch = true;
        }
    }
    shown["summary"] = json!({"fake_names":fake_names,"fake_sets":fake_sets,"fake_default":fake_catch,
        "policies":cfg["dns"]["nameserver-policy"].as_object().map_or(0,|p|p.len()),
        "host_entries":cfg["hosts"].as_object().map_or(0,|p|p.len()),
        "upstreams":cfg["dns"]["nameserver"].as_array().map_or(0,|p|p.len())});
    view["network"] = shown;
    Ok(())
}

pub fn run(data: &Value, action: &str, args: &Value, view: &Value) -> Checked<Value> {
    match action {
        "routes_page" => routes::page(view, args),
        "rule_counts" => {
            let current = crate::native::query("/providers/rules")?;
            let mut counts = json!({});
            for key in view["network"]["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if let Some(count) = current["providers"][key]["ruleCount"].as_u64() {
                    counts[key] = count.into();
                }
            }
            Ok(json!({"ok":true,"counts":counts}))
        }
        "router_zones" => crate::router::dns_zones(),
        "leases" => crate::router::leases(),
        "client_rsc" => {
            let active = crate::native::read(crate::native::ACTIVE)?;
            let servers = crate::vpn::endpoints::read(&active["vpn_endpoints"])?;
            policy::rsc::generate_with_servers(&read(data)?, args, view, &servers)
        },
        "router_clients" => crate::router::clients(),
        "router_diff" => crate::router::diff(data, view),
        "dns" => probe::lookup(args, &read(data)?),
        "cache" => Ok(probe::stats()),
        "flush" => probe::flush(),
        "lookup" => policy::lookup(
            &read(data)?,
            args["address"].as_str().ok_or("Укажите IPv4-адрес")?,
        ),
        _ => Err("Неизвестная диагностика сети"),
    }
}

// The core configuration is generated afresh for every apply, boot and rollback.
// Retain the private serial endpoint list there, never in the browser's view.
pub(crate) fn personal_serial(core: &mut Value, cfg: &mut Value, settings: &Value) -> Checked<()> {
    fn remap(v: &mut Value, old: &str, new: &str) {
        match v {
            Value::String(s) if s == old => *s = new.to_owned(),
            Value::Object(o) => o.values_mut().for_each(|v| remap(v, old, new)),
            Value::Array(a) => a.iter_mut().for_each(|v| remap(v, old, new)),
            _ => {}
        }
    }
    for (port, endpoints) in dns::scenario_forwarders(settings)? {
        if core["uvpnc-serial"].is_null() {
            core["uvpnc-serial"] = json!([]);
        }
        let rows = core["uvpnc-serial"].as_array_mut().ok_or("Некорректный список DNS")?;
        let new = 12600 + rows.len();
        remap(cfg, &format!("udp://127.0.0.1:{port}#DIRECT"), &format!("udp://127.0.0.1:{new}#DIRECT"));
        rows.push(json!([new, endpoints]));
    }
    Ok(())
}

fn serial(cfg: &Value, settings: &Value) -> Checked<Vec<(u16, Vec<dns::Endpoint>)>> {
    let mut listeners = dns::scenario_forwarders(settings)?;
    if let Some(extra) = cfg.get("uvpnc-serial") {
        let rows: Vec<(u16, Vec<dns::Endpoint>)> = serde_json::from_value(extra.clone())
            .map_err(|_| "Некорректные группы DNS клиента")?;
        listeners.extend(rows);
    }
    Ok(listeners)
}

/// Update active DNS listeners only after the parent commits the configuration.
pub fn activate(data: &Value, cfg: &Value, settings: &Value) -> Checked<()> {
    let mut net = read(data)?;
    net.scenario_serial = serial(cfg, settings)?;
    probe::activate(&net)?;
    client_dns::activate(&net, cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_vpn_domain_keeps_blocked_preset_selective() {
        let mut v = view();
        v["settings"] = json!({"mode":"fake-ip"});
        v["active"] = "blocked".into();
        v["scenarios"] = json!([{"id":"blocked","kind":"blocked"}]);
        v["preferred"] = "LOADBALANCE".into();
        v["network"] = json!({"scenario_capture":false});
        let mut data = json!({});
        let rule = json!({"id":"new","name":"Domain","enabled":true,"target":"SELECTOR",
            "condition":{"kind":"DOMAIN-SUFFIX","value":"hermesagent.com"}});
        let mut args = json!({"kind":"rules","row":rule});
        edit(&mut data,"upsert",&args,&v).unwrap();
        assert_eq!(data["rules"][0]["dns_answer"],"fake-ip");
        let mut cfg = config();
        cfg["dns"]["fake-ip-filter"] = json!(["MATCH,real-ip"]);
        let mut displayed = v.clone();
        apply(&data,&mut cfg,&mut displayed).unwrap();
        assert!(!crate::scenario_capture::configure(&mut cfg,&mut displayed).unwrap());
        assert!(cfg["dns"]["fake-ip-filter"].as_array().unwrap().iter()
            .any(|x|x=="DOMAIN-SUFFIX,hermesagent.com,fake-ip"));

        // Inherit is intentional on an edited rule. No silent migration.
        edit(&mut data,"upsert",&args,&v).unwrap();
        assert!(data["rules"][0].get("dns_answer").is_none());
        let mut cfg = config();
        cfg["dns"]["fake-ip-filter"] = json!(["MATCH,real-ip"]);
        apply(&data,&mut cfg,&mut v).unwrap();
        assert!(crate::scenario_capture::configure(&mut cfg,&mut v).unwrap());
        args["row"]["dns_answer"] = "real-ip".into();
        let mut other = json!({});
        edit(&mut other,"upsert",&args,&displayed).unwrap();
        assert_eq!(other["rules"][0]["dns_answer"],"real-ip");
    }

    #[test]
    fn domain_defaults_follow_destinations_and_respect_dns_choices() {
        let mut v = json!({"settings":{"mode":"fake-ip"},"preferred":"CHANNEL-vpn",
            "network":{"scenario_capture":true,"check_ipv4":["91.108.4.0/22"],"domain_providers":["news"]}});
        let domain = json!({"kind":"DOMAIN","value":"one.example"});
        let ip = json!({"kind":"IP-CIDR","value":"1.1.1.1/32"});
        let group = json!({"kind":"OR","children":[domain,ip]});
        let row = |target:&str,cond:&Value| json!({"id":"new","name":"Rule","target":target,"enabled":true,"condition":cond});
        for (t,c,want) in [
            ("LOADBALANCE",group.clone(),true),("SELECTOR",domain.clone(),true),
            ("CHANNEL-vpn",json!({"kind":"RULE-SET","value":"news"}),true),
            ("SELECTOR",ip,false),("SELECTOR",json!({"kind":"RULE-SET","value":"ip"}),false),
            ("DIRECT",domain.clone(),false),("TRANSIT",domain.clone(),false),
            ("PASS",domain.clone(),false),("REJECT",domain.clone(),false),
            ("SELECTOR",json!({"kind":"AND","children":[domain,{"kind":"DST-PORT","value":"443"}]}),false),
        ] {
            let mut r = row(t,&c);
            default_rule_dns(&mut r,&v);
            assert_eq!(r["dns_answer"]=="fake-ip",want,"{r}");
        }
        let mut inherit=json!({});
        edit(&mut inherit,"upsert",&json!({"kind":"rules","row":row("SELECTOR",&domain),"inherit_dns":true}),&v).unwrap();
        assert!(inherit["rules"][0].get("dns_answer").is_none());
        for change in ["preferred","full","real"] {
            let mut context=v.clone();
            match change {
                "preferred" => context["preferred"]="DIRECT".into(),
                "full" => context["network"]["check_ipv4"]=Value::Null,
                _ => context["settings"]["mode"]="redir-host".into(),
            }
            let mut r=row("SELECTOR",&domain);
            default_rule_dns(&mut r,&context);
            assert!(r.get("dns_answer").is_none());
        }
        v["network"]["scenario_capture"]=false.into();
        let mut fresh=row("SELECTOR",&group);
        fresh["id"]="second".into();
        edit(&mut inherit,"replace",&json!({"kind":"rules","rows":[row("SELECTOR",&domain),fresh]}),&v).unwrap();
        assert!(inherit["rules"][0].get("dns_answer").is_none());
        assert_eq!(inherit["rules"][1]["dns_answer"],"fake-ip");
    }
    fn config() -> Value {
        json!({"proxy-groups":[{"name":"SELECTOR"},{"name":"LOADBALANCE"},{"name":"CHANNEL-vpn"}],
            "rules":["OR,((IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve)),TRANSIT","MATCH,DIRECT"],
            "rule-providers":{"local":{"behavior":"domain","url":"https://provider.test/secret"}},
            "dns":{"nameserver":["https://provider.test/private?key=secret"],"nameserver-policy":{"full.internal":["8.8.8.8"]},
            "fake-ip-filter-mode":"rule","fake-ip-filter":["RULE-SET,local,real-ip","MATCH,fake-ip"],"enhanced-mode":"fake-ip"}})
    }
    fn view() -> Value {
        json!({"targets":[{"value":"CHANNEL-vpn","label":"VPN"}]})
    }
    fn route(id: &str, network: &str, metric: u16, t: &str) -> Value {
        json!({"name":"route","id":id,"network":network,"enabled":true,"target":t,"metric":metric})
    }
    fn client(id: &str, address: &str, t: &str) -> Value {
        json!({"name":"client","id":id,"address":address,"enabled":true,"route":t})
    }
    fn group() -> Value {
        json!({"name":"Resolver","id":"a","mode":"parallel","enabled":true,"addresses":["1.1.1.1","https://dns.google/dns-query"],"zones":["example.org","full:x.com"],"route":"CHANNEL-vpn","fake_ip":false})
    }
    #[test]
    fn manual_members_isolate_shared_scenario_and_keep_one_editor_id() {
        let id = "1111111111111111";
        let route = format!("SCENARIO:{id}:CHANNEL-vpn");
        let data = json!({
            "clients":[client("office","10.0.0.0/24",&route),client("pc","10.0.0.35",&route),
                       client("other","10.0.0.41",&route),client("shared","10.0.0.5","RULES")],
            "rules":[
                {"id":"local","name":"PC","enabled":true,"members":["pc","other"],
                 "condition":{"kind":"DOMAIN-SUFFIX","value":"pc.example.org"},"target":"SELECTOR","dns_answer":"fake-ip"},
                {"id":"old","name":"Shared","enabled":true,
                 "condition":{"kind":"DOMAIN","value":"global.example.org"},"target":"DIRECT"},
                {"id":"mixed","name":"Both","enabled":true,"members":["*","pc","other"],
                 "condition":{"kind":"DST-PORT","value":"123"},"target":"REJECT"},
                {"id":"off","name":"Off","enabled":false,"members":["other"],
                 "condition":{"kind":"PROTOCOL","value":"bittorrent"},"target":"REJECT"}
            ]
        });
        let groups = scenario_sources(&data).unwrap();
        assert_eq!(groups.len(), 2);
        let scoped = client_table(&data, "pc", id).unwrap().unwrap();
        let office = client_table(&data, "office", id).unwrap().unwrap();
        assert_ne!(scoped, office);
        assert_eq!(office,crate::personal::branch(&route));
        assert_eq!(Some(scoped.clone()),client_table(&data,"other",id).unwrap());
        assert!(client_table(&data,"shared",id).is_err());
        assert!(client_table(&data,"pc","2222222222222222").is_err());
        let mut core=config();
        let mut root=view();
        core["uvpnc-rule-ids"]=json!({"":["protected","default"]});
        let child=json!({"dns":{"enhanced-mode":"redir-host","nameserver":["9.9.9.9"]}});
        let mut dns=Vec::new();
        for (i,(token,sources)) in groups.iter().enumerate(){
            let name=crate::personal::branch(token);
            core["sub-rules"][&name]=json!(["MATCH,DIRECT"]);
            core["uvpnc-rule-ids"][&name]=json!(["fallback"]);
            let suffix=token.split_once('#').map_or("",|(_,s)|s);
            let cfg=personal_rules(&data,suffix,&child,&view(),&mut core,&root,&name,"CHANNEL-vpn").unwrap();
            if name==scoped {
                let mut sorted=sources.clone();
                sorted.sort();
                assert_eq!(sorted,["10.0.0.35/32","10.0.0.41/32"]);
                assert_eq!(cfg["enhanced-mode"],"fake-ip");
                assert!(cfg["fake-ip-filter"].as_array().unwrap().contains(&json!("DOMAIN-SUFFIX,pc.example.org,fake-ip")));
            }else{
                assert_eq!(cfg,child["dns"]);
            }
            dns.push(json!({"name":name,"sources":sources,"relay":format!("127.77.0.{}",i+1),"dns":cfg}));
        }
        core[crate::personal::DNS]=dns.into();
        apply(&data,&mut core,&mut root).unwrap();
        crate::rule_ids::verify(&core).unwrap();
        assert_eq!(core["sub-rules"][&scoped],json!(["DOMAIN-SUFFIX,pc.example.org,CHANNEL-vpn","DST-PORT,123,REJECT","MATCH,DIRECT"]));
        assert_eq!(core["sub-rules"][&office],json!(["MATCH,DIRECT"]));
        assert!(!core["dns"].to_string().contains("pc.example.org"));
        assert!(!core["rules"].to_string().contains("pc.example.org"));
        let rules=core["rules"].as_array().unwrap();
        assert!(rules.contains(&json!(format!("SUB-RULE,(SRC-IP-CIDR,10.0.0.35/32),{scoped}"))));
        assert!(rules.contains(&json!("DOMAIN,global.example.org,DIRECT")));
        let at=rules.iter().position(|v|v=="DST-PORT,123,REJECT").unwrap();
        let uid=crate::rule_ids::network_uid("rule","mixed");
        assert_eq!(core["uvpnc-rule-ids"][""][at],uid);
        assert_eq!(core["uvpnc-rule-ids"][&scoped][1],uid);
        assert_eq!(root["rule_book"][&uid]["index"],2);
        assert_eq!(root["rule_book"][crate::rule_ids::network_uid("rule","local")]["editor"],"local");
        assert_ne!(core["sniffer"]["bittorrent"],true);
        assert!(root["network"]["rules"][1].get("members").is_none());
    }

    #[test]
    fn member_validation_never_expands_a_personal_rule_to_lan() {
        let r = "SCENARIO:1111111111111111:DIRECT";
        let mut data=json!({"clients":[client("pc","10.0.0.35",r),
            client("common","10.0.0.0/24","RULES"),client("pin","10.0.0.5","DIRECT")]});
        let mut row=json!({"id":"rule","enabled":true,"name":"Private","target":"REJECT",
            "condition":{"kind":"IP-CIDR","value":"203.0.113.0/24"}});
        let original=data.clone();
        for bad in [json!([]),json!(null),json!(["missing"]),json!(["common"]),json!(["pin"]),
                    json!(["pc","pc"]),json!(["*","*"])] {
            row["members"]=bad;
            assert!(edit(&mut data,"upsert",&json!({"kind":"rules","row":row}),&view()).is_err());
            assert_eq!(data,original);
        }
        row["members"]=json!(["pc"]);
        row["export"]=true.into();
        assert!(edit(&mut data,"upsert",&json!({"kind":"rules","row":row}),&view()).is_err());
        assert!(rule_exports(&json!({"rules":[row]})).is_err());
        row["export"]=false.into();
        edit(&mut data,"upsert",&json!({"kind":"rules","row":row}),&view()).unwrap();
        assert!(edit(&mut data,"remove",&json!({"kind":"clients","key":"pc"}),&view()).is_err());
        data["clients"][0]["enabled"]=false.into();
        assert!(scenario_sources(&data).unwrap().is_empty());
        let mut cfg=config();
        apply(&data,&mut cfg,&mut view()).unwrap();
        let mut baseline=config();
        apply(&json!({"clients":data["clients"]}),&mut baseline,&mut view()).unwrap();
        assert_eq!(cfg,baseline);
        data["clients"][0]["enabled"]=true.into();
        data["clients"].as_array_mut().unwrap().push(client("equal","10.0.0.35",r));
        assert!(scenario_sources(&data).is_err());
    }

    #[test]
    fn inherited_bytes_and_provider_privacy() {
        let mut cfg = config();
        let mut shown = view();
        apply(&json!({}), &mut cfg, &mut shown).unwrap();
        assert_eq!(cfg, config());
        assert_eq!(shown["network"]["providers"], json!(["local"]));
        assert!(!shown.to_string().contains("secret"));
    }
    #[test]
    fn bittorrent_tracks_enabled_shared_rules_without_changing_profile_settings() {
        let mut data = json!({"rules":[{"id":"bt","name":"BT","enabled":true,"target":"DIRECT",
            "condition":{"kind":"PROTOCOL","value":"bittorrent"}}]});
        let mut base = config();
        base["sniffer"] = json!({"enable":false,"bittorrent":false,"skip-domain":["office.org"]});
        let mut cfg = base.clone();
        apply(&data, &mut cfg, &mut view()).unwrap();
        assert_eq!(cfg["rules"][1], "PROTOCOL,bittorrent,DIRECT");
        assert_eq!(
            cfg["sniffer"],
            json!({"enable":false,"bittorrent":true,"skip-domain":["office.org"]})
        );
        data["rules"][0]["enabled"] = false.into();
        let mut enabled = config();
        enabled["sniffer"] = json!({"bittorrent":true});
        for original in [base, config(), enabled] {
            let mut rebuilt = original.clone();
            apply(&data, &mut rebuilt, &mut view()).unwrap();
            assert_eq!(rebuilt, original);
        }
    }

    #[test]
    fn bittorrent_tracks_scenario_and_nested_provider_rules() {
        let mut cfg = config();
        let settings = json!({"routing":["PROTOCOL,bittorrent,TRANSIT","MATCH,DIRECT"]});
        crate::scenario::apply(&mut cfg, &settings, &json!([{"value":"TRANSIT"}])).unwrap();
        apply(&json!({}), &mut cfg, &mut view()).unwrap();
        assert_eq!(cfg["sniffer"], json!({"bittorrent":true}));

        let mut provider = config();
        provider["rules"] = json!([
            "AND,((NETWORK,tcp),(OR,((DST-PORT,80),(NOT,((PROTOCOL,BITTORRENT)))))),DIRECT",
            "MATCH,SELECTOR"
        ]);
        apply(&json!({}), &mut provider, &mut view()).unwrap();
        assert_eq!(provider["sniffer"], json!({"bittorrent":true}));
        for rule in [
            "DOMAIN,bittorrent,DIRECT",
            "DOMAIN,PROTOCOL,bittorrent",
            "OR,((DOMAIN,bittorrent),(DOMAIN,PROTOCOL)),DIRECT",
            "PROTOCOL,bittorrent-extra,DIRECT",
        ] {
            assert!(!uses_bittorrent(rule), "{rule}");
        }
    }

    #[test]
    fn draft_validation_and_ordering() {
        let mut data = json!({});
        for id in ["route_a", "route_b"] {
            edit(
                &mut data,
                "upsert",
                &json!({"kind":"routes","row":route(id,"9.9.9.9",10,"DIRECT")}),
                &view(),
            )
            .unwrap();
        }
        edit(
            &mut data,
            "up",
            &json!({"kind":"routes","key":"route_b"}),
            &view(),
        )
        .unwrap();
        edit(
            &mut data,
            "toggle",
            &json!({"kind":"routes","key":"route_b"}),
            &view(),
        )
        .unwrap();
        assert_eq!(data["routes"][0]["id"], "route_b");
        assert_eq!(data["routes"][0]["enabled"], false);
        let before = data.clone();
        let args = json!({"kind":"routes","rows":[data["routes"][0],data["routes"][0]]});
        assert!(edit(&mut data, "replace", &args, &view()).is_err());
        assert_eq!(data, before);
        assert!(edit(
            &mut data,
            "remove",
            &json!({"kind":"rules","key":"missing"}),
            &view()
        )
        .is_err());
        assert_eq!(data, before);
    }
    #[test]
    fn clients_ranges_and_exceptions() {
        let data = json!({"clients":[client("a","10.0.0.2-10.0.0.7","BYPASS"), client("z","10.0.0.4","RULES"),
            client("q","10.0.0.0/24","SELECTOR")]});
        let mut cfg = config();
        apply(&data, &mut cfg, &mut view()).unwrap();
        let rules = cfg["rules"].as_array().unwrap();
        assert_eq!(rules[0], config()["rules"][0]);
        assert_eq!(rules[1], "SRC-IP-CIDR,10.0.0.2/31,DIRECT");
        assert_eq!(rules[2], "SRC-IP-CIDR,10.0.0.5/32,DIRECT");
        assert_eq!(rules[3], "SRC-IP-CIDR,10.0.0.6/31,DIRECT");
        assert_eq!(rules[4], "SRC-IP-CIDR,10.0.0.0/31,SELECTOR");
        assert_eq!(
            run(&data, "lookup", &json!({"address":"10.0.0.4"}), &view()).unwrap()["client"]
                ["route"],
            "RULES"
        );
        assert_eq!(
            run(&data, "lookup", &json!({"address":"10.0.0.9"}), &view()).unwrap()["client"]
                ["route"],
            "SELECTOR"
        );
    }
    #[test]
    fn metric_precedes_length_and_network_rule_precedes_equal_metric() {
        let data = json!({"routes":[route("x","9.9.0.0/16",100,"REJECT"),route("y","9.9.9.0/24",100,"SELECTOR"),
            route("z","9.0.0.0/8",40,"DIRECT"),route("d","9.9.9.9",100,"DIRECT")],
            "rules":[{"id":"svc","target":"CHANNEL-vpn","name":"service","condition":{"kind":"IP-CIDR","value":"9.9.9.9/32"},"enabled":true}]});
        let mut cfg = config();
        apply(&data, &mut cfg, &mut view()).unwrap();
        assert_eq!(cfg["rules"][1], "IP-CIDR,9.0.0.0/8,DIRECT,no-resolve");
        assert_eq!(cfg["rules"][2], "IP-CIDR,9.9.9.9/32,CHANNEL-vpn");
        assert_eq!(cfg["rules"][3], "IP-CIDR,9.9.9.0/24,SELECTOR,no-resolve");
        assert_eq!(cfg["rules"].as_array().unwrap().len(), 6);
    }
    #[test]
    fn logical_tree_for_network_and_named_provider() {
        let mut data = json!({"rules":[{"id":"svc","name":"Https","enabled":true,"target":"SELECTOR","condition":
            {"kind":"AND","children":[{"kind":"RULE-SET","value":"local"},{"kind":"NOT","children":[{"kind":"DST-PORT","value":"80/443/1000-1100"}]}]}}]});
        let mut cfg = config();
        apply(&data, &mut cfg, &mut view()).unwrap();
        assert_eq!(
            cfg["rules"][1],
            "AND,((RULE-SET,local),(NOT,((DST-PORT,80/443/1000-1100)))),SELECTOR"
        );
        for bad in ["missing", "local,DIRECT", "a)", "a\n"] {
            data["rules"][0]["condition"]["children"][0]["value"] = bad.into();
            assert!(apply(&data, &mut config(), &mut view()).is_err());
        }
    }
    #[test]
    fn reject_unsupported_target_and_protected_networks() {
        for n in [
            "10.0.0.0/8",
            "198.18.1.1",
            "224.0.1.9",
            "192.168.1.1",
            "127.0.0.1",
            "8.8.8.8/8",
            "1.2.3.4,REJECT",
        ] {
            let data = json!({"routes":[route("r",n,5,"SELECTOR")]});
            assert!(apply(&data, &mut config(), &mut view()).is_err(), "{n}");
        }
        for t in ["CHANNEL-invalid", "SELECTOR,no-resolve"] {
            assert!(apply(
                &json!({"routes":[route("r","9.9.9.9",5,t)]}),
                &mut config(),
                &mut view()
            )
            .is_err());
        }
    }
    #[test]
    fn dns_group_arrows_cross_routeros_and_preserve_the_boundary() {
        let mut b = group();
        b["id"] = "b".into();
        let initial = json!({"groups":[group(),b]});
        let mut data = initial.clone();
        let step = |data: &mut Value, action: &str, id: &str| {
            edit(data, action, &json!({"kind":"groups","key":id}), &view())
        };
        step(&mut data, "up", "a").unwrap();
        assert_eq!(data["router_dns_position"], 1);
        assert_eq!(data["groups"], initial["groups"]);
        assert!(!same_settings(&data, &initial));
        assert!(step(&mut data, "up", "a").is_err());
        step(&mut data, "down", "a").unwrap();
        assert_eq!(data, initial);
        assert!(same_settings(&data, &initial));
        step(&mut data, "up", "b").unwrap();
        assert_eq!(data["groups"][0]["id"], "b");
        step(&mut data, "up", "b").unwrap();
        step(&mut data, "up", "a").unwrap();
        assert_eq!(data["router_dns_position"], 2);
        step(&mut data, "down", "b").unwrap();
        assert_eq!(data["groups"][0]["id"], "a");
        step(&mut data, "remove", "a").unwrap();
        assert_eq!(data["router_dns_position"], 1);
        assert_eq!(data["groups"], json!([b]));
        edit(&mut data, "replace", &json!({"kind":"groups","rows":[group()]}), &view()).unwrap();
        assert!(data.get("router_dns_position").is_none());
        assert!(read(&json!({"groups":[b],"router_dns_position":2})).is_err());
    }

    #[test]
    fn router_zone_priority_only_changes_for_explicit_matching_groups() {
        let router = json!([format!("udp://{}:53", crate::veth::current().gateway)]);
        let mut base = config();
        base["dns"]["nameserver-policy"]["+.example.org"] = router.clone();
        base["dns"]["nameserver-policy"]["+.office.org"] = router.clone();
        let build = |data: &Value| {
            let mut cfg = base.clone();
            let mut shown = view();
            apply(data, &mut cfg, &mut shown).unwrap();
            assert_eq!(cfg["dns"]["nameserver-policy"]["+.office.org"], router);
            assert_eq!(shown["network"]["groups"], data["groups"]);
            cfg["dns"].take()
        };
        let mut selected = group();
        selected["fake_ip"] = true.into();
        let lower = serial("b",json!(["example.org"]),json!(["8.8.8.8"]));
        let mut data = json!({"groups":[selected,lower],
            "zones":[{"id":"x","name":"x.com","enabled":true,"subdomains":false}]});
        let before = build(&data);
        assert_eq!(before["nameserver-policy"]["+.example.org"], router);
        assert_eq!(before["nameserver-policy"]["x.com"], router);
        let args = json!({"kind":"groups","key":"a"});
        edit(&mut data,"up",&args,&view()).unwrap();
        let after = build(&data);
        let servers = json!(["udp://1.1.1.1:53#CHANNEL-vpn","https://dns.google/dns-query#CHANNEL-vpn"]);
        assert_eq!(after["nameserver-policy"]["+.example.org"], servers);
        assert_eq!(after["nameserver-policy"]["x.com"], servers);
        let filters = after["fake-ip-filter"].as_array().unwrap();
        assert!(filters.contains(&json!("DOMAIN-SUFFIX,example.org,fake-ip")));
        assert!(!filters.contains(&json!("DOMAIN-SUFFIX,example.org,real-ip")));
        let mut disabled = data.clone();
        edit(&mut disabled,"toggle",&args,&view()).unwrap();
        assert_eq!(build(&disabled)["nameserver-policy"]["+.example.org"], router);
        let mut general = data.clone();
        general["groups"][0]["zones"] = json!([]);
        assert_eq!(build(&general)["nameserver-policy"]["+.example.org"], router);
        edit(&mut data,"down",&args,&view()).unwrap();
        assert_eq!(build(&data), before);
    }

    #[test]
    fn scoped_dns_with_hosts_and_routeros() {
        let mut cfg = config();
        let mut shown = view();
        let data = json!({"groups":[group()],"hosts":[{"id":"b","enabled":true,"name":"NAS.lan","addresses":["10.1.1.5","::1"]}],
            "zones":[{"id":"z","name":"corp.lan","enabled":true}]});
        apply(&data, &mut cfg, &mut shown).unwrap();
        let dns = &cfg["dns"];
        let p = &dns["nameserver-policy"];
        assert_eq!(cfg["hosts"]["nas.lan"], json!(["10.1.1.5", "::1"]));
        assert_eq!(
            p["+.example.org"],
            json!([
                "udp://1.1.1.1:53#CHANNEL-vpn",
                "https://dns.google/dns-query#CHANNEL-vpn"
            ])
        );
        assert_eq!(p["x.com"], p["+.example.org"]);
        assert_eq!(p["full.internal"], json!(["8.8.8.8"]));
        assert_eq!(p["+.corp.lan"], json!([format!("udp://{}:53", crate::veth::current().gateway)]));
        assert!(dns["fake-ip-filter"]
            .as_array()
            .unwrap()
            .contains(&json!("DOMAIN-SUFFIX,example.org,real-ip")));
        assert!(dns["fake-ip-filter"]
            .as_array()
            .unwrap()
            .contains(&json!("RULE-SET,local,real-ip")));
        assert_eq!(dns["nameserver"], config()["dns"]["nameserver"]);
        assert!(!shown.to_string().contains("secret"));
    }
    #[test]
    fn sequential_group_does_not_activate_on_preview() {
        let mut data = json!({"groups":[group()]});
        data["groups"][0]["mode"] = "serial".into();
        data["groups"][0]["zones"] = json!([]);
        assert!(apply(&data, &mut config(), &mut view()).is_err());
        data["groups"][0]["route"] = "DIRECT".into();
        let mut cfg = config();
        apply(&data, &mut cfg, &mut view()).unwrap();
        assert_eq!(
            cfg["dns"]["nameserver"],
            json!(["udp://127.0.0.1:11500#DIRECT"])
        );
        activate(&json!({}), &cfg, &Value::Null).unwrap();
    }
    fn serial(id: &str, zones: Value, servers: Value) -> Value {
        json!({"id":id,"name":id,"enabled":true,"mode":"serial","route":"DIRECT",
               "zones":zones,"addresses":servers,"fake_ip":false})
    }

    #[test]
    fn serial_scenario_priority_and_replacement_are_local_to_each_build() {
        let options = json!([{"value":"DIRECT"},{"value":"CHANNEL-vpn"}]);
        let common = json!({"groups":[
            serial("main",json!([]),json!(["1.1.1.1","1.0.0.1"])),
            serial("scope",json!(["office.org"]),json!(["9.9.9.9","8.8.8.8"])),
            serial("other",json!(["other.org"]),json!(["8.8.4.4","8.8.8.8"]))
        ]});
        let selected = json!([
            serial("main", json!([]), json!(["8.8.8.8", "tcp://8.8.4.4:53"])),
            serial(
                "scope",
                json!(["office.org"]),
                json!(["9.9.9.9", "https://dns.google/dns-query"])
            ),
            serial(
                "reserve",
                json!(["office.org"]),
                json!(["1.1.1.1", "1.0.0.1"])
            )
        ]);
        let build = |groups: &Value| {
            let mut cfg = config();
            let mut shown = view();
            if !groups.is_null() {
                shown["settings"] = json!({"dns_groups":groups});
                scenario_groups(groups, &mut cfg, &options).unwrap();
            }
            apply(&common, &mut cfg, &mut shown).unwrap();
            assert_eq!(shown["network"]["groups"], common["groups"]);
            assert!(shown["network"].get("scenario_serial").is_none());
            (cfg, shown)
        };
        let (first, shown) = build(&selected);
        assert_eq!(
            first["dns"]["nameserver"],
            json!(["udp://127.0.0.1:12400#DIRECT"])
        );
        let policy = &first["dns"]["nameserver-policy"];
        assert_eq!(
            policy["+.office.org"],
            json!(["udp://127.0.0.1:12401#DIRECT"])
        );
        assert_eq!(
            policy["+.other.org"],
            json!(["udp://127.0.0.1:11502#DIRECT"])
        );
        assert_eq!(shown["network"]["serial"], 5);
        let plans = dns::scenario_forwarders(&shown["settings"]).unwrap();
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[1].1.len(), 4);
        assert!(
            matches!(&plans[1].1[1], dns::Endpoint::Doh(url) if url == "https://dns.google/dns-query")
        );
        assert!(matches!(&plans[1].1[2], dns::Endpoint::Udp(ip) if ip.to_string() == "1.1.1.1:53"));

        let mut local = config();
        local["dns"]["nameserver-policy"]["+.office.org"] = json!([format!("udp://{}:53", crate::veth::current().gateway)]);
        scenario_groups(&selected, &mut local, &options).unwrap();
        assert_eq!(
            local["dns"]["nameserver-policy"]["+.office.org"],
            json!([format!("udp://{}:53", crate::veth::current().gateway)])
        );

        let mut next = selected.clone();
        next[0]["enabled"] = false.into();
        let (second, _) = build(&next);
        assert_eq!(
            second["dns"]["nameserver"],
            json!(["udp://127.0.0.1:11500#DIRECT"])
        );
        let (plain, shared) = build(&Value::Null);
        assert_eq!(
            plain["dns"]["nameserver-policy"]["+.office.org"],
            json!(["udp://127.0.0.1:11501#DIRECT"])
        );
        assert_eq!(shared["network"]["serial"], 3);
        assert_eq!(build(&selected).0, first);
    }

    #[test]
    fn scenario_serial_checks_routes_protocols_limits_and_legacy_sources() {
        let options = json!([{"value":"DIRECT"},{"value":"SELECTOR"}]);
        let row = serial("test", json!([]), json!(["1.1.1.1", "9.9.9.9"]));
        let groups = json!([row]);
        for route in ["SELECTOR", "INHERIT", "UNKNOWN"] {
            let mut invalid = groups.clone();
            invalid[0]["route"] = route.into();
            assert!(scenario_groups(&invalid, &mut config(), &options).is_err());
        }
        for item in [
            "system",
            "tls://dns.google",
            "127.0.0.1",
            "rcode://name_error",
        ] {
            let mut invalid = groups.clone();
            invalid[0]["addresses"][0] = item.into();
            assert!(scenario_groups(&invalid, &mut config(), &options).is_err());
        }
        for doc in [
            json!({"dns_groups":groups}),
            json!({"profile":{"dns":{"groups":groups}}}),
        ] {
            let mut settings = json!({"legacy":{"document":doc}});
            assert_eq!(dns::scenario_forwarders(&settings).unwrap().len(), 1);
            settings["dns_groups"] = groups.clone();
            settings["dns_groups"][0]["mode"] = "parallel".into();
            assert!(dns::scenario_forwarders(&settings).unwrap().is_empty());
        }
        let rows: Vec<_> = (0..16)
            .map(|i| {
                serial(
                    &format!("row{i}"),
                    json!([format!("s{i}.org")]),
                    json!(["9.9.9.9", "8.8.8.8"]),
                )
            })
            .collect();
        let mut cfg = config();
        let mut shown = view();
        shown["settings"] = json!({"dns_groups":rows});
        scenario_groups(&shown["settings"]["dns_groups"], &mut cfg, &options).unwrap();
        assert!(apply(&json!({"groups":groups}), &mut cfg, &mut shown).is_err());
    }

    #[test]
    fn unsafe_upstreams_fail_closed() {
        for addr in [
            "127.0.0.1",
            "10.0.0.253:9090",
            "https://host.test/secret",
            "https://foo.org/dns-query?token=abc",
            "https://abc@example.com",
            "1.1.1.1#DIRECT",
            "https://localhost/dns-query",
        ] {
            let mut data = json!({"groups":[group()]});
            data["groups"][0]["addresses"] = json!([addr]);
            assert!(apply(&data, &mut config(), &mut view()).is_err(), "{addr}");
        }
    }

    #[test]
    fn protected_prefix_survives_user_rules_geo_client_and_presets() {
        let local = "OR,((IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,172.16.0.0/12,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve)),TRANSIT";
        for guards in [
            vec![json!(local)],
            vec![
                json!("IP-CIDR,127.0.0.0/8,DIRECT,no-resolve"),
                json!(format!("IP-CIDR,{},DIRECT,no-resolve", crate::veth::current().network)),
                json!(local),
            ],
        ] {
            for kind in ["", "all", "custom", "blocked", "outside-ru", "whitelist"] {
                let mut v = view();
                v["active"] = "t2".into();
                v["scenarios"] = json!([{"id":"t2","kind":kind}]);
                let mut cfg = config();
                let mut original = guards.clone();
                original.extend([
                    json!("RULE-SET,service,PROFILE-PRIORITY-X"),
                    json!("MATCH,DIRECT"),
                ]);
                cfg["rules"] = original.into();
                cfg["dns"]["enhanced-mode"] = "redir-host".into();
                for name in [
                    "blocked-from-ru",
                    "blocked-for-ru",
                    "ru-available-only-inside",
                    "ru-whitelist-domain",
                ] {
                    cfg["rule-providers"][name] = json!({"behavior":"domain"});
                }
                for name in ["telegram-ip", "geoip-ru", "ru-whitelist-ip"] {
                    cfg["rule-providers"][name] = json!({"behavior":"ipcidr"});
                }
                crate::library::apply(&json!({}), "t2", &mut cfg, &mut v).unwrap();
                let mut prefs = crate::settings::defaults(&cfg).unwrap();
                prefs["rules"] =
                    json!([{"type":"DOMAIN","payload":"example.org","target":"CHANNEL-vpn"}]);
                crate::settings::apply(&mut cfg, &prefs, &v["targets"]).unwrap();
                v["geo_rules"] = json!(["RULE-SET,local,SELECTOR"]);
                crate::geo::route(&mut cfg, &mut v).unwrap();
                apply(
                    &json!({"clients":[client("a","10.0.0.22","DIRECT")]}),
                    &mut cfg,
                    &mut v,
                )
                .unwrap();
                let rows = cfg["rules"].as_array().unwrap();
                assert_eq!(&rows[..guards.len()], guards.as_slice());
                let user = &rows[guards.len()..];
                assert_eq!(user[0], "SRC-IP-CIDR,10.0.0.22/32,DIRECT");
                assert_eq!(user[1], "RULE-SET,local,SELECTOR");
                assert_eq!(user[2], "DOMAIN,example.org,CHANNEL-vpn");
                if kind.is_empty() {
                    assert_eq!(user[3], "RULE-SET,service,PROFILE-PRIORITY-X");
                } else if kind == "blocked" {
                    assert!(v["network"]["blocked_ready"] == true);
                    assert_eq!(
                        &user[3..],
                        json!([
                            "RULE-SET,blocked-from-ru,SELECTOR",
                            "RULE-SET,blocked-for-ru,SELECTOR",
                            "RULE-SET,telegram-ip,SELECTOR",
                            "MATCH,DIRECT"
                        ])
                        .as_array()
                        .unwrap()
                        .as_slice()
                    );
                    let filters = cfg["dns"]["fake-ip-filter"].as_array().unwrap();
                    assert!(filters.contains(&json!("RULE-SET,blocked-from-ru,fake-ip")));
                    assert!(filters.contains(&json!("RULE-SET,blocked-for-ru,fake-ip")));
                    assert_eq!(filters.last(), Some(&json!("MATCH,real-ip")));
                } else {
                    assert!(!user.contains(&json!("RULE-SET,service,PROFILE-PRIORITY-X")));
                }
            }
        }
    }

    #[test]
    fn blocked_requires_a_complete_set_not_just_private_rules() {
        let mut cfg = config();
        cfg["rules"] = json!([
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
            format!("IP-CIDR,{},DIRECT,no-resolve", crate::veth::current().network),
            "MATCH,DIRECT"
        ]);
        let mut v = json!({"active":"chosen","scenarios":[{"id":"chosen","kind":"blocked"}]});
        let mut preview = cfg.clone();
        crate::library::inspect(&json!({}), "chosen", &mut preview, &mut v.clone()).unwrap();
        assert!(preview["rules"]
            .as_array()
            .unwrap()
            .contains(&json!("RULE-SET,telegram-ip,SELECTOR")));
        assert!(!crate::library::blocked_ready(&preview));
        for name in ["blocked-from-ru", "blocked-for-ru", "telegram-ip"] {
            assert!(crate::library::apply(&json!({}), "chosen", &mut cfg, &mut v).is_err());
            cfg["rule-providers"][name] = json!({"behavior":"domain"});
        }
        assert!(!crate::library::blocked_ready(&cfg));
        cfg["rule-providers"]["telegram-ip"]["behavior"] = "ipcidr".into();
        assert!(crate::library::blocked_ready(&cfg));
    }
}

pub(crate) use policy::scenario_condition;

/// Scenario-scoped policies reuse the regular DNS validator and compiler.
/// Preview emits only loopback references. The listeners start on activation.
pub(crate) fn scenario_groups(groups: &Value, cfg: &mut Value, options: &Value) -> Checked<()> {
    let mut net = read(&json!({"groups":groups}))?;
    let mut available = options.as_array().ok_or("Нет маршрутов DNS")?.clone();
    available.push(json!({"value":"INHERIT"}));
    if !net.groups.iter().any(|g| g.enabled) {
        return Err("Включите хотя бы одну группу DNS");
    }
    for g in &net.groups {
        if g.zones.len() > 64
            || !available.iter().any(|opt| opt["value"] == g.route)
            || g.route == "REJECT"
        {
            return Err("Проверьте маршрут и домены группы DNS");
        }
    }
    let mut scratch = json!({});
    if net
        .groups
        .iter()
        .any(|g| g.enabled && g.mode == "serial" && g.addresses.len() > 1)
    {
        // Preserve the RouterOS authority before the scenario rewrites a
        // policy. Otherwise the shared pass can no longer identify it.
        dns::local_zones(&mut net, cfg, &mut scratch)?;
    }
    dns::compile(&net, cfg, &available, &mut scratch, None)
}

/// Apply only scenario answers. No shared tables or listener definitions are
/// copied into the scenario. Shared DNS is compiled later, over these filters.
pub(crate) fn scenario_answers(rules: Vec<Value>, cfg: &mut Value) -> Checked<()> {
    if rules.is_empty() {
        return Ok(());
    }
    let net = Network {
        rules: serde_json::from_value(Value::Array(rules))
            .map_err(|_| "Проверьте условия и DNS-ответ правила сценария")?,
        ..Network::default()
    };
    dns::compile(&net, cfg, &[], &mut json!({}), None)
}
