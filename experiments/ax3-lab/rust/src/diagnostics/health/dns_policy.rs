//! Expected IPv4 answers for the fixed probes on the general DNS listener.
//! Unknown means an external set or an unsupported matcher can decide the
//! answer. It is not evidence that the DNS service is malfunctioning.
use super::{list, text, Value};

pub(super) const NAMES: [&str; 3] = ["example.com", "www.youtube.com", "t.me"];
pub(super) type Samples = [Option<bool>; NAMES.len()];

fn suffix(host: &str, value: &str) -> bool {
    host == value || host.strip_suffix(value).is_some_and(|s| s.ends_with('.'))
}

fn pattern(host: &str, raw: &str) -> Option<bool> {
    let name = raw.trim_end_matches('.').to_ascii_lowercase();
    if let Some(zone) = name.strip_prefix("+.") {
        return Some(suffix(host, zone));
    }
    if name.contains(['*', '?', ':', '+']) || name.starts_with('.') {
        return None;
    }
    Some(name == host)
}

fn matches_any(host: &str, items: &[Value]) -> Option<bool> {
    let mut matched = Some(false);
    for item in items {
        match item.as_str().and_then(|s| pattern(host, s)) {
            Some(true) => return Some(true),
            None => matched = None,
            Some(false) => {}
        }
    }
    matched
}

fn matches_rule(config: &Value, host: &str, condition: &str) -> Option<bool> {
    if condition == "MATCH" {
        return Some(true);
    }
    let (kind, raw) = condition.split_once(',')?;
    if kind == "RULE-SET" {
        let provider = &config["rule-providers"][raw];
        return if provider["type"] == "inline" && provider["behavior"] == "domain" {
            matches_any(host, provider["payload"].as_array()?)
        } else {
            None
        };
    }
    let value = raw.trim_end_matches('.').to_ascii_lowercase();
    match kind {
        "DOMAIN" => Some(host == value),
        "DOMAIN-SUFFIX" => Some(suffix(host, &value)),
        "DOMAIN-KEYWORD" => Some(host.contains(&value)),
        _ => None,
    }
}

fn expected(config: &Value, host: &str) -> Option<bool> {
    let dns = &config["dns"];
    match text(&dns["enhanced-mode"]) {
        "redir-host" => return Some(false),
        "fake-ip" => {}
        _ => return None,
    }
    // Local host records can precede synthetic responses.
    if config["hosts"].as_object().is_some_and(|hosts| {
        hosts.keys().any(|key| pattern(host, key) != Some(false))
    }) {
        return None;
    }
    let filters = list(&dns["fake-ip-filter"]);
    match text(&dns["fake-ip-filter-mode"]) {
        "whitelist" => return matches_any(host, filters),
        "" | "blacklist" => return matches_any(host, filters).map(|hit| !hit),
        "rule" => {}
        _ => return None,
    }
    let mut possible = None;
    for filter in filters {
        let (expr, action) = filter.as_str()?.rsplit_once(',')?;
        let fake = match action {
            "fake-ip" => true,
            "real-ip" => false,
            _ => return None,
        };
        let hit = matches_rule(config, host, expr);
        if hit == Some(false) { continue; }
        // An earlier set may take precedence. Only assert a result when
        // every possible earlier match and the decisive rule agree.
        if possible.is_some_and(|v| v != fake) { return None; }
        if hit == Some(true) { return Some(fake); }
        possible = Some(fake);
    }
    None
}

pub(super) fn samples(config: &Value) -> Samples {
    NAMES.map(|host| expected(config, host))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn first_match_and_suffix_boundaries_determine_expectations() {
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule",
            "fake-ip-filter":["DOMAIN-SUFFIX,ample.com,fake-ip","DOMAIN,example.com,real-ip",
              "DOMAIN-SUFFIX,YOUTUBE.com,fake-ip","MATCH,real-ip"]}});
        assert_eq!(samples(&cfg), [Some(false), Some(true), Some(false)]);
        cfg["dns"]["fake-ip-filter"] = json!(["RULE-SET,external,real-ip","MATCH,fake-ip"]);
        assert_eq!(samples(&cfg), [None; 3]);
        cfg["rule-providers"]["external"] = json!({"type":"inline","behavior":"domain","payload":["+.youtube.com"]});
        assert_eq!(samples(&cfg), [Some(true), Some(false), Some(true)]);
        cfg["dns"]["enhanced-mode"] = "redir-host".into();
        assert_eq!(samples(&cfg), [Some(false); 3]);
    }

    #[test]
    fn list_modes_and_explicit_exceptions() {
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"whitelist",
            "fake-ip-filter":["+.youtube.com"]}});
        assert_eq!(samples(&cfg), [Some(false), Some(true), Some(false)]);
        cfg["dns"]["fake-ip-filter-mode"] = "blacklist".into();
        assert_eq!(samples(&cfg), [Some(true), Some(false), Some(true)]);
        cfg["hosts"]["example.com"] = "10.0.0.1".into();
        assert_eq!(samples(&cfg)[0], None);
    }
}
