//! Manual WARP imports are private scenario profiles. Never run foreign listeners,
// scripts, proxy providers or DNS policies. Only the supported routes are translated.
use super::*;
#[path = "warp_clash.rs"]
mod clash;
#[path = "warp_wiresock.rs"]
mod wiresock;

const INVALID: &str = "Проверьте конфигурацию WARP, адреса и ключи";
const ROUTES: &str = "Не удалось перенести правила WARP. Импорт отменён";
const PREFIX: &str = "Проверьте сети AllowedIPs в файле WARP";

struct Profile {
    kind: &'static str,
    title: String,
    members: Vec<(String, Value)>,
    routes: Routes,
    dns: Vec<String>,
}
enum Routes {
    Select,
    Xray,
    Allowed(Vec<String>),
}
impl Routes {
    fn build(&self, channel: &str) -> Vec<String> {
        match self {
            Self::Select => vec![format!("MATCH,{channel}")],
            Self::Xray => vec!["DST-PORT,53,DIRECT".into(), format!("MATCH,{channel}")],
            Self::Allowed(prefixes) => {
                if prefixes.iter().any(|s| s == "0.0.0.0/0") && prefixes.iter().any(|s| s == "::/0")
                {
                    return vec![format!("MATCH,{channel}")];
                }
                // Groups keep the longest split lists editable in the scenario's
                // 2048-row / 128-condition limits. All terms have the same target.
                let mut rules = Vec::new();
                for chunk in prefixes.chunks(if prefixes.len() > 128 { 64 } else { 1 }) {
                    let terms = chunk
                        .iter()
                        .map(|p| format!("IP-CIDR,{p}"))
                        .collect::<Vec<_>>();
                    let expr = if terms.len() == 1 {
                        terms[0].clone()
                    } else {
                        format!("OR,(({}))", terms.join("),("))
                    };
                    rules.push(format!("{expr},{channel}"));
                }
                rules.push("MATCH,DIRECT".into());
                rules
            }
        }
    }
}

fn networks(raw: &Value) -> Checked<Vec<String>> {
    let rows = raw
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 4096)
        .ok_or(PREFIX)?;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for row in rows {
        let v = s(row).trim();
        let (ip, width) = v.split_once('/').map_or((v, None), |(a, b)| (a, Some(b)));
        let ip = ip.parse::<IpAddr>().map_err(|_| PREFIX)?;
        let bits = if ip.is_ipv4() { 32 } else { 128 };
        let prefix = match width {
            None => bits,
            Some(n) => n.parse::<u32>().ok().filter(|n| *n <= bits).ok_or(PREFIX)?,
        };
        let addr = match ip {
            IpAddr::V4(a) => {
                IpAddr::V4((u32::from(a) & u32::MAX.checked_shl(32 - prefix).unwrap_or(0)).into())
            }
            IpAddr::V6(a) => IpAddr::V6(
                (u128::from(a) & u128::MAX.checked_shl(128 - prefix).unwrap_or(0)).into(),
            ),
        };
        let key = format!("{addr}/{prefix}");
        if seen.insert(key.clone()) {
            out.push(key)
        }
    }
    Ok(out)
}

fn dns_ips(raw: &Value) -> Checked<Vec<String>> {
    if raw.is_null() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    for item in raw.as_array().filter(|v| v.len() <= 8).ok_or(INVALID)? {
        let addr = s(item).parse::<IpAddr>().map_err(|_| INVALID)?;
        if !crate::fetch::public(addr) || addr.to_canonical() != addr {
            return Err(INVALID);
        }
        let ip = addr.to_string();
        if !out.contains(&ip) {
            out.push(ip)
        }
    }
    Ok(out)
}

// DNS queries originate in Mihomo, outside the client's data routing rules.
// Bind only the imported profile's own default group, before applying edits.
// Do not inherit its DNS if another scenario merely borrows this transport.
pub(crate) fn dns_defaults(
    id: &str,
    vpn: &Value,
    scope: &mut Value,
    cfg: &mut Value,
    options: &Value,
) -> Checked<()> {
    let Some(node) = list(&vpn["nodes"]).iter()
        .find(|n| n["dynamic"]["warp"] == true && n["dynamic"]["id"] == id)
    else { return Ok(()) };
    let source = &node["dynamic"];
    let upstreams = &source["dns"]["nameserver"];
    if list(upstreams).is_empty() { return Ok(()) }
    let Some(group) = scope["groups"].as_array_mut().into_iter().flatten().find(|g| {
        g["route"] == "INHERIT" && list(&g["zones"]).is_empty() && g["addresses"] == *upstreams
    }) else { return Ok(()) };
    group["route"] = if source["rules"][0] == "DST-PORT,53,DIRECT" {
        "DIRECT".into()
    } else {
        format!("CHANNEL-{}",node_name(node)).into()
    };
    crate::network::scenario_groups(&json!([group]),cfg,options)
}

fn wireguard(text: &str) -> Checked<Profile> {
    let mut clean = String::new();
    let mut fields = BTreeMap::new();
    let mut interface = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            interface = line == "[Interface]"
        }
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim().to_ascii_lowercase();
            if interface && matches!(key.as_str(), "id" | "ip" | "ib") {
                if fields.insert(key, value.trim()).is_some() {
                    return Err(INVALID);
                }
                continue;
            }
        }
        clean.push_str(line);
        clean.push('\n');
    }
    let mut p = parse::wg_ini(&clean, "WARP")?;
    let kind = if fields.is_empty() {
        "AmneziaWG"
    } else {
        if fields.get("ip") != Some(&"quic")
            || fields.get("ib") != Some(&"curl")
            || !p["amnezia-wg-option"].is_object()
            || !p["amnezia-wg-option"]["i1"].is_null()
        {
            return Err("Неподдерживаемые параметры WireSock для WARP");
        }
        p["amnezia-wg-option"]["i1"] = wiresock::initial(fields.get("id").ok_or(INVALID)?)?.into();
        "WireSock"
    };
    // Mihomo's single-peer adapter always sends all address families into the
    // selected tunnel. Apply the source split at the scenario routing layer.
    let allowed = networks(&p["allowed-ips"])?;
    p.as_object_mut().ok_or(INVALID)?.remove("allowed-ips");
    let dns = dns_ips(&p["dns"])?;
    Ok(Profile {
        kind,
        title: format!("WARP · {kind}"),
        members: vec![("WARP".into(), p)],
        routes: Routes::Allowed(allowed),
        dns,
    })
}

fn xray(doc: &Value) -> Checked<Profile> {
    let out = doc["outbounds"]
        .as_array()
        .filter(|v| v.len() == 2)
        .ok_or(INVALID)?;
    let tunnel = out
        .iter()
        .find(|r| r["tag"] == "warp" && r["protocol"] == "wireguard")
        .ok_or(INVALID)?;
    let extra = out
        .iter()
        .find(|r| r["tag"] == "noise-out" && r["protocol"] == "freedom")
        .ok_or(INVALID)?;
    let routing = &doc["routing"];
    if routing["rules"]
        != json!([
            {"outboundTag":"noise-out","port":"53","type":"field"},
            {"network":"tcp,udp","outboundTag":"warp","type":"field"}
        ])
        || routing.get("balancers").is_some()
        || tunnel["streamSettings"]["sockopt"]["dialerProxy"] != "noise-out"
    {
        return Err(ROUTES);
    }
    let wg = &tunnel["settings"];
    let peers = wg["peers"]
        .as_array()
        .filter(|v| v.len() == 1)
        .ok_or(INVALID)?;
    let peer = &peers[0];
    let ips = networks(&peer["allowedIPs"])?;
    if !ips.iter().any(|n| n == "0.0.0.0/0")
        || ips
            .iter()
            .any(|n| !matches!(n.as_str(), "::/0" | "0.0.0.0/0"))
    {
        return Err(ROUTES);
    }
    let ep = Url::parse(&format!("wg://{}", s(&peer["endpoint"]))).map_err(|_| INVALID)?;
    if !ep.username().is_empty()
        || ep.password().is_some()
        || ep.query().is_some()
        || ep.fragment().is_some()
        || !ep.path().is_empty()
    {
        return Err(INVALID);
    }
    let dns = dns_ips(&doc["dns"]["servers"])?;
    let mut p = json!({"name":"WARP","type":"wireguard","server":ep.host_str(),"port":ep.port(),"udp":true});
    parse::wg(
        &wg["address"],
        &mut p,
        &json!({"privatekey":wg["secretKey"],"publickey":peer["publicKey"],
        "persistentkeepalive":peer["keepAlive"],"mtu":wg["mtu"],"allowedips":ips}),
    )?;
    if p["ipv6"].is_string() != ips.iter().any(|n| n == "::/0") {
        return Err(ROUTES);
    }
    let packets = extra["settings"]["noises"]
        .as_array()
        .filter(|v| (2..=32).contains(&v.len()))
        .ok_or(INVALID)?;
    let first = &packets[0];
    let hex = s(&first["packet"]);
    if first["type"] != "hex"
        || hex.is_empty()
        || hex.len() > 8000
        || hex.len() % 2 != 0
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
        || packets[1..]
            .iter()
            .any(|x| x["type"] != "rand" || x["packet"] != "23-911")
    {
        return Err(INVALID);
    }
    p["amnezia-wg-option"] =
        json!({"version":2,"i1":format!("<b 0x{hex}>"),"jc":packets.len()-1,"jmin":23,"jmax":911});
    Ok(Profile {
        kind: "Xray",
        title: super::super::clean(s(&doc["remarks"])).to_owned(),
        members: vec![("WARP".into(), p)],
        routes: Routes::Xray,
        dns,
    })
}

// Match the generator's distinctive structure, not every .conf or JSON file.
fn detect(text: &str, hint: bool) -> Checked<Option<Profile>> {
    if text.starts_with("[Interface]") {
        let mut keys = BTreeMap::new();
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=') {
                keys.insert(key.trim().to_ascii_lowercase(), value.trim());
            }
        }
        let address = keys.get("address").copied().unwrap_or_default();
        let end = keys.get("endpoint").copied().unwrap_or_default();
        if hint
            || (keys.get("ip") == Some(&"quic")
                && keys.contains_key("ib")
                && keys.contains_key("id"))
            || (keys.contains_key("i1")
                && keys.get("jc") == Some(&"6")
                && keys.get("jmin") == Some(&"10")
                && keys.get("jmax") == Some(&"50")
                && (address.split([',', '/']).next() == Some("172.16.0.2")
                    || end.contains("cloudflareclient.com:")
                    || end.contains(".llimonix.pw:")
                    || [
                        "162.159.", "188.114.", "8.6.", "8.34.", "8.35.", "8.39.", "8.47.",
                    ]
                    .iter()
                    .any(|s| end.starts_with(s))))
        {
            return wireguard(text).map(Some);
        }
    } else if text.starts_with('{') {
        if let Ok(doc) = serde_json::from_str::<Value>(text) {
            if list(&doc["outbounds"]).iter().any(|x| {
                x["protocol"] == "wireguard"
                    && x["tag"] == "warp"
                    && x["streamSettings"]["sockopt"]["dialerProxy"] == "noise-out"
            }) {
                return xray(&doc).map(Some);
            }
        }
    } else if text
        .lines()
        .any(|l| matches!(l.trim(), "warp-common: &warp-common" | "msq: &msq"))
    {
        return clash::parse_document(text).map(Some);
    }
    if hint {
        return Err(INVALID);
    }
    Ok(None)
}
pub(crate) fn import(db: &mut Value, args: &Value) -> Checked<bool> {
    let raw = s(&args["text"]);
    if raw.len() > LIMIT {
        return Err("Источник превышает 2 МиБ");
    }
    let Some(doc) = detect(parse::expand(raw).trim(), args["warp_file"] == true)? else {
        return Ok(false);
    };
    let title = if s(&args["name"]).trim().is_empty() {
        label(&doc.title)?
    } else {
        label(s(&args["name"]))?
    };
    let mut title = title.to_owned();
    let original = title.clone();
    let mut i = 1;
    while list(&db["nodes"])
        .iter()
        .any(|n| n["source_label"] == title)
    {
        i += 1;
        title = format!("{} ({i})", original.chars().take(150).collect::<String>());
    }
    let mut suffix = 0;
    let name = loop {
        let key = format!("profile-{}", digest(format!("warp/{title}/{suffix}")));
        if !list(&db["nodes"]).iter().any(|n| node_name(n) == key)
            && !list(&db["original"]).iter().any(|v| v == &key)
        {
            break key;
        }
        suffix += 1
    };
    let id = digest(&name);
    let channel = format!("CHANNEL-{name}");
    let mut proxies = json!({});
    let mut tags = vec![];
    let mut ipv6 = false;
    for (pos, (tag, mut p)) in doc.members.into_iter().enumerate() {
        if pos >= MAX_WARP || proxies.get(&tag).is_some() {
            return Err(INVALID);
        }
        p["name"] = format!("PROFILE-OUT-{}", pos + 1).into();
        ipv6 |= p["ipv6"].is_string();
        proxies[&tag] = parse::check(p)?;
        tags.push(tag);
    }
    let first = tags.first().ok_or(INVALID)?;
    let mut policy = policy(&Value::Null, &Value::Null, &tags)?;
    policy["fallback_tag"] = first.clone().into();
    policy["candidate_tags"] = json!(tags);
    policy["observe_tags"] = json!(tags);
    if tags.len() > 1 {
        policy["balancer_tag"] = "WARP".into()
    }
    let rules = doc.routes.build(&channel);
    let dynamic = json!({"id":id,"warp":true,"model":{"policy":policy,"proxies":proxies,
        "warp_select":true,"fallback_target":format!("LAB-{id}-PROFILE-OUT-1")},
        "rules":rules,"providers":{},"categories":{},
        "dns":{"nameserver":doc.dns,"nameserver-policy":{},"hosts":{},"ipv6":ipv6}});
    push_profile(
        db["nodes"].as_array_mut().ok_or(DB_ERROR)?,
        "",
        &title,
        &name,
        dynamic,
    )?;
    db["report"] = json!({"compiled":1,"warp":doc.kind,"members":tags.len(),"rules":rules.len(),"scenario":id});
    Ok(true)
}
const MAX_WARP: usize = 32;

#[cfg(test)]
#[path = "warp_tests.rs"]
mod tests;
