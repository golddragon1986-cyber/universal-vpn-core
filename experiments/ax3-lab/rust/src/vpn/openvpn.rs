//! OpenVPN connections use the Mihomo outbound. Never read a path supplied
//! by an imported profile or launch an external OpenVPN process.
use super::{s, Checked};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const BAD: &str = "Проверьте параметры OpenVPN";
const INLINE: &str =
    "Нужны встроенные сертификаты и ключи OpenVPN. Ссылки на файлы не поддерживаются";
const BLOCKS: [&str; 6] = ["ca", "cert", "key", "tls-auth", "tls-crypt", "tls-crypt-v2"];

fn validate_block(key: &str, input: &str) -> bool {
    if input.len() > 32768 || input.contains('\0') {
        return false;
    }
    let kinds: &[&str] = match key {
        "ca" | "cert" => &["CERTIFICATE"],
        "key" => &["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"],
        "tls-crypt-v2" => &["OpenVPN tls-crypt-v2 client key"],
        _ => &["OpenVPN Static key V1"],
    };
    kinds.iter().any(|kind| {
        let Some((_, tail)) = input.split_once(&format!("-----BEGIN {kind}-----")) else {
            return false;
        };
        let Some((block, _)) = tail.split_once(&format!("-----END {kind}-----")) else {
            return false;
        };
        let code: String = block.split_whitespace().collect();
        if matches!(key, "tls-auth" | "tls-crypt") {
            code.len() == 512 && code.bytes().all(|c| c.is_ascii_hexdigit())
        } else {
            STANDARD.decode(code).is_ok_and(|bytes| {
                !bytes.is_empty() && (key != "tls-crypt-v2" || bytes.len() > 256)
            })
        }
    })
}

/// Remove the validated multiline fields before applying general JSON checks.
pub(super) fn validate(p: &Value) -> Checked<Value> {
    let mut other = p.clone();
    let map = other.as_object_mut().ok_or(BAD)?;
    for key in BLOCKS {
        if let Some(value) = map.remove(key) {
            if !validate_block(key, s(&value)) {
                return Err(INLINE);
            }
        }
    }
    const KEYS:&str="name type server port proto dev cipher data-ciphers data-ciphers-fallback auth comp-lzo key-direction username password peer-info ping ping-restart tran-window handshake-timeout mtu udp ip-stack remote-dns-resolve dns ip-version tfo mptcp";
    if map
        .keys()
        .any(|k| !KEYS.split_ascii_whitespace().any(|item| k == item))
    {
        return Err(BAD);
    }
    if p["ca"].is_null() {
        return Err(INLINE);
    }
    if p["cert"].is_null() != p["key"].is_null()
        || p["cert"].is_null() && s(&p["username"]).trim().is_empty()
    {
        return Err("Для OpenVPN нужны cert и key или логин auth-user-pass");
    }
    if ["tls-crypt", "tls-crypt-v2", "tls-auth"]
        .iter()
        .filter(|k| !p[**k].is_null())
        .count()
        > 1
    {
        return Err("Выберите только один ключ TLS для OpenVPN");
    }
    for k in [
        "ping",
        "ping-restart",
        "tran-window",
        "handshake-timeout",
        "mtu",
    ] {
        if !p[k].is_null() && !p[k].as_u64().is_some_and(|t| t <= u32::MAX as u64) {
            return Err(BAD);
        }
    }
    if !matches!(s(&p["dev"]), "" | "tun")
        || !matches!(
            s(&p["proto"]),
            "" | "udp" | "udp4" | "tcp" | "tcp-client" | "tcp4" | "tcp4-client"
        )
        || !matches!(s(&p["key-direction"]), "" | "0" | "1")
        || !matches!(
            s(&p["auth"]).to_ascii_uppercase().as_str(),
            "" | "MD5" | "SHA1" | "SHA256" | "SHA384" | "SHA512"
        )
        || !matches!(s(&p["comp-lzo"]), "" | "yes" | "no" | "adaptive")
    {
        return Err(BAD);
    }
    let cipher = |alg: &str| {
        matches!(
            alg.to_ascii_uppercase().as_str(),
            "AES-128-GCM"
                | "AES-192-GCM"
                | "AES-256-GCM"
                | "AES-128-CBC"
                | "AES-192-CBC"
                | "AES-256-CBC"
                | "CHACHA20-POLY1305"
        )
    };
    for key in ["cipher", "data-ciphers-fallback"] {
        if !p[key].is_null() && !cipher(s(&p[key])) {
            return Err(BAD);
        }
    }
    if !p["data-ciphers"].is_null()
        && !p["data-ciphers"]
            .as_array()
            .is_some_and(|a| a.iter().all(|v| cipher(s(v))))
    {
        return Err(BAD);
    }
    Ok(other)
}
pub(super) fn parse(text: &str, name: &str) -> Checked<Value> {
    let mut p = json!({"name":name,"type":"openvpn","udp":true,"proto":"udp"});
    let mut blocks = BTreeSet::new();
    let mut referenced = BTreeSet::new();
    let mut lines = text.lines();
    let mut remote_proto = None;
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(['#', ';']) {
            continue;
        }
        if let Some(k) = line.strip_prefix('<').and_then(|v| v.strip_suffix('>')) {
            if !BLOCKS.contains(&k) && k != "auth-user-pass" || !blocks.insert(k) {
                return Err(INLINE);
            }
            let close = format!("</{k}>");
            let mut values = Vec::new();
            loop {
                let next = lines.next().ok_or(INLINE)?;
                if next.trim() == close {
                    break;
                }
                values.push(next);
            }
            if k == "auth-user-pass" {
                if values.len() != 2 || values[0].trim().is_empty() {
                    return Err("В auth-user-pass укажите логин и пароль на двух строках");
                }
                p["username"] = values[0].into();
                p["password"] = values[1].into();
            } else {
                p[k] = format!("{}\n", values.join("\n").trim()).into();
            }
            continue;
        }
        let mut words = line
            .split_ascii_whitespace()
            .take_while(|w| !w.starts_with(['#', ';']))
            .map(|w| w.trim_matches(['\'', '"']));
        let opt = words.next().ok_or(BAD)?.trim_start_matches('-');
        let args = words.collect::<Vec<_>>();
        match (opt, args.as_slice()) {
            (
                "client" | "nobind" | "persist-key" | "persist-tun" | "auth-nocache"
                | "resolv-retry" | "verb" | "mute",
                _,
            ) => {}
            ("remote-cert-tls", ["server"]) => {}
            ("remote", [server, port, ..]) if args.len() <= 3 => {
                if !p["server"].is_null() {
                    return Err("Поддерживается один remote на подключение OpenVPN");
                }
                p["server"] = (*server).into();
                p["port"] = port.parse::<u16>().map_err(|_| BAD)?.into();
                remote_proto = args.get(2).copied();
            }
            (
                "proto"
                | "dev"
                | "cipher"
                | "auth"
                | "key-direction"
                | "data-ciphers-fallback"
                | "comp-lzo",
                [v],
            ) => p[opt] = (*v).into(),
            ("data-ciphers", [v]) => p[opt] = json!(v.split(':').collect::<Vec<_>>()),
            ("tun-mtu" | "ping" | "ping-restart" | "tran-window", [v]) => {
                p[if opt == "tun-mtu" { "mtu" } else { opt }] =
                    v.parse::<u32>().map_err(|_| BAD)?.into()
            }
            ("keepalive", [a, b]) => {
                p["ping"] = a.parse::<u32>().map_err(|_| BAD)?.into();
                p["ping-restart"] = b.parse::<u32>().map_err(|_| BAD)?.into()
            }
            ("tls-auth", ["[inline]", direction]) => {
                p["key-direction"] = (*direction).into();
                referenced.insert(opt);
            }
            (_, [] | ["[inline]"]) if BLOCKS.contains(&opt) || opt == "auth-user-pass" => {
                referenced.insert(opt);
            }
            _ if BLOCKS.contains(&opt) || opt == "auth-user-pass" => return Err(INLINE),
            _ => return Err("Неподдерживаемая директива OpenVPN. Проверьте конфигурацию .ovpn"),
        }
    }
    if !referenced.is_subset(&blocks) {
        return Err(INLINE);
    }
    if let Some(proto) = remote_proto {
        p["proto"] = proto.into()
    }
    if p["server"].is_null() {
        return Err("Для OpenVPN нужен remote с адресом и портом");
    }
    Ok(p)
}
#[cfg(test)]
mod tests {
    use super::super::parse::{check, parse as import};
    use super::*;
    const OVPN:&str="client\ndev tun\nremote example.test 443 tcp-client\nremote-cert-tls server\ndata-ciphers AES-128-GCM:AES-256-GCM\ndata-ciphers-fallback AES-128-GCM\n<ca>\n-----BEGIN CERTIFICATE-----\nQ0E=\n-----END CERTIFICATE-----\n</ca>\n<auth-user-pass>\nlogin\npass phrase\n</auth-user-pass>\n";
    #[test]
    fn inline_openvpn_parses_without_files() {
        let feed = import(OVPN, "Test").unwrap();
        let p = &feed.proxies[0];
        assert_eq!(p["type"], "openvpn");
        assert_eq!(p["proto"], "tcp-client");
        assert_eq!(p["password"], "pass phrase");
        assert_eq!(p["data-ciphers"][1], "AES-256-GCM");
        assert_eq!(p["data-ciphers-fallback"], "AES-128-GCM");
        assert_eq!(&check(p.clone()).unwrap(), p);
        assert!(super::super::sidecar::compatible(&json!({"proxy":p}), "xray").is_err());
    }
    #[test]
    fn openvpn_rejects_scripts_external_files_and_broken_auth() {
        for directive in [
            "ca /etc/secret",
            "auth-user-pass /etc/secret",
            "up /bin/run",
            "remote other 1194",
            "<key>\nsecret\n</key>",
            "plugin ./test",
        ] {
            assert!(import(&format!("{OVPN}{directive}"), "Test").is_err())
        }
        let mut p = parse(OVPN, "Test").unwrap();
        p["ca"] = "/etc/secret".into();
        assert!(check(p).is_err());
        assert!(import(&OVPN.replace("login\npass phrase", "login"), "Test").is_err());
    }
}
