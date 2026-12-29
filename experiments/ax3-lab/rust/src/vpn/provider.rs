//! Public catalogue projection and editor-only provider information.
use super::*;

const LINKS: [(&str, &str); 3] = [
    ("profile-web-page-url", "web_url"),
    ("support-url", "support_url"),
    ("announce-url", "announce_url"),
];

fn message(raw: &str, limit: usize) -> Option<String> {
    if raw.len() > 2048 {
        return None;
    }
    let mut raw = raw.trim();
    let decoded;
    if raw
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("base64:"))
    {
        decoded = parse::decode(&raw[7..]).ok()?;
        raw = &decoded
    } else if raw.ends_with('=') || raw.len() > limit {
        if let Ok(value) = parse::decode(raw) {
            if !value.chars().any(char::is_control) {
                decoded = value;
                raw = &decoded
            }
        }
    }
    let raw = raw.trim_start_matches('\u{feff}').trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    Some(raw.chars().take(limit).collect())
}
fn link(value: &str) -> Option<&str> {
    validate_url(value).ok().filter(|url| {
        url.len() <= 2048
            && !url.contains('\\')
            && !url.chars().any(char::is_control)
            && Url::parse(url).is_ok_and(|v| v.port() != Some(0))
    })
}
pub(super) fn metadata(sub: &mut Value, headers: &BTreeMap<String, String>) {
    let mut info = json!({});
    if let Some(title) = headers.get("profile-title").and_then(|v| message(v, 160)) {
        if label(&title).is_ok() {
            sub["title"] = title.into()
        }
    }
    if let Some(announce) = headers.get("announce").and_then(|v| message(v, 200)) {
        info["announce"] = announce.into()
    }
    for (header, key) in LINKS {
        if let Some(v) = headers.get(header).and_then(|t| link(t)) {
            info[key] = v.into()
        }
    }
    sub["provider_info"] = info;
}
pub(super) fn private_info(sub: &Value) -> Value {
    let mut result = json!({"ok":true,"configured":!s(&sub["url"]).is_empty(),
        "geo_configured":{"domain":sub["geo_sources"]["domain"].is_string(),"ipcidr":sub["geo_sources"]["ipcidr"].is_string()},
        "title":label(s(&sub["title"])).ok(),"interval_hours":sub["interval_hours"].as_u64(),
        "usage_interval":sub["usage_interval"].as_u64(),"client":sidecar::engine(sub),"automation":autobalance::settings(sub)});
    let info = &sub["provider_info"];
    if let Some(text) = info["announce"]
        .as_str()
        .filter(|t| !t.chars().any(char::is_control) && t.chars().count() <= 200)
    {
        result["announce"] = text.into()
    }
    for (_, key) in LINKS {
        if let Some(value) = link(s(&info[key])).filter(|v| *v != s(&sub["url"])) {
            result[key] = value.into()
        }
    }
    result
}

pub(super) fn code(value: &str) -> bool {
    value.len() == 2 && value.bytes().all(|c| c.is_ascii_uppercase())
}
pub(super) fn countries() -> Value {
    read("/etc/mihomo/rules/vpn-country-cache.json").unwrap_or(Value::Null)
}
fn declared_country(label: &str, p: &Value) -> Option<String> {
    let mut first = None;
    for c in label.chars() {
        if ('\u{1f1e6}'..='\u{1f1ff}').contains(&c) {
            let code = (b'A' + (c as u32 - 0x1f1e6) as u8) as char;
            if let Some(start) = first {
                return Some(format!("{start}{code}"));
            }
            first = Some(code);
        } else {
            first = None
        }
    }
    let explicit = s(&p["country"]);
    code(explicit).then(|| explicit.to_owned())
}
pub(super) fn country(label: &str, p: &Value, cache: &Value) -> String {
    declared_country(label, p).unwrap_or_else(|| {
        let cached = s(&cache[s(&p["server"])]["code"]);
        if code(cached) {
            cached.to_owned()
        } else {
            String::new()
        }
    })
}
pub(super) fn protocol(p: &Value) -> String {
    if p["amnezia-wg-option"].is_object() {
        format!(
            "AmneziaWG {}",
            p["amnezia-wg-option"]["version"].as_u64().unwrap_or(2)
        )
    } else {
        s(&p["type"]).to_ascii_uppercase()
    }
}
pub(super) fn transport(p: &Value) -> &'static str {
    if p["ws-opts"]["v2ray-http-upgrade"] == true {
        return "HTTPUpgrade";
    }
    let network = p["network"]
        .as_str()
        .or_else(|| p["proto"].as_str())
        .unwrap_or("");
    match network.to_ascii_lowercase().as_str() {
        "tcp" | "raw" => "TCP",
        "udp" => "UDP",
        "ws" => "WS",
        "grpc" => "gRPC",
        "mkcp" | "kcp" => "mKCP",
        "mekya" => "Mekya",
        "http" => "HTTP",
        "xhttp" => "XHTTP",
        "h2" => "H2",
        "h3" => "H3",
        "h3-l4proxy" => "H3-L4Proxy",
        "httpupgrade" | "http-upgrade" => "HTTPUpgrade",
        "" if matches!(s(&p["type"]), "vless" | "vmess" | "trojan") => "TCP",
        _ => "",
    }
}
pub(super) fn security(p: &Value) -> &'static str {
    if p["reality-opts"].is_object() {
        "REALITY"
    } else if p["tls"] == true {
        "TLS"
    } else {
        ""
    }
}

// Keep unresolved pointers across subsequent refreshes, until both versions
// agree again or the user explicitly saves/resets the connection.
pub(super) fn merge_conflicts(
    prev: &Value,
    base: &Value,
    local: &Value,
    fresh: Vec<String>,
) -> Value {
    let mut paths: BTreeSet<_> = fresh.into_iter().collect();
    for path in list(prev).iter().filter_map(Value::as_str) {
        if path.starts_with('/') && local.pointer(path) != base.pointer(path) {
            paths.insert(path.to_owned());
        }
    }
    json!(paths)
}
// Match only within a subscription. Keep keys private and distinguish two
// accounts or ports on the same host, even if their display names differ.
#[derive(Default)]
pub(super) struct PeerCountries {
    hosts: BTreeMap<String, Option<String>>,
    direct: BTreeMap<[u8; 32], Option<String>>,
    groups: BTreeMap<[u8; 32], Option<(String, String)>>,
}

// None records a conflict. A later duplicate must not erase that conflict.
fn remember<K: Ord, T: Eq>(map: &mut BTreeMap<K, Option<T>>, key: K, value: T) {
    map.entry(key)
        .and_modify(|prior| {
            if prior.as_ref() != Some(&value) {
                *prior = None;
            }
        })
        .or_insert(Some(value));
}

fn peer_host(proxy: &Value) -> String {
    s(&proxy["server"]).trim_end_matches('.').to_ascii_lowercase()
}

fn peer_country(label: &str, proxy: &Value) -> Option<String> {
    declared_country(label, proxy).filter(|v| {
        !matches!(v.as_str(), "EU" | "UN")
            && crate::panel::native_flag_data(&v.to_ascii_lowercase()).is_some()
    })
}

pub(super) fn peers(db: &Value, parent: &Value) -> PeerCountries {
    let mut hints = PeerCountries::default();
    if s(&parent["subscription"]).is_empty() {
        return hints;
    }
    let mut note = |label: &str, proxy: &Value, group: Option<&(String, String)>| {
        let host = peer_host(proxy);
        if matches!(host.as_str(), "" | "127.0.0.1" | "::1" | "localhost") {
            return;
        }
        if let Some(country) = peer_country(label, proxy) {
            if let Ok(key) = crate::merge::endpoint_spec(proxy) {
                remember(&mut hints.direct, key, country.clone());
            }
            remember(&mut hints.hosts, host, country);
        } else if let Some(source) = group {
            if let Ok(key) = crate::merge::endpoint_spec(proxy) {
                remember(&mut hints.groups, key, source.clone());
            }
        }
    };
    for n in list(&db["nodes"])
        .iter()
        .filter(|n| n["subscription"] == parent["subscription"] && n["stale"] != true)
    {
        let label = clean(s(&n["source_label"]));
        if !profile(n) {
            note(label, &n["proxy"], None);
            continue;
        }
        let Ok(def) = profiles::definition(n) else {
            continue;
        };
        let Some(proxies) = def["model"]["proxies"].as_object() else {
            continue;
        };
        // A group label is only a hint for an identical connection in a
        // different profile. Never paint every member with its own group flag.
        let group = if proxies.len() > 1 && node_name(n) != node_name(parent) {
            peer_country(label, &Value::Null).map(|code| (code, label.to_owned()))
        } else {
            None
        };
        for (key, origin) in proxies {
            if let Ok((p, _)) = profiles::effective(n, key, origin) {
                note(if proxies.len() == 1 { label } else { key }, &p, group.as_ref());
            }
        }
    }
    hints
}

// A member's ingress IP can be shared by exits in different countries.
// Use name hints for display only, never for the auto-selection policy.
fn name_country(tag: &str, host: &str) -> Option<String> {
    let mut found = None;
    for name in [tag, host] {
        // Only the node label, never the domain suffix or TLS server name.
        let label = name.split('.').next()?;
        for token in label.split(['-', '_', ' ']) {
            let prefix = token.trim_end_matches(|c: char| c.is_ascii_digit());
            if prefix.len() != 2 || !prefix.bytes().all(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            // Avoid interpreting ordinary words in free-form labels ("in", "to").
            if label.contains(' ') && token == prefix && !code(prefix) {
                continue;
            }
            let key = prefix.to_ascii_lowercase();
            if matches!(key.as_str(), "eu" | "un") || crate::panel::native_flag_data(&key).is_none() {
                continue;
            }
            if found.as_ref().is_some_and(|prior| prior != &key) {
                return None;
            }
            found = Some(key);
        }
    }
    found.map(|v| v.to_ascii_uppercase())
}

pub(super) fn member_country<'a>(
    tag: &str,
    p: &Value,
    hints: &'a PeerCountries,
) -> (String, Option<&'a str>) {
    if let Some(country) = declared_country(tag, p) {
        return (country, None);
    }
    let key = crate::merge::endpoint_spec(p).ok();
    let host = peer_host(p);
    if let Some(country) = key
        .and_then(|k| hints.direct.get(&k))
        .or_else(|| hints.hosts.get(&host))
    {
        return (country.clone().unwrap_or_default(), None);
    }
    if let Some(country) = name_country(tag, &host) {
        return (country, None);
    }
    if let Some(Some((code, group))) = key.and_then(|k| hints.groups.get(&k)) {
        return (code.clone(), Some(group));
    }
    (String::new(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn countries_respect_actual_endpoint_and_subscription() {
        let n = json!({"subscription":"s","source_label":"🇪🇺 pool","proxy":{"name":"profile-a"},
        "dynamic":{"id":profiles::digest("profile-a"),"model":{"proxies":{
          "test2-node-1":{"name":"x","type":"ss","server":"A.example", "password":"SECRET"},
          "test2-node-2":{"name":"y","type":"ss","server":"b.example", "password":"SECRET"}
        }}}});
        let db = json!({"nodes":[n,{"subscription":"s","source_label":"🇸🇪 SV","proxy":{"name":"SV","server":"a.example."}},
           {"subscription":"other","source_label":"🇩🇪 FR","proxy":{"name":"FR","server":"a.example"}}]});
        let res = profiles::detail(&db, &n, &Value::Null).unwrap();
        assert_eq!(res["members"][0]["country"], "SE");
        assert_eq!(res["members"][1]["country"], "");
        assert_eq!(res["members"][0]["probe_supported"], true);
        assert!(!res.to_string().contains("SECRET"));
    }
    #[test]
    fn member_flags_distinguish_same_host_and_show_group_source() {
        let endpoint = |port: u16| json!({"type":"ss","server":"shared.example","port":port,"password":"SECRET"});
        let profile = |name: &str, title: &str, proxies: Value| {
            json!({"subscription":"s","source_label":title,"proxy":{"name":name},
                "dynamic":{"id":profiles::digest(name),"model":{"proxies":proxies}}})
        };
        let pool = profile("profile-pool", "🇪🇺 pool", json!({
            "proxy":{"name":"OUT-1","port":443,"server":"gateway.example","type":"ss","password":"SECRET"},
            "proxy-2":endpoint(9443),
            "proxy-3":endpoint(8443),
            "proxy-4":endpoint(443)
        }));
        let other = json!({
            "backup":{"type":"ss","server":"gateway.example","port":443,"password":"SECRET","name":"OUT-7"},
            "primary":endpoint(9443)
        });
        let group = profile("profile-group", "🇱🇻 group", other.clone());
        let mut db = json!({"nodes":[pool,group,
            profile("profile-sweden", "🇸🇪 SE", json!({"proxy":endpoint(8443)})),
            profile("profile-somalia", "🇸🇴 SO", json!({"proxy":endpoint(9443)}))
        ]});
        let detail = |db: &Value, parent: &Value| profiles::detail(db, parent, &Value::Null).unwrap();
        let data = detail(&db, &pool);
        let rows = &data["members"];
        assert_eq!(rows[0]["country"], "LV");
        assert_eq!(rows[0]["country_group"], "🇱🇻 group");
        assert_eq!(rows[1]["country"], "SO");
        assert!(rows[1]["country_group"].is_null());
        assert_eq!(rows[2]["country"], "SE");
        assert_eq!(rows[3]["country"], "");
        assert!(!data.to_string().contains("SECRET"));
        assert!(!data.to_string().contains(".example"));
        // A group cannot be its own source. A changed credential cannot match.
        assert_eq!(detail(&db, &group)["members"][0]["country"], "");
        let mut edited = pool.clone();
        edited["dynamic"]["model"]["proxies"]["proxy"]["password"] = "changed".into();
        assert_eq!(detail(&db, &edited)["members"][0]["country"], "");
        let mut clash = profile("profile-clash", "🇩🇪 group", other);
        clash["subscription"] = "different".into();
        db["nodes"].as_array_mut().unwrap().push(clash);
        assert_eq!(detail(&db, &pool)["members"][0]["country"], "LV");
        db["nodes"][4]["subscription"] = "s".into();
        assert_eq!(detail(&db, &pool)["members"][0]["country"], "");
        db["nodes"][4]["stale"] = true.into();
        assert_eq!(detail(&db, &pool)["members"][0]["country"], "LV");
    }

    #[test]
    fn member_flags_use_only_unambiguous_name_tokens() {
        for (tag, host, expected) in [
            ("proxy-4", "nl17.example.org", "NL"),
            ("proxy-6", "NL02.v1.example.org.", "NL"),
            ("proxy-7", "nl-03.example.org", "NL"),
            ("DE 4", "edge.example.org", "DE"),
            ("proxy_fi2", "FI01.example.net", "FI"),
            ("proxy", "relay.example.nl", ""),
            ("proxy-5", "srv123.example.org", ""),
            ("proxy", "node.eu.example.de", ""),
            ("proxy", "198.51.100.2", ""),
            ("node in service", "server", ""),
            ("proxy-DE", "nl1.example.org", ""),
            ("proxy", "nl2-de3.example.org", ""),
            ("proxy", "zz01.example.org", ""),
            ("eu", "un01.example.org", ""),
        ] {
            let proxy = json!({"server":host,"servername":"us1.example.net"});
            assert_eq!(member_country(tag, &proxy, &PeerCountries::default()).0, expected, "{tag} {host}");
        }
    }

    #[test]
    fn declared_flags_win_and_conflicting_peers_remain_neutral() {
        let proxy = json!({"server":"nl17.example.org"});
        let mut hints = PeerCountries::default();
        remember(&mut hints.hosts, "nl17.example.org".into(), "DE".into());
        assert_eq!(member_country("proxy", &proxy, &hints).0, "DE");
        assert_eq!(member_country("🇸🇪 proxy", &proxy, &hints).0, "SE");
        remember(&mut hints.hosts, "nl17.example.org".into(), "SE".into());
        assert_eq!(member_country("proxy", &proxy, &hints).0, "");
        assert_eq!(country("proxy", &proxy, &Value::Null), "");
    }

    #[test]
    fn metadata_is_private_validated_and_reset_on_refresh() {
        let mut sub = json!({"url":"https://example.org/private"});
        let body=meta(&mut sub,"#profile-title: base64:VGVzdA==\n#announce: base64:SGVsbG8=\n#profile-web-page-url: https://example.org/private\n#support-url: https://user:pass@example.org/\n#announce-url: https://example.org/ann\nproxy",
            BTreeMap::from([("profile-title".into(),"Example".into())]));
        assert_eq!(body.trim(), "proxy");
        let value = private_info(&sub);
        assert_eq!(value["title"], "Example");
        assert_eq!(value["announce"], "Hello");
        assert_eq!(value["announce_url"], "https://example.org/ann");
        assert!(value["support_url"].is_null() && value["web_url"].is_null());
        let mut view = json!({"scenarios":[]});
        render(&json!({"nodes":[],"subscriptions":{"s":sub}}), &mut view).unwrap();
        assert!(!view.to_string().contains("example.org") && !view.to_string().contains("Hello"));
        meta(&mut sub, "vpn", BTreeMap::new());
        assert!(private_info(&sub)["announce"].is_null());
    }
    #[test]
    fn profile_row_uses_first_real_candidate_and_hides_credentials() {
        let db = json!({"subscriptions":{"s":{"name":"Group","client":"mihomo","usage":{"upload":12,"download":23},"usage_updated":60,"updated":50}},
        "nodes":[{"subscription":"s","proxy":{"type":"socks5","name":"profile-a"},"source_label":"Auto",
         "dynamic":{"model":{"policy":{"candidate_tags":["B","A"]},"proxies":{
            "A":{"type":"ss","password":"private"},
            "B":{"type":"vless","reality-opts":{"public-key":"another-private-key"}}
         }}}}]});
        let mut view = json!({"active":"p","scenarios":[{"profile":"profile-a","id":"p"}]});
        render(&db, &mut view).unwrap();
        assert_eq!(view["nodes"][0]["protocol"], "VLESS");
        assert_eq!(view["nodes"][0]["transport"], "TCP");
        assert_eq!(view["nodes"][0]["security"], "REALITY");
        assert_eq!(view["nodes"][0]["is_balanced"], true);
        assert_eq!(view["nodes"][0]["scenario_id"], "p");
        assert_eq!(view["scenarios"][0]["subscription_id"], "s");
        assert_eq!(view["subs"][0]["used_bytes"], 35);
        assert_eq!(view["subs"][0]["usage_updated"], 60);
        assert_eq!(view["subs"][0]["updated"], 50);
        assert!(!view.to_string().contains("private"));
    }
    #[test]
    fn country_from_flag_then_cache() {
        let p = json!({"server":"x"});
        let cache = json!({"x":{"code":"FI"}});
        assert_eq!(country("🇩🇪 Frankfurt", &p, &cache), "DE");
        assert_eq!(country("Node", &p, &cache), "FI");
        assert_eq!(country("SV", &p, &Value::Null), "");
    }
    #[test]
    fn conflicts_use_json_pointer_escaping_and_survive_refresh() {
        let mut incoming = json!({"opts":{"a/b~":"provider"}});
        let local = json!({"opts":{"a/b~":"local"}});
        let original = incoming.clone();
        let mut paths = Vec::new();
        reconcile(
            &json!({"opts":{"a/b~":"base"}}),
            &local,
            &mut incoming,
            &mut paths,
            "",
        );
        assert_eq!(paths, ["/opts/a~1b~0"]);
        assert_eq!(incoming, local);
        let conflict = json!(paths);
        assert_eq!(
            merge_conflicts(&conflict, &original, &local, vec![]),
            conflict
        );
        assert_eq!(
            merge_conflicts(&conflict, &local, &local, vec![]),
            json!([])
        );
    }
}
