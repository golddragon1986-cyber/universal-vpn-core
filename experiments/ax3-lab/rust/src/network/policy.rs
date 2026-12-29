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
    #[serde(default = "common", skip_serializing_if = "only_common")]
    members: Vec<String>,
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
    #[serde(default = "common", skip_serializing_if = "only_common")]
    members: Vec<String>,
    target: String,
    enabled: bool,
    #[serde(default)]
    export: bool,
    // Existing rules inherit the original scenario filters until explicitly edited.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dns_answer: Option<DnsAnswer>,
}

fn common() -> Vec<String> {
    vec!["*".into()]
}
fn only_common(members: &[String]) -> bool {
    members.len() == 1 && members[0] == "*"
}
impl Rule {
    fn shared(&self) -> bool {
        self.members.iter().any(|id| id == "*")
    }
}

// Members are stable client row IDs, never addresses or scenario IDs.
// A disabled assignment retains its rules but emits no source prefixes.
pub(super) fn index_members(net: &mut Network) -> Checked<()> {
    let clients: BTreeSet<_> = net.clients.iter()
        .filter(|c| crate::personal::is_route(&c.route))
        .map(|c| c.id.as_str()).collect();
    let rules = net.rules.iter().map(|r| (&r.members,r.enabled,r.export,r.id.clone()));
    let routes = net.routes.iter().map(|r| (&r.members,r.enabled,r.export,format!("route:{}",r.id)));
    for (members, enabled, export, key) in rules.chain(routes) {
        let mut seen = BTreeSet::new();
        if members.is_empty() || members.len() > 513 {
            return Err("Выберите хотя бы одного участника правила");
        }
        for id in members {
            if !seen.insert(id) {
                return Err("Участник правила указан дважды");
            }
            if id == "*" { continue; }
            if !clients.contains(id.as_str()) {
                return Err("Клиент указан в правиле или маршруте. Измените состав участников перед удалением клиента или снятием сценария");
            }
            if enabled {
                net.participants.entry(id.clone()).or_default().push(key.clone());
            }
        }
        if export && !members.iter().any(|id| id == "*") {
            return Err("Передача сетей в RouterOS доступна только при участнике «Общее»");
        }
    }
    Ok(())
}

// The suffix is internal. Neither '#' nor ',' is legal in an assignment
// or a row ID. Equal ordered rule lists share a DNS relay and a sub-table.
fn assignment(net: &Network, row: &Client) -> String {
    match net.participants.get(&row.id) {
        Some(ids) => format!("{}#{}",row.route,ids.join(",")),
        None => row.route.clone(),
    }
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

pub(crate) fn source_contains(cidr:&str,ip:u32)->bool{
    Prefix::parse(cidr).is_ok_and(|p|p.matches(u64::from(ip)))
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
    let mut spans = Vec::new();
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
            if !matches!(row.route.as_str(), "RULES" | "BYPASS")
                && !crate::personal::is_route(&row.route)
            {
                target(&row.route, choices)?;
            }
        }
        spans.push((start, end, row));
    }

    // Keep the legacy CIDR ordering (including the RouterOS policy digest) in
    // unrelated address blocks. In a block with a personal scenario, rank the
    // original intervals, not a range's incidental /32 fragments at the edges.
    spans.sort_by_key(|s| s.0);
    let mut entries = Vec::new();
    let mut from = 0;
    while from < spans.len() {
        let mut to = from + 1;
        let mut upper = spans[from].1;
        while to < spans.len() && spans[to].0 < upper {
            upper = upper.max(spans[to].1);
            to += 1;
        }
        let group = &spans[from..to];
        let scoped = group
            .iter()
            .any(|(_, _, r)| crate::personal::is_route(&r.route));
        for (i, &(start, end, row)) in group.iter().enumerate() {
            let personal = crate::personal::is_route(&row.route);
            if scoped
                && group[..i].iter().any(|&(a, b, other)| {
                    b > start
                        && b - a == end - start
                        && (personal || crate::personal::is_route(&other.route))
                        && (row.route != other.route
                            || net.participants.get(&row.id) != net.participants.get(&other.id))
                })
            {
                return Err("Конфликт политик одинакового приоритета. Уточните адрес или сеть клиента");
            }
            summarize(start, end, |p| {
                if personal {
                    rsc::validate_lan(p)?;
                }
                let width = if scoped { end - start } else { p.end() - p.start };
                entries.push((width, p, row));
                Ok(())
            })?;
        }
        from = to;
    }
    entries.sort_by_key(|(width, _, row)| (*width, &row.id, &row.list));
    let mut result = Vec::new();
    // Disjoint, merged half-open intervals. O(log n) lookup per gap.
    let mut used = BTreeMap::<u64, u64>::new();
    for (_, p, row) in entries {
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
        .map(|(p, row)| (p.start as u32, (p.end() - 1) as u32, assignment(net, row)))
        .collect())
}

pub(crate) fn client_table(data: &Value, id: &str, scenario: &str) -> Checked<Option<String>> {
    let net = super::read(data)?;
    let row = net.clients.iter().find(|r| r.id == id).ok_or("Клиент больше не существует")?;
    if crate::personal::parse(&row.route)?.0 != scenario {
        return Err("Сценарий клиента изменился. Обновите список правил");
    }
    let effective = clients(&net, None)?.iter().any(|(_, r)| r.id == id);
    Ok(effective.then(|| crate::personal::branch(&assignment(&net, row))))
}

pub(super) fn dns_source(net:&Network, id:&str) -> Checked<(Ipv4Addr,String)> {
    let (prefix, row)=clients(net,None)?.into_iter()
        .find(|(_,r)| r.id==id && crate::personal::is_route(&r.route))
        .ok_or("Для проверки DNS нужен действующий клиент с персональным сценарием")?;
    Ok((Ipv4Addr::from(prefix.start as u32),assignment(net,row)))
}

pub(crate) fn assigned_ids(data: &Value) -> Checked<BTreeSet<String>> {
    let net = super::read(data)?;
    Ok(clients(&net, None)?.into_iter()
        .filter(|(_, row)| crate::personal::is_route(&row.route))
        .map(|(_, row)| row.id.clone()).collect())
}

/// One branch per distinct assignment. Only effective source prefixes belong
/// here, including holes for more specific policies and RULES exceptions.
pub(crate) fn scenario_sources(data: &Value) -> Checked<BTreeMap<String, Vec<String>>> {
    let net = super::read(data)?;
    let mut groups = BTreeMap::<String, Vec<String>>::new();
    for (p, row) in clients(&net, None)? {
        if crate::personal::is_route(&row.route) {
            groups.entry(assignment(&net, row)).or_default().push(p.text());
        }
    }
    Ok(groups)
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
fn ranges(value: &str, max: u32) -> bool {
    let parse = |s: &str| {
        s.parse::<u32>()
            .ok()
            .filter(|n| *n <= max && s.bytes().all(|b| b.is_ascii_digit()))
    };
    value.split('/').count() <= 28
        && value.split('/').all(|part| {
            let (lo, hi) = part.split_once('-').unwrap_or((part, part));
            parse(lo).zip(parse(hi)).is_some_and(|(lo, hi)| lo <= hi)
        })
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
    let regex = matches!(
        kind,
        "DOMAIN-REGEX" | "PROCESS-NAME-REGEX" | "PROCESS-PATH-REGEX"
    );
    if !c.children.is_empty()
        || val.is_empty()
        || val.len() > 512
        || val.chars().any(char::is_control)
        || (!regex && val.contains(','))
        || (regex && val.ends_with(",no-resolve"))
        || ((depth > 0 || !regex) && val.contains(['(', ')']))
    {
        return Err("Недопустимое значение условия");
    }
    let valid = match kind {
        "DOMAIN" | "DOMAIN-SUFFIX" => dns::domain(val),
        "DOMAIN-KEYWORD" => !val.chars().any(char::is_whitespace),
        "DOMAIN-WILDCARD" => {
            val.len() <= 253
                && val
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.?*".contains(&b))
        }
        _ if regex => !val.contains("(?=") && !val.contains("(?<") && !val.contains("(?!"),
        "DSCP" => ranges(val, 63),
        "UID" => ranges(val, u32::MAX),
        "IN-TYPE" => val.split('/').all(|t| {
            matches!(
                t.to_ascii_uppercase().as_str(),
                "HTTP"
                    | "HTTPS"
                    | "SOCKS4"
                    | "SOCKS5"
                    | "SHADOWSOCKS"
                    | "SNELL"
                    | "VMESS"
                    | "VLESS"
                    | "REDIR"
                    | "TPROXY"
                    | "TROJAN"
                    | "TUNNEL"
                    | "TUN"
                    | "TUIC"
                    | "HYSTERIA2"
                    | "ANYTLS"
                    | "MIERU"
                    | "SUDOKU"
                    | "TRUSTTUNNEL"
                    | "NAIVE"
                    | "SHADOWQUIC"
                    | "INNER"
            )
        }),
        "IN-NAME" | "IN-USER" | "REMATCH-NAME" => val.split('/').all(|s| !s.trim().is_empty()),
        "PROCESS-NAME" | "PROCESS-PATH" | "PROCESS-NAME-WILDCARD" | "PROCESS-PATH-WILDCARD" => true,
        "IP-SUFFIX" | "SRC-IP-SUFFIX" => val.split_once('/').is_some_and(|(ip, bits)| {
            ip.parse::<std::net::IpAddr>()
                .ok()
                .zip(bits.parse::<u8>().ok())
                .is_some_and(|(addr, len)| len > 0 && len <= if addr.is_ipv4() { 32 } else { 128 })
        }),
        // A catch-all is only a rule. RouterOS exports still require Prefix::parse.
        "IP-CIDR" | "SRC-IP-CIDR" if val == "0.0.0.0/0" => true,
        "IP-CIDR" | "SRC-IP-CIDR" | "IP-CIDR6" if val == "::/0" => true,
        "GEOIP" | "SRC-GEOIP" | "GEOSITE" => val
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.!@".contains(&b)),
        "RULE-SET" => cfg["rule-providers"].get(val).is_some(),
        // Imported pools use IP-CIDR for both address families.
        "IP-CIDR" | "SRC-IP-CIDR" if val.contains(':') => ipv6_network(val),
        "IP-CIDR" | "SRC-IP-CIDR" => Prefix::parse(val).is_ok(),
        "IP-CIDR6" => ipv6_network(val),
        "NETWORK" => matches!(val, "tcp" | "udp"),
        "SRC-PORT" | "DST-PORT" | "IN-PORT" => ports(val),
        "PROTOCOL" => depth == 0 && val == "bittorrent",
        _ => false,
    };
    if !valid {
        return Err("Условие некорректно или набор правил отсутствует в сценарии");
    }
    let extra = if c.no_resolve {
        if !matches!(
            kind,
            "IP-CIDR" | "IP-CIDR6" | "IP-SUFFIX" | "GEOIP" | "RULE-SET"
        ) {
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
        | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "DOMAIN-REGEX" => {
            out.push(c);
            true
        }
        _ => false,
    }
}

pub(super) fn has_domain_destination(value: &Value, domain_providers: &Value) -> bool {
    let Ok(condition) = serde_json::from_value::<Condition>(value.clone()) else { return false };
    let mut leaves = Vec::new();
    destinations(&condition, &mut leaves) && leaves.iter().any(|c| match c.kind.as_str() {
        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "DOMAIN-REGEX" | "GEOSITE" => true,
        "RULE-SET" => domain_providers.as_array().is_some_and(|p| p.iter().any(|k| k == &c.value)),
        _ => false,
    })
}

pub(super) fn rule_answers(
    net: &Network,
    cfg: &Value,
    manual_auto_fake: Option<bool>,
) -> Checked<Vec<Value>> {
    let mut answers = vec![];
    for rule in net.rules.iter().filter(|r| r.enabled && r.shared()) {
        if rule.target == "PASS" {
            continue;
        }
        // Inherit leaves the scenario's ordered filters and fallback intact.
        let Some(mode) = rule.dns_answer else {
            continue;
        };
        // Resolve shared manual rules on every build. Scenario-internal rules
        // are compiled separately, before the shared DNS layer.
        let answer = match (mode, manual_auto_fake, rule.target.as_str()) {
            (DnsAnswer::Auto, Some(true), _) => "fake-ip",
            (DnsAnswer::Auto, Some(false), _) => "real-ip",
            (_, _, "TRANSIT") => "fake-ip",
            (_, _, "REJECT") | (DnsAnswer::Auto, _, "DIRECT") | (DnsAnswer::RealIp, _, _) => "real-ip",
            _ => "fake-ip",
        };
        let start = answers.len();
        let mut leaves = vec![];
        if destinations(&rule.condition, &mut leaves) {
            for c in leaves {
                let value = c.value.trim();
                let domain = match c.kind.as_str() {
                    "GEOSITE" | "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "DOMAIN-REGEX" => {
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
        if !rule.shared() {
            return Err("Личное правило нельзя экспортировать на весь роутер");
        }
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
        if route.enabled && route.members.iter().any(|id| id == "*") {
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
    source_clients: &mut Vec<String>,
) -> Checked<Vec<Value>> {
    let mut result = Vec::new();
    for (network, row) in clients(net, Some(choices))? {
        let route = match row.route.as_str() {
            "RULES" => continue,
            "BYPASS" => "DIRECT",
            route if crate::personal::is_route(route) => {
                let key = crate::personal::branch(&assignment(net, row));
                if !cfg["sub-rules"][key.as_str()]
                    .as_array()
                    .is_some_and(|r| !r.is_empty())
                {
                    return Err("Не удалось подготовить правила персонального сценария клиента");
                }
                let src = network.text();
                source_clients.push(row.id.clone());
                source_clients.push(row.id.clone());
                result.push(format!("SUB-RULE,(SRC-IP-CIDR,{src}),{key}").into());
                // A missing adapter or unsupported transport can make Mihomo
                // continue at the next root rule. Never fall into shared policy.
                result.push(format!("SRC-IP-CIDR,{src},REJECT").into());
                continue;
            }
            other => other,
        };
        source_clients.push(row.id.clone());
        result.push(format!("SRC-IP-CIDR,{},{route}", network.text()).into());
    }
    // Keep ownership parallel to the emitted rules, including deduplication
    // and stable metric sorting. A positive index is a service, negative a
    // manual route and zero a source-only rule. Indexes are one-based.
    sources.resize(result.len(), 0);
    let mut ordered = Vec::new();
    let mut rest = Vec::new();
    for (i, rule) in net.rules.iter().enumerate().filter(|(_, r)| r.enabled && r.shared()) {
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
        if rule.condition.kind == "IP-CIDR"
            && !rule.condition.value.contains(':')
            && rule.condition.value.trim() != "0.0.0.0/0"
        {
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
        .map(|(_, c)| {
            let mut selected = json!({"name":c.name,"address":c.address,"route":c.route});
            if crate::personal::is_route(&c.route) {
                selected["table"] = crate::personal::branch(&assignment(net, c)).into();
            }
            selected
        });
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
mod personal_tests {
    use super::*;

    const A: &str = "SCENARIO:6973dddd3ef9cb6a";
    const B: &str = "SCENARIO:6973dddd3ef9cb6a:CHANNEL-test";

    fn client(id: &str, address: &str, route: &str) -> Value {
        json!({"id":id,"name":"LAN","address":address,"route":route,"enabled":true})
    }

    #[test]
    fn dispatch_and_guard_precede_all_shared_policy() {
        let net = read(&json!({
            "clients":[client("a","10.0.0.8/29",A)],
            "routes":[{"id":"net","name":"network","network":"203.0.113.0/24",
                      "metric":100,"target":"DIRECT","enabled":true}],
            "rules":[{"id":"service","name":"name","condition":{"kind":"DOMAIN","value":"example.org"},
                      "target":"SELECTOR","enabled":true}]
        })).unwrap();
        let mut cfg = json!({"rules":["MATCH,DIRECT"]});
        let choices = super::super::choices(&cfg, &Value::Null);
        let key = crate::personal::branch(A);
        for invalid in [Value::Null, json!([]), json!("MATCH,DIRECT")] {
            cfg["sub-rules"][key.as_str()] = invalid;
            assert!(compile(&net, &cfg, &choices, &mut vec![], &mut vec![]).is_err());
        }
        cfg["sub-rules"][key.as_str()] = json!(["MATCH,REJECT"]);
        let mut owners = vec![];
        let rules = compile(&net, &cfg, &choices, &mut owners, &mut vec![]).unwrap();
        assert_eq!(rules, vec![
            json!(format!("SUB-RULE,(SRC-IP-CIDR,10.0.0.8/29),{key}")),
            json!("SRC-IP-CIDR,10.0.0.8/29,REJECT"),
            json!("IP-CIDR,203.0.113.0/24,DIRECT,no-resolve"),
            json!("DOMAIN,example.org,SELECTOR"),
        ]);
        assert_eq!(owners, [0, 0, -1, 1]);
    }

    #[test]
    fn all_consumers_agree_on_range_edges_hosts_and_subnets() {
        let mut lease = client("z","10.0.0.29",B);
        lease["dhcp_owner"] = "a".repeat(64).into();
        let data = json!({"clients":[
            client("a","10.0.0.1-10.0.0.29",A),
            client("b","10.0.0.0/27",B),
            client("c","10.0.0.8/29","BYPASS"),
            client("x","10.0.0.1/32","RULES"),
            client("y","10.0.0.18/31","DIRECT"),
            lease
        ]});
        let net = read(&data).unwrap();
        let policies = client_policies(&net).unwrap();
        let capture = router_clients(&data).unwrap();
        let groups = scenario_sources(&data).unwrap();
        let mut cfg = json!({});
        for route in [A, B] {
            cfg["sub-rules"][crate::personal::branch(route)] = json!(["MATCH,DIRECT"]);
        }
        let choices = super::super::choices(&cfg, &Value::Null);
        let mut owners = vec![];
        let rules = compile(&net, &cfg, &choices, &mut owners, &mut vec![]).unwrap();
        assert_eq!(owners, vec![0; rules.len()]);
        for octet in 0..32 {
            let address = format!("10.0.0.{octet}");
            let ip = ipv4(&address).unwrap();
            let expected = match octet {
                0 | 29..=31 => B,
                1 => "RULES",
                8..=15 => "BYPASS",
                18..=19 => "DIRECT",
                _ => A,
            };
            assert_eq!(lookup(&net, &address).unwrap()["client"]["route"], expected);
            let dns: Vec<_> = policies.iter()
                .filter(|(a, b, _)| (*a..=*b).contains(&(ip as u32)))
                .map(|(_, _, r)| r.as_str()).collect();
            assert_eq!(dns, [expected]);
            let matches = |s: &str| Prefix::parse(s).unwrap().matches(ip);
            let captured: Vec<_> = capture.iter().filter(|(p, _)| matches(p)).collect();
            let personal: Vec<_> = groups.iter()
                .filter(|(_, networks)| networks.iter().any(|p| matches(p)))
                .map(|(r, _)| r.as_str()).collect();
            if expected == "RULES" {
                assert!(captured.is_empty() && personal.is_empty());
                continue;
            }
            assert_eq!(captured.len(), 1);
            let (cidr, bypass) = captured[0];
            assert_eq!(*bypass, expected == "BYPASS");
            if matches!(expected, A | B) {
                assert_eq!(personal, [expected]);
                let key = crate::personal::branch(expected);
                let line = format!("SUB-RULE,(SRC-IP-CIDR,{cidr}),{key}");
                let pos = rules.iter().position(|v| v == &line).unwrap();
                assert_eq!(rules[pos + 1], format!("SRC-IP-CIDR,{cidr},REJECT"));
            } else {
                assert!(personal.is_empty());
                assert!(rules.contains(&json!(format!("SRC-IP-CIDR,{cidr},DIRECT"))));
            }
        }
    }

    #[test]
    fn conflicts_require_a_more_specific_assignment() {
        for (a, b) in [
            ("10.0.0.1","10.0.0.1/32"),
            ("10.0.0.0/28","10.0.0.0-10.0.0.15"),
            ("10.0.0.3-10.0.0.11","10.0.0.6-10.0.0.14"),
        ] {
            for other in [B, "RULES", "BYPASS", "DIRECT"] {
                let mut data = json!({"clients":[client("a",a,A),client("b",b,other)]});
                assert!(scenario_sources(&data).is_err());
                data["clients"][1]["enabled"] = false.into();
                assert!(scenario_sources(&data).is_ok());
            }
        }
        let legacy = json!({"clients":[client("a","10.0.0.3","DIRECT"),client("b","10.0.0.3","RULES")]});
        assert!(scenario_sources(&legacy).unwrap().is_empty());
        for address in ["8.8.8.8", crate::veth::current().ip.as_str()] {
            assert!(scenario_sources(&json!({"clients":[client("a",address,A)]})).is_err());
        }
    }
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
    fn core_rules_round_trip_without_router_exports() {
        for (kind, val) in [
            ("DOMAIN-WILDCARD", "*.example.org"),
            ("DOMAIN-REGEX", "^a[0-9]{1,3}[.]test$"),
            ("IP-SUFFIX", "192.0.2.1/8"),
            ("DSCP", "0/10-12/63"),
            ("IN-PORT", "7890"),
            ("IN-NAME", "ingress"),
            ("IN-USER", "a/b"),
            ("IN-TYPE", "HTTP/SOCKS5"),
            ("UID", "1000-1003"),
            ("PROCESS-NAME", "example"),
            ("IP-CIDR", "0.0.0.0/0"),
            ("IP-CIDR6", "::/0"),
        ] {
            let mut row = rule(kind, val);
            let mut cfg = config();
            apply(&json!({"rules":[row]}), &mut cfg, &mut json!({})).unwrap();
            assert_eq!(cfg["rules"][0], format!("{kind},{val},SELECTOR"));
            assert_eq!(
                crate::scenario::parse(&format!("{kind},{val}")).unwrap()["value"],
                val
            );
            row["export"] = true.into();
            assert!(rule_exports(&json!({"rules":[row]})).is_err());
        }
        for (kind, val) in [
            ("DOMAIN", "a.org,DIRECT"),
            ("DSCP", "64"),
            ("IP-SUFFIX", "10.1.1.1/33"),
            ("IN-TYPE", "BAD"),
        ] {
            assert!(apply(
                &json!({"rules":[rule(kind,val)]}),
                &mut config(),
                &mut json!({})
            )
            .is_err());
        }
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
        let mut shown = json!({"settings":{"mode":"fake-ip"}});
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
    fn manual_auto_follows_the_dns_tab_while_inherit_keeps_scenario_exceptions() {
        let mut automatic = rule("DOMAIN", "auto.example");
        automatic["dns_answer"] = "auto".into();
        let mut inherited = rule("DOMAIN", "inherit.example");
        inherited["id"] = "second".into();
        let mut fixed = rule("RULE-SET", "news");
        fixed["id"] = "third".into();
        fixed["dns_answer"] = "fake-ip".into();
        let mut data = json!({"rules":[automatic,inherited,fixed]});
        for target in ["SELECTOR", "DIRECT", "TRANSIT", "REJECT"] {
            data["rules"][0]["target"] = target.into();
            for (tab, answer, exception) in [
                ("redir-host", "real-ip", "fake-ip"),
                ("fake-ip", "fake-ip", "real-ip"),
            ] {
                let mut cfg = config();
                // Both scenarios use the FakeIP engine. Their mode and
                // per-domain policies differ, as in a selective preset.
                cfg["dns"]["fake-ip-filter"] = json!([
                    format!("DOMAIN,auto.example,{exception}"),
                    format!("DOMAIN,inherit.example,{exception}"),
                    "MATCH,real-ip"
                ]);
                let mut view = json!({"settings":{"mode":tab}});
                apply(&data, &mut cfg, &mut view).unwrap();
                let filters = cfg["dns"]["fake-ip-filter"].as_array().unwrap();
                let first = |host: &str| filters.iter().filter_map(Value::as_str)
                    .find(|f| f.starts_with(host)).unwrap().rsplit(',').next().unwrap();
                assert_eq!(first("DOMAIN,auto.example,"), answer, "{target} {tab}");
                assert_eq!(first("DOMAIN,inherit.example,"), exception);
                assert_eq!(first("RULE-SET,news,"), "fake-ip");
                assert_eq!(view["network"]["rules"][0]["dns_answer"], "auto");
                assert!(view["network"]["rules"][1].get("dns_answer").is_none());
                assert!(!view["network"]["summary"]["fake_default"].as_bool().unwrap());
            }
        }
    }

    #[test]
    fn manual_auto_does_not_enable_fake_ip_on_a_real_ip_scenario() {
        let mut r = rule("DOMAIN", "sample.example");
        r["condition"] = json!({"kind":"OR","children":[
            {"kind":"DOMAIN-SUFFIX","value":"one.example"},
            {"kind":"DOMAIN-SUFFIX","value":"two.example"},
            {"kind":"DOMAIN-SUFFIX","value":"three.example"}
        ]});
        r["dns_answer"] = "auto".into();
        let mut cfg = config();
        cfg["dns"] = json!({"enhanced-mode":"redir-host"});
        let mut view = json!({"settings":{"mode":"redir-host"}});
        apply(&json!({"rules":[r]}), &mut cfg, &mut view).unwrap();
        assert_eq!(cfg["dns"]["enhanced-mode"], "redir-host");
        assert!(cfg["dns"]["fake-ip-filter"].is_null());
        assert_eq!(view["network"]["summary"]["fake_names"], 0);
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
            apply(&json!({"rules":[r]}), &mut cfg, &mut json!({"settings":{"mode":"redir-host"}})).unwrap();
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
