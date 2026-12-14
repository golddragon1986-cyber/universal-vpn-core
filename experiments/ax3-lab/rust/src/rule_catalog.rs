//! Public rule-set captions. Never copy provider objects or source locations into a view.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::LazyLock;

// Older snapshots kept the complete provider ID, but not the category name.
// Match the same public selectors as the importers. Never infer a name from
// the active scenario, route, ordinal or just the short ID shown by the UI.
const SITES: &[&str] = &[
    "blocked-from-ru",
    "blocked-for-ru",
    "ru-blocked",
    "ru-blocked-all",
    "ru-available-only-inside",
    "ru-whitelist-domain",
    "category-ru",
    "dragonet-ru",
    "dragonet-blocked",
    "ru",
    "private",
    "youtube",
    "google",
    "google-play",
    "apple",
    "microsoft",
    "github",
    "telegram",
    "steam",
    "epicgames",
    "twitch",
    "discord",
    "whatsapp",
    "facebook",
    "instagram",
    "twitter",
    "netflix",
    "openai",
    "spotify",
    "category-ads-all",
];
const IPS: &[&str] = &[
    "ru",
    "private",
    "ru-blocked",
    "ru-whitelist",
    "telegram-ip",
    "telegram",
    "cn",
];

static KNOWN: LazyLock<BTreeMap<String, &'static str>> = LazyLock::new(|| {
    let mut keys = BTreeMap::new();
    for &name in SITES {
        keys.insert(site_key(name), name);
        keys.insert(crate::vpn::default_geo_id(true, name), name);
    }
    for &name in IPS {
        keys.insert(crate::vpn::default_geo_id(false, name), name);
    }
    keys
});

pub(crate) fn default_category(key: &str) -> Option<&'static str> {
    if key.starts_with("vpn-domain-") || key.starts_with("vpn-ipcidr-") {
        KNOWN.get(key).copied()
    } else {
        None
    }
}

// Python vpn_happ_geoip._cache_directory embeds the SHA-256 of the .dat
// in the parent directory. Only use that digest in memory for an exact match.
fn legacy_ip(provider: &Value, hash: &str) -> Option<&'static str> {
    let parent = provider["path"].as_str()?.rsplit('/').nth(1)?;
    let dir = parent.strip_prefix("v1-")?;
    let digest = dir.strip_prefix("dual-stack-").unwrap_or(dir);
    if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    IPS.iter().copied().find(|name| {
        let id = Sha256::digest(format!("{digest}:{name}").as_bytes());
        &format!("{id:x}")[..20] == hash
    })
}

fn public_id(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        && !matches!(key, "__proto__" | "constructor" | "prototype")
}

fn category(value: &Value) -> Option<&str> {
    let name = value.as_str()?.trim();
    let lower = name.to_ascii_lowercase();
    // Allow GeoSite attributes (e.g. google@cn) but no paths, parameters or URLs.
    (!name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.@".contains(&c))
        && name
            .split('@')
            .all(|part| part.bytes().any(|c| c.is_ascii_alphanumeric()))
        && !name.contains("..")
        && ![".mrs", ".dat", ".json", ".yaml", ".yml", ".list", ".txt"]
            .iter()
            .any(|suffix| lower.ends_with(*suffix)))
    .then_some(name)
}

// Python 0.7.3 profile_geosite._provider_name uses the lowercase category
// followed by the sorted unique attributes. Only match the full 80-bit ID.
fn site_key(name: &str) -> String {
    let normalized = name.to_ascii_lowercase();
    let mut parts = normalized.split('@');
    let mut selector = parts.next().unwrap_or_default().to_owned();
    let mut attrs = parts.collect::<Vec<_>>();
    attrs.sort_unstable();
    attrs.dedup();
    for attr in attrs {
        selector.push('@');
        selector.push_str(attr);
    }
    format!("{:x}", Sha256::digest(selector.as_bytes()))[..20].to_owned()
}

fn generated(key: &str) -> Option<(&'static str, &str)> {
    let (kind, hash, width) = if let Some(tail) = key.strip_prefix("PROFILE-GEOSITE-") {
        (
            "GeoSite",
            tail.strip_suffix("-domain")
                .or_else(|| tail.strip_suffix("-classical"))?,
            20,
        )
    } else if let Some(hash) = key.strip_prefix("PROFILE-GEOIP-") {
        ("GeoIP", hash, 20)
    } else if let Some(hash) = key.strip_prefix("vpn-domain-") {
        ("GeoSite", hash, 16)
    } else {
        ("GeoIP", key.strip_prefix("vpn-ipcidr-")?, 16)
    };
    (hash.len() == width && hash.bytes().all(|c| c.is_ascii_hexdigit())).then_some((kind, hash))
}

pub(crate) fn labels(config: &Value, catalog: &Value) -> Value {
    let mut labels = json!({});
    let Some(providers) = config["rule-providers"].as_object() else {
        return labels;
    };
    let metadata: BTreeMap<_, _> = catalog["geodata"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row["key"].as_str()?, row)))
        .collect();
    let mut sites = BTreeMap::new();
    if providers.keys().any(|k| k.starts_with("PROFILE-GEOSITE-")) {
        for value in metadata
            .values()
            .filter_map(|row| category(&row["category"]))
            .chain(
                catalog["rule_categories"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                    .filter_map(category),
            )
        {
            sites.insert(site_key(value), value);
        }
    }
    for (key, provider) in providers {
        if !public_id(key) || !provider.is_object() {
            continue;
        }
        let row = metadata.get(key.as_str()).copied().unwrap_or(&Value::Null);
        let tag = category(&catalog["rule_categories"][key]).or_else(|| category(&row["category"]));
        if let Some((kind, hash)) = generated(key) {
            let category = tag.or_else(|| {
                if key.starts_with("PROFILE-GEOSITE-") {
                    sites.get(hash).or_else(|| KNOWN.get(hash)).copied()
                } else if key.starts_with("PROFILE-GEOIP-") {
                    legacy_ip(provider, hash)
                } else {
                    KNOWN.get(key).copied()
                }
            });
            // Rust identifiers are source-dependent and cannot be decoded. Keep
            // two unknown sets distinguishable until the next subscription refresh.
            let mut caption = match category {
                Some("dragonet-ru") => format!("{kind} · Россия (dragonet-ru)"),
                Some("dragonet-blocked") => format!("{kind} · Блокировки (dragonet-blocked)"),
                Some("category-ru") => format!("{kind} · Российские сайты (category-ru)"),
                Some("ru") => format!("{kind} · Россия (ru)"),
                Some("private") => format!("{kind} · Локальные адреса (private)"),
                Some("youtube") => format!("{kind} · YouTube"),
                Some("telegram") => format!("{kind} · Telegram"),
                Some(name) => format!("{kind} · {name}"),
                None => format!("{kind} · #{}", &hash[..8]),
            };
            if let Some(prefix) = key.strip_suffix("-classical") {
                if providers.contains_key(&format!("{prefix}-domain")) {
                    caption.push_str(" · classical");
                }
            }
            labels[key] = caption.into();
            continue;
        }
        let kind = match provider["behavior"]
            .as_str()
            .or_else(|| row["kind"].as_str())
        {
            Some("domain") => "GeoSite",
            Some("ipcidr") => "GeoIP",
            Some("classical") => "RULE-SET",
            _ => continue,
        };
        let name = tag.unwrap_or(match (kind, key.as_str()) {
            ("GeoIP", "geoip-ru" | "GEOIP-RU") => "ru",
            _ => key.as_str(),
        });
        labels[key] = format!("{kind} · {name}").into();
    }
    labels
}

// Do not split or change the runtime configuration. Some exports still
// include the panel rule for local overrides immediately before MATCH.
// New profiles can inherit a LAN guard from the template before their own
// rules. Use the actual imported length to avoid hiding a provider's LAN rule.
const LOCAL_OVERRIDES: &str = "AND,((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),(OR,((RULE-SET,RU-BLOCKED-LOCAL),(RULE-SET,RU-BLOCKED)))),SELECTOR";

pub(crate) fn panel_rules(item: &Value, source: &Value, imported: Option<usize>) -> Value {
    let Some(rows) = source.as_array().filter(|v| v.len() >= 2) else {
        return Value::Null;
    };
    if item["kind"].as_str().is_some_and(|s| !s.is_empty()) || !item["profile"].is_string() {
        return Value::Null;
    }
    let first = rows[0].as_str().unwrap_or_default();
    let before = imported == Some(rows.len() - 1)
        && first.starts_with("OR,((IP-CIDR,10.")
        && first.ends_with(",TRANSIT");
    let after = imported.is_none() && rows[rows.len() - 2] == LOCAL_OVERRIDES;
    json!({"before":before,"after":after})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_only_identified_template_rules_from_subscription_documents() {
        let item = json!({"profile":"test"});
        let rows = json!([
            "OR,((IP-CIDR,10.0.0.0/8),(IP-CIDR,::1/128)),TRANSIT",
            LOCAL_OVERRIDES,
            "MATCH,TRANSIT"
        ]);
        assert_eq!(
            panel_rules(&item, &rows, None),
            json!({"before":false,"after":true})
        );
        assert_eq!(
            panel_rules(&item, &rows, Some(2)),
            json!({"before":true,"after":false})
        );
        assert_eq!(
            panel_rules(&item, &rows, Some(3)),
            json!({"before":false,"after":false})
        );
        assert!(panel_rules(&json!({"kind":"all","profile":"test"}), &rows, None).is_null());
        assert!(panel_rules(&item, &json!(["MATCH,TRANSIT"]), None).is_null());
    }

    #[test]
    fn metadata_takes_priority_and_never_escapes_its_provider() {
        let config = json!({"rule-providers":{
            "vpn-domain-0123456789abcdef":{"behavior":"classical","payload":["private"]},
            "vpn-ipcidr-0123456789abcdef":{"behavior":"ipcidr","path":"private.mrs"},
            "my-set":{"behavior":"domain","url":"private"},
            "geoip-ru":{"behavior":"ipcidr"},
            "other":{"behavior":"domain"}
        }});
        let catalog = json!({"geodata":[
            {"key":"my-set","category":"news@home"},
            {"key":"geoip-ru","category":"*"},
            {"key":"vpn-domain-0123456789abcdef","category":"old"},
            {"key":"forgotten","category":"private"}],
            "rule_categories":{"vpn-domain-0123456789abcdef":"music","vpn-ipcidr-0123456789abcdef":"de"}
        });
        assert_eq!(
            labels(&config, &catalog),
            json!({
                "vpn-domain-0123456789abcdef":"GeoSite · music",
                "vpn-ipcidr-0123456789abcdef":"GeoIP · de",
                "my-set":"GeoSite · news@home","geoip-ru":"GeoIP · ru","other":"GeoSite · other"
            })
        );
    }

    #[test]
    fn legacy_geosite_requires_an_exact_match_including_attributes() {
        let cfg = json!({"rule-providers":{
            "PROFILE-GEOSITE-df8da478dd826dff7d3b-domain":{"behavior":"domain"},
            "PROFILE-GEOSITE-df8da478dd826dff7d3b-classical":{"behavior":"classical"},
            "PROFILE-GEOSITE-0fbf521505ffe4ff89f6-domain":{"behavior":"domain"},
            "PROFILE-GEOSITE-df8da478dd826dff7d30-domain":{"behavior":"domain"},
            "PROFILE-GEOIP-df8da478dd826dff7d3b":{"behavior":"ipcidr"}
        }});
        let catalog = json!({"geodata":[{"key":"example","category":"news@b@a"}]});
        assert_eq!(
            labels(&cfg, &catalog),
            json!({
                "PROFILE-GEOSITE-df8da478dd826dff7d3b-domain":"GeoSite · ru-blocked",
                "PROFILE-GEOSITE-df8da478dd826dff7d3b-classical":"GeoSite · ru-blocked · classical",
                "PROFILE-GEOSITE-0fbf521505ffe4ff89f6-domain":"GeoSite · news@b@a",
                "PROFILE-GEOSITE-df8da478dd826dff7d30-domain":"GeoSite · #df8da478",
                "PROFILE-GEOIP-df8da478dd826dff7d3b":"GeoIP · #df8da478"
            })
        );
    }

    #[test]
    fn matches_public_categories_only_by_full_importer_id() {
        let digest = "a".repeat(64);
        let id = format!("{:x}", Sha256::digest(format!("{digest}:ru")));
        let key = format!("PROFILE-GEOIP-{}", &id[..20]);
        let mut cfg = json!({"rule-providers":{
            "vpn-domain-f739b3916216b04f":{"behavior":"domain"},
            "vpn-domain-f739b3916216b040":{"behavior":"domain"},
            "vpn-ipcidr-b31a388e9434986b":{"behavior":"ipcidr"},
            "PROFILE-GEOSITE-0e1c9e9f05ab86003f50-domain":{"behavior":"domain"}
        }});
        for prefix in ["v1-", "v1-dual-stack-"] {
            cfg["rule-providers"][&key] =
                json!({"path":format!("/geoip-mrs/{prefix}{digest}/{key}.mrs")});
            let view = labels(&cfg, &Value::Null);
            assert_eq!(view["vpn-domain-f739b3916216b04f"], "GeoSite · YouTube");
            assert_eq!(view["vpn-domain-f739b3916216b040"], "GeoSite · #f739b391");
            assert_eq!(view["vpn-ipcidr-b31a388e9434986b"], "GeoIP · Россия (ru)");
            assert_eq!(
                view["PROFILE-GEOSITE-0e1c9e9f05ab86003f50-domain"],
                "GeoSite · Блокировки (dragonet-blocked)"
            );
            assert_eq!(view[&key], "GeoIP · Россия (ru)");
            assert!(!view.to_string().contains(&digest));
        }
        cfg["rule-providers"][&key]["path"] = format!("/v1-{}/{key}.mrs", "b".repeat(64)).into();
        assert_eq!(
            labels(&cfg, &Value::Null)[&key],
            format!("GeoIP · #{}", &id[..8])
        );
    }

    #[test]
    fn no_urls_paths_or_invalid_identifiers() {
        let cfg = json!({"rule-providers":{
            "set":{"behavior":"domain","url":"private","path":"private.mrs"},
            "vpn-domain-abcdef0123456789":{"behavior":"domain"},
            "private/path":{"behavior":"ipcidr"},
            "__proto__":{"behavior":"domain"},
            "entry":{"behavior":"domain"}
        }});
        let view = json!({"rule_categories":{"set":"private.mrs","entry":"private/path",
            "vpn-domain-abcdef0123456789":"https://private.invalid/key"}});
        assert_eq!(
            labels(&cfg, &view),
            json!({"set":"GeoSite · set","entry":"GeoSite · entry",
            "vpn-domain-abcdef0123456789":"GeoSite · #abcdef01"})
        );
        assert_eq!(labels(&Value::Null, &view), json!({}));
    }
}
