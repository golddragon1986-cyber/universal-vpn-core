//! Read-only simulation for a new LAN flow. Unknown matchers or ambiguous
//! next hops must never suppress the conditional trace inside Mihomo.
use super::*;

const MANGLE: &str = "ip/firewall/mangle";
const NAT: &str = "ip/firewall/nat";
const LOCAL: &str = "ip/address";
const UNKNOWN: &str = "Путь зависит от других правил или состояния RouterOS.";
const MISSING: &str = "Для проверки маршрута укажите IP назначения, порт и транспорт.";

pub(crate) fn diagnose(client: &str, ip: &str, port: u16, network: &str) -> Checked<Value> {
    inspect_flow(&Session::new()?, client, ip, port, network)
}

pub(super) fn inspect_flow(
    api: &impl Rest,
    client: &str,
    ip: &str,
    port: u16,
    network: &str,
) -> Checked<Value> {
    let src = client
        .parse::<Ipv4Addr>()
        .map_err(|_| "Проверьте IPv4-адрес")?;
    let dst = if ip.is_empty() {
        None
    } else {
        Some(ip.parse::<Ipv4Addr>().map_err(|_| "Проверьте IPv4-адрес")?)
    };
    // Unknown matchers make a path conditional: do not project columns
    // away from rules on chains that this simulator can actually visit.
    let nat = select::rows(api, NAT, "", select::eq("chain","dstnat"))?;
    let mangle = select::rows(api, MANGLE, "", select::any([
        select::eq("chain","prerouting"), select::service("chain")
    ]))?;
    let mut names = BTreeSet::from([crate::install_profile::lan()]);
    for row in list(&nat)?.iter().chain(list(&mangle)?).filter(|r|enabled(r)) {
        for k in ["src-address-list","dst-address-list"] {
            let name = s(row,k).trim_start_matches('!');
            if !name.is_empty() { names.insert(name); }
        }
    }
    let acl = select::one_of(api, ACL, "list,address,disabled,invalid", "list", names)?;
    let addresses = select::fields(api, LOCAL, "address,disabled,invalid")?;
    let rules = select::fields(api, RULE, "src-address,dst-address,routing-mark,disabled,invalid")?;
    let routes = select::rows(api, ROUTE,
        "active,disabled,invalid,routing-table,dst-address,ecmp,blackhole,unreachable,prohibit,gateway,connect,connected",
        select::eq("active","true"))?;
    let locals = list(&addresses)?;
    let local = |ip| {
        locals.iter().any(|r| {
            enabled(r)
                && s(r, "address")
                    .split('/')
                    .next()
                    .and_then(|v| v.parse::<Ipv4Addr>().ok())
                    == Some(ip)
        })
    };
    let flow = Flow {
        src,
        dst,
        port,
        local: dst.is_some_and(local),
        acl: list(&acl)?,
        mangle: list(&mangle)?,
        nat: list(&nat)?,
        rules: list(&rules)?,
        routes: list(&routes)?,
    };
    let Some(source) = flow.source() else {
        return Ok(result(
            "outside",
            "Клиент не входит в активные списки RouterOS.",
            &[],
        ));
    };
    if local(src) || Some(src) == dst {
        return Ok(result("conditional", UNKNOWN, &[]));
    }
    let trace = |proto| {
        let mut path = vec!["LAN".into(), "prerouting".into()];
        match flow.lookup(proto, &mut path) {
            Ok((mode, reason)) => result(mode, reason, &path),
            Err(reason) => result("conditional", reason, &path),
        }
    };
    let mut reply = if network.is_empty() {
        let tcp = trace("tcp");
        let udp = trace("udp");
        if tcp == udp {
            tcp
        } else {
            result("conditional", MISSING, &[])
        }
    } else {
        trace(network)
    };
    reply["source"] = source.into();
    Ok(reply)
}

fn result(mode: &str, reason: &str, path: &[String]) -> Value {
    json!({"mode":mode,"certain":matches!(mode,""|"bypass"|"dns"),"reason":reason,"router_path":path})
}

fn enabled(r: &Value) -> bool {
    !yes(&r["disabled"]) && !yes(&r["invalid"])
}
fn own_chain(name: &str) -> bool {
    name.strip_prefix("uvpn-rc-")
        .is_some_and(|h| h.len() == 12 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}
fn contains(net: &str, addr: Ipv4Addr) -> bool {
    if net == "0.0.0.0/0" {
        return true;
    }
    let n = u32::from(addr);
    if let Some((a, b)) = net.split_once('-') {
        return a.parse::<Ipv4Addr>().is_ok_and(|v| v <= addr)
            && b.parse::<Ipv4Addr>().is_ok_and(|v| v >= addr);
    }
    net_parts(net, false).is_ok_and(|(lo, hi)| lo <= n && n <= hi)
}
fn number(v: &Value) -> Option<u16> {
    v.as_u64()
        .and_then(|n| n.try_into().ok())
        .or_else(|| v.as_str()?.parse().ok())
}
fn port_applies(v: &Value, port: u16) -> Checked<bool> {
    if let Some(n) = number(v) {
        return Ok(n == port);
    }
    let value = v.as_str().ok_or(UNKNOWN)?;
    let mut found = false;
    for token in value.trim_start_matches('!').split(',') {
        let (lo, hi) = token.split_once('-').unwrap_or((token, token));
        let lo = lo.parse::<u16>().map_err(|_| UNKNOWN)?;
        let hi = hi.parse::<u16>().map_err(|_| UNKNOWN)?;
        found |= (lo..=hi).contains(&port);
    }
    Ok(found != value.starts_with('!'))
}

struct Flow<'a> {
    src: Ipv4Addr,
    dst: Option<Ipv4Addr>,
    port: u16,
    local: bool,
    acl: &'a [Value],
    mangle: &'a [Value],
    nat: &'a [Value],
    rules: &'a [Value],
    routes: &'a [Value],
}

impl Flow<'_> {
    fn listed(&self, name: &str, addr: Ipv4Addr) -> bool {
        self.acl
            .iter()
            .any(|r| enabled(r) && r["list"] == name && contains(s(r, "address"), addr))
    }

    fn source(&self) -> Option<&str> {
        let find = |name: &str| {
            self.acl
                .iter()
                .filter(|r| enabled(r) && r["list"] == name)
                .map(|r| s(r, "address"))
                .filter(|net| contains(net, self.src))
                .min_by_key(|net| {
                    net_parts(net, false)
                        .map(|(a, z)| z - a)
                        .unwrap_or(u32::MAX)
                })
        };
        self.mangle
            .iter()
            .filter(|r| {
                enabled(r)
                    && r["chain"] == "prerouting"
                    && r["action"] == "jump"
                    && own_chain(s(r, "jump-target"))
            })
            .chain(self.nat.iter().filter(|r| {
                enabled(r)
                    && r["chain"] == "dstnat"
                    && r["action"] == "dst-nat"
                    && r["to-addresses"] == veth_ip()
                    && number(&r["dst-port"]) == Some(53)
            }))
            .find_map(|r| find(s(r, "src-address-list")))
            .or_else(|| find(crate::install_profile::lan()))
    }

    fn matches(&self, r: &Value, proto: &str) -> Checked<bool> {
        if !enabled(r) {
            return Ok(false);
        }
        let check = |v: &str, matched: bool| v.is_empty() || matched != v.starts_with('!');
        let plain = |k| s(r, k).trim_start_matches('!');
        if !check(
            s(r, "protocol"),
            plain("protocol") == proto
                || matches!((plain("protocol"), proto), ("6", "tcp") | ("17", "udp")),
        ) || !check(
            s(r, "src-address"),
            contains(plain("src-address"), self.src),
        ) || !check(
            s(r, "src-address-list"),
            self.listed(plain("src-address-list"), self.src),
        ) || matches!(s(r, "in-interface-list"), "WAN" | "!LAN")
            || s(r, "connection-nat-state") == "dstnat"
        {
            return Ok(false);
        }
        let dp = &r["dst-port"];
        if !dp.is_null() && dp != "" {
            if self.port == 0 {
                return Err(MISSING);
            }
            if !port_applies(dp, self.port)? {
                return Ok(false);
            }
        }
        if !s(r, "dst-address").is_empty()
            && !check(
                s(r, "dst-address"),
                contains(plain("dst-address"), self.dst.ok_or(MISSING)?),
            )
        {
            return Ok(false);
        }
        if !s(r, "dst-address-list").is_empty()
            && !check(
                s(r, "dst-address-list"),
                self.listed(plain("dst-address-list"), self.dst.ok_or(MISSING)?),
            )
        {
            return Ok(false);
        }
        match s(r, "dst-address-type") {
            "" => (),
            "local" | "!local" if self.dst.is_none() => return Err(MISSING),
            "local" | "!local" if !check(s(r, "dst-address-type"), self.local) => return Ok(false),
            "local" | "!local" => (),
            _ => return Err(UNKNOWN),
        }
        // Only model the conditions emitted by this installer and capture.rs.
        if !matches!(s(r, "in-interface-list"), "" | "LAN" | "!WAN")
            || !matches!(s(r, "connection-nat-state"), "" | "!dstnat")
            || r.as_object().ok_or(UNKNOWN)?.iter().any(|(k, v)| {
                !v.is_null()
                    && v != ""
                    && !matches!(
                        k.as_str(),
                        ".id"
                            | "bytes"
                            | "packets"
                            | "dynamic"
                            | "disabled"
                            | "invalid"
                            | "comment"
                            | "log"
                            | "log-prefix"
                            | "chain"
                            | "action"
                            | "protocol"
                            | "in-interface-list"
                            | "connection-nat-state"
                            | "src-address"
                            | "src-address-list"
                            | "dst-address"
                            | "dst-address-list"
                            | "dst-address-type"
                            | "dst-port"
                            | "jump-target"
                            | "new-routing-mark"
                            | "passthrough"
                            | "to-addresses"
                            | "to-ports"
                    )
            })
        {
            return Err(UNKNOWN);
        }
        Ok(true)
    }

    fn mark<'a>(
        &'a self,
        chain: &str,
        proto: &str,
        path: &mut Vec<String>,
    ) -> Checked<Option<&'a str>> {
        for r in self.mangle.iter().filter(|r| r["chain"] == chain) {
            if !self.matches(r, proto)? {
                continue;
            }
            match s(r, "action") {
                "jump" if chain == "prerouting" && own_chain(s(r, "jump-target")) => {
                    let next = s(r, "jump-target");
                    path.push(next.into());
                    if let Some(table) = self.mark(next, proto, path)? {
                        return Ok(Some(table));
                    }
                }
                "return" => {
                    path.push("return".into());
                    return Ok(None);
                }
                "accept" => return Ok(Some("main")),
                "mark-routing"
                    if matches!(s(r, "passthrough"), "no" | "false")
                        || r["passthrough"] == false =>
                {
                    let table = s(r, "new-routing-mark");
                    if table != BYPASS && !(table == chain && own_chain(chain)) {
                        return Err(UNKNOWN);
                    }
                    path.push(format!("mark-routing · {table}"));
                    return Ok(Some(table));
                }
                "passthrough" | "log" => (),
                _ => return Err(UNKNOWN),
            }
        }
        Ok(None)
    }

    fn lookup(&self, proto: &str, path: &mut Vec<String>) -> Checked<(&'static str, &'static str)> {
        let table = self.mark("prerouting", proto, path)?.unwrap_or("main");
        for r in self.nat.iter().filter(|r| r["chain"] == "dstnat") {
            if !self.matches(r, proto)? {
                continue;
            }
            match s(r, "action") {
                "accept" => break,
                "dst-nat"
                    if table == "main"
                        && self.local
                        && proto == "tcp"
                        && self.port == 19091
                        && r["to-addresses"] == veth_ip()
                        && number(&r["to-ports"]) == Some(9091) =>
                {
                    path.push("dstnat".into());
                    path.push(format!("{}:9091", veth_ip()));
                    return Ok((
                        "bypass",
                        "RouterOS перенаправляет подключение в панель контейнера.",
                    ));
                }
                "dst-nat"
                    if table == "main"
                        && self.port == 53
                        && r["to-addresses"] == veth_ip()
                        && (matches!(number(&r["to-ports"]), Some(53 | 1055))
                            || r["to-ports"].is_null()
                            || r["to-ports"] == "") =>
                {
                    let port = number(&r["to-ports"]).unwrap_or(53);
                    path.push("dstnat".into());
                    path.push(format!("{}:{port}", veth_ip()));
                    return Ok(("dns", "RouterOS отправляет DNS-запрос в контейнер."));
                }
                "log" | "passthrough" => (),
                _ => return Err(UNKNOWN),
            }
        }
        let dst = self.dst.ok_or(MISSING)?;
        if self.local && table == "main" {
            path.push("input".into());
            return Ok(("bypass", "Адрес принадлежит самому роутеру."));
        }
        if self.rules.iter().any(|r| {
            enabled(r)
                && (s(r, "src-address").is_empty() || contains(s(r, "src-address"), self.src))
                && (s(r, "dst-address").is_empty() || contains(s(r, "dst-address"), dst))
                && (s(r, "routing-mark").is_empty() || r["routing-mark"] == table)
        }) {
            return Err(UNKNOWN);
        }
        // RouterOS has already selected active routes by distance. Apply
        // longest-prefix matching within the selected table, excluding ECMP.
        let mut choices = vec![];
        let mut best = 0;
        for r in self
            .routes
            .iter()
            .filter(|r| enabled(r) && yes(&r["active"]))
        {
            let name = s(r, "routing-table");
            let net = s(r, "dst-address");
            if !(name == table || name.is_empty() && table == "main") || !contains(net, dst) {
                continue;
            }
            let len = net
                .split_once('/')
                .map_or(32, |(_, n)| n.parse::<u8>().unwrap_or(32));
            if len > best {
                choices.clear();
                best = len
            }
            if len == best {
                choices.push(r)
            }
        }
        let [route] = choices.as_slice() else {
            return Err(UNKNOWN);
        };
        if ["ecmp", "blackhole", "unreachable", "prohibit"]
            .iter()
            .any(|&k| yes(&route[k]))
        {
            return Err(UNKNOWN);
        }
        let via = s(route, "gateway");
        let gateway = via.split(['@', '%']).next().unwrap_or("");
        let prefix = s(route, "dst-address");
        path.push(format!("{table} · {prefix}"));
        if gateway == veth_ip() && !via.contains(',') {
            path.push(veth_ip().into());
            return Ok(("", "RouterOS отправляет пакет через контейнер."));
        }
        let connected = yes(&route["connect"]) || yes(&route["connected"]);
        let default_route = best == 0 && gateway.parse::<Ipv4Addr>().is_ok() && !via.contains(',');
        if !gateway.is_empty()
            && ((table == BYPASS || table == "main") && default_route
                || table == "main" && connected)
        {
            return Ok(("bypass", "Выбран маршрут RouterOS в обход контейнера."));
        }
        Err(UNKNOWN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CHAIN: &str = "uvpn-rc-123456abcdef";
    const CLIENT: &str = "10.0.0.35";
    const NET: &str = "uvpn-main-lan";

    struct Mock(Value);
    impl Rest for Mock {
        fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
            if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
            assert_eq!(method, "GET");
            assert!(body.is_null());
            Ok(self.0.get(path).expect("fixed RouterOS endpoint").clone())
        }
    }

    fn router() -> Mock {
        Mock(json!({
            (ACL):[{"list":NET,"address":"10.0.0.0/24"}],
            (MANGLE):[],
            (NAT):[{"chain":"dstnat","action":"dst-nat","protocol":"udp","src-address-list":NET,
                "in-interface-list":"LAN","dst-port":"53","to-addresses":veth_ip(),"to-ports":53}],
            (LOCAL):[{"address":"10.0.0.1/24"}],
            (RULE):[{"src-address":veth_ip(),"table":BYPASS,"action":"lookup-only-in-table"}],
            (ROUTE):[
                {"active":"true","gateway":"192.168.1.1","dst-address":"0.0.0.0/0","routing-table":"main"},
                {"active":"true","gateway":"bridge","connect":true,"dst-address":"10.0.0.0/24","routing-table":"main"},
                {"active":true,"gateway":veth_ip(),"dst-address":"198.18.0.0/16","routing-table":"main"},
                {"active":true,"gateway":format!("{}@main",veth_ip()),"dst-address":"0.0.0.0/0","routing-table":CHAIN},
                {"active":true,"gateway":"192.168.1.1","dst-address":"0.0.0.0/0","routing-table":BYPASS}
            ]
        }))
    }
    fn captured() -> Mock {
        let mut r = router();
        r.0[MANGLE] = json!([
            {"chain":"prerouting","action":"jump","in-interface-list":"LAN","connection-nat-state":"!dstnat","src-address-list":NET,"jump-target":CHAIN},
            {"chain":CHAIN,"action":"return","dst-address":"10.0.0.0/8"},
            {"chain":CHAIN,"action":"return","dst-address-type":"local"},
            {"chain":CHAIN,"action":"accept","src-address-list":NET,"protocol":"udp","dst-port":"53"},
            {"chain":CHAIN,"action":"mark-routing","src-address-list":NET,"new-routing-mark":CHAIN,"passthrough":"false"}
        ]);
        r
    }
    impl Mock {
        fn trace(&self, dst: &str, port: u16, proto: &str) -> Value {
            inspect_flow(self, CLIENT, dst, port, proto).unwrap()
        }
    }

    #[test]
    fn panel_port_is_not_a_proxy_connection() {
        let mut api = captured();
        api.0[NAT]
            .as_array_mut()
            .unwrap()
            .push(json!({"chain":"dstnat","action":"dst-nat",
            "in-interface-list":"LAN","dst-address":"10.0.0.1","protocol":"tcp","dst-port":"19091",
            "to-addresses":veth_ip(),"to-ports":"9091"}));
        let v = api.trace("10.0.0.1", 19091, "tcp");
        assert_eq!(v["mode"], "bypass");
        assert_eq!(
            v["router_path"].as_array().unwrap().last().unwrap(),
            &format!("{}:9091", veth_ip())
        );
    }
    #[test]
    fn active_prefix_and_unrelated_nat_ranges() {
        let mut api = router();
        api.0[ACL].as_array_mut().unwrap().extend([
            json!({"list":NET,"address":"10.0.0.32/28"}),
            json!({"list":NET,"address":CLIENT,"disabled":"yes"}),
        ]);
        api.0[NAT].as_array_mut().unwrap().insert(
            0,
            json!({
                "chain":"dstnat","action":"redirect","dst-port":"80-90,8080","protocol":"tcp"
            }),
        );
        let hit = api.trace("198.18.1.1", 443, "tcp");
        assert_eq!(hit["source"], "10.0.0.32/28");
        assert_eq!(hit["mode"], "");
        assert_eq!(api.trace("198.18.1.1", 81, "tcp")["mode"], "conditional");
        assert_eq!(api.trace("198.18.1.1", 8080, "tcp")["mode"], "conditional");
    }

    #[test]
    fn disabled_sources_are_not_matched() {
        let mut api = captured();
        api.0[ACL][0]["disabled"] = "true".into();
        let reply = api.trace("1.1.1.1", 443, "tcp");
        assert_eq!(reply["mode"], "outside");
        assert_eq!(reply["certain"], false);
    }

    #[test]
    fn selected_table_and_local_returns() {
        let mut api = captured();
        let result = api.trace("1.1.1.1", 443, "");
        assert_eq!(result["mode"], "");
        assert_eq!(result["certain"], true);
        assert!(result["router_path"].to_string().contains(CHAIN));
        for ip in ["10.0.0.1", "10.0.0.99"] {
            assert_eq!(api.trace(ip, 443, "tcp")["mode"], "bypass");
        }
        api.0[MANGLE].as_array_mut().unwrap().insert(
            3,
            json!({"chain":CHAIN,"action":"mark-routing",
            "src-address":CLIENT,"new-routing-mark":BYPASS,"passthrough":false}),
        );
        assert_eq!(api.trace("1.1.1.1", 443, "tcp")["mode"], "bypass");
        api.0[MANGLE][3]["disabled"] = true.into();
        assert_eq!(api.trace("1.1.1.1", 443, "tcp")["mode"], "");
    }

    #[test]
    fn dns_nat_precedes_local_input_and_first_action_wins() {
        let mut api = captured();
        for ip in ["10.0.0.1", "1.1.1.1"] {
            assert_eq!(api.trace(ip, 53, "udp")["mode"], "dns");
            assert_eq!(api.trace(ip, 53, "")["mode"], "conditional");
        }
        api.0[NAT][0]["to-ports"] = 1055.into();
        assert!(api.trace("10.0.0.1", 53, "udp")["router_path"]
            .to_string()
            .contains(":1055"));
        api.0[NAT].as_array_mut().unwrap().insert(
            0,
            json!({"chain":"dstnat","action":"accept","src-address":CLIENT}),
        );
        assert_eq!(api.trace("10.0.0.1", 53, "udp")["mode"], "bypass");
    }

    #[test]
    fn most_specific_active_route_wins_without_forcing_an_unknown_gateway() {
        let mut api = router();
        assert_eq!(api.trace("1.1.1.1", 443, "tcp")["mode"], "bypass");
        assert_eq!(api.trace("198.18.1.1", 443, "tcp")["mode"], "");
        let routes = api.0[ROUTE].as_array_mut().unwrap();
        routes.push(json!({"active":false,"gateway":"192.168.1.1","dst-address":"198.18.1.1/32"}));
        routes.push(json!({"active":true,"gateway":veth_ip(),"dst-address":"95.161.64.0/20"}));
        assert_eq!(api.trace("95.161.64.1", 443, "tcp")["mode"], "");
        assert_eq!(api.trace("198.18.1.1", 443, "tcp")["mode"], "");
        api.0[ROUTE][5]["active"] = true.into();
        assert_eq!(api.trace("198.18.1.1", 443, "tcp")["mode"], "conditional");
    }

    #[test]
    fn exported_prefix_only_marks_lan_and_returns_to_existing_router_policy() {
        let mut api = router();
        api.0[RULE] = json!([]);
        api.0[ROUTE].as_array_mut().unwrap().truncate(3);
        api.0[ROUTE].as_array_mut().unwrap().push(json!({
            "active":true,"gateway":veth_ip(),"dst-address":"91.108.4.0/22","routing-table":CHAIN
        }));
        api.0[ACL].as_array_mut().unwrap().extend([
            json!({"list":"prefixes","address":"91.108.4.0/22"}),
            json!({"list":"servers","address":"91.108.4.17"})
        ]);
        api.0[MANGLE]=json!([
            {"chain":"prerouting","action":"jump","in-interface-list":"LAN","connection-nat-state":"!dstnat",
             "src-address-list":NET,"dst-address-list":"prefixes","jump-target":CHAIN},
            {"chain":CHAIN,"action":"return","dst-address-list":"servers"},
            {"chain":CHAIN,"action":"mark-routing","dst-address-list":"prefixes","src-address-list":NET,
             "new-routing-mark":CHAIN,"passthrough":"false"}
        ]);
        assert_eq!(api.trace("91.108.4.50",443,"tcp")["mode"],"");
        assert_eq!(api.trace("91.108.4.17",443,"tcp")["mode"],"bypass");
        assert_eq!(api.trace("93.184.216.34",443,"tcp")["mode"],"bypass");
        api.0[MANGLE].as_array_mut().unwrap().push(json!({
            "chain":"prerouting","action":"mark-routing","new-routing-mark":"user-wan","passthrough":"no"
        }));
        assert_eq!(api.trace("91.108.4.17",443,"tcp")["mode"],"conditional");
        assert_eq!(api.trace("91.108.4.50",443,"tcp")["mode"],"");
    }

    #[test]
    fn partial_inputs_and_unmanaged_rules_are_conditional() {
        let mut api = captured();
        assert_eq!(api.trace("", 443, "tcp")["mode"], "conditional");
        assert_eq!(api.trace("1.1.1.1", 0, "udp")["mode"], "conditional");
        api.0[RULE] = json!([{"src-address":"10.0.0.0/24","action":"lookup","table":"secret"}]);
        assert_eq!(api.trace("1.1.1.1", 443, "tcp")["mode"], "conditional");
        api.0[RULE] = json!([]);
        api.0[MANGLE].as_array_mut().unwrap().insert(
            0,
            json!({"chain":"prerouting","action":"jump",
            "jump-target":"secret","comment":"private"}),
        );
        let result = api.trace("1.1.1.1", 443, "tcp");
        assert_eq!(result["certain"], false);
        assert!(!result.to_string().contains("secret") && !result.to_string().contains("private"));
    }
}
