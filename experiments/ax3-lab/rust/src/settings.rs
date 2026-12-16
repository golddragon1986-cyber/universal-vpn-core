//! Validate and apply per-scenario overrides to a fresh native snapshot.
//! Only simple public DNS addresses can cross the UI boundary. An empty
//! upstream list denotes a private provider list that must remain untouched.
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::Ipv4Addr;

type Checked<T> = Result<T, &'static str>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings<'a> {
    mode: &'a str,
    ipv6: Option<bool>,
    #[serde(borrow)]
    upstreams: Vec<&'a str>,
    #[serde(borrow)]
    rules: Vec<Rule<'a>>,
    fallback: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    payload: &'a str,
    target: &'a str,
}

fn public_ip(ip: Ipv4Addr) -> bool {
    // Exclude non-unicast, private, shared, documentation and benchmarking
    // addresses, including the range reserved by the router for FakeIP.
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

fn domain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
        && s.rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().any(|b| b.is_ascii_alphabetic()))
}

fn public_host(s: &str) -> bool {
    if let Ok(ip) = s.parse::<Ipv4Addr>() {
        return public_ip(ip);
    }
    if !domain(s) {
        return false;
    }
    let Some((_, suffix)) = s.rsplit_once('.') else {
        return false;
    };
    // Reject single-label or local names and alternate numerical IP spellings.
    (suffix.len() >= 2 && suffix.bytes().all(|b| b.is_ascii_alphabetic())
        || suffix.to_ascii_lowercase().starts_with("xn--"))
        && !matches!(
            suffix.to_ascii_lowercase().as_str(),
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
}

fn safe_server(s: &str) -> bool {
    if let Some(rest) = s.strip_prefix("https://") {
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        return matches!(path, "" | "dns-query" | "resolve") && public_host(host);
    }
    s.parse::<Ipv4Addr>().is_ok_and(public_ip)
}

fn mode(s: &str) -> Checked<&str> {
    if matches!(s, "redir-host" | "fake-ip") {
        Ok(s)
    } else {
        Err("Неизвестный режим DNS")
    }
}

fn public_list(dns: &Value) -> Checked<Option<&Value>> {
    let source = &dns["nameserver"];
    let rows = source
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or("Не заданы серверы DNS")?;
    if rows
        .iter()
        .any(|row| !row.as_str().is_some_and(|s| !s.is_empty()))
    {
        return Err("Некорректный список серверов DNS");
    }
    // Never return only a subset. Saving unrelated edits must not drop
    // a provider URL carrying a key, a path or a named routing policy.
    Ok(
        (rows.len() <= 8 && rows.iter().all(|v| v.as_str().is_some_and(safe_server)))
            .then_some(source),
    )
}

pub fn defaults(config: &Value) -> Checked<Value> {
    let dns = &config["dns"];
    let original = mode(dns["enhanced-mode"].as_str().ok_or("Не задан режим DNS")?)?;
    let upstreams = public_list(dns)?.cloned().unwrap_or_else(|| json!([]));
    let mut defaults = json!({"mode":original,"upstreams":upstreams,"rules":[],"fallback":"inherit"});
    if dns["ipv6"] == true {
        defaults["ipv6"] = true.into();
    }
    Ok(defaults)
}

fn cidr(payload: &str) -> bool {
    let Some((ip, width)) = payload.split_once('/') else {
        return false;
    };
    let (Ok(ip), Ok(bits)) = (ip.parse::<Ipv4Addr>(), width.parse::<u32>()) else {
        return false;
    };
    if bits > 32 || width != bits.to_string() {
        return false;
    }
    let mask = u32::MAX.checked_shr(bits).unwrap_or(0);
    u32::from(ip) & mask == 0
}

fn target(name: &str, targets: &[Value]) -> Checked<()> {
    if name.is_empty()
        || name.trim() != name
        || name.contains([',', '(', ')'])
        || name.chars().any(char::is_control)
        || !targets.iter().any(|row| row["value"] == name)
    {
        return Err("Выберите доступный маршрут");
    }
    Ok(())
}

impl Rule<'_> {
    fn compile(&self, targets: &[Value]) -> Checked<Value> {
        target(self.target, targets)?;
        let suffix = match self.kind {
            "DOMAIN" | "DOMAIN-SUFFIX" if domain(self.payload) => "",
            "IP-CIDR" if cidr(self.payload) => ",no-resolve",
            "DOMAIN" | "DOMAIN-SUFFIX" => return Err("Проверьте имя домена"),
            "IP-CIDR" => return Err("Укажите IPv4-сеть и длину префикса"),
            _ => return Err("Неизвестный тип правила"),
        };
        Ok(format!("{},{},{}{}", self.kind, self.payload, self.target, suffix).into())
    }
}

pub(crate) fn service_guard(cidr: &str) -> bool {
    let net = crate::veth::current();
    cidr == net.network || cidr.strip_suffix("/32").is_some_and(|ip| ip == net.ip || ip == net.gateway)
}

// Keep the complete contiguous management / private-network prelude.  A
// subscription image can start directly with the private OR; a clean volume
// also has explicit loopback and container-subnet guards ahead of it.
pub(crate) fn protected_prefix(rules: &[Value]) -> usize {
    fn destination(raw: &str) -> bool {
        let term = raw.strip_suffix(",no-resolve").unwrap_or(raw);
        if term == "GEOIP,private" {
            return true;
        }
        let Some(cidr) = term.strip_prefix("IP-CIDR,") else {
            return false;
        };
        matches!(
            cidr,
            "0.0.0.0/8"
                | "10.0.0.0/8"
                | "100.64.0.0/10"
                | "127.0.0.0/8"
                | "127.0.0.1/32"
                | "169.254.0.0/16"
                | "172.16.0.0/12"
                | "192.168.0.0/16"
                | "224.0.0.0/4"
                | "255.255.255.255/32"
                | "::1/128"
                | "fc00::/7"
                | "fe80::/10"
        ) || service_guard(cidr)
    }
    rules
        .iter()
        .take_while(|value| {
            let raw = value.as_str().unwrap_or_default();
            let raw = raw.strip_suffix(",no-resolve").unwrap_or(raw);
            let Some((expression, "TRANSIT" | "DIRECT")) = raw.rsplit_once(',') else {
                return false;
            };
            match expression
                .strip_prefix("OR,((")
                .and_then(|v| v.strip_suffix("))"))
            {
                Some(parts) => parts.split("),(").all(destination),
                None => destination(expression),
            }
        })
        .count()
}

fn enable_fake_ip(dns: &mut Value) {
    // Native redir-host snapshots can contain an all-real-ip policy.
    // Switching the mode alone would still result in zero FakeIP answers.
    let mut filters: Vec<Value> = dns["fake-ip-filter"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| s.starts_with("RULE-SET,") && s.ends_with("-EXCLUDED,real-ip"))
        .map(Value::from)
        .collect();
    for rule in [
        "DOMAIN,router.lan,real-ip",
        "DOMAIN-SUFFIX,lan,real-ip",
        "DOMAIN-SUFFIX,local,real-ip",
        "MATCH,fake-ip",
    ] {
        filters.push(rule.into());
    }
    if dns["fake-ip-range"].is_null() {
        dns["fake-ip-range"] = "198.18.0.0/16".into();
    }
    dns["fake-ip-filter-mode"] = "rule".into();
    dns["fake-ip-filter"] = filters.into();
}

// Mihomo gates AAAA on both switches. Keep explicitly configured TUN
// addresses, and avoid adding an implicit IPv6 subnet for a DNS setting.
pub(crate) fn enable_aaaa(config: &mut Value) {
    if config["dns"]["ipv6"] == true {
        config["ipv6"] = true.into();
        if config["tun"].is_object() && config["tun"]["inet6-address"].is_null() {
            config["tun"]["inet6-address"] = json!([]);
        }
    }
}

pub fn apply(config: &mut Value, settings_value: &Value, targets: &Value) -> Checked<()> {
    let settings = Settings::deserialize(settings_value)
        .map_err(|_| "Проверьте формат настроек DNS и правил")?;
    mode(settings.mode)?;
    if settings_value.get("ipv6").is_some_and(Value::is_null) {
        return Err("Поле ipv6 должно быть логическим");
    }
    let dns = &config["dns"];
    let original = mode(dns["enhanced-mode"].as_str().ok_or("Не задан режим DNS")?)?;
    let public = public_list(dns)?.is_some();
    if settings.upstreams.len() > 8
        || settings.upstreams.is_empty() && public
        || !settings.upstreams.iter().all(|s| safe_server(s))
    {
        return Err("Укажите от 1 до 8 публичных IPv4-адресов или адресов DNS через HTTPS");
    }
    if settings.rules.len() > 64 {
        return Err("Допускается до 64 дополнительных правил");
    }
    let choices = targets.as_array().ok_or("Не заданы маршруты")?;
    let extra = settings
        .rules
        .iter()
        .map(|r| r.compile(choices))
        .collect::<Checked<Vec<_>>>()?;
    let rules = config["rules"].as_array().ok_or("Нет исходных правил")?;
    let offset = protected_prefix(rules);
    let last = if settings.fallback == "inherit" {
        None
    } else {
        target(settings.fallback, choices)?;
        let index = rules
            .iter()
            .rposition(|r| r.as_str().is_some_and(|s| s.starts_with("MATCH,")))
            .ok_or("Нет итогового правила MATCH")?;
        Some((index, format!("MATCH,{}", settings.fallback)))
    };

    // All validation precedes the first mutation. The immutable provider
    // template is reloaded on each save, so overrides do not accumulate.
    let turn_on = settings.mode == "fake-ip" && original != "fake-ip";
    let rules = config["rules"]
        .as_array_mut()
        .ok_or("Нет исходных правил")?;
    if let Some((index, target)) = last {
        rules[index] = target.into();
    }
    rules.splice(offset..offset, extra);
    if let Some(enabled) = settings.ipv6 {
        config["dns"]["ipv6"] = enabled.into();
    }
    enable_aaaa(config);
    let dns = &mut config["dns"];
    if turn_on {
        enable_fake_ip(dns);
    }
    dns["enhanced-mode"] = settings.mode.into();
    if !settings.upstreams.is_empty() {
        if dns["direct-nameserver"] == dns["nameserver"] {
            dns["direct-nameserver"] = settings_value["upstreams"].clone();
        }
        dns["nameserver"] = settings_value["upstreams"].clone();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const LOCAL:&str="OR,((IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,172.16.0.0/12,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve)),TRANSIT";
    fn snapshot() -> Value {
        json!({
            "dns":{
                "enhanced-mode":"redir-host","fake-ip-range":"198.18.0.0/16","fake-ip-filter-mode":"rule",
                "fake-ip-filter":[
                    "DOMAIN,router.lan,real-ip","RULE-SET,RU-BLOCKED-EXCLUDED,real-ip",
                    "RULE-SET,RU-BLOCKED-LOCAL,real-ip","RULE-SET,RU-BLOCKED,real-ip",
                    "DOMAIN-SUFFIX,lan,real-ip","DOMAIN-SUFFIX,local,real-ip","MATCH,real-ip"
                ],
                "nameserver":["https://1.1.1.1/dns-query"],"direct-nameserver":["https://1.1.1.1/dns-query"],
                "nameserver-policy":{"router.lan":[format!("udp://{}:53", crate::veth::current().gateway)]}
            },
            "rules":[LOCAL,"RULE-SET,service,PROFILE-PRIORITY-X","MATCH,DIRECT"]
        })
    }
    fn targets() -> Value {
        json!([{"label":"VPN","value":"CHANNEL-a"},{"label":"Block","value":"REJECT"},{"label":"Direct","value":"DIRECT"}])
    }
    fn rejected(value: Value) {
        let mut config = snapshot();
        assert!(apply(&mut config, &value, &targets()).is_err());
        assert_eq!(config, snapshot());
    }

    #[test]
    fn aaaa_follows_the_profile_without_enabling_implicit_tun_addresses() {
        let mut cfg = snapshot();
        cfg["tun"] = json!({"enable":true});
        cfg["dns"]["ipv6"] = true.into();
        let mut data = defaults(&cfg).unwrap();
        assert_eq!(data["ipv6"], true);
        apply(&mut cfg, &data, &targets()).unwrap();
        assert_eq!(cfg["ipv6"], true);
        assert_eq!(cfg["tun"]["inet6-address"], json!([]));
        data["ipv6"] = false.into();
        apply(&mut cfg, &data, &targets()).unwrap();
        assert_eq!(cfg["dns"]["ipv6"], false);
        assert_eq!(cfg["ipv6"], true);
        data["ipv6"] = Value::Null;
        rejected(data);
    }

    #[test]
    fn private_source_survives_without_being_returned() {
        let mut config = snapshot();
        let hidden = json!([
            "1.1.1.1",
            "https://user:key@example.org/secret?key=secret#profile"
        ]);
        config["dns"]["nameserver"] = hidden.clone();
        let mut settings = defaults(&config).unwrap();
        assert_eq!(
            settings,
            json!({"mode":"redir-host","upstreams":[],"rules":[],"fallback":"inherit"})
        );
        settings["fallback"] = "REJECT".into();
        apply(&mut config, &settings, &targets()).unwrap();
        assert_eq!(config["dns"]["nameserver"], hidden);
        assert_eq!(config["rules"][2], "MATCH,REJECT");
        settings["upstreams"] = json!(["9.9.9.9"]);
        apply(&mut config, &settings, &targets()).unwrap();
        assert_eq!(config["dns"]["nameserver"], json!(["9.9.9.9"]));
        assert_eq!(
            config["dns"]["direct-nameserver"],
            snapshot()["dns"]["direct-nameserver"]
        );
    }

    #[test]
    fn fake_ip_overrides_the_real_ip_catchall_but_preserves_exceptions() {
        let mut config = snapshot();
        let mut settings = defaults(&config).unwrap();
        apply(&mut config, &settings, &targets()).unwrap();
        assert_eq!(config, snapshot());
        settings["mode"] = "fake-ip".into();
        settings["upstreams"] = json!([
            "https://dns.google/resolve",
            "https://9.9.9.9",
            "1.1.1.1",
            "https://resolver.example.org/"
        ]);
        apply(&mut config, &settings, &targets()).unwrap();
        let dns = &config["dns"];
        assert_eq!(dns["nameserver"], settings["upstreams"]);
        assert_eq!(dns["direct-nameserver"], settings["upstreams"]);
        assert_eq!(dns["enhanced-mode"], "fake-ip");
        assert_eq!(dns["fake-ip-range"], "198.18.0.0/16");
        assert_eq!(dns["fake-ip-filter-mode"], "rule");
        assert_eq!(
            dns["fake-ip-filter"],
            json!([
                "RULE-SET,RU-BLOCKED-EXCLUDED,real-ip",
                "DOMAIN,router.lan,real-ip",
                "DOMAIN-SUFFIX,lan,real-ip",
                "DOMAIN-SUFFIX,local,real-ip",
                "MATCH,fake-ip"
            ])
        );
        assert_eq!(
            dns["nameserver-policy"],
            snapshot()["dns"]["nameserver-policy"]
        );
        config["dns"]["fake-ip-filter"] = json!(["DOMAIN,keep.me,real-ip", "MATCH,fake-ip"]);
        let before = config.clone();
        apply(&mut config, &settings, &targets()).unwrap();
        assert_eq!(config, before);
    }

    #[test]
    fn public_dns_grammar() {
        let mut s = defaults(&snapshot()).unwrap();
        s["upstreams"] = json!(vec!["8.8.8.8"; 8]);
        apply(&mut snapshot(), &s, &targets()).unwrap();
        for bad in [
            "",
            "10.0.0.1",
            "127.0.0.1",
            "0.0.0.0",
            "100.64.1.1",
            "172.31.0.1",
            "169.254.169.254",
            "192.168.0.1",
            "198.18.1.2",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "8.8.8.8:53",
            "https://127.0.0.1/dns-query",
            "https://0177.0.0.1",
            "https://127.1",
            "https://0x7f000001",
            "http://dns.google/",
            "https://localhost",
            "https://server.lan",
            "https://router.home.arpa",
            "https://a.internal",
            "https://dns.local",
            "https://1.1.1.1:8443",
            "https://dns.google/key",
            "https://dns.google/dns-query?token=key",
            "https://dns.google#DIRECT",
            "https://key@dns.google/dns-query",
            "https://foo%40dns.google",
            "https://a-.org",
            "https://foo..net",
            "https://dns.google\n",
            "https://dns.google/resolve,REJECT",
            " 8.8.8.8",
        ] {
            s["upstreams"] = json!([bad]);
            rejected(s.clone());
        }
        s["upstreams"] = json!(vec!["8.8.8.8"; 9]);
        rejected(s.clone());
        s["upstreams"] = json!([]);
        rejected(s);
    }

    #[test]
    fn insert_after_private_transit_before_provider_and_change_last_match() {
        let mut config = snapshot();
        let mut settings = defaults(&config).unwrap();
        settings["rules"] = json!([
            {"type":"DOMAIN","payload":"a.example.org","target":"CHANNEL-a"},
            {"type":"DOMAIN-SUFFIX","payload":"example.org","target":"REJECT"},
            {"type":"IP-CIDR","payload":"203.0.113.0/24","target":"DIRECT"}
        ]);
        settings["fallback"] = "CHANNEL-a".into();
        apply(&mut config, &settings, &targets()).unwrap();
        assert_eq!(
            config["rules"],
            json!([
                LOCAL,
                "DOMAIN,a.example.org,CHANNEL-a",
                "DOMAIN-SUFFIX,example.org,REJECT",
                "IP-CIDR,203.0.113.0/24,DIRECT,no-resolve",
                "RULE-SET,service,PROFILE-PRIORITY-X",
                "MATCH,CHANNEL-a"
            ])
        );
        config["rules"] = json!(["RULE-SET,other,DIRECT", "MATCH,DIRECT"]);
        settings["fallback"] = "inherit".into();
        apply(&mut config, &settings, &targets()).unwrap();
        assert_eq!(config["rules"][0], "DOMAIN,a.example.org,CHANNEL-a");
        assert_eq!(config["rules"][4], "MATCH,DIRECT");
    }

    #[test]
    fn validation_is_atomic_and_rejects_extra_fields() {
        let mut s = defaults(&snapshot()).unwrap();
        s["mode"] = "fake-ip".into();
        s["upstreams"] = json!(["9.9.9.9"]);
        for rule in [
            json!({"type":"DOMAIN","payload":"x.com,DIRECT","target":"CHANNEL-a"}),
            json!({"type":"DOMAIN-SUFFIX","payload":"*.org","target":"REJECT"}),
            json!({"type":"DOMAIN-SUFFIX","payload":"a.org","target":"UNKNOWN"}),
            json!({"type":"DOMAIN","payload":"a.org","target":"REJECT","extra":0}),
            json!({"type":"IP-CIDR","payload":"1.2.3.4/33","target":"DIRECT"}),
            json!({"type":"IP-CIDR","payload":"1.2.3.4/24","target":"DIRECT"}),
            json!({"type":"IP-CIDR","payload":"::1/128","target":"DIRECT"}),
            json!({"type":"MATCH","payload":"","target":"DIRECT"}),
        ] {
            s["rules"] = json!([rule]);
            rejected(s.clone());
        }
        let rule = json!({"type":"DOMAIN","payload":"a.org","target":"REJECT"});
        s["rules"] = json!(vec![rule.clone(); 64]);
        apply(&mut snapshot(), &s, &targets()).unwrap();
        s["rules"] = json!(vec![rule; 65]);
        rejected(s.clone());
        s["rules"] = json!([]);
        s["fallback"] = "UNKNOWN".into();
        rejected(s.clone());
        s["fallback"] = "inherit".into();
        s["extra"] = true.into();
        rejected(s);
    }

    #[test]
    fn protected_prefix_stops_at_non_system_rules() {
        let rows=json!([
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
            format!("IP-CIDR,{},DIRECT,no-resolve", crate::veth::current().network),LOCAL,
            "OR,((IP-CIDR,0.0.0.0/8),(IP-CIDR,10.0.0.0/8),(IP-CIDR,::1/128),(IP-CIDR,fc00::/7)),TRANSIT,no-resolve",
            "GEOIP,private,DIRECT",
            "OR,((IP-CIDR,10.0.0.0/8),(IP-CIDR,9.9.9.0/24)),TRANSIT",
            "IP-CIDR,10.0.0.0/8,TRANSIT",
            "MATCH,DIRECT"]);
        let items = rows.as_array().unwrap();
        assert_eq!(protected_prefix(items), 5);
        assert_eq!(protected_prefix(&items[2..]), 3);
        assert_eq!(protected_prefix(&items[5..]), 0);
        assert_eq!(protected_prefix(&items[6..]), 1);
        assert_eq!(protected_prefix(&[]), 0);
        assert_eq!(
            protected_prefix(&["SRC-IP-CIDR,10.0.0.0/8,DIRECT".into()]),
            0
        );
        assert_eq!(protected_prefix(&["GEOIP,private,SELECTOR".into()]), 0);
    }
}
