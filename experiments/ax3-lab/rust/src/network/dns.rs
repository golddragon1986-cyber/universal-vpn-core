//! DNS policy generation. Inherited settings (including provider URLs) never enter the editor.
use super::*;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub mode: String,
    pub addresses: Vec<String>,
    #[serde(default)]
    pub zones: Vec<String>,
    pub route: String,
    pub fake_ip: Option<bool>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Host {
    id: String,
    name: String,
    enabled: bool,
    addresses: Vec<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Zone {
    id: String,
    name: String,
    enabled: bool,
    #[serde(default = "include_subdomains")]
    subdomains: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    original: String,
    #[serde(skip)]
    resolver: Option<Value>,
}

fn include_subdomains() -> bool {
    true
}

impl Zone {
    fn key(&self) -> String {
        format!(
            "{}{}",
            if self.subdomains { "+." } else { "" },
            self.name.to_ascii_lowercase()
        )
    }
    fn filter(&self) -> String {
        let kind = if self.subdomains {
            "DOMAIN-SUFFIX"
        } else {
            "DOMAIN"
        };
        format!("{kind},{},real-ip", self.name.to_ascii_lowercase())
    }
}

pub(super) fn router_dns(address: &str) -> bool {
    let host = address.split_once('#').map_or(address, |(host, _)| host);
    crate::veth::current().is_router_dns(host)
}

// Read the actual scenario policy after native::fix_dns. Keep derived rows
// out of the stored draft. A manual override can be removed to restore it.
pub(super) fn local_zones(net: &mut Network, cfg: &mut Value, shown: &mut Value) -> Checked<()> {
    let mut keys = BTreeSet::new();
    let mut overrides = BTreeSet::new();
    for row in &net.zones {
        let key = row.key();
        if !keys.insert(key.clone()) {
            return Err("Локальная зона уже добавлена");
        }
        if !row.original.is_empty() {
            if !domain(row.original.trim_start_matches("+."))
                || !overrides.insert(row.original.clone())
            {
                return Err("Проверьте исходную зону RouterOS");
            }
        }
    }
    let mut inherited = BTreeSet::new();
    let mut removed = BTreeSet::new();
    if let Some(policy) = cfg
        .pointer_mut("/dns/nameserver-policy")
        .and_then(Value::as_object_mut)
    {
        policy.retain(|name, target| {
            let servers = target
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(&*target));
            if servers.is_empty() || !servers.iter().all(|v| v.as_str().is_some_and(router_dns)) {
                return true;
            }
            let items: Vec<_> = name
                .split(',')
                .map(|s| s.trim().trim_end_matches('.').to_ascii_lowercase())
                .collect();
            if items
                .iter()
                .any(|s| !domain(s.strip_prefix("+.").unwrap_or(s)))
            {
                return true;
            }
            for key in items {
                if !inherited.insert(key.clone()) {
                    continue;
                }
                let row = Zone {
                    id: String::new(),
                    enabled: true,
                    subdomains: key.starts_with("+."),
                    name: key.trim_start_matches("+.").to_owned(),
                    original: String::new(),
                    resolver: Some(target.clone()),
                };
                if keys.contains(&key) || overrides.contains(&key) {
                    removed.insert(row.filter());
                } else {
                    net.zones.push(row);
                }
            }
            false
        });
    }
    if !removed.is_empty() {
        if let Some(filters) = cfg
            .pointer_mut("/dns/fake-ip-filter")
            .and_then(Value::as_array_mut)
        {
            filters.retain(|item| !item.as_str().is_some_and(|s| removed.contains(s)));
        }
    }
    shown["inherited_zones"] = json!(inherited);
    Ok(())
}

pub(crate) fn domain(s: &str) -> bool {
    s.len() <= 253
        && s.split('.').all(|v| {
            (1..=63).contains(&v.len())
                && !v.starts_with('-')
                && !v.ends_with('-')
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        && s.rsplit('.')
            .next()
            .is_some_and(|p| p.bytes().any(|b| b.is_ascii_alphabetic()))
}

fn public(s: &str) -> bool {
    if let Ok(ip) = s.parse::<Ipv4Addr>() {
        return !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 168, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        );
    }
    domain(s)
        && !s.contains('_')
        && s.rsplit_once('.').is_some_and(|(_, last)| {
            last.len() >= 2
                && (last.bytes().all(|b| b.is_ascii_alphabetic()) || last.starts_with("xn--"))
                && !matches!(
                    last.to_ascii_lowercase().as_str(),
                    "localhost"
                        | "local"
                        | "lan"
                        | "home"
                        | "corp"
                        | "internal"
                        | "intranet"
                        | "private"
                        | "localdomain"
                        | "arpa"
                        | "invalid"
                        | "example"
                        | "test"
                        | "onion"
                )
        })
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Endpoint {
    Udp(SocketAddr),
    Tcp(SocketAddr),
    Doh(String),
    Tls(String),
    Quic(String),
    H3(String),
}
impl Endpoint {
    pub fn parse(address: &str) -> Checked<Self> {
        let h3 = address
            .strip_suffix("#h3")
            .or_else(|| address.strip_suffix("#h3=true"));
        let address = h3.unwrap_or(address);
        if h3.is_some() && !address.starts_with("https://") {
            return Err("HTTP/3 доступен только для DNS через HTTPS");
        }
        if address.len() > 320
            || address.contains(['#', '@', '?', '&', '\\'])
            || address.chars().any(|c| c.is_control() || c.is_whitespace())
        {
            return Err("Нужен адрес DNS без логина, ключей и параметров");
        }
        let (scheme, rest) = address.split_once("://").unwrap_or(("udp", address));
        // A bare IPv6 literal (including a final :53) is the address itself.
        // Only a bracketed literal can specify a separate port.
        if matches!(scheme, "udp" | "tcp") && (rest.starts_with('[') || rest.matches(':').count() > 1) {
            let bad = "Укажите публичный IPv6-адрес DNS. Для порта используйте [IPv6]:порт";
            if rest.contains('%') { return Err(bad); }
            let socket = if let Ok(ip) = rest.parse::<Ipv6Addr>() {
                SocketAddr::new(ip.into(), 53)
            } else if let Some(inner) = rest.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                SocketAddr::new(inner.parse::<Ipv6Addr>().map_err(|_| bad)?.into(), 53)
            } else {
                rest.parse::<SocketAddr>().map_err(|_| bad)?
            };
            if !socket.ip().to_canonical().is_ipv6() || socket.port() == 0 || !crate::fetch::public(socket.ip()) {
                return Err(bad);
            }
            return Ok(if scheme == "udp" { Self::Udp(socket) } else { Self::Tcp(socket) });
        }
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (host, port) = match authority.split_once(':') {
            Some((h, n)) => (
                h,
                n.parse::<u16>()
                    .ok()
                    .filter(|v| *v != 0 && n.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or("Недопустимый порт DNS")?,
            ),
            None => (
                authority,
                match scheme {
                    "https" => 443,
                    "tls" => 853,
                    _ => 53,
                },
            ),
        };
        if !public(host) {
            return Err("Укажите общедоступный DNS-сервер");
        }
        match scheme {
            "https"
                if path.is_empty()
                    || path.split('/').all(|segment| {
                        !matches!(segment, "" | "." | "..")
                            && segment
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
                    }) =>
            {
                let url = format!(
                    "https://{authority}/{}",
                    if path.is_empty() { "dns-query" } else { path }
                );
                Ok(if h3.is_some() {
                    Self::H3(url)
                } else {
                    Self::Doh(url)
                })
            }
            "quic" if path.is_empty() => Ok(Self::Quic(format!("quic://{authority}"))),
            "tls" if path.is_empty() => Ok(Self::Tls(format!("tls://{authority}"))),
            "tcp" | "udp" if path.is_empty() => {
                let socket = SocketAddr::new(
                    host.parse::<Ipv4Addr>().map_err(|_| "Для UDP и TCP задайте IP-адрес")?.into(),
                    port,
                );
                Ok(if scheme == "udp" {
                    Self::Udp(socket)
                } else {
                    Self::Tcp(socket)
                })
            }
            _ => Err("Укажите IP-адрес, udp://, tcp://, tls:// quic:// или https://сервер/путь"),
        }
    }
    fn upstream(&self, route: &str) -> String {
        let text = match self {
            Self::Udp(a) => format!("udp://{a}"),
            Self::Tcp(a) => format!("tcp://{a}"),
            Self::Doh(s) | Self::Tls(s) | Self::Quic(s) => s.clone(),
            Self::H3(s) if route == "INHERIT" => return format!("{s}#h3=true"),
            Self::H3(s) => return format!("{s}#{route}&h3=true"),
        };
        if route == "INHERIT" {
            text
        } else {
            format!("{text}#{route}")
        }
    }
}

pub(super) const FORWARD_PORT: u16 = 11500;
// Up to 200 rows per scope. The shared and scenario row at index 0 must
// never point at the same socket, even when both groups have the same ID.
const SCENARIO_PORT: u16 = 12400;
const MAX_SERIAL: usize = 16;
type Forwarders = Vec<(u16, Vec<Endpoint>)>;

fn sequential(group: &Group) -> bool {
    group.enabled && group.mode == "serial" && group.addresses.len() > 1
}

fn serial_port(groups: &[Group], index: usize, base: u16) -> u16 {
    // Multiple serial scenario groups with exactly the same scope must not
    // race as parallel Mihomo resolvers. Preserve editor and server order.
    let first = if base == SCENARIO_PORT && sequential(&groups[index]) {
        groups[..index]
            .iter()
            .position(|g| sequential(g) && g.zones == groups[index].zones)
    } else {
        None
    };
    base + first.unwrap_or(index) as u16
}

fn serial_groups(groups: &[Group], base: u16) -> Checked<Forwarders> {
    let mut list: Forwarders = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        if !sequential(g) {
            continue;
        }
        if g.route != "DIRECT" {
            return Err(
                "Для последовательного опроса нескольких DNS выберите прямой маршрут (DIRECT)",
            );
        }
        let port = serial_port(groups, i, base);
        let mut endpoints = Vec::new();
        for addr in &g.addresses {
            let dest = Endpoint::parse(addr)?;
            if matches!(dest, Endpoint::Tls(_) | Endpoint::Quic(_) | Endpoint::H3(_)) {
                return Err(
                    "Для DoT, DoQ и HTTP/3 выберите параллельный режим или отдельную DNS-группу",
                );
            }
            endpoints.push(dest);
        }
        if let Some((_, existing)) = list.iter_mut().find(|(p, _)| *p == port) {
            if existing.len() + endpoints.len() > 32 {
                return Err("Для одной области последовательного опроса доступно до 32 серверов");
            }
            existing.extend(endpoints);
        } else {
            if list.len() >= MAX_SERIAL {
                return Err("Можно включить до 16 последовательных DNS-групп");
            }
            list.push((port, endpoints));
        }
    }
    Ok(list)
}

pub(super) fn scenario_forwarders(settings: &Value) -> Checked<Forwarders> {
    // Same precedence as legacy_scenario::apply. Ordinary imported documents
    // and subscription profiles keep DNS groups at different paths.
    let rows = settings
        .get("dns_groups")
        .or_else(|| settings.pointer("/legacy/document/profile/dns/groups"))
        .or_else(|| settings.pointer("/legacy/document/dns_groups"));
    let Some(rows) = rows else {
        return Ok(Vec::new());
    };
    if !rows.as_array().is_some_and(|items| {
        items.iter().any(|g| {
            g["enabled"] == true
                && g["mode"] == "serial"
                && g["addresses"].as_array().is_some_and(|a| a.len() > 1)
        })
    }) {
        return Ok(Vec::new());
    }
    let source = read(&json!({"groups": rows}))?;
    serial_groups(&source.groups, SCENARIO_PORT)
}

pub(super) fn forwarders(net: &Network) -> Checked<Forwarders> {
    let mut all = serial_groups(&net.groups, FORWARD_PORT)?;
    if all.len() + net.scenario_serial.len() > MAX_SERIAL {
        return Err("Можно включить до 16 последовательных DNS-групп вместе со сценарием");
    }
    all.extend(net.scenario_serial.iter().cloned());
    Ok(all)
}

fn scenario_resolver(net: &Network, raw: &Value) -> bool {
    raw.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .any(|s| {
            s.strip_prefix("udp://127.0.0.1:")
                .and_then(|s| s.strip_suffix("#DIRECT"))
                .and_then(|p| p.parse::<u16>().ok())
                .is_some_and(|port| net.scenario_serial.iter().any(|(p, _)| *p == port))
        })
}

// Keep rule-provider names case-sensitive. Emit a separate rule for each
// GeoSite or rule-set list member so commas never leak into FakeIP rules.
fn selectors(raw: &str) -> Checked<Vec<String>> {
    let raw = raw.trim();
    if let Some((kind, tags)) = raw.split_once(':') {
        if kind.eq_ignore_ascii_case("rule-set") || kind.eq_ignore_ascii_case("geosite") {
            if tags.len() > 4096 || tags.split(',').count() > 64 {
                return Err("Слишком много наборов для одной зоны DNS");
            }
            return tags
                .split(',')
                .map(|tag| {
                    let tag = tag.trim();
                    let key = if kind.eq_ignore_ascii_case("rule-set") {
                        format!("rule-set:{tag}")
                    } else {
                        format!("geosite:{}", tag.to_ascii_lowercase())
                    };
                    selector(&key)?;
                    Ok(key)
                })
                .collect();
        }
    }
    let key = raw.strip_suffix('.').unwrap_or(raw).to_ascii_lowercase();
    selector(&key)?;
    Ok(vec![key])
}

fn selector(zone: &str) -> Checked<(&'static str, &str, String)> {
    if let Some(tag) = zone.strip_prefix("rule-set:") {
        if (1..=256).contains(&tag.len())
            && !tag.contains([',', ':', '(', ')'])
            && !tag.chars().any(|c| c.is_control())
        {
            return Ok(("RULE-SET", tag, zone.into()));
        }
        return Err("Недопустимое имя доменного набора DNS");
    }
    if let Some(tag) = zone.strip_prefix("geosite:") {
        if (1..=80).contains(&tag.len())
            && tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.!@".contains(&b))
        {
            return Ok(("GEOSITE", tag, zone.into()));
        }
        return Err("Недопустимый тег GeoSite");
    }
    if let Some(host) = zone.strip_prefix("full:") {
        if domain(host) {
            return Ok(("DOMAIN", host, host.to_string()));
        }
    }
    let suffix = zone
        .strip_prefix("+.")
        .or_else(|| zone.strip_prefix('.'))
        .unwrap_or(zone);
    if !domain(suffix) {
        return Err("Проверьте домен DNS, допустимы full:домен, geosite:тег и rule-set:имя");
    }
    Ok(("DOMAIN-SUFFIX", suffix, format!("+.{suffix}")))
}

// Expose complete, public policy rows only. A single address carrying a key,
// local resolver, or unsupported route keeps the entire row in the profile.
fn profile_endpoints(raw: &Value, options: &[Value]) -> Option<Vec<(String, Vec<String>)>> {
    let list = raw
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(raw));
    if !(1..=32).contains(&list.len()) {
        return None;
    }
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for item in list {
        let raw = item.as_str()?;
        let (addr, route) = raw.split_once('#').unwrap_or((raw, "INHERIT"));
        let (route, h3) = match route {
            "h3" | "h3=true" => ("INHERIT", true),
            _ => route
                .strip_suffix("&h3=true")
                .map_or((route, false), |r| (r, true)),
        };
        // Do not surface arbitrary DoH paths from a subscription in the panel.
        if addr
            .strip_prefix("https://")
            .and_then(|a| a.split_once('/'))
            .is_some_and(|(_, path)| !matches!(path, "" | "dns-query" | "resolve"))
        {
            return None;
        }
        let addr = if addr == "system://" { "system" } else { addr };
        let addr = if h3 {
            format!("{addr}#h3")
        } else {
            addr.to_owned()
        };
        if !matches!(route, "INHERIT" | "DIRECT" | "TRANSIT" | "LOADBALANCE")
            && !options.iter().any(|o| o["value"] == route)
        {
            return None;
        }
        if !matches!(addr.as_str(), "system" | "rcode://name_error")
            && Endpoint::parse(&addr).is_err()
        {
            return None;
        }
        if groups.last().is_none_or(|(r, _)| r != route) {
            groups.push((route.into(), vec![]));
        }
        groups.last_mut()?.1.push(addr);
    }
    Some(groups)
}

fn profile_zone(key: &str) -> Option<String> {
    let value = if key.contains(':') || key.starts_with("+.") {
        key.to_string()
    } else {
        format!("full:{key}")
    };
    (selectors(&value).ok()?.len() == 1 && selector(&value).ok()?.2 == key).then_some(value)
}

pub(crate) fn dns_scope(cfg: &Value, choices: &Value) -> Value {
    let mut options = choices.as_array().cloned().unwrap_or_default();
    for item in cfg["proxy-groups"].as_array().into_iter().flatten() {
        if let Some(name) = item["name"]
            .as_str()
            .filter(|v| v.starts_with("CHANNEL-profile-"))
        {
            options.push(json!({"value":name}));
        }
    }
    let dns = &cfg["dns"];
    let mut groups: Vec<Group> = vec![];
    let mut retained = 0;
    for (key, raw) in dns["nameserver-policy"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| (Some(key.as_str()), value))
        .chain(std::iter::once((None, &dns["nameserver"])))
    {
        let zone = key.and_then(profile_zone);
        if key.is_some() && zone.is_none() {
            retained += 1;
            continue;
        }
        let Some(list) = profile_endpoints(raw, &options) else {
            retained += 1;
            continue;
        };
        for (route, addresses) in list {
            if let Some(z) = &zone {
                if let Some(g) = groups
                    .iter_mut()
                    .find(|g| g.route == route && g.addresses == addresses && g.zones.len() < 64)
                {
                    g.zones.push(z.clone());
                    continue;
                }
            }
            let n = groups.len() + 1;
            let name = match (&zone, addresses[0].as_str()) {
                (None, _) => "Основная группа".to_owned(),
                (_, "rcode://name_error") => "Блокировка доменов".to_owned(),
                _ => format!("Домены профиля · {n}"),
            };
            groups.push(Group {
                id: format!("scenario-{n}"),
                name,
                mode: "parallel".into(),
                enabled: true,
                route,
                addresses,
                zones: zone.iter().cloned().collect(),
                fake_ip: None,
            });
            if groups.len() > 200 {
                return json!({"groups":[],"retained":retained+1,"oversized":true});
            }
        }
    }
    json!({"groups":groups,"retained":retained})
}

// Changing or disabling an inherited zone must remove the old mapping as
// well. Leave local RouterOS zones and opaque provider URLs untouched.
pub(crate) fn remove_inherited(cfg: &mut Value, choices: &Value) -> Checked<()> {
    let scope = dns_scope(cfg, choices);
    if scope["oversized"] == true {
        return Err("Слишком много групп DNS для ручной замены");
    }
    if let Some(policy) = cfg["dns"]["nameserver-policy"].as_object_mut() {
        for row in scope["groups"].as_array().into_iter().flatten() {
            for z in row["zones"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                policy.remove(&selector(z)?.2);
            }
        }
    }
    Ok(())
}

pub(super) fn compile(
    net: &Network,
    cfg: &mut Value,
    available: &[Value],
    shown: &mut Value,
    manual_auto_fake: Option<bool>,
) -> Checked<()> {
    let answers = policy::rule_answers(net, cfg, manual_auto_fake)?;
    if net.groups.is_empty() && net.hosts.is_empty() && net.zones.is_empty() && answers.is_empty() {
        return Ok(());
    }
    let mut dns = cfg["dns"].clone();
    if !dns.is_object() {
        return Err("Сценарий не поддерживает настройку DNS");
    }
    let mut hosts = cfg["hosts"].clone();
    if hosts.is_null() {
        hosts = json!({});
    }
    if !hosts.is_object() {
        return Err("Неверный формат локальных записей в профиле");
    }
    let mut names = BTreeSet::new();
    let mut filters: Vec<Value> = Vec::new();
    let mut has_hosts = false;
    for h in &net.hosts {
        let host = h.name.to_ascii_lowercase();
        if !domain(&host)
            || !(1..=32).contains(&h.addresses.len())
            || !h.addresses.iter().all(|a| a.parse::<IpAddr>().is_ok())
        {
            return Err("Для локальной записи нужны домен и IPv4 или IPv6");
        }
        if !h.enabled {
            continue;
        }
        if !names.insert(host.clone()) {
            return Err("Локальная запись уже существует");
        }
        has_hosts = true;
        filters.push(format!("DOMAIN,{host},real-ip").into());
        hosts[host] = json!(h.addresses);
    }
    let mut local_keys = BTreeSet::new();
    for z in &net.zones {
        if !domain(&z.name) {
            return Err("Неверное имя локальной зоны");
        }
        if z.enabled && !local_keys.insert(z.key()) {
            return Err("Локальная зона уже добавлена");
        }
    }
    let mut policy = serde_json::Map::new();
    let host_filters = filters.len();
    let scenario = available.iter().any(|o| o["value"] == "INHERIT");
    let base = if scenario {
        SCENARIO_PORT
    } else {
        FORWARD_PORT
    };
    let forwards = if scenario {
        serial_groups(&net.groups, base)?
    } else {
        forwarders(net)?
    };
    // Keep an explicit serial scenario resolver ahead of shared groups.
    let scenario_default = scenario_resolver(net, &dns["nameserver"]);
    let mut defaults: Vec<String> = Vec::new();
    let mut override_default = None;
    let mut first_general = false;
    // Local records take priority. Service answers precede ordinary DNS
    // groups and the scenario's own fallback, in the order of the rules.
    let mut fake = answers
        .iter()
        .any(|v| v.as_str().is_some_and(|s| s.ends_with(",fake-ip")));
    filters.extend(answers);
    let mut scoped = BTreeSet::new();
    let mut enabled = false;
    for (index, g) in net.groups.iter().enumerate() {
        if !matches!(g.mode.as_str(), "serial" | "parallel")
            || !(1..=32).contains(&g.addresses.len())
            || g.zones.len() > 512
        {
            return Err("Нужен режим опроса, от 1 до 32 адресов DNS и до 512 доменов");
        }
        let mut servers = Vec::new();
        let negative = g.addresses.iter().any(|a| a == "rcode://name_error");
        if negative && (g.zones.is_empty() || g.addresses.len() != 1 || g.fake_ip == Some(true)) {
            return Err("Для NXDOMAIN укажите отдельную группу с доменами без FakeIP");
        }
        for s in &g.addresses {
            if s == "rcode://name_error" {
                servers.push(s.clone());
            } else if s == "system" || s == "system://" {
                match g.route.as_str() {
                    "DIRECT" => servers.push("system://#DIRECT".to_owned()),
                    "INHERIT" if scenario => servers.push("system".to_owned()),
                    _ => return Err("Для системного DNS выберите прямой маршрут"),
                }
            } else {
                let parsed = Endpoint::parse(s)?;
                if g.route == "INHERIT" && !matches!(parsed, Endpoint::H3(_)) {
                    servers.push(s.clone());
                } else {
                    servers.push(parsed.upstream(&g.route));
                }
            }
        }
        let mut zones = Vec::new();
        for z in &g.zones {
            zones.extend(selectors(z)?);
            if zones.len() > 512 {
                return Err("В группе DNS должно быть не больше 512 зон");
            }
        }
        if !g.enabled {
            continue;
        }
        enabled = true;
        target(&g.route, available)?;
        if g.route == "REJECT"
            || !g
                .route
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return Err("Выберите допустимый маршрут DNS");
        }
        let port = serial_port(&net.groups, index, base);
        if sequential(g) && forwards.iter().any(|(p, _)| *p == port) {
            servers = vec![format!("udp://127.0.0.1:{port}#DIRECT")];
        }
        if zones.is_empty() {
            if scenario_default {
                continue;
            }
            defaults.extend(servers);
            if !first_general {
                override_default = g.fake_ip;
                first_general = true;
            }
        } else {
            for z in &zones {
                let (kind, payload, key) = selector(z)?;
                if kind == "RULE-SET"
                    && !matches!(
                        cfg["rule-providers"][payload]["behavior"].as_str(),
                        Some("domain" | "classical")
                    )
                {
                    return Err("Для зоны DNS выберите существующий доменный набор правил");
                }
                // Only an explicit match above RouterOS can take its zone.
                // Never race the router against a lower-priority resolver.
                if (index >= net.router_dns_position && local_keys.contains(&key))
                    || scenario_resolver(net, &dns["nameserver-policy"][&key])
                {
                    continue;
                }
                if negative {
                    if policy.contains_key(&key) {
                        return Err("Для NXDOMAIN нужна отдельная зона без других серверов");
                    }
                    filters.insert(0, format!("{kind},{payload},real-ip").into());
                }
                if !first_general && scoped.insert(key.clone()) && !negative {
                    if let Some(mode) = g.fake_ip {
                        fake |= mode;
                        filters.push(
                            format!(
                                "{kind},{payload},{}",
                                if mode { "fake-ip" } else { "real-ip" }
                            )
                            .into(),
                        );
                    }
                }
                // One entry per zone. The order of duplicate matches is the group order.
                if let Some(arr) = policy
                    .entry(key)
                    .or_insert_with(|| json!([]))
                    .as_array_mut()
                {
                    if arr.iter().any(|a| a == "rcode://name_error") {
                        return Err("Не смешивайте NXDOMAIN с другими серверами зоны");
                    }
                    for s in &servers {
                        if !arr.iter().any(|v| v == s) {
                            arr.push(s.clone().into());
                        }
                    }
                }
            }
        }
    }
    if !local_keys.is_empty() {
        // Keep the RealIP guard together with its resolver. A catch-all group
        // never takes private zones, even when placed above the router.
        let mut local = serde_json::Map::new();
        let mut guards = Vec::new();
        for z in net.zones.iter().filter(|z| z.enabled) {
            let key = z.key();
            if policy.contains_key(&key) {
                continue;
            }
            local.insert(key, z.resolver.clone().unwrap_or_else(|| {
                json!([format!("udp://{}:53", crate::veth::current().gateway)])
            }));
            guards.push(Value::from(z.filter()));
        }
        filters.splice(host_filters..host_filters, guards);
        local.append(&mut policy);
        policy = local;
    }
    if !enabled && policy.is_empty() && filters.is_empty() {
        return Ok(());
    }
    if !defaults.is_empty() {
        let mut seen = BTreeSet::new();
        defaults.retain(|v| seen.insert(v.clone()));
        if !dns["direct-nameserver"].is_null() && dns["direct-nameserver"] == dns["nameserver"] {
            dns["direct-nameserver"] = json!(defaults);
        }
        dns["nameserver"] = defaults.into();
    }
    if !policy.is_empty() {
        if !dns["nameserver-policy"].is_null() && !dns["nameserver-policy"].is_object() {
            return Err("Неподдерживаемый тип DNS-политики");
        }
        if let Some(existing) = dns["nameserver-policy"].as_object() {
            for (key, value) in existing {
                if !policy.contains_key(key) {
                    policy.insert(key.clone(), value.clone());
                }
            }
        }
        dns["nameserver-policy"] = policy.into();
    }
    let old_fake = dns["enhanced-mode"] == "fake-ip";
    fake |= override_default == Some(true);
    if (old_fake || fake) && (!filters.is_empty() || override_default.is_some()) {
        let mut combined = vec![
            json!("DOMAIN-SUFFIX,lan,real-ip"),
            json!("DOMAIN-SUFFIX,local,real-ip"),
            json!("DOMAIN,router.lan,real-ip"),
        ];
        combined.extend(filters);
        let mut terminal = if old_fake {
            "MATCH,fake-ip"
        } else {
            "MATCH,real-ip"
        }
        .to_owned();
        if old_fake {
            for item in dns["fake-ip-filter"].as_array().into_iter().flatten() {
                let text = item.as_str().ok_or("Неподдерживаемый фильтр FakeIP")?;
                if dns["fake-ip-filter-mode"] == "rule" {
                    if text.starts_with("MATCH,") {
                        terminal = text.into();
                        break;
                    }
                    combined.push(item.clone());
                } else if matches!(
                    dns["fake-ip-filter-mode"].as_str(),
                    None | Some("blacklist")
                ) {
                    for zone in selectors(text)? {
                        let (kind, payload, _) = selector(&zone)?;
                        combined.push(format!("{kind},{payload},real-ip").into());
                    }
                } else {
                    return Err("Измените режим DNS в профиле перед добавлением фильтров");
                }
            }
        }
        if let Some(d) = override_default {
            terminal = if d { "MATCH,fake-ip" } else { "MATCH,real-ip" }.into();
        }
        combined.push(terminal.into());
        let mut unique = BTreeSet::new();
        combined.retain(|v| unique.insert(v.as_str().unwrap_or_default().to_owned()));
        dns["fake-ip-filter-mode"] = "rule".into();
        dns["fake-ip-filter"] = combined.into();
        if dns["fake-ip-range"].is_null() {
            dns["fake-ip-range"] = "198.18.0.0/16".into();
        }
        dns["enhanced-mode"] = "fake-ip".into();
    }
    shown["serial"] = forwards.len().into();
    if has_hosts {
        dns["use-hosts"] = true.into();
        cfg["hosts"] = hosts;
    }
    cfg["dns"] = dns;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_warp_resolvers_are_one_editable_scenario_group() {
        let addresses = json!(["1.1.1.1", "1.0.0.1", "2606:4700:4700::1111", "2606:4700:4700::1001"]);
        let mut cfg = json!({"dns":{"nameserver":addresses,"enhanced-mode":"redir-host","ipv6":false}});
        let choices = json!([{"value":"DIRECT"}]);
        let scope = dns_scope(&cfg,&choices);
        assert_eq!(scope["retained"],0);
        assert_eq!(scope["groups"].as_array().unwrap().len(),1);
        let mut groups = scope["groups"].clone();
        assert_eq!(groups[0]["addresses"],addresses);
        assert_eq!(groups[0]["route"],"INHERIT");
        crate::network::scenario_groups(&groups,&mut cfg,&choices).unwrap();
        assert_eq!(cfg["dns"]["nameserver"],addresses);
        assert_eq!(cfg["dns"]["ipv6"],false);
        groups[0]["route"]="DIRECT".into();
        crate::network::scenario_groups(&groups,&mut cfg,&choices).unwrap();
        assert_eq!(cfg["dns"]["nameserver"][2],"udp://[2606:4700:4700::1111]:53#DIRECT");
        assert_eq!(dns_scope(&cfg,&choices)["groups"][0]["addresses"][3],"udp://[2606:4700:4700::1001]:53");
        groups[0]["mode"]="serial".into();
        let serial = scenario_forwarders(&json!({"dns_groups":groups})).unwrap();
        assert_eq!(serial[0].1.len(),4);
        assert!(matches!(serial[0].1[3], Endpoint::Udp(a) if a.is_ipv6() && a.port()==53));
    }

    #[test]
    fn core_dns_transports_keep_the_route_and_do_not_expose_subscription_paths() {
        let h3 = Endpoint::parse("https://dns.example.org/dns-query#h3").unwrap();
        assert_eq!(
            h3.upstream("DIRECT"),
            "https://dns.example.org/dns-query#DIRECT&h3=true"
        );
        assert_eq!(
            h3.upstream("INHERIT"),
            "https://dns.example.org/dns-query#h3=true"
        );
        assert_eq!(
            profile_endpoints(&json!(h3.upstream("DIRECT")), &[]).unwrap()[0].1[0],
            "https://dns.example.org/dns-query#h3"
        );
        assert_eq!(
            Endpoint::parse("quic://dns.example.org")
                .unwrap()
                .upstream("VPN"),
            "quic://dns.example.org#VPN"
        );
        let custom = "https://dns.example.org/public/path";
        assert!(Endpoint::parse(custom).is_ok());
        assert!(profile_endpoints(&json!(custom), &[]).is_none());
        for v in [
            "https://dns.example.org/a/../b",
            "https://dns.example.org/#DIRECT",
            "quic://127.0.0.1",
            "https://192.168.0.1/custom",
            "https://dns.example.org/#h3&proxy=x",
            "tcp://1.1.1.1#h3",
        ] {
            assert!(Endpoint::parse(v).is_err(), "{v}");
        }
    }

    #[test]
    fn public_ipv6_resolvers_preserve_ports_and_protect_private_groups() {
        let v6="2606:4700:4700::53";
        assert_eq!(Endpoint::parse(v6).unwrap().upstream("DIRECT"),"udp://[2606:4700:4700::53]:53#DIRECT");
        assert_eq!(Endpoint::parse("tcp://[2606:4700:4700::1111]:5353").unwrap().upstream("SELECTOR"),
            "tcp://[2606:4700:4700::1111]:5353#SELECTOR");
        for invalid in ["::","::1","fc00::1","fe80::1","ff02::1","2001:db8::1",
            "::ffff:127.0.0.1","[2606:4700:4700::1111]:0","tcp://[2606:4700:4700::1111%3]:53",
            "udp://[::1]:53","https://example.org/a?token=private"] {
            let cfg=json!({"dns":{"nameserver":["1.1.1.1",v6,invalid]}});
            let scope=dns_scope(&cfg,&json!([]));
            assert_eq!(scope["groups"],json!([]));
            assert_eq!(scope["retained"],1);
        }
    }

    #[test]
    fn router_zones_merge_with_draft_without_duplicates_or_public_fallback() {
        let gateway = &crate::veth::current().gateway;
        let udp = format!("udp://{gateway}:53");
        let tcp = format!("tcp://{gateway}:53");
        let base = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule",
            "fake-ip-filter":["DOMAIN,host.office.org,real-ip","MATCH,fake-ip"],
            "nameserver-policy":{"Host.Office.org.":[tcp],
                "+.office.org":[udp],"other.org":["1.1.1.1"]}}});
        let mut cfg = base.clone();
        let mut shown = json!({});
        let mut net =
            read(&json!({"zones":[{"id":"a","name":"OFFICE.org","enabled":true}]})).unwrap();
        local_zones(&mut net, &mut cfg, &mut shown).unwrap();
        assert_eq!(
            shown["inherited_zones"],
            json!(["+.office.org", "host.office.org"])
        );
        assert_eq!(net.zones.len(), 2);
        compile(&net, &mut cfg, &[], &mut shown, None).unwrap();
        let policy = &cfg["dns"]["nameserver-policy"];
        assert_eq!(policy["host.office.org"], json!([tcp]));
        assert_eq!(policy["+.office.org"], json!([udp]));
        assert_eq!(policy["other.org"], json!(["1.1.1.1"]));
        let filters = cfg["dns"]["fake-ip-filter"].as_array().unwrap();
        assert_eq!(
            filters
                .iter()
                .filter(|v| *v == "DOMAIN,host.office.org,real-ip")
                .count(),
            1
        );
        let mut cfg = base;
        let mut net = read(&json!({"zones":[{"id":"b","name":"host.office.org","subdomains":false,"enabled":false}]})).unwrap();
        local_zones(&mut net, &mut cfg, &mut shown).unwrap();
        compile(&net, &mut cfg, &[], &mut shown, None).unwrap();
        assert!(cfg["dns"]["nameserver-policy"]
            .get("host.office.org")
            .is_none());
        assert!(!cfg["dns"]["fake-ip-filter"]
            .as_array()
            .unwrap()
            .contains(&json!("DOMAIN,host.office.org,real-ip")));
    }
    #[test]
    fn dns_group_lists_expand_into_individual_rules() {
        let net = super::super::read(&json!({"groups":[{
            "id":"a","name":"geo","enabled":true,"mode":"parallel","route":"DIRECT",
            "addresses":["1.1.1.1"],"fake_ip":true,
            "zones":["geosite:video,CHAT","RULE-SET:VPN-A,VPN-B","Full:My.Site."]
        }]}))
        .unwrap();
        let cfg = json!({"dns":{"nameserver":["9.9.9.9"]},"rule-providers":{"VPN-A":{"behavior":"domain"},"VPN-B":{"behavior":"classical"}}});
        let routes = [json!({"value":"DIRECT"})];
        let mut out = cfg.clone();
        compile(&net, &mut out, &routes, &mut json!({}), None).unwrap();
        let dns = &out["dns"];
        for (policy, kind) in [
            ("geosite:video", "GEOSITE,video"),
            ("geosite:chat", "GEOSITE,chat"),
            ("rule-set:VPN-A", "RULE-SET,VPN-A"),
            ("rule-set:VPN-B", "RULE-SET,VPN-B"),
            ("my.site", "DOMAIN,my.site"),
        ] {
            assert_eq!(
                dns["nameserver-policy"][policy],
                json!(["udp://1.1.1.1:53#DIRECT"])
            );
            assert!(dns["fake-ip-filter"]
                .as_array()
                .unwrap()
                .contains(&json!(format!("{kind},fake-ip"))));
        }
        for invalid in [json!({"behavior":"ipcidr"}), Value::Null] {
            let mut out = cfg.clone();
            out["rule-providers"]["VPN-A"] = invalid;
            assert!(compile(&net, &mut out, &routes, &mut json!({}), None).is_err())
        }
        for invalid in [
            "geosite:one,",
            "rule-set:",
            "rule-set:A,,B",
            "rule-set:A,(bad)",
        ] {
            assert!(selectors(invalid).is_err());
        }
    }
}
