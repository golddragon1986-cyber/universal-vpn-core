//! Derive server destinations from the private catalogue, never from TLS/SNI,
//! subscription URLs or TLS options. Existing endpoint exclusions survive
//! pool changes. Only newly imported, unused manual channels can wait.
use super::*;
use std::net::Ipv4Addr;

pub(crate) type Servers = BTreeSet<String>;
const INVALID: &str = "Проверьте адреса VPN-серверов";

fn host(raw: &str) -> Option<String> {
    let name = raw.trim().trim_end_matches('.');
    if let Ok(ip) = name.parse::<Ipv4Addr>() {
        let [a,b,_,_] = ip.octets();
        if ip.is_private() || ip.is_loopback() || ip.is_link_local()
            || a == 0 || a >= 224 || (a == 198 && (b == 18 || b == 19)) {
            return None;
        }
        return Some(ip.to_string());
    }
    // Never pass a CIDR, range, wildcard, or an arbitrary script fragment to ROS.
    if name.contains('.') && crate::network::local_domain(name) {
        return Some(name.to_ascii_lowercase());
    }
    None
}

fn add(out: &mut Servers, proxy: &Value) {
    if let Some(server) = host(s(&proxy["server"])) {
        out.insert(server);
    }
    for peer in list(&proxy["peers"]) {
        let addr = if let Some(uri) = peer.as_str() {
            Url::parse(uri).ok().and_then(|u| u.host_str().and_then(host))
        } else {
            host(s(&peer["server"]))
        };
        if let Some(addr) = addr { out.insert(addr); }
    }
}

pub(crate) fn collect(data: &Value, view: &Value) -> Checked<Value> {
    let db = catalogue(data, view)?;
    let mut out = Servers::new();
    for node in list(&db["nodes"]) {
        if profile(node) {
            let def = profiles::definition(node)?;
            for (key, original) in def["model"]["proxies"].as_object().into_iter().flatten() {
                let (p, _) = profiles::effective(node, key, original)?;
                add(&mut out, &p);
            }
        } else if !deferred(node) {
            add(&mut out, &node["proxy"]);
        }
    }
    Ok(json!(out))
}

fn deferred(node: &Value) -> bool {
    node["defer_router"] == true && node["balance"] == false && !profile(node)
        && s(&node["subscription"]).is_empty() && sidecar::engine(node) == "mihomo"
}

// Only an append to the existing manual catalogue is eligible. A feed that
// also installs a scenario, replaces another channel or selects a sidecar
// follows the ordinary deployment path.
pub(crate) fn defer_import(old: &Value, next: &mut Value, view: &Value) -> Checked<bool> {
    let before = catalogue(old,view)?;
    let previous = list(&before["nodes"]);
    let rows = next["nodes"].as_array_mut().ok_or(DB_ERROR)?;
    if rows.len() <= previous.len() || !rows.starts_with(previous) { return Ok(false); }
    let added = &mut rows[previous.len()..];
    if added.iter().any(|n| profile(n) || n["balance"] != false ||
        !s(&n["subscription"]).is_empty() || sidecar::engine(n) != "mihomo") {
        return Ok(false);
    }
    for row in added { row["defer_router"] = true.into(); }
    Ok(true)
}

// SELECTOR advertises every channel, even inactive ones. Inspect the selected
// route and the compiled consumers before speed-test groups are generated.
pub(crate) fn activate_used(state: &mut Value, cfg:&Value, view:&Value) -> Checked<()> {
    if !list(&state["modules"]["vpn"]["nodes"]).iter().any(|n|n["defer_router"]==true) {
        return Ok(());
    }
    fn references(v:&Value, used:&mut BTreeSet<String>) {
        match v {
            Value::String(s) => {
                for token in s.split([',','(',')','#','&',' ']) {
                    if let Some(name) = token.strip_prefix("CHANNEL-") { used.insert(name.to_owned()); }
                }
            }
            Value::Array(a) => for v in a { references(v,used); },
            Value::Object(o) => for v in o.values() { references(v,used); },
            _ => {}
        }
    }
    let mut used=BTreeSet::new();
    for value in [&state["channel"], &state["modules"]["network"]["clients"],
        &cfg["rules"], &cfg["sub-rules"], &cfg["dns"], &cfg[crate::personal::DNS]] {
        references(value,&mut used);
    }
    for group in list(&cfg["proxy-groups"]) {
        if group["name"]!="SELECTOR" { references(&group["proxies"], &mut used); }
    }
    for n in list(&view["nodes"]) {
        if n["assigned"]==true || n["enabled"]==true { used.insert(s(&n["name"]).to_owned()); }
    }
    let db=&mut state["modules"]["vpn"];
    let mut changed=false;
    for n in db["nodes"].as_array_mut().ok_or(DB_ERROR)? {
        if n["defer_router"]==true && (!deferred(n) || used.contains(node_name(n))) {
            n.as_object_mut().ok_or(DB_ERROR)?.remove("defer_router");
            changed=true;
        }
    }
    if changed { state["vpn_endpoints"]=collect(db,view)?; }
    Ok(())
}

pub(crate) fn check(items: &Servers) -> Checked<()> {
    for name in items {
        if host(name).as_ref() != Some(name) { return Err(INVALID); }
    }
    Ok(())
}

pub(crate) fn read(value: &Value) -> Checked<Servers> {
    if value.is_null() { return Ok(Servers::new()); }
    let items = serde_json::from_value(value.clone()).map_err(|_| INVALID)?;
    check(&items)?;
    Ok(items)
}

// Clients must learn the real address for the RouterOS destination list.
// Keep these generated exceptions out of the user's DNS editor and backup.
pub(crate) fn real_dns(config: &mut Value, value: &Value) -> Checked<()> {
    let domains: Vec<_> = read(value)?.into_iter().filter(|v| v.parse::<Ipv4Addr>().is_err()).collect();
    if domains.is_empty() { return Ok(()); }
    let apply = |dns: &mut Value| -> Checked<()> {
        if dns["enhanced-mode"] != "fake-ip" { return Ok(()); }
        let mut filters: Vec<Value> = match dns["fake-ip-filter-mode"].as_str() {
            Some("rule") => domains.iter().map(|d| json!(format!("DOMAIN,{d},real-ip"))).collect(),
            None | Some("blacklist") => domains.iter().map(|d| json!(d)).collect(),
            _ => return Err("Для исключения VPN-серверов нужен фильтр FakeIP в режиме правил или blacklist"),
        };
        let old = list(&dns["fake-ip-filter"]);
        filters.extend_from_slice(old);
        if old.is_empty() && dns["fake-ip-filter-mode"] == "rule" {
            filters.push(json!("MATCH,fake-ip"));
        }
        dns["fake-ip-filter"] = filters.into();
        Ok(())
    };
    if let Some(dns) = config.get_mut("dns") { apply(dns)?; }
    for branch in config.get_mut(crate::personal::DNS).and_then(Value::as_array_mut).into_iter().flatten() {
        apply(&mut branch["dns"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inactive_manual_servers_wait_for_real_consumers() {
        let old=json!({"nodes":[{"balance":false,"proxy":{"name":"first","server":"one.example.org"}}]});
        let mut next=old.clone();
        next["nodes"].as_array_mut().unwrap().push(json!({"balance":false,"proxy":{"type":"vless","name":"second","server":"two.example.org"}}));
        assert!(defer_import(&old,&mut next,&json!({})).unwrap());
        let prior=collect(&next,&json!({})).unwrap();
        assert_eq!(prior,json!(["one.example.org"]));
        let mut state=json!({"channel":"DIRECT","modules":{"vpn":next},"vpn_endpoints":prior});
        let selector=json!({"name":"SELECTOR","proxies":["DIRECT","CHANNEL-second"]});
        activate_used(&mut state,&json!({"proxy-groups":[selector]}),&json!({})).unwrap();
        assert_eq!(state["vpn_endpoints"],prior);
        for config in [json!({"rules":["DOMAIN,a.example,CHANNEL-second"]}),
            json!({"proxy-groups":[{"name":"my-group","proxies":["CHANNEL-second"]}]}),
            json!({"dns":{"nameserver":["1.1.1.1#CHANNEL-second"]}})] {
            let mut used=state.clone();
            activate_used(&mut used,&config,&json!({})).unwrap();
            assert_eq!(used["vpn_endpoints"],json!(["one.example.org","two.example.org"]));
            assert!(used["modules"]["vpn"]["nodes"][1].get("defer_router").is_none());
        }
        state["channel"]="CHANNEL-second".into();
        activate_used(&mut state,&json!({}),&json!({})).unwrap();
        assert_eq!(state["vpn_endpoints"], json!(["one.example.org","two.example.org"]));
    }

    #[test]
    fn mixed_import_or_mutation_cannot_bypass_router_preflight(){
        let old=json!({"nodes":[{"balance":false,"proxy":{"name":"first"}}]});
        for extra in [json!({"balance":true,"proxy":{"name":"p"}}),
            json!({"balance":false,"proxy":{"name":"profile-p"}}),
            json!({"balance":false,"proxy":{"name":"p"},"subscription":"s"}),
            json!({"balance":false,"proxy":{"name":"p"},"client":"xray"})] {
            let mut next=old.clone();
            next["nodes"].as_array_mut().unwrap().push(extra);
            assert!(!defer_import(&old,&mut next,&json!({})).unwrap());
        }
    }
    #[test]
    fn disabled_members_standalone_peers_and_exact_domain_are_included() {
        let n = "profile-test";
        let db = json!({"nodes":[
            {"balance":false,"subscription":"s","proxy":{"server":"8.8.4.4","servername":"cover.example.org"}},
            {"balance":false,"proxy":{"server":"My.Server.Test.","peers":[{"server":"9.9.9.9"}]}},
            {"balance":false,"proxy":{"name":n},"dynamic":{"id":profiles::digest(n),
                "model":{"proxies":{"one":{"server":"1.0.0.1"},"two":{"server":"8.8.4.4"}}}}},
            {"proxy":{"peers":["tcp://relay.example:443"],"server":"127.0.0.1"}},
            {"proxy":{"server":"::1"}}
        ],"subscriptions":{"s":{"url":"https://not-an-endpoint.test/"}}});
        let servers = collect(&db, &Value::Null).unwrap();
        assert_eq!(servers, json!(["1.0.0.1","8.8.4.4","9.9.9.9","my.server.test","relay.example"]));
        let dns = json!({"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule","fake-ip-filter":["MATCH,fake-ip"]});
        let mut cfg = json!({"dns":dns,"uvpnc-client-dns":[{"dns":dns}]});
        real_dns(&mut cfg,&servers).unwrap();
        for entry in [&cfg["dns"],&cfg["uvpnc-client-dns"][0]["dns"]] {
            assert_eq!(entry["fake-ip-filter"],json!(["DOMAIN,my.server.test,real-ip","DOMAIN,relay.example,real-ip","MATCH,fake-ip"]));
        }
    }
    #[test]
    fn no_ranges_local_networks_or_input_injection() {
        for text in ["0.0.0.0/0","*.example.org","a.test,1.1.1.1","8.8.8.1-8.8.8.4",
                     "10.1.2.3","169.254.1.1","198.18.1.1","0.0.0.0","", "host\n.test", "::"] {
            assert!(read(&json!([text])).is_err(), "{text}");
        }
    }
}
