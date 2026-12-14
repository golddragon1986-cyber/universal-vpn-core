//! Public GeoDAT inventory for the selected scenario, including inactive drafts.
//! The probe/compile path must not download anything or expose subscription URLs.
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}

#[derive(Default)]
struct Usage {
    rules: usize,
    dns: bool,
    sniffer: bool,
}

pub(crate) fn references(line: &str) -> BTreeSet<&str> {
    let mut keys = BTreeSet::new();
    if let Some((kind, names)) = line.split_once(':') {
        if kind.eq_ignore_ascii_case("rule-set") {
            keys.extend(names.split(',').map(str::trim));
            return keys;
        }
        if kind.eq_ignore_ascii_case("geosite") {
            keys.insert("meta:geosite");
            return keys;
        }
    }
    let mut fields = line.split(',').map(|s| s.trim_matches([' ', '(', ')']));
    while let Some(kind) = fields.next() {
        if kind.eq_ignore_ascii_case("RULE-SET") {
            if let Some(key) = fields.next() {
                keys.insert(key);
            }
        } else if kind.eq_ignore_ascii_case("GEOSITE") {
            keys.insert("meta:geosite");
        } else if kind.eq_ignore_ascii_case("GEOIP") || kind.eq_ignore_ascii_case("SRC-GEOIP") {
            keys.insert("meta:geoip");
        }
    }
    keys
}

fn usage(cfg: &Value) -> BTreeMap<&str, Usage> {
    let mut used = BTreeMap::<&str, Usage>::new();
    for rule in cfg["rules"].as_array().into_iter().flatten() {
        for key in references(text(rule)) {
            used.entry(key).or_default().rules += 1;
        }
    }
    let dns = &cfg["dns"];
    for field in ["nameserver-policy", "proxy-server-nameserver-policy"] {
        for (name, _) in dns[field].as_object().into_iter().flatten() {
            for key in references(name) {
                used.entry(key).or_default().dns = true;
            }
        }
    }
    for (field, sniffer) in [
        (&dns["fake-ip-filter"], false),
        (&dns["fallback-filter"]["domain"], false),
        (&cfg["sniffer"]["force-domain"], true),
        (&cfg["sniffer"]["skip-domain"], true),
    ] {
        for line in field.as_array().into_iter().flatten() {
            for key in references(text(line)) {
                let item = used.entry(key).or_default();
                if sniffer {
                    item.sniffer = true;
                } else {
                    item.dns = true;
                }
            }
        }
    }
    used
}

fn host(raw: &str) -> String {
    url::Url::parse(raw)
        .ok()
        .filter(|url| url.scheme() == "https")
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

// For an imported set, identify its origin by the complete source-specific ID.
// Never assume today's subscription setting is the source of a cached set.
fn origin(key: &str, category: &str, vpn: &Value, record: &Value) -> (&'static str, String) {
    if !category.is_empty() && (key.starts_with("vpn-domain-") || key.starts_with("vpn-ipcidr-")) {
        let domain = key.starts_with("vpn-domain-");
        if crate::vpn::default_geo_id(domain, category) == key {
            let url = crate::vpn::default_geo_source(domain, category);
            return (url, host(url));
        }
        let kind = if domain { "domain" } else { "ipcidr" };
        for (_, sub) in vpn["subscriptions"].as_object().into_iter().flatten() {
            for field in ["geo_sources", "provider_geo"] {
                if let Some(url) = sub[field][kind].as_str() {
                    if crate::vpn::geo_id(kind, url, category) == key {
                        return ("", host(url));
                    }
                }
            }
        }
    }
    ("", host(text(&record["url"])))
}

pub(crate) fn sources(config: &Value, catalog: &Value, vpn: &Value, geo: &Value) -> Value {
    let used = usage(config);
    let mut rows = BTreeMap::new();
    for builtin in crate::geo::builtin_sources().unwrap_or_default() {
        let key = text(&builtin["key"]);
        let family = if builtin["kind"] == "domain" { "GeoSite" } else { "GeoIP" };
        rows.insert(key.to_owned(), json!({
            "key":key, "label":format!("{family} · {key}"), "kind":builtin["kind"],
            "category":builtin["category"], "scenario":builtin["scenario"], "format":"mrs",
            "bytes":null, "count":null, "available":false, "preset":true,
            "origin":host(text(&builtin["url"])), "url":builtin["url"], "mirrors":[]
        }));
    }
    // geo::apply already measured the files. rule_catalog::labels has filtered
    // invalid IDs and supplied the captions shared with the condition editor.
    let sizes: BTreeMap<_, _> = catalog["geodata"].as_array().into_iter().flatten()
        .map(|r| (text(&r["key"]), r["bytes"].as_u64())).collect();
    for (key, label) in catalog["rule_labels"].as_object().into_iter().flatten() {
        let provider = &config["rule-providers"][key];
        if !provider.is_object() {
            continue;
        }
        let inline = provider["type"] == "inline";
        let count = provider["payload"].as_array().map(Vec::len);
        let bytes = sizes.get(key.as_str()).copied().flatten();
        let fmt = if inline { "inline" } else { text(&provider["format"]) };
        let row = rows.entry(key.clone()).or_insert_with(|| {
            let tag = catalog["rule_categories"][key].as_str()
                .or_else(|| geo[key]["category"].as_str())
                .or_else(|| crate::rule_catalog::default_category(key))
                .filter(|s| s.len() <= 256 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.@*".contains(&c)))
                .unwrap_or_default();
            let (url, origin) = origin(key, tag, vpn, &geo[key]);
            json!({"key":key, "category":tag, "preset":false, "url":url, "origin":origin, "mirrors":[]})
        });
        let source = &geo[key];
        if source["path"].is_string() && source["inline"] != true && !text(&source["url"]).is_empty() {
            row["managed"] = true.into();
            row["download_route"] = text(&source["download_route"]).into();
            row["mirror_count"] = source["mirrors"].as_array().map_or(0, Vec::len).into();
            // The browser only gets public preset URLs. Never echo a custom path or token.
            if row["url"] != source["url"] {
                row["url"] = "".into();
                row["origin"] = host(text(&source["url"])).into();
            }
        }
        row["label"] = label.clone();
        row["kind"] = provider["behavior"].clone();
        row["format"] = fmt.into();
        row["count"] = count.into();
        row["bytes"] = if inline { Value::Null } else { bytes.into() };
        row["available"] = if inline { count.is_some() } else { bytes.is_some() && (fmt != "mrs" || bytes != Some(0)) }.into();
    }
    for (key, label, kind) in [("meta:geosite","GeoSite","domain"), ("meta:geoip","GeoIP","ipcidr")] {
        if used.contains_key(key) {
            let name = format!("{label}.dat");
            let size = [&name, &name.to_lowercase()].into_iter()
                .find_map(|file| std::fs::metadata(std::path::Path::new("/etc/mihomo").join(file))
                    .ok().filter(|m| m.is_file() && m.len() > 0).map(|m| m.len()));
            rows.insert(key.into(), json!({"key":key, "label":name, "kind":kind, "category":"",
                "format":"dat", "bytes":size, "count":null, "available":size.is_some(),
                "preset":false, "origin":"", "url":"", "mirrors":[]}));
        }
    }
    let empty = Usage::default();
    let mut result = Vec::new();
    for (key, mut row) in rows {
        let refs = used.get(key.as_str()).unwrap_or(&empty);
        row["used"] = (refs.rules > 0 || refs.dns || refs.sniffer).into();
        row["rules"] = refs.rules.into();
        row["dns"] = refs.dns.into();
        row["sniffer"] = refs.sniffer.into();
        result.push(row);
    }
    result.sort_by_key(|r| (r["used"] != true, r["available"] != true));
    result.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row<'a>(rows: &'a Value, key: &str) -> &'a Value {
        rows.as_array().unwrap().iter().find(|r| r["key"] == key).unwrap()
    }

    #[test]
    fn uses_actual_scenario_and_counts_nested_sets_once_per_rule() {
        let cfg = json!({
            "rule-providers":{
                "news":{"type":"file","behavior":"domain","format":"mrs","path":"/private/path.mrs"},
                "music":{"type":"inline","behavior":"classical","payload":["DOMAIN,private.test"]},
                "idle":{"type":"file","behavior":"ipcidr","format":"mrs"}
            },
            "rules":["AND,((RULE-SET,news),(NOT,((RULE-SET,news)))),DIRECT","RULE-SET,news,REJECT","MATCH,DIRECT"],
            "dns":{"nameserver-policy":{"rule-set:news,music":["private.upstream"]},"fake-ip-filter":["GEOSITE,ru,real-ip"]}
        });
        let mut catalog = json!({"geodata":[{"key":"news","bytes":123}]});
        catalog["rule_labels"] = crate::rule_catalog::labels(&cfg, &catalog);
        let rows = sources(&cfg, &catalog, &Value::Null, &Value::Null);
        let news = row(&rows, "news");
        assert_eq!(news["rules"], 2);
        assert_eq!(news["dns"], true);
        assert_eq!(news["bytes"], 123);
        assert_eq!(row(&rows,"music")["used"], true);
        assert_eq!(row(&rows,"music")["count"], 1);
        assert_eq!(row(&rows,"idle")["used"], false);
        assert_eq!(row(&rows,"meta:geosite")["dns"], true);
        assert_eq!(row(&rows,"telegram-ip")["preset"], true);
        assert_eq!(row(&rows,"telegram-ip")["available"], false);
        assert!(!rows.to_string().contains("private"));
    }

    #[test]
    fn only_known_public_downloads_are_links() {
        let secret = "https://example.test/SECRET?token=SECRET";
        let id = crate::vpn::geo_id("domain",secret,"news");
        let vpn = json!({"subscriptions":{"s":{"provider_geo":{"domain":secret}}}});
        assert_eq!(origin(&id,"news",&vpn,&Value::Null),("", "example.test".into()));
        assert_eq!(origin(&id,"other",&vpn,&Value::Null),("", String::new()));
        let public = crate::vpn::default_geo_id(true,"youtube");
        assert!(origin(&public,"youtube",&vpn,&Value::Null).0.starts_with("https://"));
        assert_eq!(origin("old","youtube",&vpn,&json!({"url":secret})), ("", "example.test".into()));
    }
}
