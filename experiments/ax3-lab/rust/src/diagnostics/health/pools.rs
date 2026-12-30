//! Resolve consumers of the applied routing graph. Group definitions and
//! the alternatives advertised by SELECTOR are not consumers themselves.
use super::{list, text};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn dns_routes<'a>(dns: &'a Value, routes: &mut BTreeSet<&'a str>) {
    if dns["enable"] == false {
        return;
    }
    let mut pending = vec![
        &dns["nameserver"],
        &dns["nameserver-policy"],
        &dns["fallback"],
        &dns["default-nameserver"],
        &dns["direct-nameserver"],
        &dns["proxy-server-nameserver"],
        &dns["proxy-server-nameserver-policy"],
    ];
    while let Some(value) = pending.pop() {
        match value {
            Value::Array(values) => pending.extend(values),
            Value::Object(object) => pending.extend(object.values()),
            Value::String(server) => {
                if let Some((_, fragment)) = server.split_once('#') {
                    if let Some(route) = fragment.split('&').next() {
                        routes.insert(route);
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) fn used(cfg: &Value, view: &Value, channel: &str) -> BTreeSet<String> {
    let pools = &view["automation"]["balancers"];
    if !pools.as_object().is_some_and(|p| !p.is_empty()) {
        return BTreeSet::new();
    }
    let mut routes = BTreeSet::from([channel]);
    // Applied client assignments have already been expanded into SRC-IP-CIDR
    // rules or SUB-RULE branches, including any client-specific overrides.
    let mut tables = vec![&cfg["rules"]];
    let mut visited = BTreeSet::new();
    while let Some(rules) = tables.pop() {
        for line in list(rules).iter().filter_map(Value::as_str) {
            let Ok((expr, dest, _)) = crate::scenario::pieces(line) else {
                continue;
            };
            if expr.starts_with("SUB-RULE,") {
                if visited.insert(dest) {
                    tables.push(&cfg["sub-rules"][dest]);
                }
            } else {
                routes.insert(dest);
            }
        }
    }
    dns_routes(&cfg["dns"], &mut routes);
    for branch in list(&cfg[crate::personal::DNS]) {
        if visited.contains(text(&branch["name"])) {
            dns_routes(&branch["dns"], &mut routes);
        }
    }
    for listener in list(&cfg["listeners"]) {
        if let Some(proxy) = listener["proxy"].as_str() {
            routes.insert(proxy);
        }
    }

    // Follow only reachable wrappers and their reserves. The compiler
    // flattens fallback chains into internal *-POOL names, so keep the
    // public failure link even when that reserve currently has no members.
    let groups: BTreeMap<_, _> = list(&cfg["proxy-groups"])
        .iter()
        .map(|group| (text(&group["name"]), group))
        .collect();
    let mut used = BTreeSet::new();
    let mut seen = BTreeSet::new();
    while let Some(route) = routes.pop_first() {
        if matches!(route, "" | "SELECTOR" | "LAB-SPEED-CHANNEL") || !seen.insert(route) {
            continue;
        }
        if let Some(pool) = pools.get(route) {
            used.insert(route.to_owned());
            if let Some(failure) = pool["failure"].as_str() {
                routes.insert(failure);
            }
        }
        if let Some(group) = groups.get(route) {
            routes.extend(list(&group["proxies"]).iter().filter_map(Value::as_str));
        }
    }
    used
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view() -> Value {
        json!({"automation":{"balancers":{
            "BAL-warp":{"effective":[],"failure":"DIRECT"},
            "BAL-main":{"effective":["vpn"],"failure":"BAL-reserve"},
            "BAL-reserve":{"failure":"BAL-main"},
            "LOADBALANCE":{"default":true}
        }}})
    }

    #[test]
    fn advertised_or_dormant_groups_do_not_trigger_probes() {
        let config = json!({
            "rules":["DOMAIN,BAL-warp,DIRECT","MATCH,SELECTOR"],
            "sub-rules":{"inactive":["MATCH,BAL-warp"]},
            "uvpnc-client-dns":[{"name":"inactive","dns":{"nameserver":["8.8.8.8#BAL-warp"]}}],
            "proxy-groups":[
                {"name":"SELECTOR","proxies":["CHANNEL-a","BAL-warp","BAL-main","LOADBALANCE"]},
                {"name":"LAB-SPEED-CHANNEL","proxies":["BAL-main"]},
                {"name":"unused","proxies":["BAL-warp"]}
            ],
            "listeners":[{"proxy":"LAB-SPEED-CHANNEL"}]
        });
        assert!(used(&config, &view(), "CHANNEL-a").is_empty());
        assert_eq!(used(&config, &view(), "BAL-warp"), BTreeSet::from(["BAL-warp".into()]));
    }

    #[test]
    fn reachable_client_rules_and_reserves_are_visited_once() {
        let config = json!({
            "rules":["SRC-IP-CIDR,10.0.0.1/32,LOADBALANCE","SUB-RULE,(SRC-IP-CIDR,10.0.0.2/32),client"],
            "sub-rules":{
                "client":["SUB-RULE,(NETWORK,TCP),nested"],
                "nested":["IP-CIDR,192.0.2.0/24,wrapper,no-resolve","SUB-RULE,(NETWORK,UDP),client"]
            },
            "proxy-groups":[{"name":"wrapper","proxies":["wrapper","BAL-main"]}]
        });
        assert_eq!(used(&config, &view(), "DIRECT"), BTreeSet::from([
            "LOADBALANCE".into(),"BAL-main".into(),"BAL-reserve".into()
        ]));
    }

    #[test]
    fn dns_and_listener_routes_are_consumers() {
        for config in [
            json!({"dns":{"nameserver-policy":{"server":["https://resolver/dns-query#BAL-warp&h3=true"]}}}),
            json!({"rules":["SUB-RULE,(SRC-IP-CIDR,10.0.0.2/32),client"],
                "uvpnc-client-dns":[{"name":"client","dns":{"nameserver":["8.8.8.8#BAL-warp"]}}]}),
            json!({"listeners":[{"name":"client-dns-24000","proxy":"BAL-warp"}]}),
        ] {
            assert_eq!(used(&config, &view(), "DIRECT"), BTreeSet::from(["BAL-warp".into()]));
        }
    }
}
