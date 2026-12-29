//! Decide whether the default LAN policy needs a path to the scenario engine.
//! This is separate from individual clients and explicit RouterOS prefixes.
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

// A preceding suffix can decide an exact name. For a suffix rule even one
// earlier RealIP exception in its subtree prevents proving full coverage.
fn host_covered(kind: &str, name: &str, filters: &[Value]) -> bool {
    fn within(a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
            || a.len() > b.len()
                && a.as_bytes()[a.len() - b.len() - 1] == b'.'
                && a.as_bytes()[a.len() - b.len()..].eq_ignore_ascii_case(b.as_bytes())
    }
    for item in filters {
        let Some((expr, mode)) = item.as_str().and_then(|s| s.rsplit_once(',')) else {
            return false;
        };
        let fake = mode == "fake-ip";
        if expr == "MATCH" {
            return fake;
        }
        let Some((op, value)) = expr.split_once(',') else { return false };
        if !matches!(op, "DOMAIN" | "DOMAIN-SUFFIX") {
            // Unknown positive answers cannot make a later positive unsafe.
            if !fake { return false; }
            continue;
        }
        if (kind == "DOMAIN" && op == "DOMAIN" && name.eq_ignore_ascii_case(value))
            || (op == "DOMAIN-SUFFIX" && within(name, value))
        {
            return fake;
        }
        if kind == "DOMAIN-SUFFIX" && !fake && within(value, name) {
            return false;
        }
    }
    false
}

// A service group can mix domains and exported IPv4 prefixes. Every branch
// must have its own path to Mihomo, including leaves of nested alternatives.
fn covered_group(node: &Value, exported: bool, filters: &[Value]) -> bool {
    let kind = node["kind"].as_str().unwrap_or_default();
    let name = node["value"].as_str().unwrap_or_default();
    match kind {
        "OR" => {
            let children = rows(&node["children"]);
            !children.is_empty() && children.iter().all(|c| covered_group(c, exported, filters))
        }
        "IP-CIDR" => exported && crate::router::canonical_destination(name).is_ok(),
        "DOMAIN" | "DOMAIN-SUFFIX" => host_covered(kind, name, filters),
        _ => false,
    }
}

#[derive(Debug, PartialEq)]
enum Ingress {
    Full,
    Selective,
    // At apply and on startup RouterOS must confirm the complete path.
    Verify(Vec<String>),
}

fn ingress(cfg: &Value, view: &Value) -> Ingress {
    let selected = rows(&view["scenarios"])
        .iter()
        .find(|row| row["id"] == view["active"])
        .unwrap_or(&Value::Null);
    let kind = selected["kind"].as_str().unwrap_or_default();
    // Built-ins can borrow a subscription's transport without selecting
    // its scenario. In particular the blocked preset has selective FakeIP.
    let provider = kind.is_empty()
        && view["active_profile"]
            .as_str()
            .or_else(|| selected["profile"].as_str())
            .is_some_and(|p| !p.is_empty());
    let preferred = view["preferred"].as_str().unwrap_or("DIRECT");
    if provider || matches!(kind, "all" | "outside-ru" | "whitelist") || preferred == "TRANSIT" {
        return Ingress::Full;
    }

    let net = &view["network"];
    let mut result = Ingress::Selective;
    let rules = rows(&cfg["rules"]);
    let offset = net["route_start"]
        .as_u64()
        .map(|n| n as usize)
        .unwrap_or_else(|| crate::settings::protected_prefix(rules));
    let owners = rows(&net["route_owners"]);
    let fake = cfg["dns"]["enhanced-mode"] == "fake-ip";
    // A selective FakeIP resolver can still return real addresses for
    // individual domain sets. Use the first applicable DNS action.
    let mut answers = BTreeMap::new();
    let mut default_fake = fake;
    if fake && cfg["dns"]["fake-ip-filter-mode"] == "rule" {
        for filter in rows(&cfg["dns"]["fake-ip-filter"])
            .iter()
            .filter_map(Value::as_str)
        {
            if let Some((expr, mode)) = filter.rsplit_once(',') {
                if expr == "MATCH" {
                    default_fake = mode == "fake-ip";
                    break;
                }
                answers.entry(expr).or_insert(mode == "fake-ip");
            }
        }
    }
    // Inspect the effective rules, after disabled and shadowed rows were
    // removed. Source rules with owner zero already have per-client ingress.
    for (i, rule) in rules.iter().skip(offset).enumerate() {
        let Ok((expr, target, _)) = crate::scenario::pieces(rule.as_str().unwrap_or_default())
        else {
            continue;
        };
        let owner = owners.get(i).and_then(Value::as_i64);
        if owner == Some(0) || target == "PASS" {
            continue;
        }
        let destination = if target == "SELECTOR" {
            preferred
        } else {
            target
        };
        if expr == "MATCH" {
            return if destination == "DIRECT" { result } else { Ingress::Full };
        }
        if destination == "DIRECT" {
            continue;
        }
        if let Some(prefix) = expr.strip_prefix("IP-CIDR,") {
            let exported = match owner {
                Some(index) if index < 0 => net["routes"][(-index - 1) as usize]["export"] == true,
                Some(index) => net["rules"][(index - 1) as usize]["export"] == true,
                None => rows(&net["scenario_exports"])
                    .iter()
                    .any(|net| net == prefix),
            };
            if exported {
                continue;
            }
        }
        if fake {
            if kind == "blocked" && cfg["dns"]["fake-ip-filter-mode"] == "rule" {
                if let Some(index) = owner.filter(|&n| n > 0 && expr.starts_with("OR,")) {
                    let exported = net["rules"][(index - 1) as usize]["export"] == true;
                    if crate::scenario::parse(expr).is_ok_and(|tree| {
                        covered_group(&tree, exported, rows(&cfg["dns"]["fake-ip-filter"]))
                    }) {
                        continue;
                    }
                }
                // wire_rules narrows these domain providers by an exclusion
                // set. A negative clause cannot add destinations to a set.
                if owner.is_none() && ["blocked-from-ru", "blocked-for-ru"].iter().any(|key| {
                    let positive = format!("RULE-SET,{key}");
                    expr == format!("AND,((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),({positive}))")
                        && cfg["rule-providers"][*key]["behavior"] == "domain"
                        && answers.get(positive.as_str()) == Some(&true)
                }) {
                    continue;
                }
            }
            // Never assume a fresh install has routes for the preset's IP set.
            let set = expr.strip_prefix("RULE-SET,");
            if kind == "blocked" && owner.is_none() && set == Some("telegram-ip") {
                let Ok(prefixes) = crate::network::provider_ipv4(&cfg["rule-providers"]["telegram-ip"]) else {
                    return Ingress::Full;
                };
                if prefixes.is_empty() { return Ingress::Full; }
                result = Ingress::Verify(prefixes);
                continue;
            }
            if cfg["dns"]["fake-ip-filter-mode"] == "rule" {
                if let Some((op @ ("DOMAIN" | "DOMAIN-SUFFIX"), name)) = expr.split_once(',') {
                    if host_covered(op, name, rows(&cfg["dns"]["fake-ip-filter"])) {
                        continue;
                    }
                    return Ingress::Full;
                }
            }
            if (expr.starts_with("DOMAIN")
                || expr.starts_with("GEOSITE,")
                || set.is_some_and(|name| cfg["rule-providers"][name]["behavior"] == "domain"))
                && answers.get(expr).copied().unwrap_or(default_fake)
            {
                continue;
            }
        }
        return Ingress::Full;
    }
    result
}

// Extend default ports only for positive domain + port conjunctions.
fn domain_ports(cfg: &Value) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut tcp, mut udp) = (BTreeSet::new(), BTreeSet::new());
    for rule in rows(&cfg["rules"])
        .iter()
        .chain(
            cfg["sub-rules"]
                .as_object()
                .into_iter()
                .flat_map(|sets| sets.values())
                .flat_map(rows),
        )
        .filter_map(Value::as_str)
        .filter(|s| s.starts_with("AND,") && s.contains("DST-PORT,"))
    {
        let Ok(tree) =
            crate::scenario::pieces(rule).and_then(|(expr, _, _)| crate::scenario::parse(expr))
        else {
            continue;
        };
        let parts = rows(&tree["children"]);
        if !parts.iter().any(|leaf| {
            matches!(
                leaf["kind"].as_str(),
                Some(
                    "DOMAIN"
                        | "DOMAIN-SUFFIX"
                        | "DOMAIN-KEYWORD"
                        | "DOMAIN-WILDCARD"
                        | "DOMAIN-REGEX"
                        | "GEOSITE"
                )
            ) || (leaf["kind"] == "RULE-SET"
                && leaf["value"]
                    .as_str()
                    .is_some_and(|name| cfg["rule-providers"][name]["behavior"] == "domain"))
        }) {
            continue;
        }
        let network = parts
            .iter()
            .find(|p| p["kind"] == "NETWORK")
            .and_then(|p| p["value"].as_str());
        for port in parts
            .iter()
            .filter(|p| p["kind"] == "DST-PORT")
            .filter_map(|p| p["value"].as_str())
            .flat_map(|v| v.split('/'))
        {
            if network != Some("udp") {
                tcp.insert(port.to_owned());
            }
            if network != Some("tcp") {
                udp.insert(port.to_owned());
            }
        }
    }
    (tcp, udp)
}

const INVALID: &str = "Проверьте параметры распознавания протоколов Mihomo";

pub(crate) fn configure(cfg: &mut Value, view: &mut Value) -> Result<bool, &'static str> {
    let mode = ingress(cfg, view);
    let capture = mode != Ingress::Selective;
    if let Ingress::Verify(prefixes) = mode {
        view["network"]["check_ipv4"] = json!(prefixes);
    } else if let Some(fields) = view["network"].as_object_mut() {
        fields.remove("check_ipv4");
    }
    if !capture
        && !rows(&view["network"]["clients"])
            .iter()
            .any(|c| {
                c["enabled"] == true
                    && (c["route"] == "TRANSIT"
                        || c["route"].as_str().is_some_and(crate::personal::is_route))
            })
    {
        return Ok(false);
    }
    // A real destination IP alone cannot identify the HTTPS domain. Preserve
    // BitTorrent, skip lists and protocol-specific destination overrides.
    let (tcp, udp) = domain_ports(cfg);
    let sniffer = &mut cfg["sniffer"];
    if sniffer.is_null() {
        *sniffer = json!({});
    }
    let obj = sniffer.as_object_mut().ok_or(INVALID)?;
    obj.insert("enable".into(), true.into());
    obj.insert("force-dns-mapping".into(), true.into());
    obj.insert("parse-pure-ip".into(), true.into());
    obj.entry("override-destination").or_insert(false.into());
    let protocols = obj
        .entry("sniff")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or(INVALID)?;
    for (protocol, defaults, extra) in [
        ("HTTP", ["80", "8080-8880"], &tcp),
        ("TLS", ["443", "8443"], &tcp),
        ("QUIC", ["443", "8443"], &udp),
    ] {
        let key = protocols
            .keys()
            .find(|k| k.eq_ignore_ascii_case(protocol))
            .cloned()
            .unwrap_or_else(|| protocol.to_owned());
        let ports = protocols
            .entry(key)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or(INVALID)?
            .entry("ports")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or(INVALID)?;
        let mut present: BTreeSet<String> = ports
            .iter()
            .map(|p| {
                p.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| p.to_string())
            })
            .collect();
        for port in defaults.into_iter().chain(extra.iter().map(String::as_str)) {
            if present.insert(port.to_owned()) {
                ports.push(port.into());
            }
        }
    }
    Ok(capture)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requires_ingress(cfg: &Value, view: &Value) -> bool {
        ingress(cfg, view) != Ingress::Selective
    }

    fn view(kind: &str, profile: &str) -> Value {
        json!({"active":"chosen","preferred":"LOADBALANCE","active_profile":profile,
            "scenarios":[{"id":"other","kind":"all"},{"id":"chosen","kind":kind,"profile":profile}]})
    }

    #[test]
    fn provider_captures_even_with_transit_fallback_and_no_client_overrides() {
        let mut cfg = json!({"dns":{"enhanced-mode":"redir-host"},
            "rules":["RULE-SET,domains,CHANNEL-profile-a","MATCH,TRANSIT"],
            "sniffer":{"skip-domain":["office.test"],"bittorrent":true,
                "sniff":{"TLS":{"ports":["10443","443"],"override-destination":true}}}});
        let mut provider = view("", "profile-a");
        assert!(configure(&mut cfg, &mut provider).unwrap());
        let sniff = &cfg["sniffer"];
        assert_eq!(sniff["enable"], true);
        assert_eq!(sniff["force-dns-mapping"], true);
        assert_eq!(sniff["parse-pure-ip"], true);
        assert_eq!(sniff["override-destination"], false);
        assert_eq!(sniff["bittorrent"], true);
        assert_eq!(sniff["skip-domain"], json!(["office.test"]));
        assert_eq!(
            sniff["sniff"]["TLS"]["ports"],
            json!(["10443", "443", "8443"])
        );
        assert_eq!(sniff["sniff"]["TLS"]["override-destination"], true);
        assert_eq!(sniff["sniff"]["QUIC"]["ports"], json!(["443", "8443"]));
        let before = cfg.clone();
        configure(&mut cfg, &mut provider).unwrap();
        assert_eq!(cfg, before);
        assert!(requires_ingress(
            &json!({"rules":["MATCH,DIRECT"]}),
            &provider
        ));
    }

    #[test]
    fn neutral_direct_and_scoped_clients_do_not_force_the_lan() {
        let mut v = view("", "");
        v["preferred"] = "DIRECT".into();
        let mut cfg = crate::bootstrap::baseline()["main"].clone();
        assert!(!configure(&mut cfg, &mut v).unwrap());
        assert!(cfg["sniffer"].is_null());
        v["preferred"] = "TRANSIT".into();
        assert!(requires_ingress(&cfg, &v));
        v["preferred"] = "DIRECT".into();
        v["network"] = json!({"route_owners":[0,-1],"route_start":0,"routes":[{"export":true}],
            "clients":[{"enabled":true,"route":"TRANSIT"}]});
        cfg["rules"] = json!([
            "SRC-IP-CIDR,10.0.0.2/32,TRANSIT",
            "IP-CIDR,203.0.113.0/24,REJECT,no-resolve",
            "MATCH,SELECTOR"
        ]);
        assert!(!configure(&mut cfg, &mut v).unwrap());
        assert_eq!(cfg["sniffer"]["enable"], true);
        v["network"]["routes"][0]["export"] = false.into();
        assert!(requires_ingress(&cfg, &v));
    }

    #[test]
    fn scoped_scenario_sniffs_branch_ports_without_capturing_the_lan() {
        let mut v = view("", "");
        v["preferred"] = "DIRECT".into();
        v["network"] = json!({"route_owners":[0,0],"route_start":0,
            "clients":[{"enabled":true,"route":"SCENARIO:6973dddd3ef9cb6a"}]});
        let mut cfg = json!({
            "rules":["SUB-RULE,(SRC-IP-CIDR,10.0.0.2/32),device",
                     "SRC-IP-CIDR,10.0.0.2/32,REJECT","MATCH,DIRECT"],
            "sub-rules":{"device":[
                "AND,((DOMAIN,example.org),(NETWORK,tcp),(DST-PORT,10449)),SELECTOR",
                "AND,((RULE-SET,domains),(NETWORK,udp),(DST-PORT,10450)),SELECTOR",
                "MATCH,REJECT"
            ]},
            "rule-providers":{"domains":{"behavior":"domain"}},
            "dns":{"enhanced-mode":"redir-host"}
        });
        assert!(!configure(&mut cfg, &mut v).unwrap());
        assert_eq!(cfg["sniffer"]["enable"], true);
        assert_eq!(cfg["sniffer"]["parse-pure-ip"], true);
        let sniff = &cfg["sniffer"]["sniff"];
        assert_eq!(sniff["TLS"]["ports"], json!(["443","8443","10449"]));
        assert_eq!(sniff["QUIC"]["ports"], json!(["443","8443","10450"]));
        v["network"]["clients"][0]["enabled"] = false.into();
        cfg.as_object_mut().unwrap().remove("sniffer");
        assert!(!configure(&mut cfg, &mut v).unwrap());
        assert!(cfg["sniffer"].is_null());
    }

    #[test]
    fn blocked_fake_ip_can_borrow_a_profile_without_capturing_the_lan() {
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip"},
            "rules":["RULE-SET,blocked-from-ru,SELECTOR","MATCH,DIRECT"],
            "rule-providers":{"blocked-from-ru":{"behavior":"domain"},"telegram-ip":{"behavior":"ipcidr"}}});
        let mut v = view("blocked", "profile-a");
        assert!(!configure(&mut cfg, &mut v).unwrap());
        assert!(cfg["sniffer"].is_null());
        cfg["dns"]["fake-ip-filter-mode"] = "rule".into();
        cfg["dns"]["fake-ip-filter"] = json!(["RULE-SET,blocked-from-ru,fake-ip", "MATCH,real-ip"]);
        assert!(!requires_ingress(&cfg, &v));
        cfg["dns"]["fake-ip-filter"] = json!(["RULE-SET,blocked-from-ru,real-ip", "MATCH,fake-ip"]);
        assert!(requires_ingress(&cfg, &v));
        cfg["dns"]["enhanced-mode"] = "redir-host".into();
        assert!(requires_ingress(&cfg, &v));
        for kind in ["all", "outside-ru", "whitelist"] {
            assert!(requires_ingress(
                &json!({"rules":["MATCH,DIRECT"]}),
                &view(kind, "")
            ));
        }
    }

    #[test]
    fn first_dns_answer_applies_to_single_names_and_groups() {
        let v = view("custom", "");
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule"},
            "rules":["DOMAIN,api.example.org,SELECTOR","MATCH,DIRECT"]});
        for (first, needs) in [
            ("DOMAIN-SUFFIX,ExAmple.Org,real-ip", true),
            ("DOMAIN-SUFFIX,api.example.org,real-ip", true),
            ("DOMAIN-SUFFIX,example.org,real-ip", true),
            ("DOMAIN-SUFFIX,api.example.org,fake-ip", false),
            ("DOMAIN-SUFFIX,pi.example.org,real-ip", false),
            ("MATCH,real-ip",true),
        ] {
            cfg["dns"]["fake-ip-filter"] = json!([first, "DOMAIN,api.example.org,fake-ip","MATCH,real-ip"]);
            assert_eq!(requires_ingress(&cfg, &v), needs, "{first}");
        }
        cfg["rules"][0] = json!("DOMAIN-SUFFIX,example.org,SELECTOR");
        cfg["dns"]["fake-ip-filter"] = json!(["DOMAIN,sub.example.org,real-ip","MATCH,fake-ip"]);
        assert!(requires_ingress(&cfg,&v));
        cfg["dns"]["fake-ip-filter"] = json!(["DOMAIN-SUFFIX,example.org,fake-ip","DOMAIN,sub.example.org,real-ip"]);
        assert!(!requires_ingress(&cfg,&v));
    }

    #[test]
    fn telegram_real_ips_require_live_coverage_even_with_selective_dns() {
        let mut v = view("blocked", "profile-a");
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule","fake-ip-filter":["MATCH,real-ip"]},
            "rules":["RULE-SET,telegram-ip,SELECTOR","MATCH,DIRECT"],
            "rule-providers":{"telegram-ip":{"behavior":"ipcidr","type":"inline",
                "payload":["91.108.4.0/22","91.108.4.0/22","2001:db8::1/128"]}}});
        assert!(configure(&mut cfg,&mut v).unwrap());
        assert_eq!(v["network"]["check_ipv4"],json!(["91.108.4.0/22"]));
        cfg["rules"][0] = json!("RULE-SET,telegram-ip,DIRECT");
        assert!(!configure(&mut cfg,&mut v).unwrap());
        assert!(v["network"]["check_ipv4"].is_null());
        cfg["rules"] = json!(["RULE-SET,telegram-ip,SELECTOR","PROTOCOL,bittorrent,REJECT","MATCH,DIRECT"]);
        assert!(configure(&mut cfg,&mut v).unwrap());
        assert!(v["network"]["check_ipv4"].is_null());
        cfg["rules"] = json!(["RULE-SET,telegram-ip,SELECTOR","MATCH,DIRECT"]);
        cfg["rule-providers"]["telegram-ip"]["type"] = json!("http");
        assert!(configure(&mut cfg,&mut v).unwrap());
        assert!(v["network"]["check_ipv4"].is_null());
    }

    #[test]
    fn blocked_groups_require_a_route_or_explicit_fakeip_for_every_leaf() {
        let mut v = view("blocked", "profile-a");
        v["network"] = json!({"route_owners":[1],"route_start":0,"rules":[{"export":true}]});
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule",
            "fake-ip-filter":["DOMAIN-SUFFIX,manual.example,fake-ip","DOMAIN,exact.example,fake-ip",
            "RULE-SET,RU-BLOCKED-EXCLUDED,real-ip","RULE-SET,blocked-from-ru,fake-ip","MATCH,real-ip"]},
            "rule-providers":{"blocked-from-ru":{"behavior":"domain"}},
            "rules":["OR,((OR,((DOMAIN-SUFFIX,manual.example),(DOMAIN,exact.example))),(IP-CIDR,91.108.4.0/22,no-resolve)),SELECTOR",
             "AND,((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),(RULE-SET,blocked-from-ru)),SELECTOR",
             "MATCH,DIRECT"]});
        assert!(!requires_ingress(&cfg, &v));
        v["network"]["rules"][0]["export"] = false.into();
        assert!(requires_ingress(&cfg, &v));
        v["network"]["rules"][0]["export"] = true.into();
        for filter in ["DOMAIN,exact.example,real-ip","DOMAIN-SUFFIX,example,real-ip",
            "DOMAIN,part.manual.example,real-ip","RULE-SET,blocked-from-ru,real-ip"] {
            let mut other = cfg.clone();
            other["dns"]["fake-ip-filter"].as_array_mut().unwrap().insert(0,filter.into());
            assert!(requires_ingress(&other,&v));
        }
        for rule in ["PROTOCOL,bittorrent,REJECT","OR,((DOMAIN,exact.example),(NETWORK,udp)),SELECTOR",
            "OR,((DOMAIN,exact.example),(RULE-SET,unknown)),SELECTOR",
            "AND,((NOT,((RULE-SET,other))),(RULE-SET,blocked-from-ru)),SELECTOR"] {
            let mut other = cfg.clone();
            other["rules"][0] = rule.into();
            assert!(requires_ingress(&other,&v));
        }
        cfg["dns"]["enhanced-mode"] = "redir-host".into();
        assert!(requires_ingress(&cfg, &v));
    }
    #[test]
    fn domain_port_predicates_are_transport_specific() {
        let mut cfg = json!({"rules":[
            "AND,((DOMAIN-SUFFIX,test.org),(NETWORK,tcp),(DST-PORT,10443)),REJECT",
            "AND,((DOMAIN,example.org),(NETWORK,udp),(DST-PORT,15443-15445)),REJECT",
            "MATCH,DIRECT"
        ]});
        configure(&mut cfg, &mut view("custom", "")).unwrap();
        let protocols = &cfg["sniffer"]["sniff"];
        assert_eq!(protocols["TLS"]["ports"], json!(["443", "8443", "10443"]));
        assert_eq!(
            protocols["QUIC"]["ports"],
            json!(["443", "8443", "15443-15445"])
        );
    }

    #[test]
    fn custom_conditions_and_effective_fallback() {
        let mut v = view("custom", "");
        for expr in [
            "DOMAIN-SUFFIX,example.org",
            "PROTOCOL,bittorrent",
            "AND,((NETWORK,tcp),(DST-PORT,443))",
        ] {
            assert!(requires_ingress(
                &json!({"rules":[format!("{expr},REJECT"),"MATCH,DIRECT"]}),
                &v
            ));
        }
        assert!(requires_ingress(&json!({"rules":["MATCH,SELECTOR"]}), &v));
        assert!(!requires_ingress(&json!({"rules":["MATCH,DIRECT"]}), &v));
        assert!(configure(
            &mut json!({"sniffer":{"sniff":true},"rules":["MATCH,REJECT"]}),
            &mut v
        )
        .is_err());
    }
}
