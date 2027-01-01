//! Translate canonical Mihomo node profiles into typed, loopback-only
//! sing-box and Xray clients. No provider-supplied executable/config paths.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
const SB: &str = "sing-box";
const XR: &str = "xray";
const MI: &str = "mihomo";
const BAD: &str = "Параметры нельзя передать выбранному клиенту без потерь. Выберите Mihomo.";
const INSTALL: &str = "Сначала установите выбранный клиент в разделе «Компоненты».";
const START: &str =
    "Не удалось запустить VPN-клиент. Проверьте конфигурацию и доступность локальных портов.";
fn binary(engine: &str) -> Checked<&'static str> {
    let files = match engine {
        SB => ["/usr/local/bin/sing-box", "/usr/bin/sing-box"],
        XR => ["/usr/local/bin/xray", "/usr/bin/xray"],
        _ => return Err(BAD),
    };
    files
        .into_iter()
        .find(|f| std::path::Path::new(f).is_file())
        .ok_or(INSTALL)
}
fn copy(to: &mut Value, key: &str, v: &Value) {
    if !v.is_null() && v != "" {
        to[key] = v.clone()
    }
}
fn allowed(v: &Value, keys: &str) -> Checked<()> {
    if v.is_null() {
        return Ok(());
    }
    if v.as_object()
        .ok_or(BAD)?
        .keys()
        .any(|k| !keys.split_whitespace().any(|f| f == k))
    {
        return Err(BAD);
    }
    Ok(())
}
fn push(to: &mut Value, item: Value) -> Checked<()> {
    if to.is_null() {
        *to = json!([])
    }
    to.as_array_mut().ok_or(BAD)?.push(item);
    Ok(())
}
fn wg(p: &Value, sb: bool) -> Checked<Value> {
    if p["amnezia-wg-option"].is_object() {
        return Err("AmneziaWG поддерживается только в Mihomo");
    }
    allowed(p,"name type udp ip ipv6 private-key mtu peers dns remote-dns-resolve server port public-key pre-shared-key reserved persistent-keepalive allowed-ips")?;
    let mut addrs = Vec::new();
    let mut defaults = Vec::new();
    let mut strategy = "ForceIP";
    for k in ["ip", "ipv6"] {
        let addr = s(&p[k]);
        if addr.is_empty() {
            continue;
        }
        let (host, bits) = addr
            .split_once('/')
            .unwrap_or((addr, if k == "ip" { "32" } else { "128" }));
        let v4 = host.parse::<IpAddr>().map_err(|_| BAD)?.is_ipv4();
        if (k == "ip") != v4 || bits.parse::<u8>().map_err(|_| BAD)? > if v4 { 32 } else { 128 } {
            return Err(BAD);
        }
        addrs.push(if sb {
            format!("{host}/{bits}")
        } else {
            host.to_owned()
        });
        defaults.push(if v4 { "0.0.0.0/0" } else { "::/0" });
        strategy = if addrs.len() == 2 {
            "ForceIP"
        } else if v4 {
            "ForceIPv4"
        } else {
            "ForceIPv6"
        }
    }
    let peers = endpoints_of(p);
    if peers.is_empty() || addrs.is_empty() {
        return Err(BAD);
    }
    let mut out = Vec::new();
    let mut reserved = None;
    for src in peers {
        if !std::ptr::eq(src, p) {
            allowed(
                src,
                "server port public-key pre-shared-key allowed-ips reserved persistent-keepalive",
            )?
        }
        let host = s(&src["server"]);
        let port = src["port"]
            .as_u64()
            .filter(|v| *v > 0 && *v <= 65535)
            .ok_or(BAD)?;
        let networks = if let Some(routes) = src["allowed-ips"].as_array() {
            json!(routes)
        } else if peers.len() == 1 {
            json!(defaults)
        } else {
            return Err(BAD);
        };
        let keepalive = src
            .get("persistent-keepalive")
            .or_else(|| p.get("persistent-keepalive"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let pad = match &src["reserved"] {
            Value::Null => json!([0, 0, 0]),
            Value::String(v) => json!(STANDARD.decode(v).map_err(|_| BAD)?),
            v => v.clone(),
        };
        if host.is_empty()
            || list(&networks).is_empty()
            || list(&pad).len() != 3
            || !list(&pad)
                .iter()
                .all(|n| n.as_u64().is_some_and(|x| x <= 255))
        {
            return Err(BAD);
        }
        let mut peer = if sb {
            let mut item = json!({"address":host,"port":port,"public_key":src["public-key"],"allowed_ips":networks});
            if src.get("reserved").is_some() {
                item["reserved"] = pad
            }
            item
        } else {
            if reserved.as_ref().is_some_and(|v| v != &pad) {
                return Err("Все пиры Xray должны использовать одинаковые reserved");
            }
            reserved = Some(pad);
            let host = host.trim_matches(['[', ']']);
            let address = if host.contains(':') {
                format!("[{host}]:{port}")
            } else {
                format!("{host}:{port}")
            };
            json!({"endpoint":address,"publicKey":src["public-key"],"allowedIPs":networks})
        };
        if keepalive > 0 {
            peer[if sb {
                "persistent_keepalive_interval"
            } else {
                "keepAlive"
            }] = keepalive.into()
        }
        copy(
            &mut peer,
            if sb { "pre_shared_key" } else { "preSharedKey" },
            &src["pre-shared-key"],
        );
        out.push(peer)
    }
    let mtu = p["mtu"].as_u64().unwrap_or(1408);
    if p["remote-dns-resolve"] == true
        && (list(&p["dns"]).is_empty()
            || !list(&p["dns"])
                .iter()
                .all(|v| s(v).parse::<IpAddr>().is_ok()))
    {
        return Err(BAD);
    }
    if sb {
        return Ok(
            json!({"type":"wireguard","system":false,"address":addrs,"private_key":p["private-key"],"mtu":mtu,"peers":out}),
        );
    }
    let mut x = json!({"protocol":"wireguard","settings":{"secretKey":p["private-key"],"address":addrs,"mtu":mtu,"noKernelTun":true,"peers":out}});
    if let Some(bytes) = reserved.filter(|v| v != &json!([0, 0, 0])) {
        x["settings"]["reserved"] = bytes
    }
    if p["remote-dns-resolve"] == true {
        x["settings"]["remoteDNS"] = p["dns"].clone()
    } else {
        x["targetStrategy"] = strategy.into()
    }
    Ok(x)
}

fn transport(p: &Value, sb: bool) -> Checked<(&str, Value)> {
    let ws = &p["ws-opts"];
    let mut net = p["network"].as_str().unwrap_or("tcp");
    if net == "ws" && ws["v2ray-http-upgrade"] == true {
        net = "httpupgrade"
    }
    if ws["v2ray-http-upgrade-fast-open"] == true {
        return Err(BAD);
    }
    let mut opts = json!({});
    match net {
        "tcp" => {}
        "ws" | "httpupgrade" => {
            allowed(
                ws,
                if sb && net == "ws" {
                    "path headers v2ray-http-upgrade v2ray-http-upgrade-fast-open max-early-data early-data-header-name"
                } else {
                    "path headers v2ray-http-upgrade v2ray-http-upgrade-fast-open"
                },
            )?;
            copy(&mut opts, "path", &ws["path"]);
            let mut headers = ws["headers"].as_object().cloned().unwrap_or_default();
            if net == "httpupgrade" {
                if let Some(key) = headers
                    .keys()
                    .find(|v| v.eq_ignore_ascii_case("host"))
                    .cloned()
                {
                    opts["host"] = headers.remove(&key).ok_or(BAD)?;
                }
            }
            if !headers.is_empty() {
                opts["headers"] = headers.into()
            }
            if sb && net == "ws" {
                copy(&mut opts, "max_early_data", &ws["max-early-data"]);
                copy(
                    &mut opts,
                    "early_data_header_name",
                    &ws["early-data-header-name"],
                )
            }
        }
        "grpc" => {
            allowed(&p["grpc-opts"], "grpc-service-name")?;
            opts[if sb { "service_name" } else { "serviceName" }] =
                s(&p["grpc-opts"]["grpc-service-name"]).into();
        }
        "http" if sb => {
            let http = &p["http-opts"];
            allowed(http, "path headers")?;
            allowed(&http["headers"], "Host")?;
            if list(&http["path"]).len() > 1 {
                return Err(BAD);
            }
            opts["path"] = http["path"][0].as_str().unwrap_or("/").into();
            copy(&mut opts, "host", &http["headers"]["Host"]);
        }
        "xhttp" if !sb => {
            let x = &p["xhttp-opts"];
            allowed(x, "path host mode")?;
            if x.is_object() {
                opts = x.clone()
            }
        }
        "xhttp" => return Err("Транспорт XHTTP доступен в Mihomo и Xray"),
        _ => return Err(BAD),
    }
    if sb && net != "tcp" {
        opts["type"] = net.into()
    }
    Ok((net, opts))
}
fn convert(p: &Value, engine: &str) -> Checked<Value> {
    let sb = match engine {
        SB => true,
        XR => false,
        _ => return Err(BAD),
    };
    let kind = s(&p["type"]);
    if matches!(kind, "vmess" | "vless") && !super::parse::compatible_uuid(&p["uuid"])
        || kind == "hysteria2" && p["obfs"] == "gecko"
    {
        return Err(BAD);
    }
    match kind {
        "wireguard" => return wg(p, sb),
        "tuic" | "anytls" if sb => {}
        "vless" | "vmess" | "trojan" | "ss" | "socks5" | "http" | "hysteria2" => {}
        _ => return Err("Протокол недоступен для этого клиента"),
    }
    if kind == "tuic" && !s(&p["token"]).is_empty() {
        return Err("sing-box поддерживает TUIC v5");
    }
    if kind == "vless" && !p["encryption"].is_null() {
        let enc = p["encryption"].as_str().ok_or(BAD)?;
        if enc.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
            return Err(BAD);
        }
        if sb && !matches!(enc, "" | "none") {
            return Err("Для VLESS Encryption выберите Mihomo или Xray");
        }
    }
    allowed(p,match kind{
        "hysteria2"=>"name type server port udp tls password sni servername alpn skip-cert-verify obfs obfs-password",
        "tuic"=>"name type server port udp token uuid password tls sni servername alpn skip-cert-verify disable-sni reduce-rtt congestion-controller udp-relay-mode heartbeat-interval",
        _=>"name type server port uuid flow udp tls servername sni alpn client-fingerprint skip-cert-verify reality-opts network ws-opts grpc-opts http-opts xhttp-opts password username cipher alterId encryption",
    })?;
    let server = &p["server"];
    let port = &p["port"];
    let name = p["servername"]
        .as_str()
        .or_else(|| p["sni"].as_str())
        .unwrap_or(s(server));
    let ro = &p["reality-opts"];
    allowed(
        ro,
        "public-key short-id spider-x support-x25519mlkem768 client-version",
    )?;
    let tls = p["tls"] == true || matches!(kind, "trojan" | "hysteria2" | "tuic" | "anytls");
    let alpn = if p["alpn"].is_null() && matches!(kind, "tuic" | "hysteria2") {
        json!(["h3"])
    } else {
        p["alpn"].clone()
    };
    if !(alpn.is_null() || alpn.is_array())
        || (!list(&alpn).is_empty() && (!tls || !sb && ro.is_object()))
    {
        return Err(BAD);
    }
    let (net, opts) = transport(p, sb)?;
    let proto = match kind {
        "ss" => "shadowsocks",
        "socks5" => "socks",
        _ => kind,
    };
    if sb {
        let mut out = json!({"type":proto,"server":server,"server_port":port});
        for key in ["uuid", "flow", "password", "username"] {
            copy(&mut out, key, &p[key])
        }
        match kind {
            "ss" => out["method"] = p["cipher"].clone(),
            "vmess" => {
                out["security"] = match s(&p["cipher"]) {
                    "" | "auto" => "aes-128-gcm",
                    k => k,
                }
                .into();
                out["alter_id"] = p["alterId"].as_u64().unwrap_or(0).into()
            }
            "socks5" => out["version"] = "5".into(),
            "tuic" => {
                copy(&mut out, "congestion_control", &p["congestion-controller"]);
                copy(&mut out, "udp_relay_mode", &p["udp-relay-mode"]);
                copy(&mut out, "zero_rtt_handshake", &p["reduce-rtt"]);
                if let Some(ms) = p["heartbeat-interval"].as_u64().filter(|t| *t > 0) {
                    out["heartbeat"] = format!("{ms}ms").into()
                }
            }
            "hysteria2" if p["obfs"] == "salamander" => {
                out["obfs"] = json!({"type":"salamander","password":p["obfs-password"]})
            }
            _ => {}
        }
        if tls {
            let mut t = json!({"enabled":true,"server_name":name});
            if p["skip-cert-verify"] == true {
                t["insecure"] = true.into()
            }
            if p["disable-sni"] == true {
                t["disable_sni"] = true.into()
            }
            if !list(&alpn).is_empty() {
                t["alpn"] = alpn
            }
            if let Some(fp) = p["client-fingerprint"].as_str().filter(|x| !x.is_empty()) {
                t["utls"] = json!({"enabled":true,"fingerprint":fp});
            }
            // SpiderX and the Mihomo ML-KEM flags stay in the canonical
            // profile so switching back to Mihomo or Xray is lossless.
            if ro.is_object() {
                if t["utls"].is_null() {
                    t["utls"] = json!({"enabled":true,"fingerprint":"chrome"})
                }
                t["reality"] = json!({"enabled":true,"public_key":ro["public-key"],"short_id":s(&ro["short-id"])})
            }
            out["tls"] = t
        }
        if net != "tcp" {
            out["transport"] = opts
        }
        return Ok(out);
    }
    if kind == "hysteria2" {
        let mut stream = json!({"network":"hysteria","security":"tls","tlsSettings":{"serverName":name,"alpn":alpn},"hysteriaSettings":{"version":2,"auth":p["password"]}});
        if p["skip-cert-verify"] == true {
            stream["tlsSettings"]["allowInsecure"] = true.into()
        }
        if p["obfs"] == "salamander" {
            stream["finalmask"] =
                json!({"udp":[{"type":"salamander","settings":{"password":p["obfs-password"]}}]})
        }
        return Ok(
            json!({"protocol":"hysteria","settings":{"version":2,"address":server,"port":port},"streamSettings":stream}),
        );
    }
    let mut entry = json!({"address":server,"port":port});
    let settings = if matches!(kind, "vless" | "vmess") {
        let mut user = json!({"id":p["uuid"]});
        if kind == "vless" {
            user["encryption"] = p["encryption"]
                .as_str()
                .filter(|e| !e.is_empty())
                .unwrap_or("none")
                .into()
        } else {
            user["security"] = p["cipher"].as_str().unwrap_or("auto").into();
            user["alterId"] = p["alterId"].as_u64().unwrap_or(0).into();
        }
        copy(&mut user, "flow", &p["flow"]);
        entry["users"] = json!([user]);
        json!({"vnext":[entry]})
    } else {
        if matches!(kind, "trojan" | "ss") {
            entry["password"] = p["password"].clone()
        }
        if kind == "ss" {
            entry["method"] = p["cipher"].clone()
        }
        if !s(&p["username"]).is_empty() {
            entry["users"] = json!([{"user":p["username"],"pass":s(&p["password"])}])
        }
        json!({"servers":[entry]})
    };
    let mut stream = json!({"network":if net=="tcp"{"raw"}else{net},"security":"none"});
    if tls {
        let sec = if ro.is_object() { "reality" } else { "tls" };
        stream["security"] = sec.into();
        let mut fp = p["client-fingerprint"].as_str().unwrap_or("chrome");
        if ro["support-x25519mlkem768"] == true {
            if matches!(fp, "randomized" | "randomizednoalpn") {
                fp = "firefox"
            }
            if !matches!(fp, "firefox" | "chrome") {
                return Err("Для REALITY с ML-KEM в Xray нужен Firefox или Chrome");
            }
        }
        let mut t = json!({"serverName":name,"fingerprint":fp});
        if ro.is_object() {
            t["password"] = ro["public-key"].clone();
            t["shortId"] = s(&ro["short-id"]).into();
            copy(&mut t, "spiderX", &ro["spider-x"])
        } else {
            if p["skip-cert-verify"] == true {
                t["allowInsecure"] = true.into()
            }
            if !list(&alpn).is_empty() {
                t["alpn"] = alpn
            }
        }
        stream[format!("{sec}Settings")] = t;
    }
    if net != "tcp" {
        stream[format!("{net}Settings")] = opts
    }
    Ok(json!({"protocol":proto,"settings":settings,"streamSettings":stream}))
}

pub(super) fn engine(n: &Value) -> &str {
    n["client"].as_str().filter(|v| !v.is_empty()).unwrap_or(MI)
}
pub fn clients() -> Value {
    let mut list = vec![MI];
    for key in [SB, XR] {
        if binary(key).is_ok() {
            list.push(key)
        }
    }
    json!(list)
}
fn selected<'a>(db: &'a Value, engine_id: &'a str) -> Vec<&'a Value> {
    let mut members: Vec<_> = list(&db["nodes"])
        .iter()
        .filter(|n| engine(n) == engine_id)
        .collect();
    members.sort_by_key(|r| node_name(r));
    members
}
fn free(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok() && UdpSocket::bind(("127.0.0.1", port)).is_ok()
}
pub(super) fn compatible(node: &Value, client: &str) -> Checked<()> {
    if client == MI {
        return Ok(());
    }
    if profile(node) {
        return Err("Профиль со сценарием выполняется в общем ядре Mihomo");
    }
    convert(&node["proxy"], client).map(|_| ())
}
pub(super) fn compatibility(db: &Value, args: &Value) -> Checked<Value> {
    let server = if args["server"].is_null() {
        None
    } else {
        Some(
            s(&args["server"])
                .parse::<IpAddr>()
                .map_err(|_| "Укажите IP-адрес")?
                .to_canonical(),
        )
    };
    let mut rows = Vec::new();
    for n in list(&db["nodes"]) {
        // No resolution and no address disclosure. The caller must know the
        // exact IP. Hostnames and profile loopback ports never match.
        let matched = server.filter(|_| !profile(n)).and_then(|ip| {
            endpoints_of(&n["proxy"]).iter().find(|peer| {
                s(&peer["server"])
                    .trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|v| v.to_canonical() == ip)
            })
        });
        for client in [MI, SB, XR] {
            let result = compatible(n, client);
            let mut row = json!({"name":node_name(n),"client":client,"supported":result.is_ok(),
                "reason":result.err().unwrap_or("")});
            if server.is_some() {
                row["matched"] = matched.is_some().into()
            }
            if let Some(peer) = matched {
                if let Ok(p) = u16::try_from(peer["port"].as_u64().unwrap_or(0)) {
                    if p > 0 {
                        row["port"] = p.into()
                    }
                }
            }
            rows.push(row);
        }
    }
    Ok(json!({"ok":true,"clients":clients(),"rows":rows}))
}
pub(super) fn assign_client(db: &mut Value, args: &Value) -> Checked<()> {
    let client = s(&args["client"]);
    if !matches!(client, MI | SB | XR) {
        return Err("Неизвестный клиент VPN");
    }
    if client != MI {
        binary(client)?;
    }
    let mut names: BTreeSet<_> = list(&args["names"]).iter().map(s).collect();
    if names.is_empty() || names.contains("") {
        return Err("Выберите соединения");
    }
    let (mut assigned, mut skipped) = (0, 0);
    for n in db["nodes"].as_array_mut().ok_or(DB_ERROR)? {
        if !names.remove(node_name(n)) {
            continue;
        }
        if profile(n) || compatible(n, client).is_err() {
            skipped += 1;
            continue;
        }
        n["client"] = client.into();
        assigned += 1
    }
    if !names.is_empty() {
        return Err(NOT_FOUND);
    }
    if assigned == 0 {
        return Err("Нет совместимых отдельных соединений для выбранного клиента");
    }
    db["report"] = json!({"assigned":assigned,"skipped":skipped,"client":client});
    Ok(())
}
pub(super) fn assign(db: &mut Value) -> Checked<()> {
    for (client, first) in [(SB, 21000u16), (XR, 23000u16)] {
        let nodes = selected(db, client);
        if nodes.is_empty() {
            if let Some(map) = db.get_mut("sidecars").and_then(Value::as_object_mut) {
                map.remove(client);
            }
            continue;
        }
        if nodes.len() > 300 {
            return Err("Не более 300 соединений на дополнительный клиент");
        }
        binary(client)?;
        let mut hash = Sha256::new();
        for n in &nodes {
            let proxy = &n["proxy"];
            convert(proxy, client)?;
            hash.update(proxy.to_string());
        }
        let key = format!("{:x}", hash.finalize());
        if db["sidecars"][client]["hash"] == key {
            continue;
        }
        // Rotate the complete set of inbounds for one engine. The previous
        // process remains usable throughout the candidate's readiness check.
        let mut ports = json!({});
        let mut candidates = (first..first + 2000).filter(|v| free(*v));
        for n in nodes {
            ports[node_name(n)] = candidates
                .next()
                .ok_or("Нет свободных портов для клиента")?
                .into();
        }
        db["sidecars"][client] = json!({"hash":key,"ports":ports})
    }
    Ok(())
}
fn port(db: &Value, n: &Value) -> Checked<u16> {
    let low = match engine(n) {
        SB => 21000,
        XR => 23000,
        _ => return Err(BAD),
    };
    let num = db["sidecars"][engine(n)]["ports"][node_name(n)]
        .as_u64()
        .ok_or(BAD)?;
    if !(low..low + 2000).contains(&num) {
        return Err(BAD);
    }
    Ok(num as u16)
}
pub(super) fn payload(db: &Value, n: &Value) -> Checked<Value> {
    if engine(n) == MI {
        let mut p = n["proxy"].clone();
        if matches!(s(&p["type"]), "http" | "socks5")
            && s(&p["sni"]).is_empty()
            && !s(&p["servername"]).is_empty()
        {
            p["sni"] = p.as_object_mut().unwrap().remove("servername").unwrap();
        }
        if p["type"] == "tailscale" {
            // The core uses one shared default otherwise.
            let id = format!("{:x}", Sha256::digest(node_name(n)));
            p["state-dir"] = format!("tailscale/{}", &id[..16]).into();
        }
        return Ok(p);
    }
    let port = port(db, n)?;
    Ok(json!({"type":"socks5","server":"127.0.0.1","port":port,"udp":true,"name":node_name(n)}))
}

fn wg_dns(cfg: &mut Value, tag: &str, p: &Value) -> Checked<()> {
    let family = match (p["ip"].is_string(), p["ipv6"].is_string()) {
        (true, true) => "prefer_ipv4",
        (true, false) => "ipv4_only",
        _ => "ipv6_only",
    };
    let mut resolve = json!({"inbound":[tag],"action":"resolve","strategy":family});
    if p["remote-dns-resolve"] == true {
        for (i, d) in list(&p["dns"]).iter().enumerate() {
            let dest = format!("{tag}-dns-{i}");
            push(
                &mut cfg["dns"]["servers"],
                json!({"type":"udp","tag":dest,"server":d,"detour":tag}),
            )?;
            if list(&p["dns"]).len() == 1 {
                resolve["server"] = dest.into()
            } else if i + 1 == list(&p["dns"]).len() {
                push(
                    &mut cfg["dns"]["rules"],
                    json!({"inbound":[tag],"action":"route","server":dest}),
                )?;
            } else {
                push(
                    &mut cfg["dns"]["rules"],
                    json!({"inbound":[tag],"action":"evaluate","server":dest}),
                )?;
                push(
                    &mut cfg["dns"]["rules"],
                    json!({"inbound":[tag],"match_response":true,"response_rcode":"NOERROR","action":"respond"}),
                )?;
            }
        }
    }
    push(&mut cfg["route"]["rules"], resolve)
}
fn configuration(db: &Value, client: &str) -> Checked<Value> {
    let sb = client == SB;
    let mut cfg = if sb {
        json!({"log":{"disabled":true},"dns":{"servers":[{"type":"local","tag":"panel-local"}]},"route":{"default_domain_resolver":"panel-local","rules":[]},"inbounds":[],"outbounds":[]})
    } else {
        json!({"log":{"loglevel":"none"},"routing":{"rules":[]},"inbounds":[],"outbounds":[]})
    };
    let mut used = BTreeSet::new();
    for n in selected(db, client) {
        let key = node_name(n);
        let tag = format!("panel-{}", &format!("{:x}", Sha256::digest(key))[..16]);
        let proxy = &n["proxy"];
        let port = port(db, n)?;
        if !used.insert(port) {
            return Err(BAD);
        }
        let mut out = convert(proxy, client)?;
        out["tag"] = tag.clone().into();
        let endpoint = sb && out["type"] == "wireguard";
        push(
            &mut cfg[if endpoint { "endpoints" } else { "outbounds" }],
            out,
        )?;
        if sb {
            push(
                &mut cfg["inbounds"],
                json!({"type":"mixed","tag":tag,"listen":"127.0.0.1","listen_port":port}),
            )?;
            if endpoint {
                wg_dns(&mut cfg, &tag, proxy)?
            }
            push(
                &mut cfg["route"]["rules"],
                json!({"inbound":[tag],"action":"route","outbound":tag}),
            )?;
        } else {
            push(
                &mut cfg["inbounds"],
                json!({"protocol":"socks","tag":tag,"listen":"127.0.0.1","port":port,"settings":{"udp":true}}),
            )?;
            push(
                &mut cfg["routing"]["rules"],
                json!({"type":"field","inboundTag":[tag],"outboundTag":tag}),
            )?;
        }
    }
    Ok(cfg)
}

struct Runtime {
    cfg: Value,
    child: Child,
}
impl Drop for Runtime {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
impl Runtime {
    fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
    fn spawn(client: &str, cfg: Value) -> Checked<Self> {
        Self::spawn_at(client, cfg, None)
    }
    fn spawn_at(client: &str, cfg: Value, sandbox: Option<&std::path::Path>) -> Checked<Self> {
        let exe = binary(client)?;
        // Also check pre-existing sidecars before launching them on Linux.
        #[cfg(target_os = "linux")]
        crate::components::check_elf(std::path::Path::new(exe))?;
        let mut ports = BTreeSet::new();
        for inbound in list(&cfg["inbounds"]) {
            let port = inbound[if client == SB { "listen_port" } else { "port" }]
                .as_u64()
                .ok_or(BAD)? as u16;
            if !ports.insert(port) || !free(port) {
                return Err("Порт дополнительного клиента уже занят");
            }
        }
        let path = if let Some(dir) = sandbox {
            dir.join(format!("{client}.json")).to_str().ok_or(START)?.to_owned()
        } else {
            format!("/run/uvpnc-{client}-{}.json", fresh()?)
        };
        crate::native::save(&path, &cfg)?;
        let result = (|| {
            let mut command = Command::new(exe);
            if let Some(dir) = sandbox {
                command.current_dir(dir).env_clear().env("HOME",dir).env("TMPDIR",dir)
                    .env("GOMAXPROCS","1").env("GOMEMLIMIT","48MiB");
                crate::native::temporary_child(&mut command);
            }
            let child = command.args(["run", if client == SB { "-c" } else { "-config" }, &path])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| START)?;
            let mut candidate = Self { cfg, child };
            let deadline = Instant::now() + Duration::from_secs(12);
            while Instant::now() < deadline {
                if !candidate.running() {
                    return Err(START);
                }
                ports.retain(|p| {
                    TcpStream::connect_timeout(
                        &([127, 0, 0, 1], *p).into(),
                        Duration::from_millis(100),
                    )
                    .is_err()
                });
                if ports.is_empty() && candidate.running() {
                    return Ok(candidate);
                }
                thread::sleep(Duration::from_millis(75));
            }
            Err(START)
        })();
        let _ = fs::remove_file(path);
        result
    }
}
type Engines = BTreeMap<&'static str, Runtime>;
// Never adopt or replace a live runtime. Reassign only the requested
// nodes to free loopback ports and keep them alive for one probe batch.
pub(super) struct ProbeRuntimes { _children: Engines }
pub(super) fn temporary(nodes: Vec<Value>, dir: &std::path::Path) -> Checked<(Value, ProbeRuntimes)> {
    let mut db = json!({"nodes":nodes});
    assign(&mut db)?;
    let mut engines = Engines::new();
    for key in [SB, XR] {
        if !selected(&db, key).is_empty() {
            engines.insert(key, Runtime::spawn_at(key, configuration(&db, key)?, Some(dir))?);
        }
    }
    Ok((db, ProbeRuntimes { _children: engines }))
}
static LIVE: Mutex<Engines> = Mutex::new(BTreeMap::new());
pub struct Stage {
    retained: BTreeSet<&'static str>,
    candidates: Engines,
}
impl Stage {
    pub fn commit(self) {
        let mut active = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|engine, _| self.retained.contains(engine));
        active.extend(self.candidates)
    }
}
// The caller serializes prepare/reload via native::CHANGE. Until commit()
// the active map is untouched. Dropping this value rolls back candidates.
pub fn stage(state: &Value) -> Checked<Stage> {
    let db = &state["modules"]["vpn"];
    let mut stage = Stage {
        retained: BTreeSet::new(),
        candidates: Engines::new(),
    };
    let mut live = LIVE.lock().map_err(|_| START)?;
    for key in [SB, XR] {
        if selected(db, key).is_empty() {
            continue;
        }
        let cfg = configuration(db, key)?;
        if live
            .get_mut(key)
            .is_some_and(|p| p.cfg == cfg && p.running())
        {
            stage.retained.insert(key);
        } else {
            stage.candidates.insert(key, Runtime::spawn(key, cfg)?);
        }
    }
    Ok(stage)
}
/// Validate an installer-selected binary with a private copy of the running
/// client's exact configuration. Check mode never opens the configured ports.
pub fn check_client(engine: &str, path: &str) -> Checked<()> {
    if !matches!(engine, SB | XR) {
        return Err(BAD);
    }
    let cfg = {
        let live = LIVE.lock().map_err(|_| START)?;
        let Some(p) = live.get(engine) else {
            return Ok(());
        };
        p.cfg.clone()
    };
    let file = format!("/run/uvpnc-{engine}-{}.json", fresh()?);
    crate::native::save(&file, &cfg)?;
    let result = (|| {
        let mut cmd = Command::new(path);
        if engine == SB {
            cmd.args(["check", "-c", &file]);
        } else {
            cmd.args(["run", "-test", "-config", &file]);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| START)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        let err = "Новая версия клиента не приняла текущую конфигурацию";
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => return if status.success() { Ok(()) } else { Err(err) },
                Ok(None) => thread::sleep(Duration::from_millis(75)),
                Err(_) => break,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(err)
    })();
    let _ = fs::remove_file(file);
    result
}
/// Reuse the same ports on package upgrades. On a failed start the dead
/// entry retains its configuration, ready for restart after package rollback.
pub fn restart(engine: &str) -> Checked<()> {
    if !matches!(engine, SB | XR) {
        return Err(BAD);
    }
    let mut live = LIVE.lock().map_err(|_| START)?;
    let Some(p) = live.get_mut(engine) else {
        return Ok(());
    };
    if p.running() {
        p.child.kill().map_err(|_| START)?;
        p.child.wait().map_err(|_| START)?;
    }
    *p = Runtime::spawn(engine, p.cfg.clone())?;
    Ok(())
}
/// Hold LIVE throughout the critical section, including rollback. Otherwise
/// the background monitor could reopen the old binary just before unlink.
pub(crate) fn replace_client(
    engine: &str,
    install: impl FnOnce() -> Checked<()>,
    commit: impl FnOnce() -> Checked<()>,
    restore: impl FnOnce() -> Checked<()>,
) -> Checked<()> {
    if !matches!(engine, SB | XR) { return Err(BAD); }
    let mut live=LIVE.lock().map_err(|_|START)?;
    let mut runtime=live.get_mut(engine);
    let stop = |p:&mut Runtime| -> Checked<()> {
        if p.running() {
            p.child.kill().map_err(|_|START)?;
            p.child.wait().map_err(|_|START)?;
        }
        Ok(())
    };
    if let Some(p)=runtime.as_deref_mut(){stop(p)?;}
    let changed=(||{
        install()?;
        if let Some(p)=runtime.as_deref_mut(){*p=Runtime::spawn(engine,p.cfg.clone())?;}
        commit()
    })();
    if let Err(e)=changed {
        if let Some(p)=runtime.as_deref_mut(){stop(p)?;}
        restore()?;
        if let Some(p)=runtime { *p=Runtime::spawn(engine,p.cfg.clone()).map_err(|_|crate::storage::low::RESTORE)?; }
        return Err(e);
    }
    Ok(())
}

pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        thread::spawn(|| loop {
            thread::sleep(Duration::from_secs(10));
            let mut live = LIVE.lock().unwrap_or_else(|e| e.into_inner());
            for (key, process) in live.iter_mut() {
                if !process.running() {
                    if let Ok(replacement) = Runtime::spawn(key, process.cfg.clone()) {
                        *process = replacement
                    }
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const USER: &str = "12345678-1234-1234-1234-123456789abc";
    fn native(kind: &str) -> Value {
        json!({"type":kind,"name":"node","server":"example.test","port":443,"udp":true})
    }
    #[test]
    fn encrypted_vless_xray_preserves_the_exact_scheme() {
        let mut p = native("vless");
        p["uuid"] = USER.into();
        let scheme = "mlkem768x25519plus.native.0rtt.synthetic";
        p["encryption"] = scheme.into();
        let xr = convert(&p, XR).unwrap();
        assert_eq!(xr["settings"]["vnext"][0]["users"][0]["encryption"], scheme);
        assert!(convert(&p, SB).is_err());
        let meta = compatibility(&json!({"nodes":[{"proxy":p}]}), &json!({})).unwrap();
        assert!(!meta.to_string().contains(scheme));
        p["encryption"] = Value::Null;
        assert_eq!(
            convert(&p, XR).unwrap()["settings"]["vnext"][0]["users"][0]["encryption"],
            "none"
        );
        p["encryption"] = json!({"method":"not-valid"});
        assert!(convert(&p, XR).is_err());
    }
    #[test]
    fn reality_selection_is_lossless() {
        let mut p = native("vless");
        p["uuid"] = USER.into();
        p["tls"] = true.into();
        p["client-fingerprint"] = "randomized".into();
        p["reality-opts"] = json!({"public-key":"test","short-id":"aa","spider-x":"/probe","support-x25519mlkem768":true});
        let sb = convert(&p, SB).unwrap();
        assert_eq!(
            sb["tls"]["reality"],
            json!({"enabled":true,"public_key":"test","short_id":"aa"})
        );
        let xr = convert(&p, XR).unwrap();
        assert_eq!(
            xr["streamSettings"]["realitySettings"]["fingerprint"],
            "firefox"
        );
        assert_eq!(xr["streamSettings"]["realitySettings"]["spiderX"], "/probe");
        assert_eq!(p["client-fingerprint"], "randomized");
        p["network"] = "xhttp".into();
        p["xhttp-opts"] = json!({"path":"/test","mode":"auto"});
        assert!(convert(&p, SB).is_err());
        assert_eq!(
            convert(&p, XR).unwrap()["streamSettings"]["xhttpSettings"]["path"],
            "/test"
        )
    }
    #[test]
    fn testarm_hysteria_tuic_vmess() {
        let mut hy = native("hysteria2");
        hy["password"] = "SECRET".into();
        hy["obfs"] = "salamander".into();
        hy["obfs-password"] = "MASK".into();
        let xr = convert(&hy, XR).unwrap();
        assert_eq!(xr["streamSettings"]["hysteriaSettings"]["auth"], "SECRET");
        assert_eq!(
            xr["streamSettings"]["finalmask"]["udp"][0]["settings"]["password"],
            "MASK"
        );
        assert_eq!(convert(&hy, SB).unwrap()["obfs"]["password"], "MASK");
        let mut tuic = native("tuic");
        tuic["uuid"] = USER.into();
        tuic["password"] = "auth".into();
        tuic["heartbeat-interval"] = 500.into();
        assert_eq!(convert(&tuic, SB).unwrap()["heartbeat"], "500ms");
        assert!(convert(&tuic, XR).is_err());
        let mut vm = native("vmess");
        vm["uuid"] = USER.into();
        vm["cipher"] = "auto".into();
        assert_eq!(convert(&vm, SB).unwrap()["security"], "aes-128-gcm");
        vm["cipher"] = "chacha20-poly1305".into();
        assert_eq!(convert(&vm, SB).unwrap()["security"], "chacha20-poly1305");
    }
    #[test]
    fn userspace_wireguard_with_remote_dns() {
        let mut p = native("wireguard");
        p["ip"] = "192.0.2.2".into();
        p["private-key"] = STANDARD.encode([1; 32]).into();
        p["public-key"] = STANDARD.encode([2; 32]).into();
        p["allowed-ips"] = json!(["0.0.0.0/0"]);
        p["remote-dns-resolve"] = true.into();
        p["dns"] = json!(["1.1.1.1"]);
        let db = json!({"nodes":[{"client":SB,"proxy":p}],"sidecars":{"sing-box":{"ports":{"node":21001}}}});
        assert_eq!(
            payload(&db, &db["nodes"][0]).unwrap(),
            json!({"type":"socks5","server":"127.0.0.1","port":21001,"name":"node","udp":true})
        );
        let sb = configuration(&db, SB).unwrap();
        assert_eq!(sb["inbounds"][0]["listen"], "127.0.0.1");
        assert_eq!(sb["endpoints"][0]["system"], false);
        assert_eq!(sb["route"]["rules"][0]["action"], "resolve");
        assert_eq!(sb["dns"]["servers"][1]["detour"], sb["endpoints"][0]["tag"]);
        let xr = convert(&p, XR).unwrap();
        assert_eq!(xr["settings"]["noKernelTun"], true);
        assert_eq!(xr["settings"]["remoteDNS"][0], "1.1.1.1");
        p["amnezia-wg-option"] = json!({"version":3});
        for e in [SB, XR] {
            assert!(convert(&p, e).is_err())
        }
    }
    #[test]
    fn no_port_reuse_or_loopback_escape() {
        let p = native("http");
        let mut db =
            json!({"nodes":[{"client":XR,"proxy":p}],"sidecars":{"xray":{"ports":{"node":23000}}}});
        let cfg = configuration(&db, XR).unwrap();
        assert_eq!(cfg["inbounds"][0]["listen"], "127.0.0.1");
        assert_eq!(
            cfg["routing"]["rules"][0]["outboundTag"],
            cfg["outbounds"][0]["tag"]
        );
        db["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"client":XR,"proxy":p}));
        assert!(configuration(&db, XR).is_err());
        db["sidecars"]["xray"]["ports"]["node"] = 9090.into();
        assert!(payload(&db, &db["nodes"][0]).is_err());
    }
}
