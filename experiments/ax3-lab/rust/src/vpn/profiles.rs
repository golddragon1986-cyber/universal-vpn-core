//! Compile provider documents at import time. A normal build uses only the
//! immutable base configuration, the compiled definition and local MRS files.
use super::*;
use std::net::IpAddr;
#[path = "happ.rs"]
mod happ;
#[path = "warp.rs"]
mod warp;
pub(super) use warp::import as import_warp;
pub(crate) use warp::dns_defaults as warp_dns_defaults;

const BAD: &str = "Не удалось безопасно перенести профиль, его правила или балансировщик";
const PROBE: &str = "https://www.google.com/generate_204";

pub(super) fn digest(v: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(v.as_ref()))[..16].to_owned()
}
fn tag(v: &Value) -> Checked<&str> {
    let t = s(v);
    if t.is_empty() || t.len() > 96 || !t.chars().all(|c| c.is_alphanumeric() || "_.- ".contains(c))
    {
        return Err(BAD);
    }
    Ok(t)
}
fn atom(v: &str) -> Checked<&str> {
    if v.is_empty() || v.len() > 512 || v.contains([',', '\n', '\r', '\0']) {
        Err(BAD)
    } else {
        Ok(v)
    }
}
fn duration(v: &Value, default: f64) -> Checked<f64> {
    let mut raw = match v {
        Value::Null => return Ok(default),
        Value::String(t) if t.len() <= 80 => t.as_str(),
        _ => return Err(BAD),
    };
    if raw == "0" || raw.is_empty() {
        return Ok(default);
    }
    let mut ms = 0.;
    while !raw.is_empty() {
        let end = raw
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .ok_or(BAD)?;
        let n = raw[..end].parse::<f64>().map_err(|_| BAD)?;
        let (unit, factor) = [
            ("ms", 1.),
            ("ns", 0.000001),
            ("us", 0.001),
            ("µs", 0.001),
            ("s", 1000.),
            ("m", 60000.),
            ("h", 3600000.),
        ]
        .into_iter()
        .find(|(k, _)| raw[end..].starts_with(k))
        .ok_or(BAD)?;
        raw = &raw[end + unit.len()..];
        ms += n * factor;
    }
    if !ms.is_finite() || ms > 86400000. {
        return Err(BAD);
    }
    Ok(ms)
}
pub(super) fn endpoint(raw: &str) -> Checked<&str> {
    let u = Url::parse(raw).map_err(|_| BAD)?;
    let host = u.host_str().ok_or(BAD)?;
    if !matches!(u.scheme(), "http" | "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || u.query().is_some()
        || host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".internal")
        || raw.len() > 512
    {
        return Err(BAD);
    }
    if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        if ip.is_loopback()
            || ip.is_unspecified()
            || ip.is_multicast()
            || match ip.to_canonical() {
                IpAddr::V4(a) => a.is_link_local() || a.is_private() || a.is_loopback(),
                IpAddr::V6(a) => a.is_unicast_link_local() || a.is_unique_local(),
            }
        {
            return Err(BAD);
        }
    } else if !host.contains('.') {
        return Err(BAD);
    }
    Ok(raw)
}
fn prefixes(names: &[String], selectors: &Value) -> Checked<Vec<String>> {
    let selectors = selectors.as_array().ok_or(BAD)?;
    if selectors.len() > 200 || selectors.iter().any(|v| !v.is_string()) {
        return Err(BAD);
    }
    Ok(names
        .iter()
        .filter(|n| selectors.iter().any(|v| n.starts_with(s(v))))
        .cloned()
        .collect())
}
fn policy(profile: &Value, balancer: &Value, names: &[String]) -> Checked<Value> {
    let strategy = s(&balancer["strategy"]["type"]).to_ascii_lowercase();
    let single = balancer.is_null();
    if !single && !matches!(strategy.as_str(), "leastload" | "leastping" | "roundrobin") {
        return Err(BAD);
    }
    let candidates = if single {
        vec![names.first().ok_or(BAD)?.clone()]
    } else {
        prefixes(names, &balancer["selector"])?
    };
    if candidates.is_empty() {
        return Err(BAD);
    }
    let burst = profile["burstObservatory"].is_object();
    let observer = if burst {
        &profile["burstObservatory"]
    } else {
        &profile["observatory"]
    };
    let specified = &observer["subjectSelector"];
    let observe = if specified.is_null() {
        candidates.clone()
    } else {
        prefixes(names, specified)?
    };
    if !observe.iter().any(|n| candidates.contains(n)) {
        return Err(BAD);
    }
    let ping = &observer["pingConfig"];
    let url = if burst {
        ping["destination"]
            .as_str()
            .unwrap_or("https://connectivitycheck.gstatic.com/generate_204")
    } else {
        observer["probeURL"]
            .as_str()
            .or_else(|| observer["probeUrl"].as_str())
            .unwrap_or(PROBE)
    };
    let url = endpoint(if url.is_empty() { PROBE } else { url })?;
    let conn = s(&ping["connectivity"]);
    if !conn.is_empty() {
        endpoint(conn)?;
    }
    let interval = if burst {
        duration(&ping["interval"], 60000.)?
    } else {
        duration(&observer["probeInterval"], 10000.)?
    };
    let probe = json!({"mode":if burst{"burst"}else{"simple"},"url":url,"connectivity":conn,
        "interval_seconds":(interval/1000.).max(10.),"timeout_seconds":(duration(&ping["timeout"],5000.)?/1000.).clamp(0.1,60.),
        "sampling":if burst{ping["sampling"].as_u64().unwrap_or(10).clamp(1,128)}else{1},
        "parallel":if burst||observer["enableConcurrency"]==true{4}else{1}});
    let settings = &balancer["strategy"]["settings"];
    let expected = match strategy.as_str() {
        "leastload" => settings["expected"]
            .as_u64()
            .unwrap_or(1)
            .clamp(1, candidates.len() as u64),
        "leastping" => 1,
        _ => candidates.len() as u64,
    };
    let baselines = list(&settings["baselines"])
        .iter()
        .map(|v| duration(v, 0.))
        .collect::<Checked<Vec<_>>>()?;
    let mut costs = json!({});
    for entry in list(&settings["costs"]) {
        if entry["regexp"] == true {
            return Err(BAD);
        }
        let matcher = s(&entry["match"]);
        let weight = entry["value"]
            .as_f64()
            .filter(|v| *v > 0.)
            .or_else(|| {
                matcher
                    .split(|c: char| !c.is_ascii_digit() && c != '.')
                    .find_map(|n| n.parse::<f64>().ok())
            })
            .unwrap_or(1.);
        if !matcher.is_empty() && weight.is_finite() && weight >= 0. {
            for key in &candidates {
                if costs[key].is_null() && key.contains(matcher) {
                    costs[key] = weight.into()
                }
            }
        }
    }
    Ok(
        json!({"balancer_tag":s(&balancer["tag"]),"candidate_tags":candidates,"observe_tags":observe,
        "fallback_tag":s(&balancer["fallbackTag"]),"expected":expected,"max_rtt_ms":duration(&settings["maxRTT"],0.)?,
        "baselines_ms":baselines,"cost_by_tag":costs,"tolerance":settings["tolerance"].as_f64().unwrap_or(0.).clamp(0.,1.),
        "probe":probe,"strategy":strategy,"native_enabled":!single}),
    )
}
fn combine(op: &str, mut parts: Vec<String>) -> Checked<String> {
    if parts.is_empty() {
        return Err(BAD);
    }
    if parts.len() == 1 {
        return parts.pop().ok_or(BAD);
    }
    if !parts
        .iter()
        .all(|p| !p.contains(['(', ')']) || p.starts_with("NOT,((") || p.starts_with("OR,(("))
    {
        return Err(BAD);
    }
    Ok(format!("{op},(({}))", parts.join("),(")))
}
fn cidr(value: &str) -> Checked<String> {
    let (a, b) = value.split_once('/').unwrap_or((value, ""));
    let address = a.parse::<IpAddr>().map_err(|_| BAD)?;
    let size = if address.is_ipv4() { 32 } else { 128 };
    let bits = if b.is_empty() {
        size
    } else {
        b.parse::<u8>().map_err(|_| BAD)?
    };
    if bits > size {
        return Err(BAD);
    }
    Ok(format!("{address}/{bits}"))
}
pub(crate) fn default_geo_source(domain: bool, key: &str) -> &'static str {
    match (domain, key) {
        (true, "blocked-from-ru" | "blocked-for-ru" | "ru-blocked" | "ru-blocked-all" | "ru-available-only-inside") =>
            "https://raw.githubusercontent.com/runetfreedom/russia-blocked-geosite/release/geosite-ru-only.dat",
        (true, _) => "https://github.com/v2fly/domain-list-community/releases/latest/download/dlc.dat",
        (false, "ru-blocked" | "telegram-ip") =>
            "https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/geoip.dat",
        _ => "https://github.com/v2fly/geoip/releases/latest/download/geoip.dat",
    }
}

pub(crate) fn geo_id(kind: &str, url: &str, key: &str) -> String {
    format!("vpn-{kind}-{}", digest(format!("{url}:{key}")))
}

pub(crate) fn default_geo_id(domain: bool, key: &str) -> String {
    geo_id(
        if domain { "domain" } else { "ipcidr" },
        default_geo_source(domain, key),
        key,
    )
}

#[derive(Default)]
struct GeoCache {
    providers: BTreeMap<String, Value>,
    downloads: crate::geo::ProfileDownloads,
}
struct Geo<'a> {
    sources: &'a Value,
    providers: Value,
    categories: Value,
    cache: &'a mut GeoCache,
}
impl Geo<'_> {
    fn set(&mut self, domain: bool, key: &str) -> Checked<String> {
        if key.is_empty()
            || key.len() > 96
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.@".contains(&c))
        {
            return Err(BAD);
        }
        let kind = if domain { "domain" } else { "ipcidr" };
        let url = self.sources[kind]
            .as_str()
            .unwrap_or_else(|| default_geo_source(domain, key));
        let id = geo_id(kind, url, key);
        if !self.cache.providers.contains_key(&id) {
            if self.cache.providers.len() >= 48 {
                return Err("В источнике слишком много списков GeoDAT");
            }
            let provider = crate::geo::profile_provider(&mut self.cache.downloads, url, kind, key)?;
            self.cache.providers.insert(id.clone(), provider);
        }
        self.categories[&id] = key.into();
        self.providers[&id] = self.cache.providers.get(&id).ok_or(BAD)?.clone();
        Ok(id)
    }
    fn domain(&mut self, v: &str) -> Checked<String> {
        let (kind, payload) = atom(v)?.split_once(':').unwrap_or(("keyword", v));
        let payload = atom(payload)?;
        let k = match kind {
            "full" => "DOMAIN",
            "domain" => "DOMAIN-SUFFIX",
            "keyword" => "DOMAIN-KEYWORD",
            "regexp" => "DOMAIN-REGEX",
            "geosite" => return self.rule_set(true, payload, false),
            _ => return Err(BAD),
        };
        Ok(format!("{k},{payload}"))
    }
    fn rule_set(&mut self, domain: bool, v: &str, no_resolve: bool) -> Checked<String> {
        let key = v.strip_prefix('!').unwrap_or(v);
        let id = self.set(domain, key)?;
        let expr = format!(
            "RULE-SET,{id}{}",
            if no_resolve { ",no-resolve" } else { "" }
        );
        if key == v {
            Ok(expr)
        } else {
            Ok(format!("NOT,(({expr}))"))
        }
    }
    fn address(&mut self, v: &str, src: bool, resolve: bool) -> Checked<String> {
        if v == "geoip:private" || v == "geoip:!private" {
            let private = [
                "0.0.0.0/8",
                "10.0.0.0/8",
                "100.64.0.0/10",
                "127.0.0.0/8",
                "169.254.0.0/16",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "224.0.0.0/4",
                "255.255.255.255/32",
                "::1/128",
                "fc00::/7",
                "fe80::/10",
            ];
            let expr = combine(
                "OR",
                private
                    .iter()
                    .map(|v| self.address(v, src, resolve))
                    .collect::<Checked<_>>()?,
            )?;
            return if v.contains('!') {
                Ok(format!("NOT,(({expr}))"))
            } else {
                Ok(expr)
            };
        }
        if let Some(country) = v.strip_prefix("geoip:") {
            if src {
                return Err(BAD);
            }
            return self.rule_set(false, country, !resolve);
        }
        let key = if src { "SRC-IP-CIDR" } else { "IP-CIDR" };
        Ok(format!(
            "{key},{}{}",
            cidr(v)?,
            if !src && !resolve { ",no-resolve" } else { "" }
        ))
    }
    fn rule(&mut self, r: &Value, resolve: bool) -> Checked<String> {
        if !matches!(s(&r["type"]), "" | "field")
            || r.as_object().ok_or(BAD)?.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "type"
                        | "ruleTag"
                        | "inboundTag"
                        | "domain"
                        | "ip"
                        | "source"
                        | "port"
                        | "sourcePort"
                        | "network"
                        | "outboundTag"
                        | "balancerTag"
                        | "protocol"
                )
            })
        {
            return Err(BAD);
        }
        let mut clauses = Vec::new();
        for kind in ["domain", "ip", "source", "protocol"] {
            if r[kind].is_null() {
                continue;
            }
            let values = r[kind].as_array().ok_or(BAD)?;
            if values.len() > 4096 {
                return Err(BAD);
            }
            if values.is_empty() {
                continue;
            }
            let mut tests = Vec::new();
            for v in values {
                tests.push(match kind {
                    "domain" => self.domain(s(v))?,
                    "protocol" if v == "bittorrent" => "PROTOCOL,bittorrent".to_owned(),
                    "protocol" => return Err(BAD),
                    _ => self.address(s(v), kind == "source", resolve)?,
                });
            }
            clauses.push(combine("OR", tests)?)
        }
        for (src, to) in [("port", "DST-PORT"), ("sourcePort", "SRC-PORT")] {
            if r[src].is_null() {
                continue;
            }
            let raw = if r[src].is_number() {
                r[src].to_string()
            } else {
                s(&r[src]).to_owned()
            };
            let mut ports = Vec::new();
            for range in raw.split(',').map(str::trim) {
                let (lo, hi) = range.split_once('-').unwrap_or((range, range));
                if lo.parse::<u16>().map_err(|_| BAD)? > hi.parse::<u16>().map_err(|_| BAD)? {
                    return Err(BAD);
                }
                ports.push(range)
            }
            clauses.push(format!("{to},{}", ports.join("/")))
        }
        match s(&r["network"]).replace(' ', "").as_str() {
            "" | "tcp,udp" | "udp,tcp" | "tcp/udp" | "udp/tcp" => {}
            net @ ("tcp" | "udp") => clauses.push(format!("NETWORK,{net}")),
            _ => return Err(BAD),
        }
        if clauses.is_empty() {
            Ok("MATCH".into())
        } else {
            combine("AND", clauses)
        }
    }
}

fn dns(
    profile: &Value,
    targets: &Value,
    balance: &str,
    channel: &str,
    geo: &mut Geo<'_>,
) -> Checked<Value> {
    let d = &profile["dns"];
    if d.is_null() {
        return Ok(json!({}));
    }
    let mut servers = Vec::new();
    let mut policies = json!({});
    let mut hosts = json!({});
    let route = list(&profile["routing"]["rules"])
        .iter()
        .find(|r| !s(&d["tag"]).is_empty() && list(&r["inboundTag"]).contains(&d["tag"]));
    let target = match route {
        Some(r) if !balance.is_empty() && r["balancerTag"] == balance => channel,
        Some(r) => targets[s(&r["outboundTag"])].as_str().ok_or(BAD)?,
        None => "",
    };
    if target == "REJECT" {
        return Err(BAD);
    }
    for entry in list(&d["servers"]) {
        let addr = entry.as_str().unwrap_or_else(|| s(&entry["address"]));
        if addr == "fakedns" {
            continue;
        }
        let mut dest = target;
        let mut address = if addr == "localhost" {
            "system#DIRECT".to_string()
        } else if addr.contains("://") {
            if addr.contains('#') {
                return Err(BAD);
            }
            let u = Url::parse(addr).map_err(|_| BAD)?;
            let scheme = u.scheme().trim_end_matches("+local");
            if scheme != u.scheme() {
                dest = "DIRECT"
            }
            if !matches!(scheme, "https" | "tls" | "udp" | "tcp" | "quic")
                || u.host().is_none()
                || !u.username().is_empty()
                || u.password().is_some()
                || u.fragment().is_some()
            {
                return Err(BAD);
            }
            addr.replacen("+local://", "://", 1)
        } else {
            let ip = addr.parse::<IpAddr>().map_err(|_| BAD)?;
            if ip.is_loopback() || ip.is_unspecified() {
                return Err(BAD);
            }
            if let Some(port) = entry["port"].as_u64().filter(|v| *v > 0 && *v <= 65535) {
                std::net::SocketAddr::new(ip, port as u16).to_string()
            } else {
                addr.to_string()
            }
        };
        if !dest.is_empty() && addr != "localhost" {
            address.push('#');
            address.push_str(if dest == "TRANSIT" { "DIRECT" } else { dest });
        }
        let domains = list(&entry["domains"]);
        for v in domains {
            let key = match s(v).split_once(':') {
                Some(("geosite", key)) => format!("rule-set:{}", geo.set(true, key)?),
                Some(("full", key)) => atom(key)?.to_owned(),
                Some(("domain", key)) => format!("+.{}", atom(key)?),
                _ => return Err(BAD),
            };
            if policies[&key].is_null() {
                policies[&key] = json!([])
            }
            policies[&key]
                .as_array_mut()
                .ok_or(BAD)?
                .push(address.clone().into());
        }
        if entry["skipFallback"] != true && (domains.is_empty() || d["disableFallback"] != true) {
            servers.push(address)
        }
    }
    for (key, value) in d["hosts"].as_object().into_iter().flatten() {
        let key = match key.split_once(':') {
            Some(("full", domain)) => atom(domain)?.to_string(),
            Some(("domain", domain)) => format!("+.{}", atom(domain)?),
            None => atom(key)?.to_owned(),
            _ => return Err(BAD),
        };
        if !value.is_string()
            && !value
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_string))
        {
            return Err(BAD);
        }
        hosts[key] = value.clone();
    }
    let mut result = json!({"nameserver":servers,"nameserver-policy":policies,"hosts":hosts});
    // Xray UseIP requests both A and AAAA. An empty DNS section does
    // not replace the DNS policy of the underlying scenario.
    if d.as_object().is_some_and(|o| !o.is_empty()) {
        result["ipv6"] = match d.get("queryStrategy").map(Value::as_str) {
            None | Some(Some("UseIP")) => true.into(),
            Some(Some("UseIPv4")) => false.into(),
            _ => return Err(BAD),
        };
    }
    Ok(result)
}
fn compile(
    profile: &Value,
    id: &str,
    name: &str,
    sources: &Value,
    cache: &mut GeoCache,
) -> Checked<Value> {
    let mut geo = Geo {
        sources,
        cache,
        providers: json!({}),
        categories: json!({}),
    };
    let mut proxies = json!({});
    let mut targets = json!({});
    let mut names = Vec::new();
    let mut fallback = String::new();
    let channel = format!("CHANNEL-{name}");
    for (i, x) in list(&profile["outbounds"]).iter().enumerate() {
        if i >= 200 {
            return Err(BAD);
        }
        let key = tag(&x["tag"])?;
        if !targets[key].is_null() {
            return Err(BAD);
        }
        let target = match s(&x["protocol"]) {
            "freedom" => {
                if x["settings"].as_object().is_some_and(|v| {
                    v.keys()
                        .any(|k| !matches!(k.as_str(), "targetStrategy" | "domainStrategy"))
                }) {
                    return Err(BAD);
                }
                "TRANSIT".to_string()
            }
            "blackhole" => "REJECT".to_string(),
            "dns" => continue,
            _ => {
                let endpoint = format!("PROFILE-OUT-{}", i + 1);
                let node = parse::check(parse::xray(x, &endpoint)?)?;
                proxies[key] = node;
                names.push(key.to_string());
                format!("LAB-{id}-{endpoint}")
            }
        };
        if fallback.is_empty() {
            fallback = target.clone()
        }
        targets[key] = target.into();
    }
    if names.is_empty() {
        return Err(BAD);
    }
    let route = &profile["routing"];
    let inbound = list(&profile["inbounds"])
        .iter()
        .find(|r| matches!(s(&r["protocol"]), "socks" | "mixed"))
        .or_else(|| list(&profile["inbounds"]).first());
    let in_tag = inbound.map(|v| s(&v["tag"])).unwrap_or("");
    let enabled = |r: &&Value| {
        r["inboundTag"].is_null()
            || list(&r["inboundTag"]).is_empty()
            || list(&r["inboundTag"]).iter().any(|v| v == in_tag)
    };
    let rules: Vec<_> = list(&route["rules"]).iter().filter(enabled).collect();
    if rules.len() > 4096 {
        return Err(BAD);
    }
    let selected: BTreeSet<_> = rules
        .iter()
        .filter(|r| r["outboundTag"].is_null())
        .filter_map(|r| r["balancerTag"].as_str())
        .collect();
    let groups = list(&route["balancers"]);
    let balancer = if selected.len() == 1 {
        groups
            .iter()
            .find(|g| selected.contains(s(&g["tag"])))
            .ok_or(BAD)?
    } else if selected.is_empty() && groups.len() <= 1 {
        groups.first().unwrap_or(&Value::Null)
    } else {
        return Err(BAD);
    };
    let balance = if balancer.is_null() {
        ""
    } else {
        tag(&balancer["tag"])?
    };
    let mut policy = policy(profile, balancer, &names)?;
    let f = s(&policy["fallback_tag"]);
    let fallback_target = if !f.is_empty() {
        targets[f].as_str().ok_or(BAD)?.to_string()
    } else {
        fallback.clone()
    };
    if !proxies[f].is_object() {
        policy["fallback_tag"] = "".into()
    }
    let mut out = Vec::new();
    let strategy = s(&route["domainStrategy"]);
    if !matches!(strategy, "" | "AsIs" | "IPOnDemand" | "IPIfNonMatch") {
        return Err(BAD);
    }
    let mut terminal = false;
    for pass in 0..=usize::from(strategy == "IPIfNonMatch") {
        for r in &rules {
            let target = if !s(&r["outboundTag"]).is_empty() {
                targets[s(&r["outboundTag"])].as_str().ok_or(BAD)?
            } else if !balance.is_empty() && r["balancerTag"] == balance {
                channel.as_str()
            } else {
                return Err(BAD);
            };
            let expr = geo.rule(r, strategy == "IPOnDemand" || pass == 1)?;
            if expr == "MATCH" {
                fallback = target.to_owned();
                terminal = true;
                break;
            }
            out.push(match expr.strip_suffix(",no-resolve") {
                Some(m) => format!("{m},{target},no-resolve"),
                None => format!("{expr},{target}"),
            });
        }
        if terminal {
            break;
        }
    }
    if rules.is_empty() && !balance.is_empty() {
        fallback = channel.clone()
    }
    out.push(format!("MATCH,{fallback}"));
    let dns = dns(profile, &targets, balance, &channel, &mut geo)?;
    Ok(
        json!({"id":id,"model":{"policy":policy,"proxies":proxies,"fallback_target":fallback_target},
        "rules":out,"dns":dns,"providers":geo.providers,"categories":geo.categories}),
    )
}

fn push_profile(nodes: &mut Vec<Value>, sid: &str, title: &str, name: &str, dynamic: Value) -> Checked<()> {
    let port = (18600..19600)
        .find(|port| !nodes.iter().any(|n| n["proxy"]["port"] == *port))
        .ok_or("Недостаточно локальных портов")?;
    let sub = if sid.is_empty() { Value::Null } else { sid.into() };
    nodes.push(json!({"subscription":sub,"source_label":title,"provider_profile":{},"dynamic":dynamic,
        "proxy":{"name":name,"type":"socks5","server":"127.0.0.1","port":port,"udp":true}}));
    Ok(())
}

pub(super) fn ingest(
    nodes: &mut Vec<Value>,
    sid: &str,
    feed: &parse::Feed,
    used: &mut BTreeSet<String>,
    sources: &Value,
) -> Checked<(usize, usize)> {
    let mut cache = GeoCache::default();
    let mut matched = BTreeSet::new();
    let mut accepted = 0;
    let mut rejected = 0;
    let decorated = feed.happ.is_object() && !feed.xray_json;
    let docs = if decorated {
        &feed.proxies
    } else {
        &feed.documents
    };
    for raw in docs {
        let title = clean(
            raw[if decorated { "name" } else { "remarks" }]
                .as_str()
                .unwrap_or("VPN"),
        );
        let previous = nodes.iter().position(|n| {
            !sid.is_empty()
                && profile(n)
                && n["subscription"] == sid
                && s(&n["source_label"]) == title
                && !matched.contains(node_name(n))
        });
        let name = if let Some(i) = previous {
            node_name(&nodes[i]).to_owned()
        } else {
            let mut k = 0;
            loop {
                let key = format!("profile-{}", digest(format!("{sid}/{title}/{k}")));
                if used.insert(key.clone()) {
                    break key;
                }
                k += 1
            }
        };
        let id = digest(&name);
        let result = if decorated {
            happ::compile(&feed.happ, raw, &id, &name, sources, &mut cache)
        } else {
            compile(raw, &id, &name, sources, &mut cache)
        };
        let mut dynamic = match result {
            Ok(v) => v,
            Err(_) => {
                rejected += 1;
                continue;
            }
        };
        matched.insert(name.clone());
        if let Some(i) = previous {
            // Existing subscriptions predate the DNS switch. A routine
            // refresh with no explicit query strategy must not enable AAAA.
            if !decorated && raw["dns"].get("queryStrategy").is_none() {
                if let Some(dns) = dynamic["dns"].as_object_mut() {
                    if let Some(v) = nodes[i]["dynamic"]["dns"]["ipv6"].as_bool() {
                        dns.insert("ipv6".into(), v.into());
                    } else {
                        dns.remove("ipv6");
                    }
                }
            }
            nodes[i]["stale"] = false.into();
            nodes[i]["dynamic"] = dynamic
        } else {
            push_profile(nodes, sid, title, &name, dynamic)?;
        }
        accepted += 1;
    }
    for n in nodes.iter_mut().filter(|n| {
        !sid.is_empty() && n["subscription"] == sid && profile(n) && !matched.contains(node_name(n))
    }) {
        n["stale"] = true.into();
    }
    Ok((accepted, rejected))
}

pub fn catalog(data: &Value, catalog: &mut Value) -> Checked<()> {
    let default = catalog["default"].clone();
    let scenarios = catalog["scenarios"].as_array_mut().ok_or(BAD)?;
    // Imported legacy volumes also have a read-only copy of their original
    // scenarios. Do not recreate a removed profile on the next boot.
    let mut lost_default = false;
    if data["nodes"].is_array() && !list(&data["original"]).is_empty() {
        let mut removed: BTreeSet<_> = list(&data["original"]).iter().map(s)
            .filter(|name| !name.is_empty()).collect();
        for n in list(&data["nodes"]) {
            removed.remove(node_name(n));
        }
        lost_default = scenarios.iter().any(|row| row["id"] == default
            && removed.contains(s(&row["profile"])));
        scenarios.retain(|row| !removed.contains(s(&row["profile"])));
        if lost_default && !scenarios.iter().any(|r| r["id"] == crate::bootstrap::BASE) {
            scenarios.push(json!({"id":crate::bootstrap::BASE,"profile":"","name":"Без сценария","subscription":""}));
        }
    }
    for n in list(&data["nodes"])
        .iter()
        .filter(|n| n["dynamic"].is_object())
    {
        let key = node_name(n);
        let id = digest(key);
        if n["dynamic"]["id"] != id {
            return Err(BAD);
        }
        let row = json!({"id":id,"name":clean(s(&n["source_label"])),"profile":key,
            "subscription":s(&data["subscriptions"][s(&n["subscription"])]["name"]),"native":true});
        if let Some(existing) = scenarios.iter_mut().find(|v| v["id"] == id) {
            if existing["profile"] != key {
                return Err(BAD);
            }
            *existing = row;
        } else {
            scenarios.push(row)
        }
    }
    if lost_default {
        catalog["default"] = crate::bootstrap::BASE.into();
    }
    Ok(())
}

pub(super) fn initial(model: &Value) -> Checked<Value> {
    let p = &model["policy"];
    let mut list_out = Vec::new();
    for tag in list(&p["candidate_tags"]) {
        let key = s(tag);
        let mut node = model["proxies"][key].clone();
        if !node.is_object() {
            return Err(BAD);
        }
        node["name"] = format!("PROFILE-PICK-{}", digest(key)).into();
        list_out.push(node);
    }
    if list_out.is_empty() {
        return Err(BAD);
    }
    Ok(json!({"proxies":list_out}))
}
fn image(mut base: Value, n: &Value) -> Checked<Value> {
    let def = &n["dynamic"];
    let key = node_name(n);
    let id = digest(key);
    if def["id"] != id {
        return Err(BAD);
    }
    let channel = format!("CHANNEL-{key}");
    let local_zones = base["local_zones"].clone();
    let main = &mut base["main"];
    let groups = main["proxy-groups"].as_array_mut().ok_or(BAD)?;
    let transit = groups.iter().any(|g| g["name"] == "TRANSIT");
    let select = groups
        .iter_mut()
        .find(|g| g["name"] == "SELECTOR")
        .ok_or(BAD)?;
    let options = select["proxies"].as_array_mut().ok_or(BAD)?;
    if !options.iter().any(|v| v == &channel) {
        options.push(channel.clone().into())
    }
    groups.retain(|g| g["name"] != channel);
    let escaped = super::filter(key).replace('-', r"\-");
    groups.push(json!({"name":channel,"type":"select","filter":escaped,"use":[PROVIDER]}));
    let managed = main["managed"]["proxies"].as_array_mut().ok_or(BAD)?;
    managed.retain(|v| v["name"] != key);
    managed.push(n["proxy"].clone());
    if let Some(list) = main.get_mut("proxies").and_then(Value::as_array_mut) {
        list.retain(|p| !s(&p["name"]).starts_with("PROFILE-PRIORITY-") && p["name"] != key)
    }
    // Discard the previous subscription's routes. Keep the system's private
    // service routes and local-zone DNS, whose addresses belong to RouterOS.
    let mut rules = Vec::new();
    for r in list(&main["rules"]) {
        let raw = s(r);
        if raw.starts_with("OR,((IP-CIDR,10.") && raw.ends_with(",TRANSIT") {
            rules.push(r.clone());
            continue;
        }
        let mut fields = raw.split(',');
        if fields.next() == Some("IP-CIDR")
            && fields.next().is_some_and(|x| x.starts_with("127.") || crate::settings::service_guard(x))
            && fields.next() == Some("DIRECT")
        {
            rules.push(r.clone())
        }
    }
    for raw in list(&def["rules"]).iter().map(s) {
        if !transit {
            if let Some(stem) = raw.strip_suffix(",TRANSIT") {
                rules.push(format!("{stem},DIRECT").into());
                continue;
            }
            if let Some(stem) = raw.strip_suffix(",TRANSIT,no-resolve") {
                rules.push(format!("{stem},DIRECT,no-resolve").into());
                continue;
            }
        }
        rules.push(raw.into());
    }
    main["rules"] = rules.into();
    for (name, p) in def["providers"].as_object().into_iter().flatten() {
        main["rule-providers"][name] = p.clone()
    }
    let own = &def["dns"];
    let previous = &mut main["dns"];
    if let Some(enabled) = own["ipv6"].as_bool() {
        previous["ipv6"] = enabled.into();
    }
    let upstreams = if !list(&own["nameserver"]).is_empty() {
        own["nameserver"].clone()
    } else if !list(&previous["default-nameserver"]).is_empty() {
        previous["default-nameserver"].clone()
    } else {
        json!(["https://1.1.1.1/dns-query"])
    };
    let mut policy = own["nameserver-policy"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    for (zone, entry) in previous["nameserver-policy"]
        .as_object()
        .into_iter()
        .flatten()
    {
        if list(&local_zones).iter().any(|v| v == zone) || entry == &json!(["tcp://127.0.0.1:1054"])
        {
            policy.insert(zone.to_string(), entry.clone());
        }
    }
    previous["nameserver-policy"] = policy.into();
    previous["nameserver"] = upstreams.clone();
    for field in ["fallback", "direct-nameserver", "proxy-server-nameserver"] {
        if previous[field].to_string().contains("://127.0.0.1:114") {
            previous[field] = upstreams.clone()
        }
    }
    if own["direct-nameserver-follow-policy"] == true {
        for field in [
            "default-nameserver",
            "direct-nameserver",
            "proxy-server-nameserver",
        ] {
            if !list(&own[field]).is_empty() {
                previous[field] = own[field].clone()
            }
        }
        previous["direct-nameserver-follow-policy"] = true.into();
    }
    for (domain, answer) in own["hosts"].as_object().into_iter().flatten() {
        main["hosts"][domain] = answer.clone();
    }
    let mut transport = channel_image(n)?;
    transport["main"] = main.take();
    transport["local_zones"] = local_zones;
    Ok(transport)
}

// Independent channels need the same private provider and pool as an active
// profile, but never inherit its rules, resolvers or listener addresses.
pub(super) fn channel_image(n: &Value) -> Checked<Value> {
    let def = &n["dynamic"];
    if !def.is_object() {
        return definition(n);
    }
    let key = node_name(n);
    let id = digest(key);
    if def["id"] != id {
        return Err(BAD);
    }
    let model = &def["model"];
    let generation = digest(serde_json::to_vec(def).map_err(|_| BAD)?);
    let home = format!("/etc/mihomo/profile-runtime/{id}/{generation}");
    let file = format!("{home}/pool.json");
    let channel = format!("CHANNEL-{key}");
    let proxies: Vec<_> = model["proxies"]
        .as_object()
        .ok_or(BAD)?
        .values()
        .cloned()
        .collect();
    let mut config = json!({
        "mode":"rule","proxies":proxies,
        "listeners":[{"name":"profile-connection","type":"socks","listen":"127.0.0.1","port":n["proxy"]["port"],"proxy":"PROFILE-POOL"}],
        "proxy-groups":[{"name":"PROFILE-POOL","type":"load-balance","strategy":"round-robin","use":["profile-pool"],"empty-fallback":"REJECT"}],
        "proxy-providers":{"profile-pool":{"type":"file","path":file,"health-check":{"enable":false}}},
        "managed_pool_file":file,
    });
    if model["warp_select"] == true {
        config["proxy-groups"][0] = json!({"name":"PROFILE-POOL","type":"select","use":["profile-pool"]});
    }
    Ok(json!({"id":id,"profile":key,"channel":channel,"home":home,"model":model,"config":config}))
}
// Member overrides are stored privately alongside the subscription, never in
// the pool file. Refresh can therefore update credentials that were not edited.
pub(super) fn definition(n: &Value) -> Checked<Value> {
    if !profile(n) {
        return Err(PROFILE_ERR);
    }
    let id = digest(node_name(n));
    if n["dynamic"]["id"] == id {
        return Ok(n["dynamic"].clone());
    }
    let src = crate::bootstrap::snapshot(&id)?;
    if src["id"] != id || src["profile"] != node_name(n) {
        return Err(BAD);
    }
    Ok(src)
}
pub(super) fn effective(n: &Value, key: &str, origin: &Value) -> Checked<(Value, Vec<String>)> {
    if !origin.is_object() {
        return Err(NOT_FOUND);
    }
    let edit = &n["member_edits"][key];
    let mut proxy = origin.clone();
    let mut conflict = Vec::new();
    if edit.is_object() {
        reconcile(&edit["base"], &edit["proxy"], &mut proxy, &mut conflict, "");
        proxy["name"] = origin["name"].clone();
        proxy = parse::check(proxy)?;
    }
    Ok((proxy, conflict))
}
pub(super) fn detail(db: &Value, n: &Value, member: &Value) -> Checked<Value> {
    let d = definition(n)?;
    let model = &d["model"];
    let policy = &model["policy"];
    let eligible = list(&policy["candidate_tags"]);
    if member.is_string() {
        let key = tag(member)?;
        let (proxy, conflict) = effective(n, key, &model["proxies"][key])?;
        return Ok(
            json!({"ok":true,"proxy":proxy,"provider_proxy":model["proxies"][key],"conflict":!conflict.is_empty(),"conflict_fields":conflict,"client":"mihomo","clients":["mihomo"]}),
        );
    }
    let mut members = Vec::new();
    let hints = provider::peers(db, n);
    for (key, origin) in model["proxies"].as_object().ok_or(BAD)? {
        tag(&json!(key))?;
        let (p, conflict) = effective(n, key, origin)?;
        let (country, country_group) = provider::member_country(key, &p, &hints);
        members.push(json!({"tag":key,"in_pool":eligible.iter().any(|v|v==key),"fallback":policy["fallback_tag"]==*key,
            "modified":n["member_edits"][key].is_object(),"conflict":!conflict.is_empty(),"probe_supported":true,"country":country,"country_group":country_group,"editable":p["dialer-proxy"].is_null(),
            "protocol":provider::protocol(&p),"transport":provider::transport(&p),
            "security":provider::security(&p)}));
    }
    members.sort_by_key(|item| {
        eligible
            .iter()
            .position(|v| v == &item["tag"])
            .unwrap_or(usize::MAX)
    });
    Ok(
        json!({"ok":true,"members":members,"group":policy["balancer_tag"],"strategy":policy["strategy"],"expected":policy["expected"]}),
    )
}
pub(super) fn edit_member(n: &mut Value, args: &Value, reset: bool) -> Checked<()> {
    let key = tag(&args["member"])?;
    if reset {
        if let Some(o) = n["member_edits"].as_object_mut() {
            o.remove(key);
        }
        return Ok(());
    }
    let d = definition(n)?;
    let base = &d["model"]["proxies"][key];
    if !base.is_object() {
        return Err(NOT_FOUND);
    }
    if !base["dialer-proxy"].is_null() {
        return Err("Параметры цепочки определяет провайдер");
    }
    if args["proxy"]["name"] != base["name"] {
        return Err("Системное имя участника изменить нельзя");
    }
    let proxy = parse::check(args["proxy"].clone())?;
    if proxy == *base {
        if let Some(o) = n["member_edits"].as_object_mut() {
            o.remove(key);
        }
    } else {
        n["member_edits"][key] = json!({"base":base,"proxy":proxy});
    }
    Ok(())
}
pub(super) fn overridden(image: &mut Value, n: &Value) -> Checked<()> {
    let Some(edits) = n["member_edits"].as_object().filter(|o| !o.is_empty()) else {
        return Ok(());
    };
    let mut changed = false;
    for key in edits.keys() {
        let origin = &image["model"]["proxies"][key];
        if origin.is_null() {
            continue;
        } // Keep a dormant edit if the tag returns.
        let (p, _) = effective(n, key, origin)?;
        let outbound = image["config"]["proxies"]
            .as_array_mut()
            .ok_or(BAD)?
            .iter_mut()
            .find(|r| r["name"] == p["name"])
            .ok_or(BAD)?;
        *outbound = p.clone();
        image["model"]["proxies"][key] = p;
        changed = true;
    }
    if changed {
        // Use a fresh pool even if the source profile is already running.
        // Old generations are immutable during preview or failed reloads.
        let id = digest(node_name(n));
        let generation =
            digest(serde_json::to_vec(&json!([image["home"], image["model"]])).map_err(|_| BAD)?);
        let home = format!("/etc/mihomo/profile-runtime/{id}/{generation}");
        let file = format!("{home}/pool.json");
        image["home"] = home.into();
        image["config"]["managed_pool_file"] = file.clone().into();
        image["config"]["proxy-providers"]["profile-pool"]["path"] = file.into();
    }
    Ok(())
}

pub fn prepare(data: &Value, catalog: &mut Value, id: &str) -> Checked<Option<Value>> {
    let Some(n) = list(&data["nodes"]).iter().find(|n| {
        n["dynamic"]["id"] == id
            || n["member_edits"].as_object().is_some_and(|o| !o.is_empty())
                && profile(n)
                && digest(node_name(n)) == id
    }) else {
        return Ok(None);
    };
    catalog["rule_categories"] = n["dynamic"]["categories"].clone();
    let mut image = if n["dynamic"].is_object() {
        let default = s(&catalog["default"]);
        if default.len() != 16 || !default.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(BAD);
        }
        let base = crate::bootstrap::snapshot(default)?;
        image(base, n)?
    } else {
        definition(n)?
    };
    overridden(&mut image, n)?;
    let file = s(&image["config"]["managed_pool_file"]);
    if !std::path::Path::new(file).exists() {
        let pool = initial(&image["model"])?;
        fs::create_dir_all(s(&image["home"])).map_err(|_| "Не удалось создать каталог пула")?;
        crate::native::save(file, &pool)?;
    }
    Ok(Some(image))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn document() -> Value {
        let out = |name: &str, port: u16| json!({"tag":name,"protocol":"vless","settings":{"vnext":[{"address":"example.test","port":port,"users":[{"id":"12345678-1234-1234-1234-123456789abc","encryption":"none"}]}]},"streamSettings":{"network":"raw","security":"tls","tlsSettings":{"serverName":"example.test"}}});
        json!({"remarks":"Sample","inbounds":[{"protocol":"socks","tag":"in"}],"outbounds":[out("node-1",443),out("node-2",8443),{"tag":"blocked","protocol":"blackhole"},{"tag":"direct","protocol":"freedom"}],
          "routing":{"domainStrategy":"IPIfNonMatch","balancers":[{"tag":"auto","selector":["node-"],"fallbackTag":"node-2","strategy":{"type":"leastLoad","settings":{"expected":2,"tolerance":0.34,"maxRTT":"1s","baselines":["150ms"],"costs":[{"match":"node-2","value":2.0}]}}}],
          "rules":[{"inboundTag":["other"],"outboundTag":"direct"},{"domain":["domain:foo.test"],"outboundTag":"node-1"},{"port":"443","network":"udp","outboundTag":"blocked"},{"ip":["geoip:private"],"outboundTag":"direct"},{"balancerTag":"auto"}]},
          "dns":{"servers":["https+local://1.1.1.1/dns-query","localhost"]},
          "burstObservatory":{"subjectSelector":["node-"],"pingConfig":{"sampling":3,"interval":"1m","timeout":"4s","destination":"https://www.google.com/generate_204"}}})
    }
    pub(super) fn base() -> Value {
        json!({"local_zones":[],"main":{"panel_runtime":true,"mode":"rule","proxy-providers":{"USER-MANAGED":{"type":"file","path":"./user.yaml"},"SRV":{"type":"file","path":"./srv.yaml"}},"managed":{"proxies":[{"name":"old","type":"socks5","server":"127.0.0.1","port":18601,"udp":true}]},
           "proxy-groups":[{"name":"SELECTOR","type":"select","proxies":["CHANNEL-old"]},{"name":"CHANNEL-old","type":"select","use":["USER-MANAGED"],"filter":"^old$"},{"name":"LOADBALANCE","type":"load-balance","proxies":["CHANNEL-old"]}],
           "rules":["DOMAIN,previous.invalid,REJECT","MATCH,CHANNEL-old"],"dns":{"nameserver":["udp://127.0.0.1:11400"],"nameserver-policy":{"local":["tcp://127.0.0.1:1054"]}}}})
    }
    #[test]
    fn deleted_original_does_not_return_from_static_catalog() {
        let db=json!({"original":["profile-a","profile-b"],"nodes":[{"proxy":{"name":"profile-b"}}]});
        let mut v=json!({"default":"a","scenarios":[{"profile":"profile-a","id":"a"},{"profile":"profile-b","id":"b"}]});
        catalog(&db,&mut v).unwrap();
        assert_eq!(v["default"],crate::bootstrap::BASE);
        assert_eq!(v["scenarios"][0]["id"],"b");
        assert_eq!(list(&v["scenarios"]).len(),2);
        catalog(&db,&mut v).unwrap();
        assert_eq!(list(&v["scenarios"]).len(),2);
    }

    #[test]
    fn imported_dns_strategy_is_preserved_in_images_and_old_subscriptions() {
        let mut db = json!({"nodes":[],"subscriptions":{"s":{"name":"Provider"}}});
        let refresh = |db: &mut Value, strategy: Option<&str>| {
            let mut raw = document();
            if let Some(value) = strategy {
                raw["dns"]["queryStrategy"] = value.into();
            }
            let feed = parse::parse(&raw.to_string(), "VPN").unwrap();
            super::super::ingest(db, "s", feed, false).unwrap();
            image(base(), &db["nodes"][0]).unwrap()
        };
        let first = refresh(&mut db, None);
        assert_eq!(first["main"]["dns"]["ipv6"], true);
        let reduced = super::super::portable::reduce_snapshot(first).unwrap();
        assert_eq!(reduced["dns"]["ipv6"], true);
        db["nodes"][0]["dynamic"]["dns"]
            .as_object_mut()
            .unwrap()
            .remove("ipv6");
        assert!(refresh(&mut db, None)["main"]["dns"]["ipv6"].is_null());
        for (strategy, enabled) in [
            (Some("UseIPv4"), false),
            (None, false),
            (Some("UseIP"), true),
        ] {
            let cfg = refresh(&mut db, strategy);
            assert_eq!(cfg["main"]["dns"]["ipv6"], enabled);
        }
    }
    #[test]
    fn happ_routes_plain_feeds_but_never_overrides_xray() {
        let mut d = json!({"nodes":[],"subscriptions":{"s":{"name":"Provider"}}});
        let header = json!({"BlockSites":["domain:blocked.test"],"ProxySites":["full:direct.test","domain:proxy.test"],"DirectSites":["full:direct.test"],"GlobalProxy":false,"DirectIp":["192.168.0.0/16"]});
        let mut feed = parse::parse("trojan://demo@example.test:443#Server", "VPN").unwrap();
        feed.happ = header.clone();
        super::super::ingest(&mut d, "s", feed, false).unwrap();
        assert_eq!(d["report"]["compiled"], 1);
        let n = &d["nodes"][0];
        let first = image(base(), n).unwrap();
        let rules = first["main"]["rules"].as_array().unwrap();
        assert_eq!(rules[0], "DOMAIN-SUFFIX,blocked.test,REJECT");
        assert_eq!(rules.last().unwrap(), "MATCH,DIRECT");
        let dns = &first["main"]["dns"];
        assert_eq!(
            dns["nameserver-policy"]["+.blocked.test"][0],
            "rcode://name_error"
        );
        assert_eq!(
            dns["nameserver-policy"]["direct.test"][0],
            "https://dns.google/dns-query"
        );
        assert!(s(&dns["nameserver-policy"]["+.proxy.test"][0]).ends_with(s(&first["channel"])));
        assert_eq!(dns["default-nameserver"][0], "8.8.8.8");
        super::super::validate_backup(&mut d).unwrap();
        let mut feed = parse::parse(&document().to_string(), "VPN").unwrap();
        feed.happ = header.clone();
        super::super::ingest(&mut d, "s", feed, false).unwrap();
        assert!(!d["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["source_label"] == "Sample")
            .unwrap()["dynamic"]
            .to_string()
            .contains("blocked.test"));
        let mut feed = parse::parse("trojan://demo@example.test:443#New", "VPN").unwrap();
        feed.happ = json!({"RemoteDNSIP":"127.0.0.1"});
        super::super::ingest(&mut d, "s", feed, false).unwrap();
        assert_eq!(d["report"]["routed"], 1);
        assert_eq!(d["report"]["compiled"], 0);
    }
    #[test]
    fn legacy_snapshot_backup_has_same_profile_and_proxy_settings() {
        let mut d = json!({"nodes":[],"subscriptions":{"s":{"name":"Provider"}}});
        let feed = parse::parse(&document().to_string(), "VPN").unwrap();
        super::super::ingest(&mut d, "s", feed, false).unwrap();
        let n = &d["nodes"][0];
        let first = image(base(), n).unwrap();
        let dynamic = super::super::portable::reduce_snapshot(first.clone()).unwrap();
        assert_eq!(dynamic["id"], first["id"]);
        assert_eq!(dynamic["model"], first["model"]);
        assert_eq!(dynamic["rules"], first["main"]["rules"]);
        let mut copy = d.clone();
        copy["nodes"][0]["dynamic"] = dynamic;
        super::super::validate_backup(&mut copy).unwrap();
        let second = image(base(), &copy["nodes"][0]).unwrap();
        assert_eq!(first["profile"], second["profile"]);
        assert_eq!(first["main"]["rules"], second["main"]["rules"]);
        assert_eq!(
            first["main"]["dns"]["nameserver"],
            second["main"]["dns"]["nameserver"]
        );
    }
    #[test]
    fn composite_subscription_compiles_to_single_mihomo() {
        let mut d = json!({"nodes":[],"subscriptions":{"s":{"name":"Provider"}}});
        let mut v = json!({"scenarios":[]});
        for _ in 0..2 {
            let feed = parse::parse(&document().to_string(), "VPN").unwrap();
            super::super::ingest(&mut d, "s", feed, false).unwrap();
            catalog(&d, &mut v).unwrap();
        }
        assert_eq!(list(&d["nodes"]).len(), 1);
        assert_eq!(list(&v["scenarios"]).len(), 1);
        assert!(!v.to_string().contains("12345678"));
        let mut src = image(base(), &d["nodes"][0]).unwrap();
        let p = &src["model"]["policy"];
        assert_eq!(p["probe"]["interval_seconds"], 60.);
        assert_eq!(p["probe"]["timeout_seconds"], 4.);
        assert_eq!(p["probe"]["sampling"], 3);
        assert_eq!(p["max_rtt_ms"], 1000.);
        assert_eq!(p["baselines_ms"], json!([150.0]));
        assert_eq!(p["cost_by_tag"]["node-2"], 2.);
        let name = s(&src["profile"]).to_owned();
        let id = digest(&name);
        src["config"]["pool"] = initial(&src["model"]).unwrap();
        let merged = crate::merge::merge(
            src["main"].take(),
            json!({(name.clone()):src["config"].take()}),
        )
        .unwrap();
        assert_eq!(
            merged["rules"][0],
            format!("DOMAIN-SUFFIX,foo.test,LAB-{id}-PROFILE-OUT-1")
        );
        assert_eq!(
            merged["rules"][1],
            "AND,((DST-PORT,443),(NETWORK,udp)),REJECT"
        );
        assert_eq!(merged["rules"][3], format!("MATCH,CHANNEL-{name}"));
        assert_eq!(
            merged["dns"]["nameserver"][0],
            "https://1.1.1.1/dns-query#DIRECT"
        );
        assert!(merged["proxy-providers"][format!("LAB-{id}-profile-pool")].is_object());
        assert!(!merged.to_string().contains("previous.invalid"));
    }
    #[test]
    fn independent_profile_uses_scoped_transports_and_preserves_scenario() {
        let mut db = json!({"nodes":[],"subscriptions":{"s":{"name":"Provider"}}});
        for name in ["First", "Second"] {
            let mut raw = document();
            raw["remarks"] = name.into();
            let feed = parse::parse(&raw.to_string(), "VPN").unwrap();
            super::super::ingest(&mut db, "s", feed, false).unwrap();
        }
        let mut source = image(base(), &db["nodes"][0]).unwrap();
        let primary = source["profile"].clone();
        source["config"]["pool"] = initial(&source["model"]).unwrap();
        let mut cfg = crate::merge::merge(
            source["main"].take(),
            json!({ (s(&primary)):source["config"].take() }),
        )
        .unwrap();
        let mut view = json!({"scenarios":[],"active_profile":primary,"active":source["id"]});
        catalog(&db, &mut view).unwrap();
        render(&db, &mut view).unwrap();
        let secondary = node_name(&db["nodes"][1]).to_owned();
        let key = digest(&secondary);
        let channel = format!("CHANNEL-{secondary}");
        let mut args = json!({"name":primary,"enabled":false});
        assert!(super::super::edit(&mut db, "profile_channel", &args, &view).is_err());
        args = json!({"name":secondary,"enabled":true});
        db["report"] = json!({"added":3});
        super::super::edit(&mut db, "profile_channel", &args, &view).unwrap();
        assert_eq!(db["report"]["added"], 3);
        let feed = parse::parse(
            &{
                let mut doc = document();
                doc["remarks"] = "Second".into();
                doc.to_string()
            },
            "VPN",
        )
        .unwrap();
        super::super::ingest(&mut db, "s", feed, false).unwrap();
        assert!(channels::enabled(&db, &json!(channel)));
        super::super::apply(&db, &mut cfg, &mut view).unwrap();
        let previous = cfg.clone();
        let mut state = json!({"id":source["id"],"profile":primary,"generation":1});
        channels::configure(&db, &mut cfg, &mut state).unwrap();
        let node = list(&view["nodes"])
            .iter()
            .find(|n| n["name"] == secondary)
            .unwrap();
        assert!(
            node["enabled"] == true
                && node["independent"] == true
                && node["active_profile"] == false
        );
        for k in ["rules", "dns", "listeners", "rule-providers"] {
            assert_eq!(cfg[k], previous[k]);
        }
        assert_eq!(state["profile"], primary);
        assert_eq!(state["channel_pools"][&key]["profile"], secondary);
        assert_eq!(
            cfg["proxy-providers"][format!("LAB-{key}-profile-pool")]["type"],
            "file"
        );
        let group = |v: &Value, name: &str| {
            list(&v["proxy-groups"])
                .iter()
                .find(|g| g["name"] == name)
                .unwrap()
                .clone()
        };
        assert_eq!(group(&cfg, "LOADBALANCE"), group(&previous, "LOADBALANCE"));
        assert_eq!(group(&cfg, &channel)["proxies"], json!([secondary]));
        assert!(list(&group(&cfg, "SELECTOR")["proxies"]).contains(&json!(channel)));
        assert!(list(&cfg["proxies"])
            .iter()
            .any(|p| p["name"] == format!("LAB-{key}-PROFILE-OUT-1")));
        state["modules"]["automation"]["profile_strategies"][&key] = "fallback".into();
        let mut other = previous.clone();
        channels::configure(&db, &mut other, &mut state).unwrap();
        assert_eq!(group(&other, &secondary)["type"], "fallback");
        assert!(other["proxy-providers"][format!("LAB-{key}-profile-pool")].is_null());
        args["enabled"] = false.into();
        view["preferred"] = channel.clone().into();
        assert!(super::super::edit(&mut db, "profile_channel", &args, &view).is_err());
        view["preferred"] = source["channel"].clone();
        super::super::edit(&mut db, "profile_channel", &args, &view).unwrap();
        assert!(!channels::enabled(&db, &json!(channel)));
        assert!(db["nodes"][1].get("independent").is_none());
    }
    #[test]
    fn subscription_strategy_merges_all_candidates_with_provider_checks() {
        let mut db = json!({"nodes":[],"subscriptions":{"s":{"name":"Provider"}}});
        let feed = parse::parse(&document().to_string(), "VPN").unwrap();
        super::super::ingest(&mut db, "s", feed, false).unwrap();
        let original = image(base(), &db["nodes"][0]).unwrap();
        let profile = s(&original["profile"]);
        let id = digest(profile);
        for mode in [
            "round-robin",
            "consistent-hashing",
            "sticky-sessions",
            "url-test",
            "fallback",
        ] {
            let data = json!({"profile_strategies":{(id.clone()):mode}});
            let mut cfg = original["config"].clone();
            let mut model = original["model"].clone();
            assert!(
                crate::automation::configure_strategy(&data, &id, &mut model, &mut cfg).unwrap()
            );
            assert!(crate::automation::pool_meta(&model).is_null());
            assert_eq!(model["balance_strategy"], mode);
            let merged =
                crate::merge::merge(original["main"].clone(), json!({(profile):cfg})).unwrap();
            let pool = list(&merged["proxy-groups"])
                .iter()
                .find(|r| r["name"] == profile)
                .unwrap();
            if matches!(mode, "fallback" | "url-test") {
                assert_eq!(pool["type"], mode);
                assert!(pool.get("strategy").is_none());
            } else {
                assert_eq!(pool["type"], "load-balance");
                assert_eq!(pool["strategy"], mode);
            }
            assert_eq!(pool["interval"], 60);
            assert_eq!(pool["timeout"], 4000);
            assert_eq!(pool["lazy"], false);
            assert_eq!(pool["url"], model["policy"]["probe"]["url"]);
            assert_eq!(
                pool["proxies"],
                json!([
                    format!("LAB-{id}-PROFILE-OUT-1"),
                    format!("LAB-{id}-PROFILE-OUT-2")
                ])
            );
            assert!(merged["proxy-providers"][format!("LAB-{id}-profile-pool")].is_null());
            assert_eq!(
                merged["rules"][0],
                format!("DOMAIN-SUFFIX,foo.test,LAB-{id}-PROFILE-OUT-1")
            );
            assert_eq!(merged["rules"][3], format!("MATCH,CHANNEL-{profile}"));
        }
    }
    #[test]
    fn incomplete_scenario_is_never_flattened() {
        let mut bad = document();
        bad["routing"]["rules"][1]["outboundTag"] = "missing".into();
        let text = json!([bad, document()]).to_string();
        let mut d = json!({"nodes":[],"subscriptions":{}});
        edit(&mut d, "import", &json!({"text":text}), &json!({})).unwrap();
        assert_eq!(d["report"]["routed"], 1);
        assert_eq!(d["report"]["compiled"], 1);
        assert_eq!(list(&d["nodes"]).len(), 1);
        assert!(d["nodes"][0]["dynamic"].is_object());
    }
    #[test]
    fn local_probe_and_unknown_strategy_are_rejected() {
        let mut doc = document();
        doc["burstObservatory"]["pingConfig"]["destination"] = "http://127.0.0.1/admin".into();
        assert!(compile(&doc, "id", "name", &Value::Null, &mut GeoCache::default()).is_err());
        let mut doc = document();
        doc["routing"]["balancers"][0]["strategy"]["type"] = "unsupported".into();
        assert!(compile(&doc, "id", "name", &Value::Null, &mut GeoCache::default()).is_err());
    }
    #[test]
    fn first_profile_and_member_edit_use_independent_generations() {
        let mut data = json!({"nodes":[],"subscriptions":{}});
        let mut catalog_view = json!({"scenarios":[{"id":crate::bootstrap::BASE,"profile":""}]});
        let args = json!({"text":document().to_string()});
        edit(&mut data, "import", &args, &catalog_view).unwrap();
        catalog(&data, &mut catalog_view).unwrap();
        let name = node_name(&data["nodes"][0]).to_owned();
        assert_eq!(catalog_view["scenarios"][1]["profile"], name);
        let source = image(crate::bootstrap::baseline(), &data["nodes"][0]).unwrap();
        let info = run(&data, "profile", &json!({"name":name}), &catalog_view).unwrap();
        assert_eq!(list(&info["members"]).len(), 2);
        assert!(!info.to_string().contains("12345678"));
        let mut request = json!({"name":name,"member":"node-2"});
        let mut proxy = run(&data, "connection", &request, &catalog_view).unwrap()["proxy"].clone();
        proxy["port"] = 8888.into();
        request["proxy"] = proxy.clone();
        edit(&mut data, "connection", &request, &catalog_view).unwrap();
        let mut src = source.clone();
        overridden(&mut src, &data["nodes"][0]).unwrap();
        assert_ne!(src["home"], source["home"]);
        assert_eq!(source["model"]["proxies"]["node-2"]["port"], 8443);
        assert_eq!(src["model"]["proxies"]["node-2"], proxy);
        src["config"]["pool"] = initial(&src["model"]).unwrap();
        let mut merged = crate::merge::merge(
            src["main"].take(),
            json!({(name.clone()):src["config"].take()}),
        )
        .unwrap();
        apply(&data, &mut merged, &mut catalog_view).unwrap();
        assert!(list(&merged["proxies"]).iter().any(|r| r["port"] == 8888));
        assert_eq!(
            merged["proxy-providers"][PROVIDER]["payload"][0]["name"],
            name
        );
        assert!(
            list(&merged["proxy-groups"][0]["proxies"]).contains(&json!(format!("CHANNEL-{name}")))
        );
        let mut plain =
            crate::merge::merge(crate::bootstrap::baseline()["main"].clone(), json!({})).unwrap();
        apply(&data, &mut plain, &mut catalog_view).unwrap();
        assert_eq!(plain["proxy-groups"][0]["proxies"][0], "DIRECT");
        assert!(
            !list(&plain["proxy-groups"][0]["proxies"]).contains(&json!(format!("CHANNEL-{name}")))
        );
        edit(&mut data, "reset", &request, &catalog_view).unwrap();
        assert_eq!(
            run(&data, "connection", &request, &catalog_view).unwrap()["proxy"]["port"],
            8443
        );
    }
    #[test]
    fn mixed_geosite_has_one_provider_for_routing_and_dns() {
        let sources = json!({"domain":"https://provider.test/site.dat"});
        let id = format!(
            "vpn-domain-{}",
            digest("https://provider.test/site.dat:video")
        );
        let rules = json!({"type":"inline","behavior":"classical","payload":["DOMAIN-REGEX,^cdn[1-9]{1,2}$","DOMAIN,video.test"]});
        let mut cache = GeoCache::default();
        cache.providers.insert(id.clone(), rules.clone());
        let mut doc = document();
        doc["routing"]["rules"][1]["domain"] = json!(["geosite:video"]);
        doc["dns"]["servers"][0] = json!({"address":"8.8.8.8","domains":["geosite:video"]});
        let def = compile(&doc, "id", "name", &sources, &mut cache).unwrap();
        assert_eq!(def["providers"][&id], rules);
        assert_eq!(def["categories"][&id], "video");
        assert!(s(&def["rules"][0]).starts_with(&format!("RULE-SET,{id},")));
        assert!(def["dns"]["nameserver-policy"][format!("rule-set:{id}")].is_array());
    }
    #[test]
    fn route_and_dns_use_cached_mrs() {
        let sources = json!({"domain":"https://provider.test/private/d.dat","ipcidr":"https://provider.test/private/i.dat"});
        let mut cache = GeoCache::default();
        for (kind, key) in [("domain", "local"), ("ipcidr", "ru")] {
            let url = s(&sources[kind]);
            let id = format!("vpn-{kind}-{}", digest(format!("{url}:{key}")));
            cache.providers.insert(id, json!({"type":"file","behavior":kind,"format":"mrs","path":format!("/etc/mihomo/native/geo/{kind}.mrs")}));
        }
        let mut doc = document();
        doc["routing"]["rules"][1]["domain"] = json!(["geosite:local"]);
        doc["routing"]["rules"][3]["ip"] = json!(["geoip:ru"]);
        doc["dns"]["servers"][0] = json!({"address":"8.8.8.8","domains":["geosite:local"]});
        let def = compile(&doc, "id", "name", &sources, &mut cache).unwrap();
        assert_eq!(def["providers"].as_object().unwrap().len(), 2);
        assert!(s(&def["rules"][0]).starts_with("RULE-SET,vpn-domain-"));
        assert!(s(&def["rules"][2]).starts_with("RULE-SET,vpn-ipcidr-"));
        assert!(def["dns"]["nameserver-policy"]
            .to_string()
            .contains("rule-set:vpn-domain-"));
        assert!(!def.to_string().contains("private/"));
    }
}
