//! Manual, offline RouterOS client policy export. Never send these commands
//! through REST. All source networks are recomputed server-side and all router
//! identifiers are fixed. User names, comments and list names are UI-only.
use super::*;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

const CHAIN: &str = "uvpn-lab-clients";
const FORCED: &str = "uvpn-lab-core";
const SERVERS: &str = "uvpn-lab-servers";
const BYPASS: &str = "uvpn-lab-wan";
const WAN: &str = "uvpn-main-direct";
const SECTIONS: [&str; 5] = [
    "ip firewall address-list",
    "ip firewall nat",
    "ip firewall mangle",
    "ip route",
    "routing table",
];

pub(super) fn validate_lan(p: Prefix) -> Checked<()> {
    let first = Ipv4Addr::from(p.start as u32);
    let last = Ipv4Addr::from((p.end() - 1) as u32);
    if !first.is_private() || !last.is_private() || first.octets()[0] != last.octets()[0] {
        return Err("Выберите частные IPv4-адреса клиентов LAN");
    }
    let service = Prefix::parse(&crate::veth::current().network)?;
    if p.start < service.end() && p.end() > service.start {
        return Err("Клиенты пересекаются со служебной сетью контейнера");
    }
    Ok(())
}

fn guard(out: &mut String, condition: &str, error: &str) {
    let _ = writeln!(out, ":if ({condition}) do={{ :error \"{error}\" }}");
}
fn reject_existing(out: &mut String, section: &str, condition: &str, error: &str) {
    guard(
        out,
        &format!("[:len [/{section} find where {condition}]] > 0"),
        error,
    )
}
fn cleanup() -> String {
    let mut out = String::new();
    for section in SECTIONS {
        let _=writeln!(out,"    :foreach id in=[/{section} find where comment=$tag] do={{ /{section} remove $id }}");
    }
    out
}

#[cfg(test)]
fn generate(net: &Network, args: &Value, view: &Value) -> Checked<Value> {
    generate_with_servers(net, args, view, &BTreeSet::new())
}
pub(in crate::network) fn generate_with_servers(net: &Network, args: &Value, view: &Value,
    servers: &crate::vpn::endpoints::Servers) -> Checked<Value> {
    crate::vpn::endpoints::check(servers)?;
    if view["pending"] == true {
        return Err("Сначала примените или отмените общий черновик");
    }
    let Some(keys) = args["keys"].as_array().filter(|v| !v.is_empty()) else {
        return Err("Явно отметьте клиентов для выгрузки");
    };
    let ids: BTreeSet<_> = keys.iter().filter_map(Value::as_str).collect();
    if ids.len() != keys.len() || ids.len() > 512 {
        return Err("Проверьте выбранные политики");
    }
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    let mut count = 0u64;
    let mut core = false;
    let mut bypass = false;
    // Resolve overlap across ALL rows, including unselected exceptions.
    for (p, row) in clients(net, None)? {
        if !ids.contains(row.id.as_str()) {
            continue;
        }
        validate_lan(p)?;
        let name =
            match row.route.as_str() {
                "RULES" => return Err(
                    "«По правилам сценария» является исключением и сохраняет действующий маршрут",
                ),
                "BYPASS" => {
                    bypass = true;
                    BYPASS
                }
                _ => {
                    core = true;
                    FORCED
                }
            };
        seen.insert(row.id.as_str());
        count += p.end() - p.start;
        list.push((p.text(), name));
    }
    if seen != ids {
        return Err("Клиент отключён, удалён или полностью перекрыт более точной политикой");
    }
    if list.len() > 256 {
        return Err("Более 256 фрагментов сети, сократите выбор для RSC");
    }
    let dns = args["dns"] == true;
    if dns && !core {
        return Err("Перенаправление DNS доступно только для клиентов через контейнер");
    }
    list.sort_unstable();
    let veth = crate::veth::current();
    let ip = &veth.ip;
    let mut hash = Sha256::new();
    hash.update(veth.cidr.as_bytes());
    hash.update(veth.gateway.as_bytes());
    hash.update([u8::from(dns)]);
    for server in servers {
        hash.update(server.as_bytes());
        hash.update([0]);
    }
    for (source, name) in &list {
        hash.update(source.as_bytes());
        hash.update(name.as_bytes());
    }
    let id = format!("{:x}", hash.finalize())[..16].to_owned();
    let intro = format!("{{\n:local tag \"uvpn-lab:client:{id}\"\n");
    let undo = cleanup();
    let rollback = format!("{intro}{undo}:put \"Removed the selected lab client policy\"\n}}\n");
    let mut out = intro;
    out.push_str("# Manual import only. Review in Safe Mode. Does not grant firewall access.\n");
    guard(
        &mut out,
        "[:len [/interface list find where name=\"LAN\"]] != 1",
        "Missing LAN interface list",
    );
    guard(
        &mut out,
        "[:len [/interface list member find where list=\"LAN\"]] = 0",
        "Empty LAN interface list",
    );
    guard(
        &mut out,
        &format!("[:len [/ip address find where address=\"{}\" and !disabled]] != 1", veth.bridge),
        "Unexpected container subnet",
    );
    reject_existing(
        &mut out,
        "ip firewall filter",
        "action=fasttrack-connection and !disabled",
        "Review FastTrack exclusions first",
    );
    reject_existing(
        &mut out,
        "ip firewall mangle",
        "chain=prerouting and action=jump and !disabled",
        "Existing prerouting jump",
    );
    reject_existing(
        &mut out,
        "ip firewall mangle",
        "chain=prerouting and action=mark-routing and !disabled",
        "Existing routing marks",
    );
    reject_existing(
        &mut out,
        "ip firewall mangle",
        &format!("chain=\"{CHAIN}\""),
        "Client chain already exists",
    );
    reject_existing(
        &mut out,
        "ip firewall mangle",
        &format!("jump-target=\"{CHAIN}\""),
        "Client chain already referenced",
    );
    for name in [FORCED, BYPASS, SERVERS] {
        reject_existing(
            &mut out,
            "ip firewall address-list",
            &format!("list=\"{name}\""),
            "Client list already exists",
        );
        // A list may have no members yet still be referenced by an ACL.
        for table in [
            "ip firewall filter",
            "ip firewall nat",
            "ip firewall mangle",
            "ip firewall raw",
        ] {
            for field in ["src-address-list", "dst-address-list"] {
                reject_existing(
                    &mut out,
                    table,
                    &format!("{field}=\"{name}\""),
                    "Existing client ACL reference",
                );
            }
        }
    }
    for path in SECTIONS {
        reject_existing(
            &mut out,
            path,
            "comment=$tag",
            "Policy already present; review rollback first",
        )
    }
    if core {
        reject_existing(
            &mut out,
            "routing table",
            &format!("name=\"{CHAIN}\""),
            "Policy routing table already exists",
        );
        guard(
            &mut out,
            &format!("[/ping address={ip} count=2] = 0"),
            "Container is not responding",
        );
    }
    if bypass || (core && !servers.is_empty()) {
        guard(&mut out,&format!("[:len [/ip route find where routing-table=\"{WAN}\" and dst-address=\"0.0.0.0/0\" and active=yes]] = 0"),"Missing active direct WAN default route");
    }
    if dns {
        reject_existing(
            &mut out,
            "ip firewall nat",
            "chain=dstnat and dst-port=\"53\" and !disabled",
            "Review existing DNS interception first",
        );
    }
    out.push_str(":do {\n");
    if core {
        for server in servers {
            let _=writeln!(out,"    /ip firewall address-list add list=\"{SERVERS}\" address={server} disabled=yes comment=$tag");
        }
    }
    // All packet matches use disabled, isolated address-list records. No
    // policy becomes reachable until the final enable command.
    for (source, name) in &list {
        let _=writeln!(out,"    /ip firewall address-list add list=\"{name}\" address={source} disabled=yes comment=$tag");
    }
    if core {
        let _ = writeln!(
            out,
            "    /routing table add name=\"{CHAIN}\" fib=yes comment=$tag"
        );
        let _=writeln!(out,"    /ip route add dst-address=0.0.0.0/0 gateway={ip}@main routing-table=\"{CHAIN}\" comment=$tag");
        out.push_str("    :delay 1s\n");
        let _=writeln!(out,"    :if ([:len [/ip route find where comment=$tag and active=yes]] != 1) do={{ :error \"Inactive container route\" }}");
    }
    let mangle = format!("    /ip firewall mangle add chain=\"{CHAIN}\"");
    for network in [
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "127.0.0.0/8",
        "169.254.0.0/16",
        "224.0.0.0/3",
    ] {
        let _ = writeln!(
            out,
            "{mangle} dst-address={network} action=return comment=$tag"
        );
    }
    let _ = writeln!(
        out,
        "{mangle} dst-address-type=local action=return comment=$tag"
    );
    if dns {
        for protocol in ["udp", "tcp"] {
            let _=writeln!(out,"{mangle} src-address-list=\"{FORCED}\" protocol={protocol} dst-port=53 action=return comment=$tag");
            let _=writeln!(out,"    /ip firewall nat add chain=dstnat in-interface-list=LAN src-address-list=\"{FORCED}\" protocol={protocol} dst-port=53 action=dst-nat to-addresses={ip} to-ports=53 comment=$tag");
        }
    }
    if bypass {
        let _=writeln!(out,"{mangle} src-address-list=\"{BYPASS}\" dst-address=198.18.0.0/16 action=return comment=$tag");
    }
    if core && !servers.is_empty() {
        let _=writeln!(out,"{mangle} src-address-list=\"{FORCED}\" dst-address-list=\"{SERVERS}\" action=mark-routing new-routing-mark=\"{WAN}\" passthrough=no comment=$tag");
    }
    for (enabled, name, table) in [(core, FORCED, CHAIN), (bypass, BYPASS, WAN)] {
        if enabled {
            let _=writeln!(out,"{mangle} src-address-list=\"{name}\" action=mark-routing new-routing-mark=\"{table}\" passthrough=no comment=$tag");
            let _=writeln!(out,"    /ip firewall mangle add chain=prerouting in-interface-list=LAN src-address-list=\"{name}\" connection-nat-state=\"!dstnat\" action=jump jump-target=\"{CHAIN}\" comment=$tag");
        }
    }
    let _ = writeln!(
        out,
        "    /ip firewall address-list enable [find where comment=$tag]"
    );
    let _ = writeln!(
        out,
        "}} on-error={{\n{undo}    :error \"Client policy failed; verify rollback\"\n}}"
    );
    out.push_str(":put \"Client policy enabled. Check fresh sessions.\"\n}\n");
    let networks: Vec<_> = list
        .iter()
        .map(|(s, n)| json!({"source":s,"bypass":*n==BYPASS}))
        .collect();
    Ok(
        json!({"ok":true,"id":id,"addresses":count,"dns":dns,"networks":networks,
        "install":out.replace('\n',"\r\n"),"rollback":rollback.replace('\n',"\r\n")}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(key: &str, ip: &str, route: &str) -> Value {
        json!({"address":ip,"id":key,"enabled":true,"route":route,
            "list":"injection //","name":"user\"; $bad"})
    }
    fn export(rows: Value, args: Value) -> Checked<Value> {
        let net = read(&json!({"clients":rows}))?;
        generate(&net, &args, &json!({}))
    }
    #[test]
    fn no_implicit_export_or_draft() {
        let rows = json!([row("a", "10.0.0.35", "SELECTOR")]);
        assert!(export(rows.clone(), json!({})).is_err());
        assert!(export(rows.clone(), json!({"keys":[]})).is_err());
        assert!(export(rows.clone(), json!({"keys":["b"]})).is_err());
        assert!(export(rows.clone(), json!({"keys":["a","a"]})).is_err());
        let net = read(&json!({"clients":rows})).unwrap();
        assert!(generate(&net, &json!({"keys":["a"]}), &json!({"pending":true})).is_err());
        for network in [
            "8.8.8.8",
            crate::veth::current().ip.as_str(),
            crate::veth::current().network.as_str(),
            "10.0.0.1;invalid",
        ] {
            assert!(export(
                json!([row("a", network, "SELECTOR")]),
                json!({"keys":["a"]})
            )
            .is_err())
        }
    }
    #[test]
    fn scoped_activation_and_matching_cleanup() {
        let rows = json!([
            row("a", "10.0.0.32/29", "SELECTOR"),
            row("b", "10.0.0.35", "RULES"),
            row("c", "10.0.0.36", "BYPASS"),
            row("x", "10.0.1.1", "SELECTOR")
        ]);
        let result = export(rows.clone(), json!({"keys":["a","c"],"dns":true})).unwrap();
        let body = result["install"].as_str().unwrap();
        let undo = result["rollback"].as_str().unwrap();
        assert!(!body.contains("10.0.0.35"));
        assert!(!body.contains("10.0.1.1"));
        assert!(!body.contains("injection"));
        assert!(!body.contains("$bad"));
        assert_eq!(result["addresses"], 7);
        for row in result["networks"].as_array().unwrap() {
            let p = Prefix::parse(row["source"].as_str().unwrap()).unwrap();
            assert!(!p.matches(ipv4("10.0.0.35").unwrap()));
            assert_eq!(row["bypass"], p.matches(ipv4("10.0.0.36").unwrap()));
        }
        assert!(body.contains("chain=prerouting in-interface-list=LAN src-address-list="));
        assert!(body.contains("active=yes"));
        let veth = crate::veth::current();
        assert!(body.contains(&format!("address=\"{}\"", veth.bridge)));
        assert!(body.contains(&format!("address={} count=2", veth.ip)));
        assert!(body.contains(&format!("gateway={}@main", veth.ip)));
        assert_eq!(body.matches(&format!("to-addresses={} to-ports=53", veth.ip)).count(), 2);
        // On RouterOS 7.25.1, !disabled also matches enabled firewall rules
        // missed by the disabled=no comparison.
        assert!(!body.contains("disabled=no"));
        for guard in [
            "action=fasttrack-connection and !disabled",
            "chain=prerouting and action=jump and !disabled",
            "chain=prerouting and action=mark-routing and !disabled",
            r#"chain=dstnat and dst-port="53" and !disabled"#,
        ] {
            assert!(body.contains(guard), "{guard}");
        }
        assert!(!body.contains("firewall filter add"));
        assert!(body.find("enable [find").unwrap() > body.rfind("action=jump").unwrap());
        assert!(body.contains("on-error={"));
        for line in undo.lines().filter(|v| v.contains(" remove ")) {
            assert!(line.contains("find where comment=$tag"));
            assert!(body.contains(line));
        }
        for script in [body, undo] {
            assert!(script.contains(result["id"].as_str().unwrap()));
            assert_eq!(script.matches('{').count(), script.matches('}').count());
            assert!(script.is_ascii());
            assert!(!script.contains("disable [find"));
        }
        let no_dns = export(rows, json!({"keys":["a"]})).unwrap();
        assert_ne!(no_dns["id"], result["id"]);
        assert_eq!(no_dns["addresses"], 6);
        assert!(!no_dns["install"]
            .as_str()
            .unwrap()
            .contains("action=dst-nat"));
    }
    #[test]
    fn scenario_range_export_respects_host_exceptions_and_port_forwarding() {
        let rows = json!([
            row("a","10.0.0.1-10.0.0.12","SCENARIO:6973dddd3ef9cb6a:CHANNEL-private"),
            row("x","10.0.0.1","RULES"),
            row("z","10.0.0.12","BYPASS")
        ]);
        let result = export(rows, json!({"keys":["a","z"],"dns":true})).unwrap();
        assert_eq!(result["addresses"], 11);
        let script = result["install"].as_str().unwrap();
        assert!(!script.contains("CHANNEL-private"));
        assert_eq!(script.matches("connection-nat-state=\"!dstnat\" action=jump").count(), 2);
        for row in result["networks"].as_array().unwrap() {
            let p = Prefix::parse(row["source"].as_str().unwrap()).unwrap();
            assert!(!p.matches(ipv4("10.0.0.1").unwrap()));
            assert_eq!(row["bypass"], p.matches(ipv4("10.0.0.12").unwrap()));
        }
    }

    #[test]
    fn bypass_never_creates_gateway_or_dns() {
        let rows = json!([row("b", "192.168.3.2-192.168.3.7", "BYPASS")]);
        let result = export(rows.clone(), json!({"keys":["b"]})).unwrap();
        assert_eq!(result["addresses"], 6);
        let text = result["install"].as_str().unwrap();
        assert!(text.contains("new-routing-mark=\"uvpn-main-direct\""));
        assert!(text.contains("dst-address=198.18.0.0/16 action=return"));
        assert!(!text.contains("gateway="));
        assert!(export(rows, json!({"keys":["b"],"dns":true})).is_err());
    }
}
