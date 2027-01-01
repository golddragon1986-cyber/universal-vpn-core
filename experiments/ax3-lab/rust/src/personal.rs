//! Client assignments are routes, never proxy names. The global scenario and
//! its SELECTOR remain untouched when a source changes policy.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

// Hold the writer across both the core reload and listener swap, including
// rollback. A loopback address can belong to a different group afterwards.
pub(crate) static DNS_CHANGE: std::sync::RwLock<()> = std::sync::RwLock::new(());

type Checked<T> = Result<T, &'static str>;
const PREFIX: &str = "SCENARIO:";
pub(crate) const DNS: &str = "uvpnc-client-dns";
const MISSING: &str = "Сценарий назначен клиентам. Сначала измените их назначения";
const UNAVAILABLE: &str = "Канал персонального сценария недоступен. Проверьте подключения клиентов";
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

pub(crate) fn is_route(route: &str) -> bool {
    route.starts_with(PREFIX)
}
pub(crate) fn branch(route: &str) -> String {
    format!("uvpn-{:x}", Sha256::digest(route.as_bytes()))[..29].to_owned()
}

pub(crate) fn parse(route: &str) -> Checked<(&str, Option<&str>)> {
    let s = route.strip_prefix(PREFIX).ok_or(MISSING)?;
    let (id, channel) = s.split_once(':').map_or((s, None), |(id, c)| (id, Some(c)));
    if id.len() != 16 || !id.bytes().all(|c| c.is_ascii_hexdigit()) || id == crate::bootstrap::BASE
    {
        return Err(MISSING);
    }
    if channel.is_some_and(|c| {
        c.is_empty()
            || c.len() > 256
            || c.contains([',', '(', ')', '#', '&'])
            || c.chars().any(char::is_control)
            || matches!(c, "RULES" | "SELECTOR" | "REJECT" | "BYPASS" | "PASS")
            || is_route(c)
    }) {
        return Err(UNAVAILABLE);
    }
    Ok((id, channel))
}

fn scenario<'a>(view: &'a Value, id: &str) -> Checked<&'a Value> {
    list(&view["scenarios"])
        .iter()
        .find(|v| v["id"] == id)
        .ok_or(MISSING)
}
fn source_profile(row: &Value) -> &str {
    if row["builtin"] == true || !text(&row["kind"]).is_empty() {
        ""
    } else {
        text(&row["profile"])
    }
}

const DISABLED_NODE: &str = "Соединение недоступно для назначения. Сначала включите его в разделе VPN";
const DISABLED_PROFILE: &str = "Профиль недоступен для назначения. Сначала включите его в разделе VPN";
const LEGACY_SELECTOR: &str = "Выберите общий сценарий или конкретный маршрут для клиента";

// Check the public draft catalogue *before* attach() prepares private
// transports for existing clients. A dormant profile must not enable itself
// merely because it was submitted as the source of a new personal scenario.
pub(crate) fn validate_client_changes(old:&Value, next:&Value, view:&Value) -> Checked<()> {
    let previous:BTreeMap<_,_> = list(&old["clients"]).iter()
        .map(|r|(text(&r["id"]),r)).collect();
    let enabled:BTreeSet<_> = list(&view["nodes"]).iter()
        .filter(|n|n["enabled"]==true && n["stale"]!=true && n["personal_only"]!=true)
        .map(|n|text(&n["name"])).collect();
    for row in list(&next["clients"]) {
        // Keep legacy assignments readable and removable. Re-enabling a
        // client or moving a policy to a different address is a new binding.
        if previous.get(text(&row["id"])).is_some_and(|prior|
            ["address","list","dhcp_owner","route"].iter().all(|key| prior[*key]==row[*key])
                && (prior["enabled"]==true || row["enabled"]!=true)) {
            continue;
        }
        let route = text(&row["route"]);
        if route=="SELECTOR" {return Err(LEGACY_SELECTOR)}
        let target = if is_route(route) {
            let (id,explicit)=parse(route)?;
            let item=scenario(view,id)?;
            let profile=source_profile(item);
            if item["enabled"]==false || item["stale"]==true ||
                !profile.is_empty() && !enabled.contains(profile) {
                return Err(DISABLED_PROFILE);
            }
            match explicit {
                Some(key)=>key,
                None if profile.is_empty()=>view["preferred"].as_str().unwrap_or(text(&view["channel"])),
                None=>continue,
            }
        } else {route};
        if let Some(name)=target.strip_prefix("CHANNEL-") {
            if name.is_empty() || !enabled.contains(name) {return Err(DISABLED_NODE)}
        } else if (target=="LOADBALANCE" || target.starts_with("BAL-"))
            && view["automation"]["balancers"][target]["enabled"]==false {
            return Err(UNAVAILABLE);
        }
    }
    Ok(())
}

// Bind the default channel at assignment time. A later change of the global
// selector must not reroute clients which have a separate scenario.
pub(crate) fn prepare(db: &mut Value, settings: &Value, view: &Value) -> Checked<()> {
    let effective = crate::network::assigned_ids(&db["network"])?;
    let mut ids = BTreeSet::new();
    for row in db["network"]["clients"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        if row["enabled"] != true || !is_route(text(&row["route"])) {
            continue;
        }
        let (id, c) = parse(text(&row["route"]))?;
        let source = scenario(view, id)?;
        if effective.contains(text(&row["id"])) {
            ids.insert(id.to_owned());
        }
        if c.is_none() && source_profile(source).is_empty() {
            let dest = view["preferred"]
                .as_str()
                .or_else(|| view["channel"].as_str())
                .ok_or(UNAVAILABLE)?;
            let bound = format!("{PREFIX}{id}:{dest}");
            parse(&bound)?;
            row["route"] = bound.into();
        }
    }
    for id in ids {
        crate::geo::ensure_scenario(db, settings, scenario(view, &id)?, view)?;
        mark_owner(db, &id);
    }
    Ok(())
}
fn mark_owner(db: &mut Value, id: &str) {
    if let Some(tasks) = db
        .get_mut("automation")
        .and_then(|a| a.get_mut("tasks"))
        .and_then(Value::as_object_mut)
    {
        for task in tasks.values_mut().filter(|t| t["owner_scenario"] == id) {
            task["owner_scope"] = "personal".into();
        }
    }
}

// Only change the runtime copy of the subscription database. Removing the
// last assignment releases its pool unless it was independently selected.
pub(crate) fn attach(network: &Value, view: &Value, vpn: &mut Value) -> Checked<()> {
    if !list(&network["clients"])
        .iter()
        .any(|r| is_route(text(&r["route"])))
    {
        return Ok(());
    }
    let effective = crate::network::assigned_ids(network)?;
    let mut need = BTreeSet::new();
    for row in list(&network["clients"]) {
        let route = text(&row["route"]);
        if !is_route(route) {
            continue;
        }
        let (id, channel) = parse(route)?;
        let item = scenario(view, id)?;
        if !effective.contains(text(&row["id"])) {
            continue;
        }
        let profile = source_profile(item);
        if !profile.is_empty() {
            need.insert(profile);
        }
        if let Some(name) = channel.and_then(|c| c.strip_prefix("CHANNEL-")) {
            if name.starts_with("profile-") {
                need.insert(name);
            }
        }
    }
    for name in need {
        let n = vpn["nodes"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .find(|n| n["proxy"]["name"] == name)
            .filter(|n| n["stale"] != true)
            .ok_or(UNAVAILABLE)?;
        n["personal_only"] = (n["independent"] != true).into();
        n["assigned"] = true.into();
        crate::vpn::channels::set_independent(vpn, name, true).map_err(|_| UNAVAILABLE)?;
    }
    Ok(())
}

pub(crate) fn check_core(config: &Value) -> Checked<()> {
    if !list(&config[DNS]).is_empty() && crate::native::query("/version")?[DNS] != true {
        return Err("Для персональных сценариев нужен Mihomo с поддержкой раздельного DNS");
    }
    Ok(())
}
fn available(cfg: &Value, name: &str) -> bool {
    matches!(name, "DIRECT" | "REJECT")
        || ["proxy-groups", "proxies"]
            .iter()
            .any(|k| list(&cfg[*k]).iter().any(|row| row["name"] == name))
}

fn overrides_channel(value: &str, profile: &str) -> bool {
    value == "SELECTOR" || (!profile.is_empty() && value.strip_prefix("CHANNEL-") == Some(profile))
}

fn bind_dns(v: &mut Value, profile: &str, channel: &str) {
    match v {
        Value::Array(a) => {
            for item in a {
                bind_dns(item, profile, channel)
            }
        }
        Value::Object(o) => {
            for item in o.values_mut() {
                bind_dns(item, profile, channel)
            }
        }
        Value::String(s) => {
            if let Some((host, fragment)) = s.split_once('#') {
                let (dest, opts) = fragment
                    .split_once('&')
                    .map_or((fragment, ""), |(d, _)| (d, &fragment[d.len()..]));
                if overrides_channel(dest, profile) {
                    *s = format!("{host}#{channel}{opts}");
                }
            }
        }
        _ => (),
    }
}

fn install_rules(
    core: &mut Value,
    child: &Value,
    name: &str,
    profile: &str,
    channel: &str,
) -> Checked<()> {
    if core["sub-rules"].get(name).is_some() {
        return Err("Совпали имена групп правил клиентов");
    }
    for (key, provider) in child["rule-providers"].as_object().into_iter().flatten() {
        if let Some(old) = core["rule-providers"].get(key) {
            if old != provider {
                return Err("В сценариях разные источники набора с одинаковым именем");
            }
        } else {
            core["rule-providers"][key] = provider.clone();
        }
    }
    let body = crate::scenario::body(child)?;
    let mut rules = Vec::new();
    for rule in list(&body) {
        let (expr, dest, nr) = crate::scenario::pieces(text(rule))?;
        let to = if overrides_channel(dest, profile) {
            channel
        } else {
            dest
        };
        if !available(core, to) || expr.starts_with("SUB-RULE,") {
            return Err(UNAVAILABLE);
        }
        rules.push(format!(
            "{expr},{to}{}",
            if nr { ",no-resolve" } else { "" }
        ));
    }
    if !rules.last().is_some_and(|r| r.starts_with("MATCH,")) {
        return Err("У сценария клиента нет завершающего маршрута");
    }
    core["sub-rules"][name] = rules.into();
    Ok(())
}

pub(crate) fn compile(old: &Value, core: &mut Value, view: &mut Value) -> Checked<()> {
    let net = &old["modules"]["network"];
    if !list(&net["clients"])
        .iter()
        .any(|r| r["enabled"] == true && is_route(text(&r["route"])))
    {
        return Ok(());
    }
    let sources = crate::network::scenario_sources(net)?;
    if sources.len() > 254 {
        return Err("Слишком много разных сочетаний сценария и канала");
    }
    if sources.values().map(Vec::len).sum::<usize>() > 512 {
        return Err("Более 512 сетей после учёта исключений клиентов");
    }
    let mut by_scenario = BTreeMap::<&str, Vec<_>>::new();
    for (assignment, cidrs) in &sources {
        let (route, suffix) = assignment.split_once('#').unwrap_or((assignment, ""));
        let (id, channel) = parse(route)?;
        by_scenario
            .entry(id)
            .or_default()
            .push((assignment, suffix, cidrs, channel));
    }
    let mut dns = Vec::new();
    for (id, targets) in by_scenario {
        let row = scenario(view, id)?.clone();
        let profile = source_profile(&row);
        let mut group = json!({"name":row["name"],"profile":profile});
        let (child, local) = crate::native::personal_config(id, old)?;
        group["mode"] = child["dns"]["enhanced-mode"].clone();
        let mut channels = BTreeSet::new();
        let mut branches = Vec::new();
        for (assignment, suffix, cidrs, explicit) in targets {
            let channel = explicit.unwrap_or(text(&local["preferred"]));
            if channel.starts_with("CHANNEL-")
                && !list(&view["nodes"])
                    .iter()
                    .any(|n| n["channel"] == channel && n["enabled"] == true && n["stale"] != true)
            {
                return Err(UNAVAILABLE);
            }
            if !available(core, channel)
                || !(channel == "DIRECT"
                    || channel == "TRANSIT"
                    || channel == "LOADBALANCE"
                    || list(&view["targets"]).iter().any(|t| t["value"] == channel)
                    || list(&view["extra_targets"])
                        .iter()
                        .any(|t| t["value"] == channel))
            {
                return Err(UNAVAILABLE);
            }
            let name = branch(assignment);
            branches.push(name.clone());
            core["uvpnc-scenarios"][&name] = id.into();
            install_rules(core, &child, &name, profile, channel)?;
            crate::rule_ids::personal(core, view, &child, &local, &name)?;
            let mut cfg = crate::network::personal_rules(
                net, suffix, &child, &local, core, view, &name, channel,
            )?;
            group["dns_modes"][&name] = cfg["enhanced-mode"].clone();
            bind_dns(&mut cfg, profile, channel);
            crate::network::personal_serial(core, &mut cfg, &local["settings"])?;
            let relay = format!("127.77.0.{}", dns.len() + 1);
            dns.push(json!({"name":name,"relay":relay,"sources":cidrs,"dns":cfg}));
            channels.insert(channel.to_owned());
        }
        group["channels"] = json!(channels);
        group["branches"] = branches.into();
        view["personal"][id] = group;
    }
    if !dns.is_empty() {
        core[DNS] = dns.into()
    }
    Ok(())
}

pub(crate) fn retarget(db: &mut Value, owner: &str, target: &str, channel: &str) -> Checked<()> {
    let effective = crate::network::assigned_ids(&db["network"])?;
    let mut count = 0;
    for row in db["network"]["clients"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        let route = text(&row["route"]);
        if !effective.contains(text(&row["id"])) || !is_route(route) || parse(route)?.0 != owner {
            continue;
        }
        let next = if channel.is_empty() {
            format!("{PREFIX}{target}")
        } else {
            format!("{PREFIX}{target}:{channel}")
        };
        parse(&next)?;
        row["route"] = next.into();
        count += 1;
    }
    if count == 0 {
        return Err("Назначения сценария уже изменились");
    }
    mark_owner(db, owner);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIRST: &str = "1111111111111111";
    const OTHER: &str = "2222222222222222";
    fn view() -> Value {
        json!({"active":OTHER,"preferred":"CHANNEL-alpha","scenarios":[
            {"id":FIRST,"kind":"all","builtin":true,"name":"All"},
            {"id":OTHER,"name":"Provider","profile":"profile-beta"}]})
    }
    fn data() -> Value {
        json!({"main_channel":"CHANNEL-alpha","network":{"clients":[
            {"id":"a","name":"device","address":"192.168.10.0/24","route":format!("SCENARIO:{FIRST}"),"enabled":true},
            {"id":"b","name":"device","address":"192.168.11.9","route":format!("SCENARIO:{FIRST}:DIRECT"),"enabled":true},
            {"id":"c","name":"device","address":"192.168.12.0/24","route":format!("SCENARIO:{OTHER}"),"enabled":true},
            {"id":"d","name":"device","address":"192.168.13.8","route":format!("SCENARIO:{FIRST}"),"enabled":false},
            {"id":"e","name":"device","address":"192.168.14.8","route":"RULES","enabled":true}]},
            "automation":{"tasks":{"one":{"owner_scenario":FIRST},"any":{"name":"shared"}}}})
    }
    #[test]
    fn new_assignments_check_both_profile_and_explicit_transport() {
        let mut v=view();
        v["nodes"]=json!([
            {"name":"alpha","enabled":true},
            {"name":"off","enabled":false},
            {"name":"gone","enabled":true,"stale":true},
            {"name":"profile-beta","enabled":false,"profile":true},
            {"name":"profile-pinned","enabled":true,"personal_only":true}
        ]);
        let client=|route:&str|json!({"clients":[{"id":"a","address":"10.0.0.2","enabled":true,"route":route}]});
        let old=client("RULES");
        for route in ["CHANNEL-off","CHANNEL-gone","CHANNEL-missing","CHANNEL-profile-pinned",
            "CHANNEL-profile-beta","SCENARIO:1111111111111111:CHANNEL-off"] {
            assert_eq!(validate_client_changes(&old,&client(route),&v),Err(DISABLED_NODE),"{route}");
        }
        for route in [format!("SCENARIO:{OTHER}"),format!("SCENARIO:{OTHER}:CHANNEL-alpha")]{
            assert_eq!(validate_client_changes(&old,&client(&route),&v),Err(DISABLED_PROFILE));
        }
        for route in ["RULES","BYPASS","DIRECT","TRANSIT","REJECT","LOADBALANCE","CHANNEL-alpha",
            "SCENARIO:1111111111111111","SCENARIO:1111111111111111:CHANNEL-alpha"] {
            validate_client_changes(&old,&client(route),&v).unwrap();
        }
        v["nodes"][3]["enabled"]=true.into();
        validate_client_changes(&old,&client(&format!("SCENARIO:{OTHER}")),&v).unwrap();
        v["preferred"]="CHANNEL-off".into();
        assert_eq!(validate_client_changes(&old,&client(&format!("SCENARIO:{FIRST}")),&v),Err(DISABLED_NODE));
        v["automation"]["balancers"]["BAL-off"]=json!({"enabled":false});
        assert_eq!(validate_client_changes(&old,&client("BAL-off"),&v),Err(UNAVAILABLE));
    }

    #[test]
    fn legacy_routes_may_be_removed_but_not_copied_or_reactivated() {
        for route in ["SELECTOR","CHANNEL-off"] {
            let old=json!({"clients":[{"id":"a","address":"10.0.0.2","enabled":true,"route":route}]});
            let mut next=old.clone();
            validate_client_changes(&old,&next,&view()).unwrap();
            next["clients"][0]["enabled"]=false.into();
            validate_client_changes(&old,&next,&view()).unwrap();
            assert!(validate_client_changes(&next,&old,&view()).is_err());
            assert!(validate_client_changes(&json!({}),&next,&view()).is_err());
            next["clients"][0]["address"]="10.0.0.3".into();
            assert!(validate_client_changes(&old,&next,&view()).is_err());
            next["clients"][0]["route"]="RULES".into();
            validate_client_changes(&old,&next,&view()).unwrap();
            validate_client_changes(&old,&json!({}),&view()).unwrap();
        }
    }
    #[test]
    fn no_profile_or_task_for_an_entirely_shadowed_network() {
        let mut db = data();
        db["network"]["clients"] = json!([
            {"id":"a","name":"net","address":"192.168.10.0/31","route":format!("SCENARIO:{OTHER}"),"enabled":true},
            {"id":"b","name":"explicit","address":"192.168.10.0","route":"RULES","enabled":true},
            {"id":"c","name":"explicit","address":"192.168.10.1","route":"DIRECT","enabled":true}]);
        db["automation"]["tasks"]["one"]["owner_scenario"] = OTHER.into();
        let mut vpn = json!({});
        attach(&db["network"], &view(), &mut vpn).unwrap();
        assert_eq!(vpn, json!({}));
        prepare(&mut db, &json!({}), &view()).unwrap();
        assert!(db["automation"]["tasks"]["one"]
            .get("owner_scope")
            .is_none());
        assert!(retarget(&mut db, OTHER, FIRST, "DIRECT").is_err());
    }

    #[test]
    fn pins_default_and_binds_task_once_across_clients() {
        let mut db = data();
        let mut v = view();
        prepare(&mut db, &json!({}), &v).unwrap();
        let before = db.clone();
        v["preferred"] = "DIRECT".into();
        prepare(&mut db, &json!({}), &v).unwrap();
        assert_eq!(db, before);
        assert_eq!(
            db["network"]["clients"][0]["route"],
            format!("SCENARIO:{FIRST}:CHANNEL-alpha")
        );
        assert_eq!(db["automation"]["tasks"]["one"]["owner_scope"], "personal");
        assert!(db["automation"]["tasks"]["any"]
            .get("owner_scope")
            .is_none());
        assert_eq!(
            db["network"]["clients"][2]["route"],
            format!("SCENARIO:{OTHER}")
        );
    }
    #[test]
    fn task_retargets_only_the_enabled_group() {
        let mut db = data();
        let before = db.clone();
        retarget(&mut db, FIRST, OTHER, "CHANNEL-backup").unwrap();
        let rows = list(&db["network"]["clients"]);
        assert!(rows[..2]
            .iter()
            .all(|r| r["route"] == format!("SCENARIO:{OTHER}:CHANNEL-backup")));
        assert_eq!(rows[2..], list(&before["network"]["clients"])[2..]);
        assert_eq!(db["main_channel"], before["main_channel"]);
        assert!(retarget(&mut db, FIRST, FIRST, "DIRECT").is_err());
    }
    #[test]
    fn assignments_require_a_known_scenario_and_a_valid_channel() {
        for invalid in [
            "SCENARIO:",
            "SCENARIO:0000000000000000",
            "SCENARIO:1111111111111111:",
            "SCENARIO:1111111111111111:SELECTOR",
            "SCENARIO:1111111111111111:CHANNEL-X,REJECT",
            "SCENARIO:1111111111111111:SCENARIO:1111111111111111",
        ] {
            assert!(parse(invalid).is_err());
        }
        let mut db = data();
        db["network"]["clients"][0]["route"] = "SCENARIO:deadbeefdeadbeef".into();
        assert!(prepare(&mut db, &json!({}), &view()).is_err());
        let mut vpn = json!({"nodes":[{"proxy":{"name":"profile-beta"}}]});
        let before = vpn.clone();
        assert!(attach(&db["network"], &view(), &mut vpn).is_err());
        attach(&data()["network"], &view(), &mut vpn).unwrap();
        assert_eq!(vpn["nodes"][0]["independent"], true);
        assert!(before["nodes"][0].get("independent").is_none());
        vpn["nodes"][0]["stale"] = true.into();
        assert!(attach(&data()["network"], &view(), &mut vpn).is_err());
    }
    #[test]
    fn isolated_branch_preserves_policy_terms_and_explicit_targets() {
        let child = json!({"rule-providers":{"local":{"type":"file","path":"one.mrs"}},
            "rules":["IP-CIDR,127.0.0.0/8,DIRECT,no-resolve","DOMAIN,deny.invalid,REJECT",
                "IP-CIDR,203.0.113.0/24,CHANNEL-profile-beta,no-resolve","MATCH,SELECTOR"]});
        let mut core = json!({"proxy-groups":[{"name":"CHANNEL-red"}],
            "rules":["DOMAIN,deny.invalid,DIRECT","MATCH,DIRECT"],"dns":{"nameserver":["9.9.9.9"]}});
        let initial = core.clone();
        install_rules(&mut core, &child, "test", "profile-beta", "CHANNEL-red").unwrap();
        assert_eq!(
            core["sub-rules"]["test"],
            json!([
                "DOMAIN,deny.invalid,REJECT",
                "IP-CIDR,203.0.113.0/24,CHANNEL-red,no-resolve",
                "MATCH,CHANNEL-red"
            ])
        );
        assert_eq!(core["rules"], initial["rules"]);
        assert_eq!(core["dns"], initial["dns"]);
        let mut dns = json!({"nameserver":["https://one.invalid/dns-query#SELECTOR&h3","1.1.1.1#DIRECT"],
            "nameserver-policy":{"+.lab":["9.9.9.9#CHANNEL-profile-beta"]}});
        bind_dns(&mut dns, "profile-beta", "CHANNEL-red");
        assert_eq!(
            dns["nameserver"][0],
            "https://one.invalid/dns-query#CHANNEL-red&h3"
        );
        assert_eq!(dns["nameserver"][1], "1.1.1.1#DIRECT");
        assert_eq!(dns["nameserver-policy"]["+.lab"][0], "9.9.9.9#CHANNEL-red");
        core["rule-providers"]["local"]["path"] = "other.mrs".into();
        assert!(install_rules(&mut core, &child, "bad", "profile-beta", "CHANNEL-red").is_err());
        assert!(install_rules(
            &mut core,
            &json!({"rules":["DOMAIN,a.invalid,DIRECT"]}),
            "bad",
            "",
            "DIRECT"
        )
        .is_err());
    }
}
