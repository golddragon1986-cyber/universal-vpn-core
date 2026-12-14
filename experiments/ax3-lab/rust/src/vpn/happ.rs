//! Happ routing headers decorate plain URI / Mihomo feeds. Xray JSON has its
//! own rules, so it only consumes the provider's explicit GeoDAT URLs.
use super::*;
use std::net::Ipv4Addr;

fn flag(v: &Value, default: bool) -> Checked<bool> {
    if v.is_null() {
        return Ok(default);
    }
    if let Some(b) = v.as_bool() {
        return Ok(b);
    }
    match s(v).to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(BAD),
    }
}
fn ipv4(raw: &str) -> Checked<Ipv4Addr> {
    let ip = raw.parse::<Ipv4Addr>().map_err(|_| BAD)?;
    if ip.is_private()
        || ip.is_loopback()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_documentation()
        || ip.is_link_local()
        || matches!(
            ip.octets(),
            [0 | 240..=255, ..] | [100, 64..=127, ..] | [198, 18 | 19, ..] | [192, 0, 0, _]
        )
    {
        return Err(BAD);
    }
    Ok(ip)
}
fn resolver(profile: &Value, prefix: &str, hosts: &mut Value) -> Checked<(String, String)> {
    let (host, ip) = if prefix == "Remote" {
        ("cloudflare-dns.com", "1.1.1.1")
    } else {
        ("dns.google", "8.8.8.8")
    };
    let raw = s(&profile[format!("{prefix}Dns")]);
    let attr = |field: &str| s(&profile[format!("{prefix}DNS{field}")]);
    let mut address = if attr("IP").is_empty() {
        raw
    } else {
        attr("IP")
    };
    let mode = match attr("Type") {
        "" if raw.is_empty() => "DoH",
        "" => "DoU",
        t => t,
    };
    if mode == "DoU" {
        let ip = ipv4(if address.is_empty() { ip } else { address })?.to_string();
        return Ok((ip.clone(), ip));
    }
    if mode != "DoH" {
        return Err(BAD);
    }
    let default = format!("https://{host}/dns-query");
    let url = if attr("Domain").is_empty() {
        default.as_str()
    } else {
        attr("Domain")
    };
    let parsed = Url::parse(endpoint(url)?).map_err(|_| BAD)?;
    if parsed.scheme() != "https" {
        return Err(BAD);
    }
    let name = parsed.host_str().ok_or(BAD)?;
    if let Ok(literal) = name.parse::<Ipv4Addr>() {
        if !address.is_empty() && ipv4(address)? != literal {
            return Err(BAD);
        }
        address = name;
    } else {
        if address.is_empty() {
            if name != host {
                return Err(BAD);
            }
            address = ip;
        }
        if !hosts[name].is_null() && hosts[name] != address && hosts[name] != json!([address]) {
            return Err(BAD);
        }
        hosts[name] = address.into()
    }
    Ok((url.to_owned(), ipv4(address)?.to_string()))
}
fn hosts(profile: &Value) -> Checked<Value> {
    let mut hosts = json!({});
    if profile["DnsHosts"].is_null() {
        return Ok(hosts);
    }
    let rules = profile["DnsHosts"]
        .as_object()
        .filter(|o| o.len() <= 400)
        .ok_or(BAD)?;
    for (name, values) in rules {
        let name = atom(name)?;
        if let Some(items) = values.as_array() {
            if items.is_empty() || items.len() > 32 {
                return Err(BAD);
            }
            let mut addrs = Vec::new();
            for item in items {
                if let IpAddr::V4(addr) = s(item).parse::<IpAddr>().map_err(|_| BAD)? {
                    addrs.push(addr.to_string())
                }
            }
            if !addrs.is_empty() {
                hosts[name] = json!(addrs)
            }
        } else if let IpAddr::V4(addr) = s(values).parse::<IpAddr>().map_err(|_| BAD)? {
            hosts[name] = addr.to_string().into()
        }
    }
    Ok(hosts)
}
pub(super) fn compile(
    profile: &Value,
    proxy: &Value,
    id: &str,
    name: &str,
    sources: &Value,
    cache: &mut GeoCache,
) -> Checked<Value> {
    const ALLOWED:&str="Name GlobalProxy RouteOrder DomainStrategy FakeDNS UseChunkFiles Geoipurl Geositeurl LastUpdated DnsHosts RemoteDNSType DomesticDNSType RemoteDNSDomain DomesticDNSDomain RemoteDNSIP DomesticDNSIP RemoteDns DomesticDns BlockSites BlockIp ProxySites ProxyIp DirectSites DirectIp";
    if profile
        .as_object()
        .ok_or(BAD)?
        .keys()
        .any(|k| !ALLOWED.split_ascii_whitespace().any(|p| p == k))
        || flag(&profile["FakeDNS"], false)?
    {
        return Err(BAD);
    }
    let global = flag(&profile["GlobalProxy"], true)?;
    let strategy = profile["DomainStrategy"].as_str().unwrap_or("IPIfNonMatch");
    if !matches!(strategy, "IPIfNonMatch" | "IPOnDemand" | "AsIs") {
        return Err(BAD);
    }
    let order = profile["RouteOrder"]
        .as_str()
        .unwrap_or("block-direct-proxy")
        .to_ascii_lowercase()
        .replace('_', "-");
    let parts = order.split('-').collect::<Vec<_>>();
    if parts.len() != 3
        || !["block", "direct", "proxy"]
            .iter()
            .all(|v| parts.contains(v))
    {
        return Err(BAD);
    }
    let mut hosts = hosts(profile)?;
    let (domestic, ip) = resolver(profile, "Domestic", &mut hosts)?;
    let channel = format!("CHANNEL-{name}");
    let remote = format!("{}#{channel}", resolver(profile, "Remote", &mut hosts)?.0);
    let mut servers = json!({});
    let mut suffixes = Vec::<String>::new();
    let mut src = if sources.is_object() {
        sources.clone()
    } else {
        json!({})
    };
    for (key, file) in [("domain", "geosite.dat"), ("ipcidr", "geoip.dat")] {
        if src[key].is_null() {
            src[key] = format!(
                "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/{file}"
            )
            .into()
        }
    }
    let mut geo = Geo {
        cache,
        sources: &src,
        providers: json!({}),
        categories: json!({}),
    };
    let mut lines = Vec::new();
    let mut retry = Vec::new();
    for action in parts {
        let (key, target, resolver) = match action {
            "block" => ("Block", "REJECT", "rcode://name_error"),
            "proxy" => ("Proxy", channel.as_str(), remote.as_str()),
            "direct" => ("Direct", "TRANSIT", domestic.as_str()),
            _ => return Err(BAD),
        };
        for kind in ["Sites", "Ip"] {
            let field = &profile[format!("{key}{kind}")];
            if field.is_null() {
                continue;
            }
            let entries = field.as_array().filter(|a| a.len() <= 400).ok_or(BAD)?;
            for entry in entries {
                let value = atom(s(entry))?;
                if kind == "Ip" {
                    if !value.starts_with("geoip:")
                        && value
                            .split('/')
                            .next()
                            .is_some_and(|s| s.parse::<std::net::Ipv6Addr>().is_ok())
                    {
                        continue;
                    }
                    let expr = geo.address(value, false, strategy == "IPOnDemand")?;
                    lines.push(match expr.strip_suffix(",no-resolve") {
                        Some(before) => format!("{before},{target},no-resolve"),
                        None => format!("{expr},{target}"),
                    });
                    if strategy == "IPIfNonMatch" {
                        retry.push(format!("{},{target}", geo.address(value, false, true)?))
                    }
                } else {
                    let expr = geo.domain(value)?;
                    lines.push(format!("{expr},{target}"));
                    let (op, domain) = expr.split_once(',').ok_or(BAD)?;
                    let domain = domain.trim_end_matches('.').to_ascii_lowercase();
                    if op != "RULE-SET"
                        && suffixes.iter().any(|suffix| {
                            suffix == &domain || domain.ends_with(&format!(".{suffix}"))
                        })
                    {
                        continue;
                    }
                    let dns_key = match op {
                        "DOMAIN" => domain,
                        "DOMAIN-SUFFIX" => {
                            suffixes.push(domain.clone());
                            format!("+.{domain}")
                        }
                        "RULE-SET" => format!("rule-set:{domain}"),
                        _ => return Err(BAD),
                    };
                    if servers[&dns_key].is_null() {
                        servers[&dns_key] = json!([resolver])
                    }
                }
            }
        }
    }
    lines.extend(retry);
    lines.push(format!(
        "MATCH,{}",
        if global { channel.as_str() } else { "TRANSIT" }
    ));
    let mut proxy = proxy.clone();
    proxy["name"] = "PROFILE-OUT-1".into();
    let mut policy = policy(&Value::Null, &Value::Null, &["proxy".to_owned()])?;
    policy["fallback_tag"] = "proxy".into();
    let upstream = if global {
        remote.as_str()
    } else {
        domestic.as_str()
    };
    Ok(
        json!({"id":id,"model":{"policy":policy,"proxies":{"proxy":proxy},"fallback_target":format!("LAB-{id}-PROFILE-OUT-1")},
        "rules":lines,"providers":geo.providers,"categories":geo.categories,
        "dns":{"nameserver":[upstream],"nameserver-policy":servers,"hosts":hosts,"direct-nameserver":[domestic],
            "proxy-server-nameserver":[domestic],"default-nameserver":[ip],"direct-nameserver-follow-policy":true}}),
    )
}
