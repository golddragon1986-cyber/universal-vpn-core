//! Import only proxy definitions. Do not copy rules, scripts, tunnels or
//! provider URLs from remotely supplied documents into the active config.
use super::{s, Checked, LIMIT};
use base64::{
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use serde_json::{json, Value};
use std::net::IpAddr;
use url::Url;

const BAD: &str = "Некорректное соединение или неподдерживаемые параметры";
const MAX: usize = 200;

pub(super) fn decode(src: &str) -> Checked<String> {
    let v: String = src.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
        .iter()
        .find_map(|e| e.decode(&v).ok())
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or(BAD)
}

fn unquote(src: &str) -> Checked<String> {
    // application/x-www-form-urlencoded would convert '+' in keys to spaces.
    let mut bytes = src.bytes();
    let mut out = Vec::new();
    while let Some(c) = bytes.next() {
        if c != b'%' {
            out.push(c);
            continue;
        }
        let mut digit = || {
            bytes
                .next()
                .and_then(|c| (c as char).to_digit(16))
                .ok_or(BAD)
        };
        out.push((digit()? * 16 + digit()?) as u8);
    }
    String::from_utf8(out).map_err(|_| BAD)
}
fn number(v: &Value) -> Checked<u64> {
    v.as_u64().or_else(|| s(v).parse().ok()).ok_or(BAD)
}
fn flag(v: &Value) -> Checked<bool> {
    match v.as_bool() {
        Some(b) => Ok(b),
        None => match s(v).to_ascii_lowercase().as_str() {
            "1" | "true" => Ok(true),
            "0" | "false" => Ok(false),
            _ => Err(BAD),
        },
    }
}
fn put(to: &mut Value, key: &str, v: &Value) {
    if !v.is_null() && v != "" {
        to[key] = v.clone()
    }
}
fn csv(v: &Value) -> Value {
    if v.is_array() {
        return v.clone();
    }
    Value::Array(
        s(v).split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(Value::from)
            .collect(),
    )
}
pub(super) fn compatible_uuid(v: &Value) -> bool {
    let id = s(v).replace('-', "");
    id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) && id.bytes().any(|c| c != b'0')
}
fn wgkey(v: &Value) -> bool {
    STANDARD.decode(s(v)).is_ok_and(|b| b.len() == 32)
}

fn safe_tree(v: &Value, depth: usize) -> bool {
    if depth > 20 {
        return false;
    }
    match v {
        Value::Array(a) => a.len() < 1024 && a.iter().all(|v| safe_tree(v, depth + 1)),
        Value::Object(o) => {
            o.len() <= 256
                && o.iter().all(
                    |(k, v)| match k.to_ascii_lowercase().replace('_', "-").as_str() {
                        "certificate" | "ca" | "ca-file" | "cert-file" | "private-key-file"
                        | "key-file" | "dialer-proxy" | "interface-name" | "routing-mark"
                        | "state-dir" | "planet" | "listeners" | "mapped-listeners"
                        | "privatekey" | "statedir" | "mappedlisteners" | "provider" | "script"
                        | "command" | "__proto__" | "prototype" | "constructor" => false,
                        "private-key" => {
                            depth == 0
                                && o.get("type").is_some_and(|v| v == "wireguard")
                                && wgkey(v)
                        }
                        _ => safe_tree(v, depth + 1),
                    },
                )
        }
        Value::String(t) => t.len() <= 8192 && !t.contains(['\0', '\r', '\n']),
        _ => true,
    }
}
fn keyed(p: &Value) -> Checked<Value> {
    let mut other = p.clone();
    if let Some(value) = other.as_object_mut().ok_or(BAD)?.remove("private-key") {
        let key = value.as_str().ok_or(BAD)?;
        if p["type"] == "ssh" {
            // Mihomo interprets a non-PEM SSH key as a filesystem path.
            if key.len() > 32768
                || ![
                    "OPENSSH PRIVATE KEY",
                    "RSA PRIVATE KEY",
                    "EC PRIVATE KEY",
                    "PRIVATE KEY",
                    "ENCRYPTED PRIVATE KEY",
                ]
                .iter()
                .any(|kind| {
                    key.trim().starts_with(&format!("-----BEGIN {kind}-----"))
                        && key.trim().ends_with(&format!("-----END {kind}-----"))
                })
            {
                return Err("Для SSH укажите приватный ключ целиком, без ссылки на файл");
            }
        } else {
            for raw in [key, s(&p["public-key"])] {
                if raw.len() > 4096
                    || !STANDARD
                        .decode(raw)
                        .is_ok_and(|der| der.len() > 48 && der[0] == 0x30)
                {
                    return Err(BAD);
                }
            }
        }
    }
    Ok(other)
}
fn overlay(mut p: Value) -> Checked<Value> {
    let name = if p["name"].is_null() {
        s(&p["type"])
    } else {
        s(&p["name"])
    };
    super::label(name)?;
    if name.contains(['/', '\\']) || matches!(name, "." | "..") {
        return Err(BAD);
    }
    p["name"] = name.into();
    match s(&p["type"]) {
        "tailscale" => {
            if s(&p["auth-key"]).is_empty() {
                return Err("Укажите ключ авторизации Tailscale");
            }
            if !p["control-url"].is_null() {
                super::validate_url(s(&p["control-url"]))?;
            }
        }
        "zerotier" => {
            let network = s(&p["network"]);
            if network.len() != 16
                || !network.bytes().all(|c| c.is_ascii_hexdigit())
                || network == "0000000000000000"
            {
                return Err(BAD);
            }
        }
        "easytier" => {
            if s(&p["network-name"]).is_empty()
                || p["enable-exit-node"] == true
                || p["no-listener"] == false
                || !p["proxy-networks"].is_null()
                || !p["peers"].as_array().is_some_and(|peers| {
                    !peers.is_empty()
                        && peers.iter().all(|entry| {
                            Url::parse(s(entry)).is_ok_and(|url| {
                                url.host().is_some()
                                    && matches!(
                                        url.scheme(),
                                        "tcp" | "udp" | "quic" | "ws" | "wss" | "wg"
                                    )
                                    && url.username().is_empty()
                                    && url.password().is_none()
                            })
                        })
                })
            {
                return Err(
                    "Для EasyTier нужны имя сети и адреса узлов. Поддерживается режим клиента.",
                );
            }
            p["no-listener"] = true.into();
        }
        _ => return Err(BAD),
    }
    Ok(p)
}
fn endpoint(p: &mut Value, wireguard_peer: bool) -> Checked<()> {
    let kind = if wireguard_peer {
        "wireguard"
    } else {
        s(&p["type"])
    };
    let range = match kind {
        "mieru" => s(&p["port-range"]),
        "hysteria" | "hysteria2" => s(&p["ports"]),
        _ => "",
    };
    if !range.is_empty() {
        if kind == "mieru" && !p["port"].is_null() {
            return Err("Для Mieru задайте либо port, либо port-range");
        }
        let port = |x: &str| {
            x.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| x.parse::<u16>().ok())
                .flatten()
                .filter(|n| *n != 0)
        };
        let mut total = 0u32;
        for (index, item) in range.split([',', '/']).enumerate() {
            let (a, b) = item.split_once('-').unwrap_or((item, item));
            let Some((lo, hi)) = port(a).zip(port(b)) else {
                return Err("Проверьте диапазон портов от 1 до 65535");
            };
            if lo > hi
                || index >= 28
                || kind == "mieru" && (index != 0 || !item.contains('-'))
                || kind == "hysteria" && range.contains('/')
            {
                return Err("Неверный диапазон портов");
            }
            total += u32::from(hi - lo) + 1;
            if total > 65535 {
                return Err("Слишком много портов");
            }
        }
    }
    if range.is_empty() || !p["port"].is_null() {
        let port = number(&p["port"])?;
        if !(1..=65535).contains(&port) {
            return Err("Порт должен быть от 1 до 65535");
        }
        p["port"] = port.into();
    }
    let host = s(&p["server"]).trim_matches(['[', ']']);
    if host.is_empty()
        || host.len() > 253
        || host
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "/@?#,\\".contains(c))
        || host.parse::<IpAddr>().is_ok_and(|a| a.is_unspecified())
        || (host.contains(':') && host.parse::<IpAddr>().is_err())
    {
        return Err("Неверный адрес VPN-сервера");
    }
    p["server"] = host.to_string().into();
    Ok(())
}

pub(super) fn wg_networks(raw: &Value) -> Checked<Vec<String>> {
    const PREFIX: &str = "Проверьте сети AllowedIPs в файле WireGuard";
    let rows = raw
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 4096)
        .ok_or(PREFIX)?;
    let mut seen = std::collections::BTreeSet::new();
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

// In the full Mihomo form the endpoint and keys live in each peer.
// Keep the list intact: flattening it changes AllowedIPs semantics.
fn wg_peers(p: &mut Value) -> Checked<()> {
    const PEER: &str = "Проверьте адрес, порт и ключи каждого пира WireGuard";
    const KEEP: &str = "Для пиров WireGuard укажите общий persistent-keepalive от 0 до 65535";
    let interval = |v: &Value| number(v).ok().filter(|n| *n <= 65535).ok_or(KEEP);
    let mut keep = p.get("persistent-keepalive").map(interval).transpose()?;
    let peers = p["peers"].as_array_mut().filter(|v| !v.is_empty()).ok_or(PEER)?;
    let mut assigned = std::collections::BTreeSet::new();
    for peer in peers {
        endpoint(peer, true).map_err(|_| PEER)?;
        if !wgkey(&peer["public-key"])
            || peer.get("pre-shared-key").is_some_and(|k| k != "" && !wgkey(k))
        {
            return Err(PEER);
        }
        let valid_reserved = match &peer["reserved"] {
            Value::Null => true,
            Value::String(v) => STANDARD.decode(v).is_ok_and(|b| b.len() == 3),
            Value::Array(a) => a.len() == 3 && a.iter().all(|n| n.as_u64().is_some_and(|i| i <= 255)),
            _ => false,
        };
        if !valid_reserved {
            return Err("Поле reserved пира WireGuard должно содержать три байта");
        }
        let routes = wg_networks(&peer["allowed-ips"])?;
        for route in &routes {
            if !assigned.insert(route.clone()) {
                return Err("Одинаковые сети AllowedIPs указаны у разных пиров WireGuard");
            }
        }
        peer["allowed-ips"] = routes.into();
        // Mihomo 1.19.36 has only one keepalive interval for all peers.
        if let Some(value) = peer.as_object_mut().ok_or(PEER)?.remove("persistent-keepalive") {
            let secs = interval(&value)?;
            if keep.is_some_and(|prior| prior != secs) {
                return Err(KEEP);
            }
            keep = Some(secs);
        }
    }
    if let Some(secs) = keep {
        p["persistent-keepalive"] = secs.into();
    }
    Ok(())
}

pub(super) fn check(mut p: Value) -> Checked<Value> {
    if !p.is_object() || p.to_string().len() > 65536 {
        return Err(BAD);
    }
    let rest;
    let fields = match s(&p["type"]) {
        "openvpn" => {
            rest = super::openvpn::validate(&p)?;
            &rest
        }
        "ssh" | "masque" => {
            rest = keyed(&p)?;
            &rest
        }
        _ => &p,
    };
    if !safe_tree(fields, 0) {
        return Err(
            "Импорт отклонён. Проверьте ссылки на файлы, системные параметры и вложенные поля",
        );
    }
    if matches!(s(&p["type"]), "direct" | "reject" | "dns" | "rematch") {
        return Err(
            "Служебное направление нельзя добавить в пул VPN. Настройте маршрут или DNS в сценарии",
        );
    }
    if matches!(s(&p["type"]), "tailscale" | "zerotier" | "easytier") {
        return overlay(p);
    }
    if matches!(s(&p["type"]), "http" | "socks5") {
        // Prior versions of the form wrote servername for HTTP and SOCKS.
        if let Some(alias) = p.as_object_mut().unwrap().remove("servername") {
            if s(&p["sni"]).is_empty() && !s(&alias).is_empty() {
                p["sni"] = alias;
            }
        }
        if p["type"] == "http" {
            if !p["alpn"].is_null()
                && !p["alpn"]
                    .as_array()
                    .is_some_and(|a| a.iter().all(|v| v == "http/1.1"))
            {
                return Err("HTTP CONNECT поддерживает только ALPN http/1.1");
            }
            p.as_object_mut().unwrap().remove("udp");
        }
    }
    if p["type"] == "hysteria" && p.get("disable_mtu_discovery").is_some() {
        let alias = p
            .as_object_mut()
            .unwrap()
            .remove("disable_mtu_discovery")
            .unwrap();
        if p["disable-mtu-discovery"].is_null() {
            p["disable-mtu-discovery"] = alias;
        }
    }
    let full_wg = p["type"] == "wireguard" && p.get("peers").is_some();
    if full_wg {
        wg_peers(&mut p)?;
    } else {
        endpoint(&mut p, false)?;
    }
    let need = |key: &str| !s(&p[key]).is_empty();
    let kind = s(&p["type"]);
    let net = s(&p["network"]);
    let valid = match kind {
        "vless" | "vmess" | "trojan" => {
            let auth = if kind == "trojan" {
                need("password")
            } else {
                // Mihomo UUIDMap also accepts a non-empty user ID (VMess and VLESS only).
                let id = s(&p["uuid"]);
                compatible_uuid(&p["uuid"])
                    || (!id.trim().is_empty()
                        && id.len() <= 256
                        && !id.bytes().all(|b| matches!(b, b'0' | b'-')))
            };
            let transport = match net {
                "" | "tcp" | "ws" | "grpc" => true,
                "h2" | "http" => kind != "trojan",
                "mkcp" | "kcp" | "mekya" => kind == "vmess",
                "xhttp" => {
                    kind == "vless"
                        && matches!(
                            s(&p["xhttp-opts"]["mode"]),
                            "" | "auto" | "stream-up" | "stream-one" | "packet-up"
                        )
                }
                _ => false,
            };
            let ro = &p["reality-opts"];
            auth && transport
                && (ro.is_null()
                    || ((kind == "trojan" || p["tls"] == true) && !s(&ro["public-key"]).is_empty()))
        }
        "ss" | "ssr" => {
            if s(&p["cipher"]).starts_with("2022-") {
                let len = match s(&p["cipher"]) {
                    "2022-blake3-aes-128-gcm" => 16,
                    "2022-blake3-aes-256-gcm" | "2022-blake3-chacha20-poly1305" => 32,
                    _ => return Err(BAD),
                };
                if !s(&p["password"])
                    .split(':')
                    .all(|k| STANDARD.decode(k).is_ok_and(|b| b.len() == len))
                {
                    return Err("Неверный размер ключа Shadowsocks 2022");
                }
            }
            need("cipher") && need("password")
        }
        "wireguard" => {
            wgkey(&p["private-key"])
                && (full_wg || wgkey(&p["public-key"]))
                && (need("ip") || need("ipv6"))
                && (full_wg || !need("pre-shared-key") || wgkey(&p["pre-shared-key"]))
        }
        "tuic" => {
            if need("token") && (need("uuid") || need("password")) {
                return Err("Для TUIC выберите token для v4 либо UUID и пароль для v5");
            }
            if need("uuid") && !compatible_uuid(&p["uuid"]) {
                return Err("Проверьте UUID для TUIC v5");
            }
            need("token") || compatible_uuid(&p["uuid"]) && need("password")
        }
        "hysteria2" => {
            let (lo, hi) = (&p["obfs-min-packet-size"], &p["obfs-max-packet-size"]);
            if !lo.is_null() || !hi.is_null() {
                let size = |v: &Value| if v.is_null() { Ok(0) } else { number(v) };
                let (lo, hi) = (size(lo)?, size(hi)?);
                if p["obfs"] != "gecko" || lo > 65535 || hi > 65535 || hi != 0 && lo > hi {
                    return Err("Проверьте размеры пакетов Gecko и их порядок");
                }
            }
            need("password")
                && match s(&p["obfs"]) {
                    "" => !need("obfs-password"),
                    "salamander" | "gecko" => need("obfs-password"),
                    _ => false,
                }
        }
        "anytls" => {
            if !p["reality-opts"].is_null() {
                return Err("AnyTLS не поддерживает REALITY");
            }
            need("password")
        }
        "mieru" => {
            need("username") && need("password") && matches!(s(&p["transport"]), "TCP" | "UDP")
        }
        "snell" => {
            if number(&p["version"]) == Ok(6) && !(12..=255).contains(&s(&p["psk"]).len()) {
                return Err("Для Snell v6 длина PSK должна быть от 12 до 255 байт");
            }
            need("psk")
        }
        "ssh" => {
            if need("private-key-passphrase") && !need("private-key") {
                return Err("Пароль ключа SSH указан без самого ключа");
            }
            need("username") && (need("password") || need("private-key"))
        }
        "shadowquic" => {
            if !need("username") {
                return Err("Для ShadowQUIC укажите имя пользователя");
            }
            need("password")
        }
        "sudoku" => {
            let legacy = p.get("padding-min").is_some() || p.get("padding-max").is_some();
            if legacy {
                let pct = |v: &Value| if v.is_null() { Ok(0) } else { number(v) };
                let (min, max) = (pct(&p["padding-min"])?, pct(&p["padding-max"])?);
                if min > max || max > 100 || need("server-key") || p.get("padding-rate").is_some() {
                    return Err("Проверьте диапазон padding-min/max для Sudoku v1 или задайте только padding-rate");
                }
            }
            if p.get("padding-rate")
                .is_some_and(|v| !v.as_f64().is_some_and(|r| (0.0..=1.0).contains(&r)))
            {
                return Err("Значение padding-rate должно быть от 0 до 1");
            }
            need("key")
        }
        "masque" => {
            need("private-key")
                && need("public-key")
                && (need("ip") || need("ipv6") || net == "h3-l4proxy")
        }
        "naive" => {
            if p["udp"] == true && p["udp-over-tcp"] != true {
                return Err("Для UDP в Naive включите udp-over-tcp");
            }
            matches!(s(&p["protocol"]), "" | "https" | "quic" | "http")
                && (p["udp-over-tcp-version"].is_null()
                    || matches!(number(&p["udp-over-tcp-version"]), Ok(1 | 2)))
        }
        "trusttunnel" => {
            if (number(&p["max-connections"]).unwrap_or(0) > 0
                || number(&p["min-streams"]).unwrap_or(0) > 0)
                && number(&p["max-streams"]).unwrap_or(0) > 0
            {
                return Err("Для TrustTunnel нельзя совмещать max-streams с max-connections или min-streams");
            }
            true
        }
        "gost-relay" => true,
        "socks5" | "http" | "hysteria" | "openvpn" => true,
        _ => false,
    };
    if !valid {
        return Err(BAD);
    }
    if p["name"].is_null() {
        p["name"] = if full_wg { "wireguard".into() } else { p["server"].clone() }
    }
    if s(&p["name"]).trim().is_empty() || s(&p["name"]).chars().count() > 220 {
        return Err(BAD);
    }
    Ok(p)
}

fn transport(p: &mut Value, q: &Value) -> Checked<()> {
    let net = s(&q["type"]).to_ascii_lowercase();
    let net = match net.as_str() {
        "" | "raw" => "tcp",
        "websocket" => "ws",
        "http-upgrade" => "httpupgrade",
        "splithttp" => "xhttp",
        v => v,
    };
    let net = match s(&q["headerType"]) {
        "" | "none" => net,
        "http" if net == "tcp" => "http",
        _ => return Err(BAD),
    };
    let path = if s(&q["path"]).is_empty() {
        json!("/")
    } else {
        q["path"].clone()
    };
    let host = &q["host"];
    p["network"] = net.into();
    let allowed = match net {
        "tcp" => Vec::new(),
        "ws" | "httpupgrade" => {
            p["network"] = "ws".into();
            let mut opts = json!({"path":path});
            if !s(host).is_empty() {
                opts["headers"] = json!({"Host":host})
            }
            if net == "httpupgrade" {
                opts["v2ray-http-upgrade"] = true.into()
            }
            if !q["ed"].is_null() {
                opts["max-early-data"] = number(&q["ed"])?.into()
            }
            put(&mut opts, "early-data-header-name", &q["eh"]);
            p["ws-opts"] = opts;
            vec!["path", "host", "ed", "eh"]
        }
        "grpc" => {
            if !matches!(s(&q["mode"]), "" | "single" | "gun") {
                return Err(BAD);
            }
            p["grpc-opts"] = json!({"grpc-service-name":s(&q["serviceName"])});
            vec!["serviceName", "mode"]
        }
        "http" | "h2" => {
            if net == "http" {
                p["http-opts"] = json!({"path":csv(&path)});
                if !s(host).is_empty() {
                    p["http-opts"]["headers"] = json!({"Host":csv(host)})
                }
            } else {
                p["h2-opts"] = json!({"path":path});
                if !s(host).is_empty() {
                    p["h2-opts"]["host"] = csv(host)
                }
            }
            vec!["path", "host"]
        }
        "xhttp" => {
            let mut opts = json!({"path":path,"mode":"auto"});
            put(&mut opts, "host", host);
            put(&mut opts, "mode", &q["mode"]);
            put(&mut opts, "x-padding-bytes", &q["x_padding_bytes"]);
            if !q["extra"].is_null() {
                let extra: Value = serde_json::from_str(s(&q["extra"])).map_err(|_| BAD)?;
                for (key, v) in extra.as_object().ok_or(BAD)? {
                    if !matches!(
                        key.as_str(),
                        "headers"
                            | "mode"
                            | "xPaddingBytes"
                            | "xPaddingKey"
                            | "xPaddingHeader"
                            | "xPaddingPlacement"
                            | "xPaddingMethod"
                            | "uplinkHTTPMethod"
                            | "sessionPlacement"
                            | "sessionKey"
                            | "sessionTable"
                            | "sessionLength"
                            | "sessionIDPlacement"
                            | "sessionIDKey"
                            | "sessionIDTable"
                            | "sessionIDLength"
                            | "seqPlacement"
                            | "seqKey"
                            | "uplinkDataPlacement"
                            | "uplinkDataKey"
                            | "uplinkChunkSize"
                            | "scMaxEachPostBytes"
                            | "scMinPostsIntervalMs"
                            | "noGRPCHeader"
                            | "xPaddingObfsMode"
                    ) {
                        return Err(BAD);
                    }
                    let mut field = String::new();
                    for c in key
                        .replace("sessionID", "session")
                        .replace("HTTP", "Http")
                        .replace("GRPC", "Grpc")
                        .chars()
                    {
                        if c.is_ascii_uppercase() {
                            field.push('-')
                        }
                        field.push(c.to_ascii_lowercase());
                    }
                    if key == "mode" && q["mode"].is_string() && v != &q["mode"] {
                        return Err(BAD);
                    }
                    opts[field] = if v.is_number() {
                        v.to_string().into()
                    } else {
                        v.clone()
                    };
                }
            }
            p["xhttp-opts"] = opts;
            vec!["path", "host", "mode", "x_padding_bytes", "extra"]
        }
        _ => return Err(BAD),
    };
    for key in [
        "path",
        "host",
        "ed",
        "eh",
        "mode",
        "serviceName",
        "authority",
        "x_padding_bytes",
        "extra",
    ] {
        if !allowed.contains(&key) && !s(&q[key]).is_empty() {
            return Err(BAD);
        }
    }
    Ok(())
}

fn tls(p: &mut Value, q: &Value, sec: &str) -> Checked<()> {
    let optional = matches!(s(&p["type"]), "vless" | "vmess");
    if optional {
        p["tls"] = true.into()
    }
    put(
        p,
        if optional {
            "servername"
        } else {
            "sni"
        },
        &q["sni"],
    );
    if !q["alpn"].is_null() {
        p["alpn"] = csv(&q["alpn"])
    }
    put(p, "client-fingerprint", &q["fp"]);
    for key in ["insecure", "allowInsecure", "allow_insecure"] {
        if !q[key].is_null() {
            p["skip-cert-verify"] = flag(&q[key])?.into()
        }
    }
    if sec == "reality" {
        if !matches!(s(&p["type"]), "vless" | "trojan" | "vmess") || s(&q["pbk"]).is_empty() {
            return Err(BAD);
        }
        let mut ro = json!({"public-key":q["pbk"]});
        put(&mut ro, "short-id", &q["sid"]);
        if q["spx"] != "/" {
            put(&mut ro, "spider-x", &q["spx"])
        }
        let key = "support-x25519mlkem768";
        if !q[key].is_null() {
            ro[key] = flag(&q[key])?.into()
        } else if std::env::var("MIHOMO_REALITY_COMPAT").as_deref() == Ok("1") {
            ro[key] = true.into()
        }
        p["reality-opts"] = ro;
    }
    Ok(())
}

pub(super) fn wg(address: &Value, p: &mut Value, fields: &Value) -> Checked<()> {
    for subnet in csv(address).as_array().ok_or(BAD)? {
        let ip = s(subnet)
            .split('/')
            .next()
            .unwrap_or("")
            .trim()
            .parse::<IpAddr>()
            .map_err(|_| BAD)?;
        let key = if ip.is_ipv4() { "ip" } else { "ipv6" };
        if !p[key].is_null() {
            return Err(BAD);
        }
        p[key] = ip.to_string().into();
    }
    for (key, to) in [
        ("publickey", "public-key"),
        ("presharedkey", "pre-shared-key"),
        ("privatekey", "private-key"),
    ] {
        put(p, to, &fields[key]);
    }
    for (key, to) in [
        ("mtu", "mtu"),
        ("keepalive", "persistent-keepalive"),
        ("persistentkeepalive", "persistent-keepalive"),
    ] {
        if !fields[key].is_null() {
            p[to] = number(&fields[key])?.into()
        }
    }
    if !fields["dns"].is_null() {
        p["dns"] = csv(&fields["dns"]);
        p["remote-dns-resolve"] = true.into()
    }
    if !fields["allowedips"].is_null() {
        p["allowed-ips"] = csv(&fields["allowedips"])
    }
    Ok(())
}

pub(super) fn wg_ini(text: &str, name: &str) -> Checked<Value> {
    let mut section = "";
    let mut fields = json!({});
    let mut opts = json!({});
    let mut v3 = false;
    for line in text
        .lines()
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.starts_with(['#', ';']))
    {
        match line {
            "[Interface]" if section.is_empty() => {
                section = "interface";
                continue;
            }
            "[Peer]" if section == "interface" => {
                section = "peer";
                continue;
            }
            _ => {}
        }
        let (k, v) = line.split_once('=').ok_or(BAD)?;
        let k = k.trim().to_ascii_lowercase();
        let k = k.as_str();
        let v = json!(v.trim());
        if !fields[k].is_null() || !opts[k].is_null() {
            return Err(BAD);
        }
        if section == "peer"
            && matches!(
                k,
                "publickey" | "presharedkey" | "allowedips" | "endpoint" | "persistentkeepalive"
            )
        {
            fields[k] = v;
            continue;
        }
        if section != "interface" {
            return Err(BAD);
        }
        match k {
            "privatekey" | "address" | "dns" | "mtu" | "listenport" | "version" => fields[k] = v,
            "jc" | "jmin" | "jmax" | "s1" | "s2" | "s3" | "s4" => opts[k] = number(&v)?.into(),
            "h1" | "h2" | "h3" | "h4" | "i1" | "i2" | "i3" | "i4" | "i5" => opts[k] = v,
            _ => {
                let key = match k {
                    "headerprotectionkey" => "header-protection-key",
                    "contentpaddingaddition" => "content-padding-addition",
                    "randomtrailers" => "random-trailers",
                    "disablecookies" => "disable-cookies",
                    "rekeyaftertime" => "rekey-after-time",
                    "rekeytimeout" => "rekey-timeout",
                    "rejectaftertime" => "reject-after-time",
                    "keepalivetimeout" => "keepalive-timeout",
                    "maxhandshakeattempts" => "max-handshake-attempts",
                    _ => return Err(BAD),
                };
                v3 = true;
                opts[key] = if matches!(k, "randomtrailers" | "disablecookies") {
                    match s(&v).to_ascii_lowercase().as_str() {
                        "on" => true.into(),
                        "off" => false.into(),
                        _ => flag(&v)?.into(),
                    }
                } else {
                    v
                };
            }
        }
    }
    let endpoint = Url::parse(&format!("wg://{}", s(&fields["endpoint"]))).map_err(|_| BAD)?;
    let mut p = json!({"name":name,"type":"wireguard","server":endpoint.host_str(),"port":endpoint.port(),"udp":true});
    wg(&fields["address"], &mut p, &fields)?;
    if opts != json!({}) {
        opts["version"] = if !fields["version"].is_null() {
            number(&fields["version"])?.into()
        } else {
            json!(if v3 { 3 } else { 2 })
        };
        p["amnezia-wg-option"] = opts;
    }
    Ok(p)
}

fn vmess(text: &str) -> Checked<Value> {
    let mut q: Value = serde_json::from_str(&decode(text)?).map_err(|_| BAD)?;
    if !q.is_object() {
        return Err(BAD);
    }
    let mut p = json!({"type":"vmess","name":q["ps"],"server":q["add"],"port":q["port"],"uuid":q["id"],"alterId":number(&q["aid"]).unwrap_or(0),"cipher":q["scy"].as_str().unwrap_or("auto"),"udp":true});
    if q["tls"] == "tls" {
        tls(&mut p, &q, "tls")?
    }
    if matches!(s(&q["net"]), "kcp" | "mkcp" | "mekya") {
        p["network"] = q["net"].clone();
        if q["net"] == "mekya" {
            p["mekya-opts"] = json!({"url":s(&q["path"])});
        } else {
            p["mkcp-opts"] = json!({"header":s(&q["type"]),"seed":s(&q["path"])});
        }
        return Ok(p);
    }
    if q["net"] == "grpc" {
        q["serviceName"] = q["path"].take();
        if !matches!(s(&q["type"]), "" | "none" | "gun" | "single") {
            return Err(BAD);
        }
    } else {
        q["headerType"] = q["type"].take()
    }
    q["type"] = q["net"].take();
    transport(&mut p, &q)?;
    Ok(p)
}

fn uri(line: &str) -> Checked<Value> {
    let (scheme, rest) = line.split_once("://").ok_or(BAD)?;
    let (rest, label) = rest.split_once('#').unwrap_or((rest, ""));
    let label = unquote(label)?;
    let scheme = scheme.to_ascii_lowercase();
    let kind = match scheme.as_str() {
        "vpn" => {
            return wg_ini(
                decode(rest)?.trim_start_matches('\u{feff}'),
                if label.is_empty() {
                    "AmneziaWG"
                } else {
                    &label
                },
            )
        }
        "vmess" => return vmess(rest),
        "wg" | "wireguard" => "wireguard",
        "socks" | "socks5" => "socks5",
        "http" | "https" => "http",
        "hy2" | "hysteria2" => "hysteria2",
        "vless" | "tuic" | "trojan" | "ss" | "anytls" => &scheme,
        _ => return Err(BAD),
    };
    let (authority, query) = rest.split_once('?').unwrap_or((rest, ""));
    let legacy;
    let (creds, host) = if kind == "ss" && !authority.contains('@') {
        // Legacy SS encodes the entire authority. Its decoded password is
        // literal, so percent escapes inside it must survive unchanged.
        legacy = decode(authority.trim_end_matches('/'))?;
        let (creds, host) = legacy.rsplit_once('@').ok_or(BAD)?;
        (creds.to_owned(), host)
    } else {
        let (creds, host) = authority.rsplit_once('@').unwrap_or(("", authority));
        (unquote(creds)?, host)
    };
    let u = Url::parse(&format!("vpn://{host}")).map_err(|_| BAD)?;
    if !matches!(u.path(), "" | "/") {
        return Err(BAD);
    }
    let port = u.port().or(match scheme.as_str() {
        "https" | "hy2" | "hysteria2" => Some(443),
        "http" => Some(80),
        _ => None,
    });
    let mut p = json!({"name":if label.is_empty(){u.host_str().ok_or(BAD)?}else{&label},"type":kind,"server":u.host_str(),"port":port,"udp":true});
    let mut q = json!({});
    for (index, (k, v)) in url::form_urlencoded::parse(query.as_bytes()).enumerate() {
        if v.is_empty() {
            continue;
        }
        let k = k.as_ref();
        if index >= 100 {
            return Err(BAD);
        }
        let allowed = match k {
            "sni" | "insecure" | "allowInsecure" | "alpn" | "fp" | "security" => {
                kind != "wireguard" && kind != "ss"
            }
            "type" | "headerType" => matches!(kind, "vless" | "trojan" | "ss"),
            "path" | "host" | "serviceName" | "authority" | "mode" | "ed" | "eh" => {
                matches!(kind, "vless" | "trojan")
            }
            "pbk" | "sid" | "spx" | "support-x25519mlkem768" => matches!(kind, "vless" | "trojan"),
            "encryption" | "flow" | "packetEncoding" | "extra" | "x_padding_bytes" => {
                kind == "vless"
            }
            "obfs"
            | "obfs-password"
            | "obfs-min-packet-size"
            | "obfs-max-packet-size"
            | "mport"
            | "ports" => kind == "hysteria2",
            "allow_insecure" | "congestion_control" | "udp_relay_mode" => kind == "tuic",
            "address" | "publickey" | "presharedkey" | "allowedips" | "mtu" | "dns"
            | "keepalive" => kind == "wireguard",
            _ => false,
        };
        if !allowed {
            return Err(BAD);
        }
        if k == "alpn" && !q[k].is_null() {
            q[k] = format!("{},{}", s(&q[k]), v).into()
        } else if q[k].is_null() {
            q[k] = v.as_ref().into()
        } else {
            return Err(BAD);
        }
    }
    let sec = s(&q["security"]);
    match kind {
        "vless" => {
            p["uuid"] = creds.into();
            for key in ["flow", "encryption"] {
                put(&mut p, key, &q[key])
            }
            if !matches!(s(&q["packetEncoding"]), "" | "xudp" | "packetaddr") {
                return Err(BAD);
            }
            put(&mut p, "packet-encoding", &q["packetEncoding"]);
            match sec {
                "" | "none" => {}
                "tls" | "reality" => tls(&mut p, &q, sec)?,
                _ => return Err(BAD),
            }
            transport(&mut p, &q)?;
        }
        "wireguard" => {
            p["private-key"] = creds.into();
            wg(&q["address"], &mut p, &q)?
        }
        "ss" => {
            if !matches!(s(&q["type"]), "" | "raw" | "tcp")
                || !matches!(s(&q["headerType"]), "" | "none")
            {
                return Err(BAD);
            }
            let creds = if creds.contains(':') {
                creds
            } else {
                decode(&creds)?
            };
            let (cipher, pass) = creds.split_once(':').ok_or(BAD)?;
            p["cipher"] = cipher.into();
            p["password"] = pass.into();
        }
        "socks5" | "http" => {
            if !creds.is_empty() {
                let (user, pw) = creds.split_once(':').unwrap_or((&creds, ""));
                p["username"] = user.into();
                p["password"] = pw.into();
            }
            if scheme == "https" || sec == "tls" {
                p["tls"] = true.into()
            }
            tls(&mut p, &q, "tls")?;
        }
        _ => {
            if sec == "reality" && kind == "trojan" {
                tls(&mut p, &q, sec)?;
            } else if matches!(sec, "" | "tls") {
                tls(&mut p, &q, "tls")?;
            } else {
                return Err(BAD);
            }
            if kind == "tuic" {
                let (user, pw) = creds.split_once(':').ok_or(BAD)?;
                p["uuid"] = user.into();
                p["password"] = pw.into();
                put(&mut p, "congestion-controller", &q["congestion_control"]);
                put(&mut p, "udp-relay-mode", &q["udp_relay_mode"]);
            } else {
                p["password"] = creds.into();
                if kind == "trojan" {
                    transport(&mut p, &q)?
                }
                if kind == "hysteria2" {
                    if !s(&q["ports"]).is_empty() && !s(&q["mport"]).is_empty() {
                        return Err(BAD);
                    }
                    for k in ["ports", "mport"] {
                        put(&mut p, "ports", &q[k]);
                    }
                    for k in ["obfs-min-packet-size", "obfs-max-packet-size"] {
                        if !q[k].is_null() {
                            p[k] = number(&q[k])?.into();
                        }
                    }
                    for k in ["obfs", "obfs-password"] {
                        put(&mut p, k, &q[k])
                    }
                }
            }
        }
    }
    Ok(p)
}

pub(super) fn xray(x: &Value, label: &str) -> Checked<Value> {
    if !x["proxySettings"].is_null() || x["mux"]["enabled"] == true {
        return Err(BAD);
    }
    let protocol = s(&x["protocol"]);
    let kind = match protocol {
        "vless" | "vmess" | "trojan" | "http" => protocol,
        "shadowsocks" => "ss",
        "socks" => "socks5",
        _ => return Err(BAD),
    };
    let settings = &x["settings"];
    let stream = &x["streamSettings"];
    if !stream["sockopt"]["dialerProxy"].is_null() {
        return Err(BAD);
    }
    let mut endpoint = settings;
    for k in ["vnext", "servers"] {
        if let Some(all) = settings[k].as_array() {
            if all.len() != 1 {
                return Err(BAD);
            }
            endpoint = &all[0];
        }
    }
    let user = if let Some(a) = endpoint["users"].as_array() {
        if a.len() != 1 {
            return Err(BAD);
        }
        &a[0]
    } else {
        endpoint
    };
    let mut p = json!({"name":if !label.is_empty(){label}else{x["tag"].as_str().unwrap_or(kind)},"type":kind,"server":endpoint["address"],"port":endpoint["port"],"udp":true});
    match kind {
        "vless" | "vmess" => {
            p["uuid"] = user["id"].clone();
            put(&mut p, "flow", &user["flow"]);
            if user["encryption"] != "none" {
                put(&mut p, "encryption", &user["encryption"])
            }
            if kind == "vmess" {
                p["alterId"] = number(&user["alterId"]).unwrap_or(0).into();
                p["cipher"] = user["security"].as_str().unwrap_or("auto").into();
            }
        }
        "ss" => {
            p["cipher"] = user["method"].clone();
            p["password"] = user["password"].clone()
        }
        "trojan" => p["password"] = user["password"].clone(),
        _ => {
            put(&mut p, "username", &user["user"]);
            put(&mut p, "password", &user["pass"])
        }
    }
    let sec = s(&stream["security"]);
    let mut q = json!({});
    match sec {
        "tls" | "reality" => {
            let t = &stream[format!("{sec}Settings")];
            for (from, to) in [
                ("serverName", "sni"),
                ("fingerprint", "fp"),
                ("alpn", "alpn"),
                ("allowInsecure", "insecure"),
                ("publicKey", "pbk"),
                ("password", "pbk"),
                ("shortId", "sid"),
                ("spiderX", "spx"),
            ] {
                put(&mut q, to, &t[from])
            }
            tls(&mut p, &q, sec)?;
            if matches!(kind, "http" | "socks5") {
                p["tls"] = true.into()
            }
            if kind == "ss" {
                return Err(BAD);
            }
        }
        "" | "none" if kind != "trojan" => {}
        _ => return Err(BAD),
    }
    let net = s(&stream["network"]);
    let t = &stream[format!("{net}Settings")];
    q["type"] = net.into();
    match net {
        "" | "tcp" | "raw" => {
            if !matches!(s(&t["header"]["type"]), "" | "none") {
                return Err(BAD);
            }
        }
        "ws" | "httpupgrade" | "xhttp" | "splithttp" => {
            put(&mut q, "path", &t["path"]);
            put(&mut q, "host", &t["headers"]["Host"]);
            put(&mut q, "host", &t["host"]);
            put(&mut q, "mode", &t["mode"]);
            if t["extra"].is_object() {
                q["extra"] = t["extra"].to_string().into()
            }
        }
        "grpc" if t["multiMode"] != true => {
            put(&mut q, "serviceName", &t["serviceName"]);
            put(&mut q, "authority", &t["authority"])
        }
        _ => return Err(BAD),
    }
    if matches!(kind, "vless" | "vmess" | "trojan") {
        transport(&mut p, &q)?;
        if let Some(headers) = t["headers"].as_object() {
            if net == "ws" {
                p["ws-opts"]["headers"] = headers.clone().into()
            }
        }
    } else if !matches!(net, "" | "tcp" | "raw") {
        return Err(BAD);
    }
    Ok(p)
}

#[derive(Default)]
pub(super) struct Feed {
    pub proxies: Vec<Value>,
    pub skipped: usize,
    pub routed: usize,
    pub documents: Vec<Value>,
    pub xray_json: bool,
    pub happ: Value,
    single_error: Option<&'static str>,
}

impl Feed {
    fn add(&mut self, candidate: Checked<Value>) -> Checked<()> {
        if self.proxies.len() + self.skipped + self.routed >= MAX {
            return Err("Не более 200 соединений за один импорт");
        }
        let wg = candidate.as_ref().is_ok_and(|p| p["type"] == "wireguard");
        match candidate.and_then(check) {
            Ok(mut p) => {
                if p["name"] == p["server"] || p["name"] == p["type"] {
                    p["name"] = format!(
                        "{} {}",
                        s(&p["type"]).to_ascii_uppercase(),
                        self.proxies.len() + 1
                    )
                    .into();
                }
                self.proxies.push(p)
            }
            Err(error) => {
                if wg || error != BAD {
                    self.single_error = Some(if error == BAD {
                        "Проверьте адрес интерфейса и ключи WireGuard"
                    } else {
                        error
                    });
                }
                self.skipped += 1;
            }
        }
        Ok(())
    }
    fn document(&mut self, data: Value) -> Checked<()> {
        let items = match data {
            Value::Array(a) => a,
            mut object if object["proxies"].is_array() => {
                object["proxies"].take().as_array().cloned().ok_or(BAD)?
            }
            v => vec![v],
        };
        if items.len() > MAX {
            return Err("Не более 200 соединений за один импорт");
        }
        for item in items {
            // protocol is also a native SSR / Hysteria / Naive option.
            if item["type"].is_string()
                && !item["outbounds"].is_array()
                && !item["settings"].is_object()
            {
                self.add(Ok(item))?
            } else if let Some(xs) = item["outbounds"].as_array() {
                self.xray_json = true;
                let mut candidates = xs.iter().filter(|v| {
                    !matches!(
                        s(&v["protocol"]),
                        "blackhole" | "freedom" | "dns" | "loopback"
                    )
                });
                // Never convert a provider scenario to a plain endpoint,
                // or replace a compiled balancer with one of its members.
                if let Some(x) = candidates.next() {
                    if candidates.next().is_some()
                        || item["routing"]["balancers"]
                            .as_array()
                            .is_some_and(|a| !a.is_empty())
                        || item["routing"]["rules"]
                            .as_array()
                            .is_some_and(|a| !a.is_empty())
                    {
                        self.routed += 1;
                        self.documents.push(item);
                    } else {
                        self.add(xray(x, s(&item["remarks"])))?
                    }
                }
            } else if item["protocol"].is_string() {
                self.xray_json = true;
                self.add(xray(&item, ""))?
            } else if let Some(text) = item.as_str() {
                self.add(uri(text))?
            } else {
                self.add(Ok(item))?
            }
        }
        Ok(())
    }
}

// Check parser events before serde_yaml can expand aliases. Only the top-level
// proxies list is imported. Unrelated sections (such as proxy-groups and rules)
// are skipped via IgnoredAny by the derived deserializer below.
fn check_yaml(text: &str) -> Checked<()> {
    check_yaml_events(text, false)
}

pub(super) fn check_yaml_events(text: &str, strict: bool) -> Checked<()> {
    use std::mem::MaybeUninit;
    use unsafe_libyaml as yaml;
    const INVALID: &str = "Некорректный YAML";
    const UNSUPPORTED: &str = "Ссылки, теги и якоря в списке proxies не поддерживаются";
    if text.lines().count() > 30_000 {
        return Err("В YAML больше 30 000 строк");
    }
    if !text.contains(['&', '*', '!']) {
        return Ok(());
    }
    let mut storage = MaybeUninit::<yaml::yaml_parser_t>::uninit();
    let parser = storage.as_mut_ptr();
    // SAFETY: the parser and UTF-8 input stay in place until parser_delete.
    // Read only the union field matching the event, prior to event_delete.
    // No pointers into the parser or the event escape the loop.
    unsafe {
        if yaml::yaml_parser_initialize(parser).fail {
            return Err(INVALID);
        }
        yaml::yaml_parser_set_encoding(parser, yaml::YAML_UTF8_ENCODING);
        yaml::yaml_parser_set_input_string(parser, text.as_ptr(), text.len() as u64);
        let mut depth = 0usize;
        let mut key = true;
        let mut proxies = false;
        let result = loop {
            let mut slot = MaybeUninit::<yaml::yaml_event_t>::uninit();
            let event = slot.as_mut_ptr();
            if yaml::yaml_parser_parse(parser, event).fail {
                break Err(INVALID);
            }
            let kind = (*event).type_;
            let mut reject = false;
            match kind {
                yaml::YAML_MAPPING_START_EVENT | yaml::YAML_SEQUENCE_START_EVENT => {
                    let special = if kind == yaml::YAML_MAPPING_START_EVENT {
                        let map = &(*event).data.mapping_start;
                        !map.anchor.is_null() || !map.tag.is_null()
                    } else {
                        let seq = &(*event).data.sequence_start;
                        !seq.anchor.is_null() || !seq.tag.is_null()
                    };
                    reject = (depth == 1 && key) || ((strict || depth == 0 || proxies) && special);
                    depth += 1;
                }
                yaml::YAML_MAPPING_END_EVENT | yaml::YAML_SEQUENCE_END_EVENT => {
                    depth = depth.saturating_sub(1);
                    if depth == 1 {
                        key = true;
                        proxies = false;
                    }
                }
                yaml::YAML_ALIAS_EVENT => {
                    reject = strict || proxies || depth == 0 || (depth == 1 && key);
                    if depth == 1 {
                        key = true;
                    }
                }
                yaml::YAML_SCALAR_EVENT => {
                    let scalar = &(*event).data.scalar;
                    reject = (strict || proxies || (depth == 1 && key))
                        && (!scalar.anchor.is_null() || !scalar.tag.is_null());
                    if depth == 1 {
                        proxies = key
                            && scalar.length == 7
                            && std::slice::from_raw_parts(scalar.value, 7) == b"proxies";
                        key = !key;
                    }
                }
                _ => {}
            }
            yaml::yaml_event_delete(event);
            if reject {
                break Err(UNSUPPORTED);
            }
            if kind == yaml::YAML_STREAM_END_EVENT {
                break Ok(());
            }
        };
        yaml::yaml_parser_delete(parser);
        result
    }
}

pub(super) fn expand(text: &str) -> String {
    let t = text.trim_start_matches('\u{feff}').trim();
    if !t.is_empty()
        && t.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_+/= \t\r\n".contains(&c))
    {
        if let Ok(decoded) = decode(t) {
            return decoded.trim_start_matches('\u{feff}').trim().to_string();
        }
    }
    t.to_string()
}
pub(super) fn parse(text: &str, label: &str) -> Checked<Feed> {
    if text.len() > LIMIT {
        return Err("Источник превышает 2 МиБ");
    }
    let text = expand(text);
    let mut feed = Feed::default();
    let text = text.trim();
    if text.starts_with("[Interface]") {
        feed.add(wg_ini(text, label))?;
    } else if text.lines().any(|line| {
        matches!(
            line.split_whitespace().next(),
            Some("remote" | "--remote" | "<ca>")
        )
    }) {
        feed.proxies
            .push(check(super::openvpn::parse(text, label)?)?);
    } else if let Ok(json) = serde_json::from_str(text) {
        feed.document(json)?;
    } else if text
        .lines()
        .any(|line| line.trim_start().starts_with("proxies:"))
        || text.starts_with('{')
    {
        #[derive(serde::Deserialize)]
        struct ProxyList {
            proxies: Option<Vec<serde_yaml::Value>>,
        }
        check_yaml(text)?;
        let doc: ProxyList = serde_yaml::from_str(text).map_err(|_| "Некорректный YAML")?;
        for entry in doc.proxies.ok_or("Нет списка proxies")? {
            feed.add(serde_json::to_value(entry).map_err(|_| BAD))?;
        }
    } else {
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("happ://routing/"))
        {
            feed.add(uri(line))?;
        }
    }
    if feed.proxies.is_empty() && feed.routed == 0 {
        if feed.skipped == 1 {
            if let Some(reason) = feed.single_error {
                return Err(reason);
            }
        }
        return Err("Нет поддерживаемых соединений. Проверьте формат и параметры транспорта.");
    }
    Ok(feed)
}

#[cfg(test)]
mod import_tests {
    use super::*;
    #[test]
    fn native_protocols_and_ranges_are_preserved() {
        let doc = json!({"proxies":[
            {"type":"ssr","server":"one.test","port":443,"cipher":"aes-128-ctr","password":"demo","protocol":"origin","obfs":"plain"},
            {"type":"hysteria","server":"one.test","ports":"1000-1100","protocol":"udp","disable_mtu_discovery":true},
            {"type":"hysteria2","server":"one.test","ports":"5000-5010","password":"demo","obfs":"gecko","obfs-password":"test"},
            {"type":"mieru","server":"one.test","port-range":"2000-2100","transport":"UDP","username":"u","password":"demo"},
            {"type":"naive","server":"one.test","port":443,"protocol":"https"},
            {"type":"vmess","server":"one.test","port":443,"uuid":"text-id","network":"mkcp","mkcp-opts":{"header":"none"}},
            {"type":"vmess","server":"one.test","port":443,"uuid":"text-id","network":"mekya","mekya-opts":{"url":"https://one.test/a"}}
        ]});
        let feed = parse(&doc.to_string(), "vpn").unwrap();
        assert_eq!(feed.skipped, 0);
        assert_eq!(feed.proxies.len(), 7);
        assert!(!feed.xray_json);
        assert_eq!(feed.proxies[0]["protocol"], "origin");
        assert_eq!(feed.proxies[1]["disable-mtu-discovery"], true);
        assert!(feed.proxies[1..4].iter().all(|p| p.get("port").is_none()));
        assert_eq!(feed.proxies[5]["mkcp-opts"]["header"], "none");
        assert_eq!(feed.proxies[6]["mekya-opts"]["url"], "https://one.test/a");
        for bad in ["0", "-1", "1-0", "1-65536", "1,,3", "3-2", "1.5", "x"] {
            let mut p = feed.proxies[2].clone();
            p["ports"] = bad.into();
            assert!(check(p).is_err(), "{bad}");
        }
        let mut p = feed.proxies[3].clone();
        p["port"] = 443.into();
        assert!(check(p).is_err());
        let mut peer = json!({"type":"hysteria2","server":"one.test","ports":"400-500"});
        assert!(endpoint(&mut peer, true).is_err());
    }

    #[test]
    fn tls_aliases_and_protocol_constraints_are_explicit() {
        for kind in ["socks5", "http"] {
            let p=check(json!({"type":kind,"server":"one.test","port":443,"tls":true,"servername":"cert.test"})).unwrap();
            assert_eq!(p["sni"], "cert.test");
            assert!(p.get("servername").is_none());
        }
        let p=parse("trojan://demo@one.test:443?security=reality&pbk=BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc&sid=0123","vpn").unwrap();
        assert_eq!(p.proxies[0]["reality-opts"]["short-id"], "0123");
        for mut p in [
            json!({"type":"anytls","reality-opts":{}}),
            json!({"type":"tuic","uuid":"00000000-0000-4000-8000-000000000001","token":"demo"}),
            json!({"type":"trusttunnel","max-streams":20,"min-streams":2}),
            json!({"type":"trusttunnel","max-streams":20,"max-connections":2}),
            json!({"type":"shadowquic"}),
            json!({"type":"naive","udp":true}),
            json!({"type":"sudoku","key":"demo","padding-rate":0.1,"padding-max":10}),
            json!({"type":"hysteria2","obfs":"gecko","obfs-password":"x","obfs-min-packet-size":500,"obfs-max-packet-size":20}),
        ] {
            p["server"] = "one.test".into();
            p["port"] = 443.into();
            p["password"] = "demo".into();
            assert!(check(p.clone()).is_err(), "{}", p["type"]);
        }
    }

    #[test]
    fn imports_cannot_install_system_settings_or_service_exits() {
        for field in [
            "interface-name",
            "routing-mark",
            "dialer-proxy",
            "ca-file",
            "listeners",
            "state-dir",
            "command",
            "script",
        ] {
            let mut p = json!({"type":"http","server":"one.test","port":8080});
            p["headers"][field] = "demo".into();
            assert!(check(p).is_err(), "{field}");
        }
        for kind in ["direct", "dns", "rematch", "reject"] {
            assert!(check(json!({"type":kind,"name":"demo"})).is_err());
        }
    }

    #[test]
    fn mihomo_awg_yaml_import_and_editor_round_trip() {
        let raw = format!(r#"proxies:
  - name: AWG WARP
    type: wireguard
    ip: 172.16.0.2
    private-key: {}
    peers:
      - server: 192.0.2.77
        port: '2408'
        public-key: {}
        allowed-ips: ['0.0.0.0/0']
        persistent-keepalive: 25
        reserved: [1, 2, 3]
    amnezia-wg-option:
      jc: 6
      jmin: 10
      jmax: 50
      h1: 12346
    udp: true"#, STANDARD.encode([17;32]), STANDARD.encode([23;32]));
        let mut db = json!({"nodes":[],"subscriptions":{}});
        super::super::edit(&mut db, "import", &json!({"text":raw,"client":"mihomo"}), &json!({})).unwrap();
        let n = &db["nodes"][0];
        let p = &n["proxy"];
        assert_eq!(n["source_label"], "AWG WARP");
        assert_eq!(n["balance"], false);
        assert!(p.get("server").is_none() && p.get("port").is_none());
        assert_eq!(p["peers"][0]["port"], 2408);
        assert_eq!(p["persistent-keepalive"], 25);
        assert_eq!(p["amnezia-wg-option"]["jc"], 6);
        assert_eq!(p["peers"][0]["reserved"], json!([1,2,3]));
        assert_eq!(check(p.clone()).unwrap(), *p);
        assert_eq!(super::super::sidecar::payload(&db,n).unwrap(), *p);
        assert_eq!(super::super::endpoints::collect(&db,&json!({})).unwrap(), json!(["192.0.2.77"]));
        let mut restored = db.clone();
        super::super::validate_backup(&mut restored).unwrap();
        assert_eq!(restored["nodes"][0]["proxy"], *p);
    }

    #[test]
    fn wireguard_checks_each_peer_even_with_a_flat_endpoint() {
        let key = |n| STANDARD.encode([n;32]);
        let mut p = json!({"name":"Multi","type":"wireguard","private-key":key(1),"ip":"172.16.0.2",
            "peers":[{"server":"relay.test","port":2408,"public-key":key(2),"allowed-ips":["0.0.0.0/0"]},
                     {"server":"[2001:db8::3]","port":"443","public-key":key(3),"pre-shared-key":key(4),
                      "allowed-ips":["::/0"],"reserved":"AQID"}]});
        let checked = parse(&json!({"proxies":[p]}).to_string(),"VPN").unwrap().proxies.remove(0);
        assert_eq!(checked["peers"][1]["server"],"2001:db8::3");
        assert_eq!(checked["peers"][1]["port"],443);
        let mut other = checked.clone();
        other["peers"][1]["server"] = "elsewhere.test".into();
        assert!(!super::super::same_endpoint(&checked,&other));
        assert!(super::super::same_endpoint(&checked,&checked));
        p["public-key"] = key(8).into();
        p["server"] = "decoy.test".into();
        p["port"] = 443.into();
        for (field, invalid) in [
            ("public-key",json!("invalid")), ("pre-shared-key",json!(false)),
            ("port",json!(0)), ("port",json!(65536)), ("server",json!("bad/path")),
            ("allowed-ips",json!([])), ("allowed-ips",json!(["0.0.0.0/0"])),
            ("allowed-ips",json!(["::/129"])), ("reserved",json!([1,2,500])),
            ("private-key",json!(key(9))), ("interface-name",json!("test"))
        ] {
            let mut bad = p.clone();
            bad["peers"][1][field] = invalid;
            assert!(check(bad).is_err(), "{field}");
        }
        p["peers"][0]["persistent-keepalive"] = 25.into();
        p["peers"][1]["persistent-keepalive"] = 30.into();
        assert!(check(p.clone()).is_err());
        for bad in [json!([]), json!([null]), json!("not a list")] {
            p["peers"] = bad;
            assert!(check(p.clone()).is_err());
        }
    }

    #[test]
    fn yaml_proxies_ignore_unrelated_template_syntax_and_literal_punctuation() {
        let list = r#"
templates: &base { interval: 60 }
proxy-groups: [{ <<: *base, filter: ".*" }]
proxies:
  - {name: "Plan ! VPN", type: http, server: example.test, port: 8080, password: "p & * !"} # !!!
rules: ["MATCH,DIRECT"]
"#;
        let feed = parse(list, "").unwrap();
        assert_eq!(feed.proxies.len(), 1);
        assert_eq!(feed.proxies[0]["password"], "p & * !");
        for raw in [
            "base: &a {type: http}\nproxies: [*a]",
            "proxies: [&a {name: test}]",
            "proxies: !!seq []",
            "proxies: [{name: !!str test}]",
            "base: &a []\nproxies: *a",
            "base: &a []\n{proxies: *a}",
            "proxies: [{name: test, port: &p 80}, *p]",
        ] {
            assert!(check_yaml(raw).is_err(), "{raw}");
        }
        assert_eq!(
            check_yaml(&"#\n".repeat(30001)),
            Err("В YAML больше 30 000 строк")
        );
    }

    #[test]
    fn shadowsocks_legacy_password_is_literal() {
        for password in ["p%2F:a+@z", "100%"] {
            let raw = format!("aes-128-gcm:{password}@example.test:47109");
            let uri = format!("ss://{}#legacy", STANDARD.encode(raw));
            let feed = parse(&uri, "").unwrap();
            let node = &feed.proxies[0];
            assert_eq!(node["password"], password);
            assert_eq!(node["cipher"], "aes-128-gcm");
            assert_eq!(node["server"], "example.test");
            assert_eq!(node["port"], 47109);
        }
    }

    #[test]
    fn shadowsocks_sip002_decodes_userinfo_once() {
        let raw = "aes-128-gcm:p%2F:a+@zxy?z";
        for userinfo in [
            URL_SAFE_NO_PAD.encode(raw),
            STANDARD.encode(raw),
            "aes-128-gcm:p%252F%3Aa+%40zxy%3Fz".to_owned(),
        ] {
            let uri =
                format!("ss://{userinfo}@example.test:47109/?type=tcp&headerType=none#SS%20AEAD");
            let feed = parse(&uri, "").unwrap();
            let node = &feed.proxies[0];
            assert_eq!(node["password"], "p%2F:a+@zxy?z");
            assert_eq!(node["cipher"], "aes-128-gcm");
            assert_eq!(node["name"], "SS AEAD");
        }
    }

    #[test]
    fn shadowsocks_2022_accepts_percent_encoded_keys() {
        let key = STANDARD.encode([0xfb; 16]);
        let encoded = key
            .replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D");
        let uri = format!("ss://2022-blake3-aes-128-gcm:{encoded}@example.test:443");
        let feed = parse(&uri, "").unwrap();
        assert_eq!(feed.proxies[0]["password"], key);
        assert!(parse(&format!("{uri}/?plugin=unsupported"), "").is_err());
    }

    #[test]
    fn mihomo_json_extended_protocols() {
        let mut der = [0u8; 96];
        der[0] = 0x30;
        let key = STANDARD.encode(der);
        let doc = json!({"proxies":[
            {"type":"ssh","server":"example.test","port":22,"username":"u","password":"p"},
            {"type":"gost-relay","server":"example.test","port":443},
            {"type":"sudoku","server":"example.test","port":443,"key":"test"},
            {"type":"trusttunnel","server":"example.test","port":443,"username":"u","password":"test"},
            {"type":"shadowquic","server":"example.test","port":443,"username":"u","password":"test"},
            {"type":"masque","server":"example.test","port":443,"private-key":key,"public-key":key,"ip":"192.0.2.2"},
            {"type":"tailscale","auth-key":"token"},
            {"type":"zerotier","network":"0123456789abcdef"},
            {"type":"easytier","network-name":"name","network-secret":"token","peers":["tcp://example.test:11010"]},
            {"type":"ssh","server":"example.test","port":22,"username":"u","private-key":"/etc/test"},
            {"type":"tailscale","state-dir":"../../private","auth-key":"token"},
            {"type":"zerotier","network":"0123456789abcdef","planet":"/etc/test"},
            {"type":"easytier","network-name":"name","peers":["file:///etc/test"]},
            {"type":"easytier","network-name":"name","peers":["tcp://example.test:11010"],"listeners":["tcp://0.0.0.0:9090"]}
        ]});
        let feed = parse(&doc.to_string(), "VPN").unwrap();
        assert_eq!(feed.proxies.len(), 9);
        assert_eq!(feed.skipped, 5);
        let mut db = json!({"nodes":[],"subscriptions":{}});
        super::super::ingest(&mut db, "", feed, false).unwrap();
        let mut view = json!({"scenarios":[]});
        super::super::render(&db, &mut view).unwrap();
        let public = view.to_string();
        for secret in ["0123456789abcdef", "token", "example.test", &key] {
            assert!(!public.contains(secret))
        }
        super::super::validate_backup(&mut db).unwrap();
    }
}
