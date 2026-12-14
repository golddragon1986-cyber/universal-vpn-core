//! IPv4 policy precedence follows client_policy.effective and network_priority.
//! Only packets already reaching the shared core can be affected by this module.
use super::*;
#[path = "clients_rsc.rs"]
pub(super) mod rsc;
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Client {
    id: String,
    name: String,
    address: String,
    route: String,
    enabled: bool,
    #[serde(default)]
    list: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    dhcp_owner: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Route {
    id: String,
    name: String,
    network: String,
    metric: u16,
    target: String,
    enabled: bool,
    #[serde(default)]
    export: bool,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rule {
    id: String,
    name: String,
    condition: Condition,
    target: String,
    enabled: bool,
    #[serde(default)]
    export: bool,
    // Existing rules inherit the original scenario filters until explicitly edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dns_answer: Option<DnsAnswer>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum DnsAnswer {
    Auto,
    FakeIp,
    RealIp,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    children: Vec<Condition>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    no_resolve: bool,
}

fn ipv4(s: &str) -> Checked<u64> {
    s.parse::<Ipv4Addr>()
        .map(|ip| u32::from(ip) as u64)
        .map_err(|_| "Неверный IPv4-адрес")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
struct Prefix {
    start: u64,
    len: u8,
}
impl Prefix {
    fn parse(s: &str) -> Checked<Self> {
        let (ip, n) = s.split_once('/').unwrap_or((s, "32"));
        let start = ipv4(ip)?;
        let len = n
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=32).contains(n))
            .ok_or("Маска сети должна быть от /1 до /32")?;
        if start % (1u64 << (32 - len)) != 0 {
            return Err("Укажите адрес начала сети для выбранной маски");
        }
        Ok(Self { start, len })
    }
    fn end(&self) -> u64 {
        self.start + (1u64 << (32 - self.len))
    }
    fn matches(&self, address: u64) -> bool {
        self.start <= address && address < self.end()
    }
    fn text(&self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.start as u32), self.len)
    }
    fn validate_route(&self) -> Checked<()> {
        for reserved in [
            "0.0.0.0/8",
            "10.0.0.0/8",
            "100.64.0.0/10",
            "127.0.0.0/8",
            "169.254.0.0/16",
            "172.16.0.0/12",
            "192.168.0.0/16",
            "198.18.0.0/16",
            "224.0.0.0/3",
        ] {
            let other = Self::parse(reserved)?;
            if self.start < other.end() && self.end() > other.start {
                return Err("Маршрут пересекается с локальной, служебной сетью или FakeIP");
            }
        }
        Ok(())
    }
}

fn summarize(mut start: u64, end: u64, mut emit: impl FnMut(Prefix) -> Checked<()>) -> Checked<()> {
    while start < end {
        let bits = start
            .trailing_zeros()
            .min(63 - (end - start).leading_zeros());
        emit(Prefix {
            start,
            len: (32 - bits) as u8,
        })?;
        start += 1u64 << bits;
    }
    Ok(())
}

fn clients<'a>(
    net: &'a Network,
    available: Option<&[Value]>,
) -> Checked<Vec<(Prefix, &'a Client)>> {
    let mut entries = Vec::new();
    let mut owners = BTreeSet::new();
    let mut singles = BTreeMap::new();
    for row in &net.clients {
        if row.list.len() > 100 || row.list.chars().any(char::is_control) {
            return Err("Проверьте название списка клиентов");
        }
        let (start, end) = if let Some((a, b)) = row.address.split_once('-') {
            (ipv4(a.trim())?, ipv4(b.trim())? + 1)
        } else {
            let p = Prefix::parse(&row.address)?;
            (p.start, p.end())
        };
        if start >= end
            || start < (1 << 24)
            || end > (224 << 24)
            || start < (128 << 24) && end > (127 << 24)
        {
            return Err("Укажите адрес, CIDR или диапазон IPv4 клиентов");
        }
        let linked = !row.dhcp_owner.is_empty();
        if linked
            && (end - start != 1
                || row.dhcp_owner.len() != 64
                || !row.dhcp_owner.bytes().all(|c| c.is_ascii_hexdigit())
                || !owners.insert(&row.dhcp_owner))
        {
            return Err("Проверьте привязку клиента к аренде DHCP");
        }
        if row.enabled && end - start == 1 {
            if let Some(previous) = singles.insert(start, linked) {
                if linked || previous {
                    return Err(
                        "Конфликт маршрутов. Для этого IP уже задан маршрут вручную или через DHCP",
                    );
                }
            }
        }
        if !row.enabled {
            continue;
        }
        if let Some(choices) = available {
            if !matches!(row.route.as_str(), "RULES" | "BYPASS") {
                target(&row.route, choices)?;
            }
        }
        summarize(start, end, |p| {
            entries.push((p, row));
            Ok(())
        })?;
    }
    entries.sort_by_key(|(p, row)| (32 - p.len, &row.id, &row.list));
    let mut result = Vec::new();
    // Disjoint, merged half-open intervals. O(log n) lookup per gap.
    let mut used = BTreeMap::<u64, u64>::new();
    for (p, row) in entries {
        let mut next = p.start;
        if let Some((_, stop)) = used.range(..=next).next_back() {
            next = next.max(*stop);
        }
        if next >= p.end() {
            continue;
        }
        let mut emit = |piece| {
            if result.len() >= 4096 {
                return Err("Слишком много пересечений сетей клиентов");
            }
            result.push((piece, row));
            Ok(())
        };
        for (&a, &b) in used.range(next..p.end()) {
            summarize(next, a, &mut emit)?;
            next = next.max(b);
        }
        summarize(next, p.end(), emit)?;
        let mut begin = p.start;
        let mut end = p.end();
        if let Some((&a, &b)) = used.range(..=begin).next_back() {
            if b >= begin {
                begin = a;
                end = end.max(b);
            }
        }
        while let Some((&a, &b)) = used.range(begin..=end).next() {
            used.remove(&a);
            end = end.max(b);
        }
        used.insert(begin, end);
    }
    Ok(result)
}

pub(super) fn client_policies(net: &Network) -> Checked<Vec<(u32, u32, String)>> {
    Ok(clients(net, None)?
        .into_iter()
        .map(|(p, row)| (p.start as u32, (p.end() - 1) as u32, row.route.clone()))
        .collect())
}

/// Resolve exceptions here once, with exactly the same priority as the core.
pub(crate) fn router_clients(data: &Value) -> Checked<BTreeMap<String, bool>> {
    let net = super::read(data)?;
    let mut result = BTreeMap::new();
    for (p, row) in clients(&net, None)? {
        if row.route == "RULES" {
            continue;
        }
        rsc::validate_lan(p)?;
        result.insert(p.text(), row.route == "BYPASS");
    }
    Ok(result)
}

fn ports(s: &str) -> bool {
    s.len() <= 256
        && s.split('/').all(|part| {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let num = |n: &str| {
                n.parse::<u16>()
                    .ok()
                    .filter(|v| *v > 0 && n.bytes().all(|c| c.is_ascii_digit()))
            };
            matches!((num(a),num(b)),(Some(left),Some(right)) if left<=right)
        })
}
fn ipv6_network(s: &str) -> bool {
    let Some((ip, n)) = s.split_once('/') else {
        return false;
    };
    match (ip.parse::<Ipv6Addr>(), n.parse::<u8>()) {
        (Ok(ip), Ok(n @ 1..=128)) => u128::from(ip).trailing_zeros() >= 128 - u32::from(n),
        _ => false,
    }
}
fn condition(
    c: &Condition,
    depth: u8,
    cfg: &Value,
    target: Option<&str>,
    budget: &mut usize,
) -> Checked<String> {
    if depth > 12 || *budget == 0 {
        return Err("Слишком сложное правило, разрешено 12 уровней и 128 условий");
    }
    *budget -= 1;
    let suffix = target.map(|s| format!(",{s}")).unwrap_or_default();
    let kind = c.kind.as_str();
    if matches!(kind, "AND" | "OR" | "NOT") {
        if c.no_resolve
            || !c.value.is_empty()
            || if kind == "NOT" {
                c.children.len() != 1
            } else {
                c.children.len() < 2
            }
        {
            return Err("Для НЕ нужно одно условие, для И и ИЛИ — минимум два");
        }
        let mut parts = Vec::new();
        for sub in &c.children {
            parts.push(format!(
                "({})",
                condition(sub, depth + 1, cfg, None, budget)?
            ));
        }
        return Ok(format!("{kind},({}){suffix}", parts.join(",")));
    }
    let val = c.value.trim();
    if !c.children.is_empty()
        || val.is_empty()
        || val.len() > 512
        || val.chars().any(char::is_control)
        || val.contains(',')
        || ((depth > 0 || kind != "DOMAIN-REGEX") && val.contains(['(', ')']))
    {
        return Err("Недопустимое значение условия");
    }
    let valid = match kind {
        "DOMAIN" | "DOMAIN-SUFFIX" => dns::domain(val),
        "DOMAIN-KEYWORD" => !val.chars().any(char::is_whitespace),
        "DOMAIN-REGEX" => !val.contains("(?=") && !val.contains("(?<"),
        "GEOIP" | "SRC-GEOIP" | "GEOSITE" => val
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.!@".contains(&b)),
        "RULE-SET" => cfg["rule-providers"].get(val).is_some(),
        // Imported pools use IP-CIDR for both address families.
        "IP-CIDR" | "SRC-IP-CIDR" if val.contains(':') => ipv6_network(val),
        "IP-CIDR" | "SRC-IP-CIDR" => Prefix::parse(val).is_ok(),
        "IP-CIDR6" => ipv6_network(val),
        "NETWORK" => matches!(val, "tcp" | "udp"),
        "SRC-PORT" | "DST-PORT" => ports(val),
        "PROTOCOL" => depth == 0 && val == "bittorrent",
        _ => false,
    };
    if !valid {
        return Err("Условие некорректно или набор правил отсутствует в сценарии");
    }
    let extra = if c.no_resolve {
        if !matches!(kind, "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET") {
            return Err("Здесь нельзя отключать разрешение имён");
        }
        ",no-resolve"
    } else {
        ""
    };
    Ok(format!("{kind},{val}{suffix}{extra}"))
}

// A route or a DNS reply cannot preserve qualifiers such as source, port,
// negation or conjunction. Only decompose an unconditional union.
fn destinations<'a>(c: &'a Condition, out: &mut Vec<&'a Condition>) -> bool {
    match c.kind.as_str() {
        "OR" => c.children.iter().all(|child| destinations(child, out)),
        "IP-CIDR" | "IP-CIDR6" | "GEOIP" | "RULE-SET" | "GEOSITE" | "DOMAIN" | "DOMAIN-SUFFIX"
        | "DOMAIN-KEYWORD" | "DOMAIN-REGEX" => {
            out.push(c);
            true
        }
        _ => false,
    }
}

pub(super) fn rule_answers(net: &Network, cfg: &Value) -> Checked<Vec<Value>> {
    let mut answers = vec![];
    for rule in net.rules.iter().filter(|r| r.enabled) {
        if rule.target == "PASS" {
            continue;
        }
        let Some(mode) = rule.dns_answer else {
            continue;
        };
        let answer = match (rule.target.as_str(), mode) {
            ("TRANSIT", _) => "fake-ip",
            ("REJECT", _) | ("DIRECT", DnsAnswer::Auto) | (_, DnsAnswer::RealIp) => "real-ip",
            _ => "fake-ip",
        };
        let start = answers.len();
        let mut leaves = vec![];
        if destinations(&rule.condition, &mut leaves) {
            for c in leaves {
                let value = c.value.trim();
                let domain = match c.kind.as_str() {
                    "GEOSITE" | "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-REGEX" => {
                        true
                    }
                    "RULE-SET" => matches!(
                        cfg["rule-providers"][value]["behavior"].as_str(),
                        Some("domain" | "classical")
                    ),
                    _ => false,
                };
                if domain {
                    answers.push(format!("{},{value},{answer}", c.kind).into());
                }
            }
        }
        if answers.len() == start && !matches!(mode, DnsAnswer::Auto) {
            return Err(
                "Ответ DNS можно задать для домена или доменного набора без дополнительных условий",
            );
        }
    }
    Ok(answers)
}

// Take only explicit IPv4 literals. Never fetch or expand changing geodata
// when calculating RouterOS changes, including deletion and rollback.
pub(crate) fn rule_exports(data: &Value) -> Checked<Vec<String>> {
    let mut prefixes = Vec::new();
    for row in data["rules"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["enabled"] == true && r["export"] == true)
    {
        let rule = Rule::deserialize(row).map_err(|_| "Проверьте поля правила для RouterOS")?;
        if matches!(rule.target.as_str(), "DIRECT" | "TRANSIT" | "PASS") {
            return Err("Через RouterOS экспортируют только VPN-маршруты и блокировки");
        }
        let mut leaves = vec![];
        let error = "Для RouterOS нужны явные IPv4-сети назначения без дополнительных условий";
        if !destinations(&rule.condition, &mut leaves) {
            return Err(error);
        }
        let start = prefixes.len();
        for c in leaves {
            if c.kind == "IP-CIDR" && !c.value.contains(':') {
                prefixes.push(Prefix::parse(c.value.trim())?.text());
            }
        }
        if prefixes.len() == start {
            return Err(error);
        }
    }
    Ok(prefixes)
}

fn ordered_routes(net: &Network) -> Checked<Vec<(u16, Prefix, &Route)>> {
    let mut result = Vec::new();
    for route in &net.routes {
        if !(1..=254).contains(&route.metric) {
            return Err("Метрика маршрута должна быть от 1 до 254");
        }
        let prefix = Prefix::parse(&route.network)?;
        prefix.validate_route()?;
        if route.export && matches!(route.target.as_str(), "DIRECT" | "TRANSIT") {
            return Err("Через RouterOS экспортируют только VPN-маршруты и блокировки");
        }
        if route.enabled {
            result.push((route.metric, prefix, route));
        }
    }
    result.sort_by_key(|(metric, p, _)| (*metric, 32 - p.len));
    Ok(result)
}

pub(super) fn compile(
    net: &Network,
    cfg: &Value,
    choices: &[Value],
    sources: &mut Vec<i32>,
) -> Checked<Vec<Value>> {
    let mut result = Vec::new();
    for (network, row) in clients(net, Some(choices))? {
        let route = match row.route.as_str() {
            "RULES" => continue,
            "BYPASS" => "DIRECT",
            other => other,
        };
        result.push(format!("SRC-IP-CIDR,{},{route}", network.text()).into());
    }
    // Keep ownership parallel to the emitted rules, including deduplication
    // and stable metric sorting. A positive index is a service, negative a
    // manual route and zero a source-only rule. Indexes are one-based.
    sources.resize(result.len(), 0);
    let mut ordered = Vec::new();
    let mut rest = Vec::new();
    for (i, rule) in net.rules.iter().enumerate().filter(|(_, r)| r.enabled) {
        if rule.target == "PASS" {
            // Validate like any other rule, but continue to the following one.
            condition(&rule.condition, 0, cfg, None, &mut 128)?;
            continue;
        }
        target(&rule.target, choices)?;
        let text = condition(&rule.condition, 0, cfg, Some(&rule.target), &mut 128)?;
        if text.len() > 4096 {
            return Err("Правило длиннее 4096 байт");
        }
        if rule.condition.kind == "IP-CIDR" && !rule.condition.value.contains(':') {
            let prefix = Prefix::parse(rule.condition.value.trim())?;
            ordered.push((100, prefix, text, i as i32 + 1));
        } else {
            rest.push((text, i as i32 + 1));
        }
    }
    let index: BTreeMap<_, _> = net
        .routes
        .iter()
        .enumerate()
        .map(|(i, r)| (r.id.as_str(), -(i as i32) - 1))
        .collect();
    for (metric, prefix, route) in ordered_routes(net)? {
        target(&route.target, choices)?;
        ordered.push((
            metric,
            prefix,
            format!("IP-CIDR,{},{},no-resolve", prefix.text(), route.target),
            index[route.id.as_str()],
        ));
    }
    ordered.sort_by_key(|(m, p, _, _)| (*m, 32 - p.len));
    let mut covered = BTreeSet::new();
    for (_, p, text, owner) in ordered {
        if covered.insert(p) {
            sources.push(owner);
            result.push(text.into());
        }
    }
    for (text, owner) in rest {
        result.push(text.into());
        sources.push(owner);
    }
    Ok(result)
}

pub(super) fn lookup(net: &Network, address: &str) -> Checked<Value> {
    let ip = ipv4(address)?;
    let owner = clients(net, None)?
        .into_iter()
        .find(|(p, _)| p.matches(ip))
        .map(|(_, c)| json!({"name":c.name,"address":c.address,"route":c.route}));
    let routes:Vec<_>=ordered_routes(net)?.into_iter().filter(|(_,p,_)|p.matches(ip))
        .map(|(_,_,route)|json!({"network":route.network,"metric":route.metric,"target":route.target,"name":route.name})).collect();
    Ok(json!({"ok":true,"client":owner,"routes":routes}))
}

pub(crate) fn scenario_condition(
    cfg: &Value,
    attrs: Value,
    target: &str,
    text: &str,
) -> Checked<()> {
    let rule: Condition =
        serde_json::from_value(attrs).map_err(|_| "Проверьте значение условия")?;
    if condition(&rule, 0, cfg, Some(target), &mut 128)? != text {
        return Err("Проверьте синтаксис правила");
    }
    Ok(())
}

#[cfg(test)]
mod service_tests {
    use super::*;
    use crate::network::apply;
    use crate::router::exports;

    fn rule(kind: &str, value: &str) -> Value {
        json!({"id":"first", "name":"Test", "condition":{"kind":kind,"value":value},
               "target":"SELECTOR", "enabled":true})
    }
    fn config() -> Value {
        json!({"rules":["MATCH,DIRECT"],"proxy-groups":[{"name":"TRANSIT"}],
          "rule-providers":{"news":{"behavior":"domain"},"nets":{"behavior":"ipcidr"}},
          "dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule",
                 "fake-ip-filter":["DOMAIN,previous.example,real-ip","MATCH,fake-ip"]}})
    }

    #[test]
    fn pass_has_no_route_or_dns_side_effects() {
        let mut r = rule("DOMAIN", "test.example");
        r["target"] = "PASS".into();
        r["dns_answer"] = "real-ip".into();
        let mut cfg = config();
        let mut shown = json!({});
        apply(&json!({"rules":[r]}), &mut cfg, &mut shown).unwrap();
        assert_eq!(cfg, config());
        assert_eq!(shown["network"]["rules"][0]["target"], "PASS");
    }

    #[test]
    fn legacy_and_disabled_rules_keep_inherited_answers() {
        let mut r = rule("DOMAIN", "test.example");
        let mut cfg = config();
        let mut shown = json!({});
        apply(&json!({"rules":[r]}), &mut cfg, &mut shown).unwrap();
        assert_eq!(cfg["dns"], config()["dns"]);
        assert!(shown["network"]["rules"][0].get("dns_answer").is_none());
        r["enabled"] = false.into();
        r["dns_answer"] = "real-ip".into();
        r["export"] = true.into();
        let mut cfg = config();
        apply(&json!({"rules":[r]}), &mut cfg, &mut shown).unwrap();
        assert_eq!(cfg, config());
        assert!(exports(&json!({"rules":[r]})).unwrap().is_empty());
    }

    #[test]
    fn union_projects_dns_and_router_destinations_separately() {
        let mut r = rule("DOMAIN", "test.example");
        r["condition"] = json!({"kind":"OR","children":[
            {"kind":"DOMAIN-SUFFIX","value":"test.example"},
            {"kind":"IP-CIDR","value":"9.9.9.9","no_resolve":true},
            {"kind":"OR","children":[{"kind":"RULE-SET","value":"news"},
                {"kind":"RULE-SET","value":"nets","no_resolve":true}]}
        ]});
        r["export"] = true.into();
        r["dns_answer"] = "auto".into();
        let data = json!({"rules":[r]});
        let mut cfg = config();
        let mut shown = json!({});
        apply(&data, &mut cfg, &mut shown).unwrap();
        assert_eq!(
            exports(&data).unwrap(),
            BTreeMap::from([("9.9.9.9/32".to_owned(), 100)])
        );
        assert_eq!(
            cfg["dns"]["fake-ip-filter"],
            json!([
                "DOMAIN-SUFFIX,lan,real-ip",
                "DOMAIN-SUFFIX,local,real-ip",
                "DOMAIN,router.lan,real-ip",
                "DOMAIN-SUFFIX,test.example,fake-ip",
                "RULE-SET,news,fake-ip",
                "DOMAIN,previous.example,real-ip",
                "MATCH,fake-ip"
            ])
        );
        assert_eq!(shown["network"]["rules"][0]["export"], true);
        assert_eq!(shown["network"]["rules"][0]["dns_answer"], "auto");
        assert!(cfg["rules"][0].as_str().unwrap().starts_with("OR,"));
    }

    #[test]
    fn answers_respect_target_and_do_not_change_unrelated_names() {
        for (target, mode, expected) in [
            ("TRANSIT", "real-ip", "fake-ip"),
            ("REJECT", "fake-ip", "real-ip"),
            ("SELECTOR", "real-ip", "real-ip"),
            ("DIRECT", "auto", "real-ip"),
            ("DIRECT", "fake-ip", "fake-ip"),
        ] {
            let mut r = rule("DOMAIN", "test.example");
            r["target"] = target.into();
            r["dns_answer"] = mode.into();
            let mut cfg = config();
            apply(&json!({"rules":[r]}), &mut cfg, &mut json!({})).unwrap();
            assert_eq!(
                cfg["dns"]["fake-ip-filter"][3],
                format!("DOMAIN,test.example,{expected}")
            );
        }
        let mut cfg = config();
        cfg["dns"] = json!({"enhanced-mode":"redir-host"});
        let mut r = rule("DOMAIN-SUFFIX", "test.example");
        r["dns_answer"] = "fake-ip".into();
        apply(&json!({"rules":[r]}), &mut cfg, &mut json!({})).unwrap();
        assert_eq!(cfg["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(cfg["dns"]["fake-ip-filter"][4], "MATCH,real-ip");
    }

    #[test]
    fn no_broadening_of_qualified_or_source_rules() {
        let mut r = rule("DOMAIN", "test.example");
        r["condition"] = json!({"kind":"AND","children":[
            {"kind":"DOMAIN","value":"test.example"},{"kind":"DST-PORT","value":"443"}]});
        r["dns_answer"] = "auto".into();
        let mut cfg = config();
        apply(&json!({"rules":[r]}), &mut cfg, &mut json!({})).unwrap();
        assert_eq!(cfg["dns"], config()["dns"]);
        for mode in ["bogus", "fake-ip", "real-ip"] {
            r["dns_answer"] = mode.into();
            assert!(apply(&json!({"rules":[r]}), &mut config(), &mut json!({})).is_err());
        }
        r["export"] = true.into();
        for condition in [
            json!({"kind":"NOT","children":[{"kind":"IP-CIDR","value":"9.9.9.9"}]}),
            json!({"kind":"SRC-IP-CIDR","value":"9.9.9.9"}),
            json!({"kind":"IP-CIDR","value":"2001:db8::/32"}),
            json!({"kind":"GEOIP","value":"FR"}),
            json!({"kind":"IP-CIDR","value":"192.168.10.0/24"}),
            json!({"kind":"IP-CIDR","value":"8.8.8.0/24"}),
        ] {
            r["condition"] = condition;
            assert!(exports(&json!({"rules":[r]})).is_err());
        }
    }

    #[test]
    fn combined_export_limits_and_duplicates_are_checked_in_draft() {
        let mut r = rule("IP-CIDR", "9.9.9.9");
        r["export"] = true.into();
        for target in ["DIRECT", "TRANSIT"] {
            r["target"] = target.into();
            assert!(exports(&json!({"rules":[r]})).is_err());
        }
        r["target"] = "SELECTOR".into();
        let mut routes: Vec<_> = (0..128)
            .map(|i| {
                json!({
                    "id":format!("r{i}"),"name":"test","network":format!("9.10.11.{i}"),
                    "metric":10,"target":"SELECTOR","enabled":true,"export":true
                })
            })
            .collect();
        assert!(crate::network::read(&json!({"routes":routes,"rules":[r]})).is_err());
        routes.pop();
        assert!(crate::network::read(&json!({"routes":routes,"rules":[r]})).is_ok());
        routes[0]["network"] = "9.9.9.9/32".into();
        assert!(crate::network::read(&json!({"routes":routes,"rules":[r]})).is_err());
    }
}
