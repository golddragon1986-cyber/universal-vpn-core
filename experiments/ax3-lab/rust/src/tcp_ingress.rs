//! Image-specific REDIRECT backends. Only the container controls the ingress mode.
//! Never trust an imported profile to pick a bind address, interface or policy.
use crate::veth;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

type Checked<T> = Result<T, &'static str>;
const TABLE: &str = "uvpnc_redirect";
const NAME: &str = "uvpnc-tcp-in";
const PORT: u16 = 19077;
const ERROR: &str = "Не удалось настроить TCP REDIRECT";
const CONFLICT: &str = "Порт или имя TCP REDIRECT заняты";
const NFT: &str = "/usr/sbin/nft";
mod legacy;

fn supported(value: &str, armv7: bool) -> bool {
    match value {
        "tun" => true,
        "redirect" => !armv7,
        "redirect-legacy" => armv7,
        _ => false,
    }
}

pub fn validate_mode() -> Checked<()> {
    match std::env::var("UVPNC_TCP_INGRESS") {
        Err(std::env::VarError::NotPresent) => Ok(()), // stock pre-0.9 image
        Ok(v) if supported(&v, crate::components::ARMV7)
            || (crate::components::PC && v == "redirect-legacy") => Ok(()),
        _ => Err("Неверный режим TCP для архитектуры образа"),
    }
}

pub fn enabled() -> bool {
    matches!(
        std::env::var("UVPNC_TCP_INGRESS").as_deref(),
        Ok("redirect" | "redirect-legacy")
    )
}

// Called for every build, including preview, hot apply, rollback and restart.
// The user's saved profile is never used as storage for the generated listener.
pub fn configure(config: &mut Value) -> Checked<()> {
    validate_mode()?;
    if enabled() {
        inject(config, veth::current())?;
    }
    Ok(())
}

fn inject(config: &mut Value, net: &veth::Network) -> Checked<()> {
    if config["tun"]["enable"] != true || config["allow-lan"] != false {
        return Err(ERROR);
    }
    let occupied = |val: &Value| {
        val.as_u64() == Some(u64::from(PORT))
            || val.as_str().is_some_and(|s| {
                s.split(',').any(|r| {
                    let (lo, hi) = r.split_once('-').unwrap_or((r, r));
                    matches!((lo.trim().parse::<u16>(), hi.trim().parse::<u16>()),
                         (Ok(lo), Ok(hi)) if lo <= PORT && PORT <= hi)
                })
            })
    };
    if [
        "port",
        "mixed-port",
        "socks-port",
        "redir-port",
        "tproxy-port",
    ]
    .iter()
    .any(|k| occupied(&config[k]))
    {
        return Err(CONFLICT);
    }
    if config["listeners"].is_null() {
        config["listeners"] = json!([]);
    }
    let list = config["listeners"].as_array_mut().ok_or(CONFLICT)?;
    let entry = json!({"name": NAME, "type":"redir", "listen":net.ip, "port":PORT, "udp":false});
    let mut found = false;
    for row in list.iter() {
        if row["name"] == NAME || occupied(&row["port"]) {
            if found || *row != entry {
                return Err(CONFLICT);
            }
            found = true;
        }
    }
    if !found {
        list.push(entry);
    }
    config["tun"]["gso"] = true.into();
    config["tun"]["gso-max-size"] = 65536.into();
    Ok(())
}

fn valid_interface(iface: &str) -> Checked<()> {
    if iface.is_empty()
        || iface.len() > 15
        || !iface
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
    {
        return Err(ERROR);
    }
    Ok(())
}

fn program(iface: &str, net: &veth::Network) -> Checked<String> {
    valid_interface(iface)?;
    // The local table precedes the iif rule for Meta. Exclude DNS, service
    // traffic and destinations owned by this namespace. Outer VPN replies
    // remain local. The FakeIP range must reach the same Mihomo rules.
    Ok(format!(
        r#"create table ip {TABLE}
table ip {TABLE} {{
 chain protect {{
  type filter hook input priority -5; policy accept;
  iifname "{iface}" ip daddr {ip} tcp dport {PORT} ct status dnat counter accept
  ip daddr {ip} tcp dport {PORT} counter drop
 }}
 chain ingress {{
  type nat hook prerouting priority -100; policy accept;
  iifname != "{iface}" return
  ip protocol != tcp return
  tcp dport 53 return
  ip daddr {subnet} return
  ip daddr {{ 0.0.0.0/8, 127.0.0.0/8, 169.254.0.0/16, 224.0.0.0/3 }} return
  fib daddr type local return
  tcp flags & (syn | ack | fin | rst) == syn counter redirect to :{PORT}
 }}
}}
"#,
        ip = net.ip,
        subnet = net.network
    ))
}

fn nft_show(args: &[&str]) -> Checked<String> {
    let out = Command::new(NFT).args(args).output().map_err(|_| ERROR)?;
    if !out.status.success() {
        return Err(ERROR);
    }
    String::from_utf8(out.stdout).map_err(|_| ERROR)
}

fn exists() -> Checked<bool> {
    Ok(nft_show(&["list", "tables"])?
        .lines()
        .any(|s| s.trim() == format!("table ip {TABLE}")))
}

fn installed(iface: &str, net: &veth::Network) -> Checked<()> {
    let table = nft_show(&["-n", "list", "table", "ip", TABLE])?;
    verify_table(&table, iface, net)
}

fn verify_table(table: &str, iface: &str, net: &veth::Network) -> Checked<()> {
    // nft -n prints the IPS_DST_NAT bit numerically on Alpine 3.25.
    let target = format!("ip daddr {} tcp dport {PORT} ", net.ip);
    let mut guard = table.lines().filter(|row| row.contains(&target));
    let allow = guard.next().ok_or(ERROR)?;
    let deny = guard.next().ok_or(ERROR)?;
    if !allow.contains(&format!("iifname \"{iface}\""))
        || !(allow.contains("ct status 0x20 ") || allow.contains("ct status dnat "))
        || !allow.trim_end().ends_with(" accept")
        || !deny.trim_end().ends_with(" drop")
        || guard.next().is_some()
    {
        return Err(ERROR);
    }
    for item in [
        "chain protect",
        "chain ingress",
        "tcp dport 53 return",
        &format!("iifname != \"{iface}\""),
        &format!("ip daddr {} return", net.network),
        &format!("redirect to :{PORT}"),
    ] {
        if !table.contains(item) {
            return Err(ERROR);
        }
    }
    Ok(())
}

// Install before the first core process binds the socket. Never flush
// third-party chains or touch the router's own netfilter namespace.
pub fn install() -> Checked<()> {
    validate_mode()?;
    if !enabled() {
        return Ok(());
    }
    let net = veth::current();
    let iface = ethernet(net)?;
    if legacy::selected() {
        return legacy::install(&iface, net);
    }
    if exists()? {
        return installed(&iface, net);
    }
    let rules = program(&iface, net)?;
    let mut proc = Command::new(NFT)
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| ERROR)?;
    let written = proc.stdin.take().ok_or(ERROR)?.write_all(rules.as_bytes());
    if !proc.wait().map_err(|_| ERROR)?.success() || written.is_err() {
        return Err(ERROR);
    }
    installed(&iface, net)
}

fn ethernet(net: &veth::Network) -> Checked<String> {
    let out = Command::new("/sbin/ip")
        .args(["-o", "-4", "addr", "show"])
        .output()
        .map_err(|_| ERROR)?;
    if !out.status.success() {
        return Err(ERROR);
    }
    let addrs = String::from_utf8(out.stdout).map_err(|_| ERROR)?;
    let mut rows = addrs.lines().filter_map(|s| {
        let mut f = s.split_whitespace();
        let dev = f.nth(1)?.split('@').next()?;
        (f.next()? == "inet" && f.next()? == net.cidr && dev != "lo").then_some(dev)
    });
    let dev = rows.next().ok_or(ERROR)?;
    if rows.next().is_some() {
        return Err(ERROR);
    }
    Ok(dev.to_owned())
}

pub fn verify(iface: &str) -> Checked<()> {
    if !enabled() {
        return Ok(());
    }
    let net = veth::current();
    if legacy::selected() {
        legacy::verify(iface, net)?;
    } else {
        installed(iface, net)?;
    }
    let ip = net.ip.parse::<std::net::Ipv4Addr>().map_err(|_| ERROR)?;
    let target = format!("{:08X}:{PORT:04X}", u32::from_le_bytes(ip.octets()));
    let table = std::fs::read_to_string("/proc/net/tcp").map_err(|_| ERROR)?;
    if !table.lines().any(|l| {
        let mut parts = l.split_whitespace();
        parts.nth(1) == Some(target.as_str()) && parts.nth(1) == Some("0A")
    }) {
        return Err("Нет слушателя TCP REDIRECT");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_selects_backend_and_rejects_mismatches() {
        for armv7 in [false, true] {
            assert!(supported("tun", armv7));
            assert_eq!(supported("redirect", armv7), !armv7);
            assert_eq!(supported("redirect-legacy", armv7), armv7);
            assert!(!supported("", armv7));
            assert!(!supported("auto", armv7));
        }
    }
    #[test]
    fn generated_rules_do_not_change_panel_or_udp() {
        let net = veth::default_network();
        let mut config = crate::bootstrap::baseline()["main"].clone();
        config["listeners"] =
            json!([{"name":"old","type":"socks","listen":"127.0.0.1","port":19075}]);
        let old = config.clone();
        inject(&mut config, net).unwrap();
        inject(&mut config, net).unwrap();
        for field in [
            "rules",
            "dns",
            "proxy-groups",
            "proxies",
            "external-controller",
            "allow-lan",
        ] {
            assert_eq!(config[field], old[field]);
        }
        assert_eq!(config["listeners"][0], old["listeners"][0]);
        assert_eq!(config["listeners"].as_array().unwrap().len(), 2);
        assert_eq!(config["listeners"][1]["udp"], false);
        assert_eq!(config["listeners"][1]["listen"], net.ip);
        assert_eq!(config["tun"]["gso"], true);
        let script = program("uvpn-main-veth", net).unwrap();
        let numeric = script
            .replace("ct status dnat", "ct status 0x20")
            .replace("counter ", "counter packets 0 bytes 0 ");
        assert!(verify_table(&numeric, "uvpn-main-veth", net).is_ok());
        assert!(verify_table(&script, "uvpn-main-veth", net).is_ok());
        assert!(verify_table(&numeric.replace("0x20", "0x40"), "uvpn-main-veth", net).is_err());
        assert!(verify_table(&numeric.replace(" drop", " accept"), "uvpn-main-veth", net).is_err());
        for fragment in [
            "ip protocol != tcp return",
            "tcp dport 53 return",
            "fib daddr type local return",
            "ip daddr 172.31.41.0/24 return",
            "ct status dnat",
            "counter drop",
            "redirect to :19077",
        ] {
            assert!(script.contains(fragment));
        }
        assert!(!script.contains("10.0.0.35") && !script.contains("172.29.26.10"));
        assert!(program("eth0; x", net).is_err());
    }
    #[test]
    fn no_overwrite_of_other_listeners() {
        for port in [json!(19077), json!("19077"), json!("19070-19080")] {
            let mut cfg = crate::bootstrap::baseline()["main"].clone();
            cfg["listeners"] = json!([{"name":"custom","port":port}]);
            assert_eq!(inject(&mut cfg, veth::default_network()), Err(CONFLICT));
        }
    }
}
