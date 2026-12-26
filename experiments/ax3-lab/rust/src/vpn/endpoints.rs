//! Derive server destinations from the private catalogue, never from TLS/SNI,
//! subscription URLs, rule targets, or the enabled subset sent to Mihomo.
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
        } else {
            add(&mut out, &node["proxy"]);
        }
    }
    Ok(json!(out))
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
