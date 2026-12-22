use super::*;

// Only replace the three static, one-level templates emitted by the generator.
// No YAML alias reaches deserialization, including templates outside proxies.
fn normalize(text: &str) -> Checked<String> {
    if text.len() > 512 * 1024 || text.lines().count() > 4096 {
        return Err(INVALID);
    }
    let mut out = String::new();
    let mut templates = BTreeSet::new();
    for line in text.lines() {
        let line = line.trim_end();
        if let Some((key, anchor)) = line.split_once(": &") {
            if matches!(key, "warp-common" | "awg" | "msq") {
                if key != anchor || !templates.insert(key) {
                    return Err(INVALID);
                }
                out.push_str(key);
                out.push_str(":\n");
                continue;
            }
        }
        if let Some(refs) = line.strip_prefix("  <<:") {
            let refs = refs.trim();
            let refs = if let Some(inner) = refs.strip_prefix('[') {
                inner.strip_suffix(']').ok_or(INVALID)?
            } else {
                refs
            };
            let names = refs
                .split(',')
                .map(|x| {
                    x.trim()
                        .strip_prefix('*')
                        .filter(|k| templates.contains(*k))
                        .ok_or(INVALID)
                })
                .collect::<Checked<Vec<_>>>()?;
            if !matches!(
                names.as_slice(),
                ["warp-common"] | ["msq"] | ["warp-common", "awg"]
            ) {
                return Err(INVALID);
            }
            out.push_str("  uvpnc-warp-base: ");
            out.push_str(&names.join("+"));
            out.push('\n');
        } else {
            if line.contains("uvpnc-warp-base") {
                return Err(INVALID);
            }
            out.push_str(line);
            out.push('\n');
        }
    }
    parse::check_yaml_events(&out, true)?;
    Ok(out)
}

fn proxy(root: &Value, row: &Value) -> Checked<Value> {
    let source = s(&row["uvpnc-warp-base"]);
    if !matches!(source, "warp-common" | "msq" | "warp-common+awg") {
        return Err(INVALID);
    }
    let mut p = json!({});
    for part in source.split('+').map(|key| &root[key]).chain([row]) {
        for (k, v) in part.as_object().ok_or(INVALID)? {
            match k.as_str() {
                "uvpnc-warp-base" | "name" => continue,
                "type" | "server" | "port" | "ip" | "ipv6" | "private-key" | "public-key"
                | "mtu" | "udp" | "dns" | "remote-dns-resolve" | "allowed-ips"
                | "amnezia-wg-option" | "network" | "sni" => {}
                _ => return Err(INVALID),
            }
            p[k] = v.clone()
        }
    }
    if source == "msq" {
        if p["type"] != "masque" || !matches!(s(&p["network"]), "" | "h2" | "h3") {
            return Err(INVALID);
        }
    } else if p["type"] != "wireguard" || !p["amnezia-wg-option"].is_object() {
        return Err(INVALID);
    }
    for (key, v6) in [("ip", false), ("ipv6", true)] {
        if let Some(raw) = p[key].as_str() {
            let ip = raw
                .split('/')
                .next()
                .ok_or(INVALID)?
                .parse::<IpAddr>()
                .map_err(|_| INVALID)?;
            if ip.is_ipv6() != v6 || ip.is_unspecified() {
                return Err(INVALID);
            }
            p[key] = ip.to_string().into();
        }
    }
    if p.get("allowed-ips").is_some()
        && p["allowed-ips"] != json!(["0.0.0.0/0"])
        && p["allowed-ips"] != json!(["0.0.0.0/0", "::/0"])
    {
        return Err(ROUTES);
    }
    dns_ips(&p["dns"])?;
    if let Some(obj) = p
        .get_mut("amnezia-wg-option")
        .and_then(Value::as_object_mut)
    {
        for key in [
            "content-padding-addition",
            "rekey-after-time",
            "rekey-timeout",
            "reject-after-time",
            "keepalive-timeout",
            "max-handshake-attempts",
            "h1",
            "h2",
            "h3",
            "h4",
        ] {
            if let Some(v) = obj.get_mut(key) {
                if v.is_number() {
                    *v = v.to_string().into()
                }
            }
        }
    }
    Ok(p)
}

pub(super) fn parse_document(text: &str) -> Checked<Profile> {
    let normalized = normalize(text)?;
    let value: serde_yaml::Value = serde_yaml::from_str(&normalized).map_err(|_| INVALID)?;
    let doc = serde_json::to_value(value).map_err(|_| INVALID)?;
    let groups = list(&doc["proxy-groups"]);
    if groups.len() != 1 || groups[0]["type"] != "select" {
        return Err(ROUTES);
    }
    let group = &groups[0];
    let name = s(&group["name"]);
    if !matches!(name, "WARP" | "WARP + llimonix")
        || doc["rules"] != json!([format!("MATCH,{name}")])
    {
        return Err(ROUTES);
    }
    let rows = list(&doc["proxies"]);
    if !(1..=MAX_WARP).contains(&rows.len()) || list(&group["proxies"]).len() != rows.len() {
        return Err(ROUTES);
    }
    let mut members = Vec::new();
    let mut names = BTreeSet::new();
    let mut dns = Vec::new();
    for label in list(&group["proxies"]) {
        let key = s(label);
        if key.is_empty() || key.chars().count() > 80 || !names.insert(key) {
            return Err(ROUTES);
        }
        let item = rows.iter().find(|r| r["name"] == *label).ok_or(ROUTES)?;
        let p = proxy(&doc, item)?;
        if members.is_empty() {
            dns = dns_ips(&p["dns"])?
        }
        // Profile member identifiers are restricted by the editor and backup format.
        let tag = key
            .replace("[LTE]", "LTE")
            .chars()
            .filter(|c| !('\u{1f1e6}'..='\u{1f1ff}').contains(c))
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if tag.is_empty()
            || !tag
                .chars()
                .all(|c| c.is_alphanumeric() || "_.- ".contains(c))
            || matches!(
                tag.as_str(),
                "__proto__" | "prototype" | "constructor" | "." | ".."
            )
        {
            return Err(INVALID);
        }
        members.push((tag, p));
    }
    let kind = if members.iter().all(|(_, p)| p["type"] == "masque") {
        "MASQUE"
    } else {
        "Clash"
    };
    Ok(Profile {
        kind,
        title: format!("{name} · {kind}"),
        members,
        routes: Routes::Select,
        dns,
    })
}
