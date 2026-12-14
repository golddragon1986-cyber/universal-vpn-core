//! VPN portion of the private, portable backup. Trusted runtime files and
//! sidecar socket assignments must never be supplied by an uploaded archive.
use super::*;
use std::path::Path;
const BAD: &str = "Неверный формат резервной копии VPN";
const LEGACY: &str = "Для этого профиля нужен исходный том. Обновите подписку перед экспортом";
const GEO: &str = "/etc/mihomo/native/geo/";

fn identifier(value: &str) -> Checked<()> {
    label(value)?;
    if value.contains([',', '\\', '/', '\0'])
        || matches!(
            value,
            "." | ".." | "__proto__" | "prototype" | "constructor"
        )
    {
        return Err(BAD);
    }
    Ok(())
}
fn check_node(p: &mut Value) -> Checked<()> {
    let key = s(&p["name"]);
    identifier(key)?;
    if matches!(
        key,
        "DIRECT" | "TRANSIT" | "REJECT" | "PASS" | "GLOBAL" | "SELECTOR" | "LOADBALANCE"
    ) || ["CHANNEL-", "LAB-", "PROFILE-PRIORITY-"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
    {
        return Err(BAD);
    }
    *p = parse::check(p.take())?;
    Ok(())
}
fn file_kind(path: &str, kind: &str) -> Checked<()> {
    if !matches!(kind, "domain" | "ipcidr") {
        return Err(BAD);
    }
    let hash = path
        .strip_prefix(GEO)
        .and_then(|v| v.strip_prefix(kind))
        .and_then(|v| v.strip_prefix('-'))
        .and_then(|v| v.strip_suffix(".mrs"))
        .ok_or(BAD)?;
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err(BAD);
    }
    Ok(())
}
fn validate_dynamic(n: &mut Value) -> Checked<()> {
    let id = profiles::digest(node_name(n));
    let def = &mut n["dynamic"];
    if def["id"] != id {
        return Err(BAD);
    }
    let model = &mut def["model"];
    let proxies = model["proxies"].as_object_mut().ok_or(BAD)?;
    if proxies.is_empty() || proxies.len() > 200 {
        return Err(BAD);
    }
    let mut keys = BTreeSet::new();
    let mut labels = BTreeSet::new();
    for (tag, proxy) in proxies {
        identifier(tag)?;
        check_node(proxy)?;
        let name = s(&proxy["name"]);
        if !name.starts_with("PROFILE-OUT-") || !labels.insert(name.to_owned()) {
            return Err(BAD);
        }
        keys.insert(tag.clone());
    }
    let policy = &model["policy"];
    let candidates = list(&policy["candidate_tags"]);
    if candidates.is_empty()
        || candidates.len() > keys.len()
        || candidates
            .iter()
            .chain(list(&policy["observe_tags"]))
            .any(|k| !keys.contains(s(k)))
        || (!s(&policy["fallback_tag"]).is_empty() && !keys.contains(s(&policy["fallback_tag"])))
    {
        return Err(BAD);
    }
    let probe = &policy["probe"];
    for field in ["url", "connectivity"] {
        if !s(&probe[field]).is_empty() {
            profiles::endpoint(s(&probe[field]))?;
        }
    }
    if !probe["interval_seconds"]
        .as_f64()
        .is_some_and(|x| (1.0..=86400.).contains(&x))
        || !probe["timeout_seconds"]
            .as_f64()
            .is_some_and(|x| (0.01..=60.).contains(&x))
        || !probe["sampling"]
            .as_u64()
            .is_some_and(|x| (1..=128).contains(&x))
    {
        return Err(BAD);
    }
    for (k, provider) in def["providers"].as_object().ok_or(BAD)? {
        identifier(k)?;
        if crate::geo::valid_inline_domains(provider) {
            continue;
        }
        if provider["type"] != "file"
            || provider["format"] != "mrs"
            || provider
                .as_object()
                .ok_or(BAD)?
                .keys()
                .any(|k| !matches!(k.as_str(), "type" | "format" | "behavior" | "path"))
        {
            return Err(BAD);
        }
        file_kind(s(&provider["path"]), s(&provider["behavior"]))?;
    }
    let rules = def["rules"].as_array().ok_or(BAD)?;
    if rules.len() > 16384
        || !rules.last().is_some_and(|v| s(v).starts_with("MATCH,"))
        || rules
            .iter()
            .any(|v| !v.is_string() || s(v).chars().any(char::is_control))
    {
        return Err(BAD);
    }
    let dns = &def["dns"];
    if dns.get("ipv6").is_some_and(|value| !value.is_boolean()) {
        return Err(BAD);
    }
    for values in [
        "nameserver",
        "direct-nameserver",
        "proxy-server-nameserver",
        "default-nameserver",
    ]
    .iter()
    .map(|k| &dns[*k])
    .chain(
        dns["nameserver-policy"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.values()),
    ) {
        for v in list(values) {
            let t = s(v).split('#').next().ok_or(BAD)?;
            if matches!(t, "system" | "rcode://name_error")
                || t.parse::<std::net::IpAddr>().is_ok()
                || t.parse::<std::net::SocketAddr>().is_ok()
            {
                continue;
            }
            let url = Url::parse(t).map_err(|_| BAD)?;
            if !matches!(url.scheme(), "https" | "tls" | "udp" | "tcp" | "quic")
                || url.host().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return Err(BAD);
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_backup(db: &mut Value) -> Checked<()> {
    let fields = db.as_object_mut().ok_or(BAD)?;
    fields.retain(|k, _| {
        matches!(
            k.as_str(),
            "hwid" | "nodes" | "subscriptions" | "original" | "balance_overrides"
        )
    });
    if !db["hwid"].is_null() {
        let v = s(&db["hwid"]);
        if v.len() != 36 || !v.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
            return Err(BAD);
        }
    }
    let mut subs = BTreeSet::new();
    for (sid, sub) in db["subscriptions"].as_object_mut().ok_or(BAD)? {
        identifier(sid)?;
        label(s(&sub["name"]))?;
        if !sub.is_object()
            || !matches!(s(&sub["profile"]), "" | "standard" | "happ" | "happ-hwid")
            || !matches!(sidecar::engine(sub), "mihomo" | "sing-box" | "xray")
        {
            return Err(BAD);
        }
        if !s(&sub["url"]).is_empty() {
            validate_url(s(&sub["url"]))?;
        }
        for source in ["provider_geo", "geo_sources"] {
            for url in sub[source].as_object().into_iter().flat_map(|v| v.values()) {
                validate_url(s(url))?;
            }
        }
        if !sub["usage_interval"].is_null()
            && !sub["usage_interval"].as_u64().is_some_and(|v| v <= 10080)
        {
            return Err(BAD);
        }
        autobalance::validate(sub)?;
        subs.insert(sid.clone());
    }
    let mut keys = BTreeSet::new();
    let mut ports = BTreeSet::new();
    let rows = db["nodes"].as_array_mut().ok_or(BAD)?;
    if rows.len() > 1024 || subs.len() > 1024 {
        return Err(BAD);
    }
    for n in rows {
        if !n.is_object()
            || !matches!(sidecar::engine(n), "mihomo" | "sing-box" | "xray")
            || !keys.insert(node_name(n).to_owned())
            || !n["subscription"].is_null() && !subs.contains(s(&n["subscription"]))
        {
            return Err(BAD);
        }
        check_node(&mut n["proxy"])?;
        if profile(n) {
            if sidecar::engine(n) != "mihomo"
                || !node_name(n).starts_with("profile-")
                || n["proxy"]["server"] != "127.0.0.1"
                || n["proxy"]["type"] != "socks5"
                || n["proxy"]["udp"] == false
                || !n["proxy"]["port"]
                    .as_u64()
                    .is_some_and(|v| (18600..19600).contains(&v) && ports.insert(v))
            {
                return Err(BAD);
            }
            if n["dynamic"].is_object() {
                validate_dynamic(n)?
            } else if profiles::definition(n).is_err() {
                return Err(LEGACY);
            }
            if let Some(edits) = n["member_edits"].as_object_mut() {
                for (tag, edit) in edits {
                    if !edit.is_object() {
                        return Err(BAD);
                    }
                    identifier(tag)?;
                    for field in ["base", "proxy"] {
                        check_node(&mut edit[field])?
                    }
                    if edit["base"]["name"] != edit["proxy"]["name"] {
                        return Err(BAD);
                    }
                }
            }
        } else {
            if !n["dynamic"].is_null() || !n["member_edits"].is_null() {
                return Err(BAD);
            }
            if !n["connection_provider"].is_null() {
                check_node(&mut n["connection_provider"])?;
                if n["connection_provider"]["name"] != n["proxy"]["name"] {
                    return Err(BAD);
                }
            }
        }
    }
    for k in list(&db["original"]) {
        identifier(s(k))?;
    }
    // Never trust cached binaries, config hashes, runtime files, or ports.
    sidecar::assign(db)
}

fn migrate_file(source: &str, kind: &str) -> Checked<String> {
    if file_kind(source, kind).is_ok() {
        return Ok(source.into());
    }
    let path = Path::new("/etc/mihomo")
        .join(source)
        .canonicalize()
        .map_err(|_| LEGACY)?;
    if !path.starts_with("/etc/mihomo")
        || !matches!(kind, "ipcidr" | "domain")
        || fs::metadata(&path).map_err(|_| LEGACY)?.len() > 16 * 1024 * 1024
    {
        return Err(LEGACY);
    }
    let content = fs::read(&path).map_err(|_| LEGACY)?;
    match path.extension().and_then(|s| s.to_str()) {
        Some("mrs") => crate::geo::import_mrs(&content, kind),
        Some("txt") => crate::geo::pack(&content, kind),
        Some("yaml" | "yml") => {
            // These are Mihomo's existing local rule lists, never an archive path.
            let parsed: Value = serde_yaml::from_slice(&content).map_err(|_| LEGACY)?;
            let mut raw = String::new();
            for entry in parsed["payload"].as_array().ok_or(LEGACY)? {
                raw.push_str(entry.as_str().ok_or(LEGACY)?);
                raw.push('\n')
            }
            crate::geo::pack(raw.as_bytes(), kind)
        }
        _ => Err(LEGACY),
    }
}

// Turn a Python-era prepared profile into the same restricted representation
// as imported scenarios. Controller, TUN, listeners and file paths always
// come from the *destination* bootstrap, never from a portable backup.
pub(super) fn reduce_snapshot(mut image: Value) -> Checked<Value> {
    let id = s(&image["id"]).to_owned();
    let profile = s(&image["profile"]).to_owned();
    if id != profiles::digest(&profile) {
        return Err(LEGACY);
    }
    image["config"]["pool"] = profiles::initial(&image["model"])?;
    let config = crate::merge::merge(
        image["main"].take(),
        json!({(profile):image["config"].take()}),
    )
    .map_err(|_| LEGACY)?;
    let mut rules = Vec::new();
    let mut alias = BTreeMap::new();
    for g in list(&config["proxy-groups"]) {
        let key = s(&g["name"]);
        if key.starts_with("PROFILE-PRIORITY-") && list(&g["proxies"]).len() == 1 {
            alias.insert(key, s(&g["proxies"][0]));
        }
    }
    let mut providers = json!({});
    let mut names = BTreeSet::new();
    for rule in config["rules"].as_array().ok_or(LEGACY)? {
        let mut parts: Vec<&str> = s(rule).split(',').collect();
        let pos = parts
            .len()
            .checked_sub(if parts.last() == Some(&"no-resolve") {
                2
            } else {
                1
            })
            .ok_or(LEGACY)?;
        if let Some(target) = alias.get(parts[pos]) {
            parts[pos] = target
        }
        if parts[pos].starts_with("PROFILE-PRIORITY-") {
            return Err(LEGACY);
        }
        for w in parts.windows(2) {
            if w[0].trim_start_matches('(') == "RULE-SET" {
                names.insert(w[1].trim_end_matches(')').to_owned());
            }
        }
        rules.push(parts.join(","));
    }
    let mut dns = json!({"nameserver":config["dns"]["nameserver"],"nameserver-policy":{},"hosts":config["hosts"]});
    if let Some(enabled) = config["dns"]["ipv6"].as_bool() {
        dns["ipv6"] = enabled.into();
    }
    for (key, value) in config["dns"]["nameserver-policy"]
        .as_object()
        .into_iter()
        .flatten()
    {
        if list(&image["local_zones"]).iter().any(|v| v == key)
            || value == &json!(["tcp://127.0.0.1:1054"])
        {
            continue;
        }
        if let Some(k) = key.strip_prefix("rule-set:") {
            names.extend(k.split(',').map(str::to_string))
        }
        dns["nameserver-policy"][key] = value.clone();
    }
    for k in names {
        let p = &config["rule-providers"][&k];
        if p["type"] != "file" {
            return Err(LEGACY);
        }
        let kind = s(&p["behavior"]);
        let path = migrate_file(s(&p["path"]), kind)?;
        providers[&k] = json!({"type":"file","behavior":kind,"format":"mrs","path":path});
    }
    Ok(json!({"id":id,"model":image["model"],"rules":rules,"providers":providers,"dns":dns}))
}

pub(crate) fn backup(data: &Value, view: &Value) -> Checked<Value> {
    let mut db = load(data, view)?;
    if !db["hwid"].is_string()
        && db["subscriptions"]
            .as_object()
            .is_some_and(|o| o.values().any(|sub| sub["profile"] == "happ-hwid"))
    {
        if let Ok(id) = fs::read_to_string("/etc/mihomo/.subscription-hwid") {
            db["hwid"] = id.trim().into()
        }
    }
    let fields = db.as_object_mut().ok_or(BAD)?;
    fields.remove("sidecars");
    fields.remove("report");
    for n in db["nodes"].as_array_mut().ok_or(BAD)? {
        if profile(n) && !n["dynamic"].is_object() {
            let image = profiles::definition(n).map_err(|_| LEGACY)?;
            let Ok(dynamic) = reduce_snapshot(image) else {
                // This copy can still be restored to the original volume.
                // Restores to a new volume must fail instead of substituting DIRECT.
                continue;
            };
            n["dynamic"] = dynamic;
            if validate_dynamic(n).is_err() {
                n.as_object_mut().ok_or(BAD)?.remove("dynamic");
            }
        }
    }
    Ok(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> Value {
        json!({"original":["vpn-test"],"nodes":[{"proxy":{"name":"vpn-test","type":"http","server":"example.test","port":443},"source_label":"Test"}],"subscriptions":{}})
    }
    #[test]
    fn backup_rejects_runtime_injection_and_invalid_clients() {
        let mut src = source();
        src["sidecars"] = json!({"xray":{"ports":{"vpn-test":9090}}});
        let mut copy = backup(&src, &json!({})).unwrap();
        assert!(copy["sidecars"].is_null());
        validate_backup(&mut copy).unwrap();
        assert_eq!(copy, source());
        for key in [
            "script",
            "command",
            "dialer-proxy",
            "ca-file",
            "interface-name",
        ] {
            let mut bad = source();
            bad["nodes"][0]["proxy"][key] = "/path".into();
            assert!(validate_backup(&mut bad).is_err())
        }
        let mut bad = source();
        bad["nodes"][0]["client"] = "unknown".into();
        assert!(validate_backup(&mut bad).is_err());
    }
    #[test]
    fn archived_scenario_checks_every_provider_and_member() {
        let mut src = source();
        let xray = json!({"remarks":"Sample","outbounds":[{"tag":"node","protocol":"vless","settings":{"vnext":[{"address":"example.test","port":443,"users":[{"id":"12345678-1234-1234-1234-123456789abc"}]}]}}],"routing":{"rules":[{"outboundTag":"node"}]}});
        edit(
            &mut src,
            "import",
            &json!({"text":xray.to_string()}),
            &json!({}),
        )
        .unwrap();
        let mut copy = backup(&src, &json!({})).unwrap();
        validate_backup(&mut copy).unwrap();
        assert_eq!(
            copy["nodes"][1]["dynamic"]["id"],
            src["nodes"][1]["dynamic"]["id"]
        );
        copy["nodes"][1]["dynamic"]["providers"]["foo"] = json!({"type":"inline","behavior":"classical","payload":["DOMAIN-REGEX,^test[0-9]{1,3}$","DOMAIN-SUFFIX,example.org"]});
        validate_backup(&mut copy).unwrap();
        copy["nodes"][1]["dynamic"]["providers"]["foo"]["payload"][0] =
            "PROCESS-NAME,unrelated".into();
        assert!(validate_backup(&mut copy).is_err());
        copy["nodes"][1]["dynamic"]["providers"]["foo"] = json!({"type":"file","format":"mrs","behavior":"domain","path":"/etc/mihomo/native/geo/../foo.mrs"});
        assert!(validate_backup(&mut copy).is_err());
        let mut bad = src.clone();
        bad["nodes"][1]["dynamic"]["model"]["proxies"]["node"]["script"] = "x".into();
        assert!(validate_backup(&mut bad).is_err())
    }
}
