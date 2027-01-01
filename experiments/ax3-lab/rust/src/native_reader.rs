//! Permissions for an authenticated observer. Keep the write dispatcher,
//! command receipts, credential exports and configuration log out of this path.
use super::{json, operation, Value};

const ACTIONS: &[(&str, &[&str])] = &[
    ("scenario", &["inspect", "lookup"]),
    (
        "network",
        &[
            "lookup",
            "domains",
            "routes_page",
            "rule_counts",
            "leases",
            "router_clients",
            "router_zones",
            "router_diff",
            "router_audit",
            "cache",
        ],
    ),
    ("router", &["inspect", "leases"]),
    (
        "vpn",
        &["profile", "subscription", "connection", "compatibility"],
    ),
    ("geo", &["catalog", "browse"]),
    ("diagnostics", &["connections", "trace"]),
    (
        "system",
        &["events", "core", "components", "connections", "memory-read"],
    ),
    ("corelog", &["logs", "status"]),
    ("queue", &["events"]),
    ("speed", &["status","history"]),
    ("components", &["status", "components"]),
    ("upgrade", &["status"]),
    ("image", &["diagnose"]),
];
pub(crate) fn paths(path: &str, post: bool) -> bool {
    if post {
        return path == "/api/native/run";
    }
    path.starts_with("/assets/")
        || matches!(
            path,
            "/" | "/api/native/status"
                | "/api/native/events"
                | "/api/native/stream"
                | "/api/dashboard"
                | "/api/lab/status"
                | "/api/native/upgrade-check"
                | "/api/native/image-state"
        )
}
fn allowed(module: &str, action: &str) -> bool {
    ACTIONS
        .iter()
        .any(|(m, ops)| *m == module && ops.contains(&action))
}
pub(crate) fn capabilities() -> Value {
    let mut out = json!({});
    for (module, ops) in ACTIONS {
        out[*module] = json!(ops)
    }
    out
}
fn secret_field(k: &str) -> bool {
    let key = k.to_ascii_lowercase().replace('_', "-");
    matches!(
        key.as_str(),
        "url"
            | "uri"
            | "mirrors"
            | "headers"
            | "authorization"
            | "cookie"
            | "credentials"
            | "uuid"
            | "psk"
            | "auth"
            | "hwid"
            | "userpass"
            | "supervisor"
            | "provider-proxy"
            | "privatekey"
            | "presharedkey"
            | "secretkey"
            | "apikey"
            | "api-key"
            | "subscription-address"
            | "quick-setup-id"
            | "access-key"
            | "passphrase"
            | "user-info"
            | "tls-key"
            | "salt"
            | "pbkdf2-sha256"
    ) || key.contains("password")
        || key.contains("private-key")
        || key.contains("preshared-key")
        || key.contains("pre-shared-key")
        || key.contains("token")
        || key.contains("secret")
        || key.ends_with("-url")
        || key.ends_with("-uri")
}
fn private_string(s: &str) -> bool {
    if s.contains("://") {
        // A displayed URL may contain a bearer value even when there is no query.
        return true;
    }
    if !s.contains(['=', ':'])
        && !s.starts_with("-----")
        && !s
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("bearer "))
    {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    [
        "bearer ",
        "password=",
        "secret=",
        "token=",
        "authorization:",
        "privatekey=",
        "private-key=",
        "-----begin ",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}
pub(crate) fn sanitize(v: &mut Value) {
    match v {
        Value::Array(values) => {
            for item in values {
                sanitize(item)
            }
        }
        Value::Object(map) => {
            map.retain(|key, item| {
                !(key == "installation" && item.is_string())
                    && !secret_field(key)
                    && !private_string(key)
            });
            for value in map.values_mut() {
                sanitize(value)
            }
        }
        Value::String(s) if private_string(s) => *s = "••••".into(),
        _ => {}
    }
}
fn projection(module: &str, action: &str, mut v: Value) -> Value {
    // Never return the raw transport or its provider copy to a reader.
    if module == "vpn" && action == "connection" {
        let mut fields = json!({});
        for k in [
            "name",
            "type",
            "server",
            "port",
            "network",
            "tls",
            "udp",
            "sni",
            "servername",
            "cipher",
            "client-fingerprint",
            "fingerprint",
            "flow",
            "tfo",
            "ip-version",
            "mtu",
            "keepalive",
            "skip-cert-verify",
        ] {
            let value = &v["proxy"][k];
            if value.is_string() || value.is_number() || value.is_boolean() {
                fields[k] = value.clone()
            }
        }
        v = json!({"ok":true,"proxy":fields,"client":v["client"],"clients":v["clients"],"masked":true});
    }
    if module == "network" && action == "router_audit" {
        v["can_restore"] = false.into();
        if let Some(profile) = v["profile"].as_object_mut() {
            profile.remove("token");
            profile.insert("repairable".into(), false.into());
        }
    }
    sanitize(&mut v);
    v
}

pub(crate) fn run(body: &[u8]) -> (&'static str, Value) {
    let denied = || {
        (
            "403 Forbidden",
            json!({"ok":false,"message":"Только чтение. Изменения требуют полного доступа."}),
        )
    };
    let Ok(req) = serde_json::from_slice::<Value>(body) else {
        return denied();
    };
    let (Some(module), Some(action)) = (req["module"].as_str(), req["action"].as_str()) else {
        return denied();
    };
    if !allowed(module, action) || !req["args"].is_object() {
        return denied();
    }
    // Bypass the mutation queue and system::track even for POST-based reads.
    let result = match (module, action) {
        ("queue", "events") => Ok(crate::system::observed_events()),
        ("diagnostics", _) => crate::diagnostics::run(&req),
        ("image", "diagnose") => Ok(crate::router::image_update::diagnose()),
        ("corelog", _) => crate::corelog::run(action, &req["args"]),
        ("speed", "status") => Ok(crate::speed::status()),
        ("speed", "history") => crate::speed::history::list(),
        ("system", "events") => Ok(crate::system::observed_events()),
        _ => operation(false, req.clone(), &mut None),
    };
    match result {
        Ok(v) => ("200 OK", projection(module, action, v)),
        Err(message) => (
            "400 Bad Request",
            json!({"ok":false,"message":message,"error":message}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_policy_denies_writers_private_endpoints_and_unknown_operations() {
        for (m, a) in [
            ("queue", "submit"),
            ("queue", "result"),
            ("queue", "ack"),
            ("queue", "cancel"),
            ("vpn", "subscription_address"),
            ("vpn", "probe"),
            ("network", "setup_connections"),
            ("vpn", "delete_preview"),
            ("speed", "record"),
            ("speed", "start"),
            ("speed", "stop"),
            ("network", "flush"),
            ("network", "router_restore"),
            ("network", "router_disable"),
            ("network", "guard_install"),
            ("network", "guard_update"),
            ("network", "guard_status"),
            ("network", "client_sync"),
            ("corelog", "clear"),
            ("corelog", "settings"),
            ("automation", "run_task"),
            ("system", "memory-apply"),
            ("system", "veth-apply"),
            ("system", "profile-prepare"),
            ("system", "profile-check"),
            ("system", "profile-result"),
            ("system", "backup"),
            ("system", "portable"),
            ("system", "portable_challenge"),
            ("system", "package"),
            ("system", "clear"),
            ("image", "install"),
            ("image", "check"),
            ("components", "install"),
            ("upgrade", "restart"),
            ("upgrade", "isolate"),
            ("geo", "preview"),
            ("geo", "index_search"),
            ("future", "save"),
        ] {
            let req =
                json!({"module":m,"action":a,"args":{"body":{"module":"queue","action":"events"}}});
            assert_eq!(
                run(req.to_string().as_bytes()).0,
                "403 Forbidden",
                "{m}/{a}"
            );
        }
        assert!(!paths("/api/native/edit", true));
        assert!(!paths("/api/native/veth-health", false));
        assert!(paths("/api/native/stream", false));
        assert!(allowed("network", "routes_page"));
        assert!(allowed("diagnostics", "connections"));
        assert!(!allowed("diagnostics", "health"));
        assert!(allowed("scenario", "inspect"));
    }
    #[test]
    fn observer_responses_do_not_include_secrets() {
        let proxy = json!({"name":"Example","server":"host.test","type":"vless","port":443,
            "uuid":"sensitive","password":"sensitive","ws-opts":{"headers":{"X-Key":"sensitive"}},
            "private-key":"sensitive","client-id":"sensitive","unknown":"sensitive"});
        let view = projection(
            "vpn",
            "connection",
            json!({"proxy":proxy,"provider_proxy":proxy,"source":"sensitive"}),
        );
        assert_eq!(view["proxy"]["port"], 443);
        assert!(!view.to_string().contains("sensitive"));
        let mut stream = json!({"state":{"subs":[{"id":"test","name":"Public","url":"sensitive","secret":"sensitive"}]},
            "data":{"token":"sensitive","headers":{"Authorization":"sensitive"},"rows":["https://host.test/sensitive"]}});
        sanitize(&mut stream);
        assert_eq!(stream["state"]["subs"][0]["name"], "Public");
        assert!(!stream.to_string().contains("sensitive"));
    }
}
