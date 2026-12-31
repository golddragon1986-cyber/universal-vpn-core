//! Scoped RouterOS ingress. A replacement is built ahead of its predecessor.
//! The existing 0.7.3 policy and all access lists remain the fallback.
use super::*;
pub(crate) mod audit;
use crate::vpn::endpoints::{self, Servers};
type Prefixes = BTreeMap<String, u16>;
type Sources = BTreeMap<String, bool>; // true = bypass the container
const TABLE: &str = "routing/table";
const FILTER: &str = "ip/firewall/filter";
const NAT: &str = "ip/firewall/nat";
const MANGLE: &str = "ip/firewall/mangle";
const TAG: &str = select::CLIENT_TAG;
const PATHS: [&str; 6] = [TABLE, ROUTE, ACL, FILTER, NAT, MANGLE];
const CONFLICT: &str =
    "Изменены правила клиентов Rust в RouterOS. Сверьте правила перед применением";
const NOT_READY: &str = "RouterOS не подтвердил правила клиентов";
const DNS_PORT: &str = "1055";
#[cfg(test)]
const LAN_LIST: &str = "uvpn-main-lan";

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Delta {
    before: Sources,
    after: Sources,
    // Older inverse journals describe only explicit client policies.
    #[serde(default)]
    before_scenario: bool,
    #[serde(default)]
    after_scenario: bool,
    #[serde(default)]
    before_servers: Servers,
    #[serde(default)]
    after_servers: Servers,
    // Missing flags denote a journal written by a pre-delegation build.
    #[serde(default)]
    before_scoped: bool,
    #[serde(default)]
    after_scoped: bool,
    #[serde(default)]
    before_prefixes: Prefixes,
    #[serde(default)]
    after_prefixes: Prefixes,
}
impl Delta {
    pub(super) fn summary(&self) -> Value {
        json!({"what":"Перехват клиентов","key":"IPv4","action":"Изменить","from":self.before.len() + usize::from(self.before_scenario),"to":self.after.len() + usize::from(self.after_scenario)})
    }
    pub(super) fn display(&self) -> Vec<Value> {
        let desc = |mode: Option<&bool>| match mode {
            None => "По общим правилам",
            Some(true) => "Обход контейнера и его DNS",
            Some(false) => "Через контейнер и его DNS",
        };
        let mut rows: Vec<_> = self.before.keys().chain(self.after.keys()).collect::<BTreeSet<_>>().into_iter()
        .filter_map(|k|{
            let (a,b)=(self.before.get(k),self.after.get(k));
            (a!=b).then(||json!({"what":"Клиент LAN","key":k,"action":if b.is_none(){"Удалить"}else if a.is_none(){"Добавить"}else{"Изменить"},"from":desc(a),"to":desc(b)}))
        }).collect();
        if self.before_scenario != self.after_scenario {
            let path = |on| {
                if on {
                    "Через контейнер"
                } else {
                    "По таблице роутера"
                }
            };
            rows.push(
                json!({"what":"Маршрут клиентов сценария","key":crate::install_profile::lan(),"action":"Изменить",
                "from":path(self.before_scenario),"to":path(self.after_scenario)}),
            );
        }
        if self.before_servers != self.after_servers {
            rows.push(json!({"what":"VPN-серверы вне перехвата","key":"IPv4 / DNS","action":"Изменить",
                "from":self.before_servers.len(), "to":self.after_servers.len()}));
        }
        for net in self.before_prefixes.keys().chain(self.after_prefixes.keys()).collect::<BTreeSet<_>>() {
            let from = self.before_prefixes.get(net);
            let to = self.after_prefixes.get(net);
            if from != to {
                rows.push(json!({"what":"Маршрут LAN","key":net,
                    "action":if to.is_none() {"Удалить"} else if from.is_none() {"Добавить"} else {"Изменить"},
                    "from":from,"to":to}));
            }
        }
        if !self.before_scoped && self.after_scoped {
            rows.push(json!({"what":"Выбор WAN","key":"RouterOS","action":"Изменить"}));
        }
        rows
    }
}
pub(super) fn needed(a: &Value, b: &Value) -> bool {
    [a, b].iter().any(|v| {
        exports(v).is_ok_and(|nets| !nets.is_empty()) || v["vpn_endpoints"].as_array().is_some_and(|s| !s.is_empty())
            || v["scenario_capture"] == true || v["clients"].as_array().is_some_and(|r| !r.is_empty())
    })
}
struct Entry {
    path: &'static str,
    fields: Value,
}
struct Policy {
    name: String,
    tag: String,
    entries: Vec<Entry>,
}
fn checked_sources(data: &Value) -> Checked<Sources> {
    // scenario_capture is derived by the router adapter, never a network editor field.
    let Some(rows) = data.get("clients") else {
        return Ok(Sources::new());
    };
    let out = crate::network::router_clients(&json!({"clients":rows}))?;
    if out.len() > 512 {
        return Err("После учёта исключений получилось более 512 сетей клиентов RouterOS");
    }
    Ok(out)
}

// Match the installed generation, not an unsaved draft or a user-created default.
pub(super) fn managed_prefix(row: &Value) -> bool {
    let Some(tag) = s(row, "comment").strip_prefix(TAG) else {return false};
    let Some((id,_)) = tag.split_once(':') else {return false};
    id.len() == 12 && row["routing-table"] == format!("uvpn-rc-{id}")
        && row["dst-address"] != "0.0.0.0/0"
}

pub(super) fn route_scope(state: &Value, route: &Value) -> Option<Value> {
    let general = state["published_scenario_capture"] == true;
    let sources = checked_sources(&state["modules"]["network"]).ok()?;
    let servers = endpoints::read(&state["published_vpn_endpoints"]).ok()?;
    let prefixes = exports(&published(state).ok()?).ok()?;
    let policy = Policy::build(&sources, general, &servers, &prefixes, true).ok()?;
    if route["routing-table"] != policy.name || route["comment"] != format!("{}1",policy.tag) {
        return None;
    }
    let clients: Vec<_> = sources.into_iter().filter_map(|(net,wan)| (!wan).then_some(net)).collect();
    if !general && clients.is_empty() { return None; }
    Some(json!({"general":general,"clients":clients}))
}

impl Policy {
    #[cfg(test)]
    fn new(sources: &Sources, scenario: bool, servers: &Servers) -> Checked<Self> {
        Self::build(sources, scenario, servers, &Prefixes::new(), true)
    }

    fn build(sources: &Sources, scenario: bool, servers: &Servers, prefixes: &Prefixes, scoped: bool) -> Checked<Self> {
        if !prefixes.is_empty() {
            if !scoped || prefixes.len() > EXPORT_LIMIT { return Err(CONFLICT); }
            let routes: Vec<_> = prefixes.iter().map(|(net,metric)| json!({
                "network":net,"metric":metric,"enabled":true,"export":true
            })).collect();
            if exports(&json!({"routes":routes}))? != *prefixes { return Err(CONFLICT); }
        }
        endpoints::check(servers)?;
        // Check journal data too. No field supplied by a browser selects a REST path,
        // a firewall action, a comment or an interface.
        // Preserve the original digest and exact entry order for existing client rules.
        let mut hash = Sha256::new();
        if scoped && (!prefixes.is_empty() || !servers.is_empty() || sources.values().any(|b| *b)) {
            hash.update(b"routeros-wan-v1\0");
            hash.update(serde_json::to_vec(prefixes).map_err(|_| CONFLICT)?);
        }
        if scenario {
            hash.update(b"scenario\0");
        }
        if !servers.is_empty() {
            hash.update(b"vpn-endpoints-v1\0");
            hash.update(serde_json::to_vec(servers).map_err(|_| CONFLICT)?);
        }
        hash.update(serde_json::to_vec(sources).map_err(|_| CONFLICT)?);
        let digest = format!("{:x}", hash.finalize());
        let name = format!("uvpn-rc-{}", &digest[..12]);
        let tag = format!("{TAG}{}:", &digest[..12]);
        let mut entries = vec![];
        let mut emit = |path, mut fields: Value| {
            fields["comment"] = format!("{tag}{}", entries.len()).into();
            entries.push(Entry { path, fields })
        };
        let modes: BTreeSet<_> = sources.values().copied().collect();
        let group = |b: bool| format!("{name}-{}", if b { "wan" } else { "vpn" });
        let full = scenario || modes.contains(&false);
        if full || !prefixes.is_empty() {
            emit(TABLE, json!({"name":name,"fib":"true"}));
        }
        if full {
            emit(
                ROUTE,
                json!({"dst-address":"0.0.0.0/0","routing-table":name,"gateway":format!("{}@main",veth_ip())}),
            );
        }
        // The table contains only destinations routed to the VETH. There is
        // no provider gateway, and no global route that can capture a reply
        // or a new connection opened by Mihomo itself.
        let exported = format!("{name}-prefixes");
        for (prefix, metric) in prefixes {
            emit(ROUTE, json!({"dst-address":prefix,"routing-table":name,
                "gateway":format!("{}@main", veth_ip()),"distance":metric.to_string()}));
            if !scenario {
                emit(ACL, json!({"list":exported,"address":prefix}));
            }
        }
        let service = net_parts(&crate::veth::current().network, true)?;
        for (net, b) in sources {
            let (a, z) = net_parts(net, true)?;
            if !Ipv4Addr::from(a).is_private()
                || !Ipv4Addr::from(z).is_private()
                || a >> 24 != z >> 24
                || overlaps((a, z), service)
            {
                return Err("Проверьте сеть клиента LAN");
            }
            emit(ACL, json!({"list":group(*b),"address":net}));
        }
        let dest = format!("{name}-servers");
        for server in servers {
            emit(ACL, json!({"list":dest,"address":server}));
        }
        // Explicit groups are disjoint and must match before the broader scenario
        // list. Reuse the base ACL without copying or changing any of its members.
        let mut scopes: Vec<_> = modes.iter().map(|&wan| (group(wan), wan)).collect();
        if scenario {
            scopes.push((crate::install_profile::lan().to_owned(), false));
        }
        // Only established/related flows for the selected LAN clients bypass
        // FastTrack. No change to FastTrack itself or to the default forward policy.
        if !scenario && !prefixes.is_empty() {
            for (lan, dst, iface) in [
                ("src-address-list","dst-address-list","in-interface-list"),
                ("dst-address-list","src-address-list","out-interface-list"),
            ] {
                emit(FILTER,json!({"chain":"forward","action":"accept","connection-state":"established,related",
                    (lan):crate::install_profile::lan(),(dst):exported,(iface):"LAN"}));
            }
        }
        for (acl, wan) in &scopes {
            if scoped && *wan { continue; }
            for (addr, iface) in [
                ("src-address-list", "in-interface-list"),
                ("dst-address-list", "out-interface-list"),
            ] {
                emit(
                    FILTER,
                    json!({"chain":"forward","action":"accept","connection-state":"established,related",(addr):acl,(iface):"LAN"}),
                );
            }
            if !wan && acl != crate::install_profile::lan() {
                for protocol in ["udp", "tcp"] {
                    emit(
                        FILTER,
                        json!({"chain":"forward","action":"accept","in-interface-list":"LAN","src-address-list":acl,
                "dst-address":veth_ip(),"protocol":protocol,"dst-port":DNS_PORT,"connection-nat-state":"dstnat"}),
                    );
                }
            }
        }
        // The shared ACL already has its port 53 mapping owned by the installer.
        // Leave those bindings intact so edits can still split management access.
        for &wan in &modes {
            for protocol in ["udp", "tcp"] {
                let mut rule = json!({"chain":"dstnat","in-interface-list":"LAN","src-address-list":group(wan),
                "protocol":protocol,"dst-port":"53","action":"accept"});
                if !wan {
                    rule["action"] = "dst-nat".into();
                    rule["to-addresses"] = veth_ip().into();
                    rule["to-ports"] = DNS_PORT.into();
                }
                emit(NAT, rule)
            }
        }
        if !scopes.is_empty() || !servers.is_empty() || !prefixes.is_empty() {
            // Local traffic returns to the pre-existing rules. DNS that is to be
            // translated to a local address must not inherit a WAN routing mark.
            for net in [
                "10.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "127.0.0.0/8",
                "169.254.0.0/16",
                "224.0.0.0/3",
            ] {
                emit(
                    MANGLE,
                    json!({"chain":name,"action":"return","dst-address":net}),
                );
            }
            emit(
                MANGLE,
                json!({"chain":name,"action":"return","dst-address-type":"local"}),
            );
            // Return to prerouting for site-specific PCC, routing marks and
            // failover. The older layout is used only to undo a migration.
            if scoped && !servers.is_empty() {
                emit(MANGLE,json!({"chain":name,"action":"return","dst-address-list":dest}));
            } else if !servers.is_empty() {
                emit(MANGLE, json!({"chain":name,"action":"return","dst-address":"198.18.0.0/15","dst-address-list":dest}));
                for proto in ["tcp", "udp"] {
                    emit(MANGLE, json!({"chain":name,"action":"accept","dst-address-list":dest,
                        "protocol":proto,"dst-port":"53"}));
                }
                emit(MANGLE, json!({"chain":name,"action":"mark-routing","dst-address-list":dest,
                    "new-routing-mark":BYPASS,"passthrough":"false"}));
            }
            if !scoped && modes.contains(&true) {
                emit(
                    MANGLE,
                    json!({"chain":name,"action":"return","src-address-list":group(true),"dst-address":"198.18.0.0/16"}),
                );
            }
            for (acl, wan) in &scopes {
                if scoped && *wan {
                    emit(MANGLE,json!({"chain":name,"action":"return","src-address-list":acl}));
                    continue;
                }
                if !wan {
                    for protocol in ["udp", "tcp"] {
                        emit(
                            MANGLE,
                            json!({"chain":name,"action":"accept","src-address-list":acl,"protocol":protocol,"dst-port":"53"}),
                        )
                    }
                }
                emit(
                    MANGLE,
                    json!({"chain":name,"action":"mark-routing","src-address-list":acl,
                "new-routing-mark":if *wan{BYPASS}else{name.as_str()},"passthrough":"false"}),
                );
            }
            // Replies from LAN servers to forwarded ports belong to the inbound
            // connection. Leave their return path to RouterOS.
            if !scenario && !prefixes.is_empty() {
                for proto in ["udp", "tcp"] {
                    emit(MANGLE, json!({"chain":name,"action":"accept","src-address-list":crate::install_profile::lan(),
                        "protocol":proto,"dst-port":"53"}));
                }
                emit(MANGLE,json!({"chain":name,"action":"mark-routing","src-address-list":crate::install_profile::lan(),
                    "dst-address-list":exported,"new-routing-mark":name,"passthrough":"false"}));
                emit(MANGLE,json!({"chain":"prerouting","in-interface-list":"LAN","src-address-list":crate::install_profile::lan(),
                    "dst-address-list":exported,"connection-nat-state":"!dstnat","action":"jump","jump-target":name}));
            } else if !scenario && !servers.is_empty() {
                // In selective mode match only endpoints, never add a VPN default.
                emit(MANGLE, json!({"chain":"prerouting","in-interface-list":"LAN","src-address-list":crate::install_profile::lan(),
                    "dst-address-list":dest,"connection-nat-state":"!dstnat","action":"jump","jump-target":name}));
            }
            for (acl, _) in scopes {
                emit(
                    MANGLE,
                    json!({"chain":"prerouting","in-interface-list":"LAN","src-address-list":acl,
                        "connection-nat-state":"!dstnat","action":"jump","jump-target":name}),
                );
            }
        }
        Ok(Self { name, tag, entries })
    }
}

// REST may return /32 addresses without a prefix and serializes flags as strings.
fn matches_entry(expected: &Value, actual: &Value) -> bool {
    if yes(&actual["disabled"]) || yes(&actual["dynamic"]) {
        return false;
    }
    expected.as_object().unwrap().iter().all(|(k, want)| {
        let got = &actual[k];
        if got == want {
            return true;
        }
        match k.as_str() {
            // Old generations omitted this one matcher. Never relax DNS filters.
            "connection-nat-state" => {
                want == "!dstnat" && expected["chain"] == "prerouting"
                    && expected["action"] == "jump" && !yes(&actual["invalid"])
                    && (actual.get(k.as_str()).is_none() || got == "")
            }
            "address" | "dst-address" => {
                s(actual, k).trim_end_matches("/32") == s(expected, k).trim_end_matches("/32")
            }
            "distance" => got.as_u64().is_some_and(|v| v.to_string() == s(expected,k)),
            "gateway" => s(actual, k) == veth_ip() && s(expected, k).strip_suffix("@main") == Some(veth_ip()),
            "connection-state" => {
                s(actual, k).split(',').collect::<BTreeSet<_>>()
                    == s(expected, k).split(',').collect()
            }
            // This flag is present as an empty string on RouterOS 7.25.1.
            "fib" => (got == "" || yes(got)) && yes(want),
            "passthrough" => matches!(got.as_str(), Some("no" | "false")) || got == false,
            "dst-port" | "to-ports" => got
                .as_u64()
                .is_some_and(|n| n.to_string() == s(expected, k)),
            _ => false,
        }
    })
}
struct Snapshot(BTreeMap<&'static str, Value>);
impl Snapshot {
    fn read_table(api: &impl Rest, path: &str, audit: bool) -> Checked<Value> {
        match path {
            TABLE => select::capture_tables(api, audit),
            ROUTE => select::capture_routes(api, audit),
            ACL => select::capture_acl(api, audit),
            FILTER | NAT | MANGLE => select::firewall(api, path, audit),
            _ => Err(CONFLICT),
        }
    }
    fn read(api: &impl Rest) -> Checked<Self> {
        Self::snapshot(api, false)
    }
    fn snapshot(api: &impl Rest, audit: bool) -> Checked<Self> {
        let mut snap = BTreeMap::new();
        for path in PATHS {
            let rows = Self::read_table(api, path, audit)?;
            snap.insert(path, rows);
        }
        Ok(Self(snap))
    }
    fn rows(&self, path: &str) -> &[Value] {
        self.0[path].as_array().unwrap()
    }
    // A RouterOS FQDN entry owns dynamic /32 children. They can change on
    // every DNS refresh and must never be treated as static records or deleted.
    fn generated(path: &str, row: &Value, p: &Policy) -> bool {
        path == ACL && yes(&row["dynamic"]) && s(row,"list") == format!("{}-servers", p.name)
            && s(row,"address").trim_end_matches("/32").parse::<Ipv4Addr>().is_ok()
            && p.entries.iter().any(|e| e.path == ACL && e.fields["list"] == row["list"]
                && s(&e.fields,"address").parse::<Ipv4Addr>().is_err())
    }
    fn validate(&self, a: &Policy, b: &Policy) -> Checked<()> {
        let names = [a.name.as_str(), b.name.as_str()];
        let mut seen = BTreeSet::new();
        for path in PATHS {
            for r in self.rows(path) {
                if Self::generated(path, r, a) || Self::generated(path, r, b) { continue; }
                let t = s(r, "comment");
                if t.starts_with(TAG) {
                    let (p, n) = [a, b]
                        .into_iter()
                        .find_map(|p| t.strip_prefix(&p.tag).map(|idx| (p, idx)))
                        .ok_or("Найдены правила клиентов из другой версии конфигурации")?;
                    let item = p
                        .entries
                        .get(n.parse::<usize>().map_err(|_| "Некорректный номер правила клиентов")?)
                        .ok_or("Номер правила выходит за пределы набора клиентов")?;
                    if !seen.insert(t) {
                        return Err("Повторяется служебная метка правила клиентов");
                    }
                    if item.path != path {
                        return Err("Служебное правило найдено в другой таблице RouterOS");
                    }
                    if !matches_entry(&item.fields, r) || audit::additional(item, r) {
                        return Err(match path {
                            TABLE => "Изменены параметры таблицы маршрутизации клиентов",
                            ROUTE => "Изменены параметры маршрута клиентов",
                            ACL => "Изменена запись в списке адресов клиентов",
                            FILTER => "Изменено правило клиентов в ip/firewall/filter",
                            NAT => "Изменено правило клиентов в ip/firewall/nat",
                            MANGLE => "Изменено правило клиентов в ip/firewall/mangle",
                            _ => CONFLICT,
                        });
                    }
                    rid(r)?;
                } else {
                    // A foreign use of these names would change the scope or ownership.
                    for k in [
                        "name",
                        "list",
                        "src-address-list",
                        "dst-address-list",
                        "address-list",
                        "routing-mark",
                        "chain",
                        "jump-target",
                        "new-routing-mark",
                        "routing-table",
                    ] {
                        let v = s(r, k).trim_start_matches('!');
                        if !v.is_empty() && names.iter().any(|name| v.starts_with(*name)) {
                            return Err("Стороннее правило использует служебное имя перехвата LAN");
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn count(&self, p: &Policy) -> usize {
        PATHS
            .into_iter()
            .map(|path| {
                self.rows(path)
                    .iter()
                    .filter(|r| !yes(&r["dynamic"]) && s(r, "comment").starts_with(&p.tag))
                    .count()
            })
            .sum()
    }
    // Only after validate(): any other value than absent/empty or !dstnat conflicts.
    fn legacy_jumps<'a>(&'a self, p: &'a Policy) -> impl Iterator<Item = &'a Value> {
        self.rows(MANGLE).iter().filter(move |r| {
            s(r, "comment").starts_with(&p.tag) && r["chain"] == "prerouting"
                && r["action"] == "jump" && r["connection-nat-state"] != "!dstnat"
        })
    }
    fn prerequisites(&self, api: &impl Rest, sources: &Sources, scenario: bool, servers: &Servers, prefixes: &Prefixes) -> Checked<()> {
        if sources.is_empty() && !scenario && servers.is_empty() && prefixes.is_empty() {
            return Ok(());
        }
        if !list(&select::rows(api,select::MEMBERS,"list,disabled",select::eq("list","LAN"))?)?
            .iter()
            .any(|r| r["list"] == "LAN" && !yes(&r["disabled"]))
        {
            return Err("Не найден активный интерфейс в списке LAN");
        }
        if (scenario || !prefixes.is_empty() || sources.values().any(|b| !*b))
            && !list(&select::fields(api,select::ADDRESS,"address,disabled")?)?
                .iter()
                .any(|r| r["address"] == crate::veth::current().bridge && !yes(&r["disabled"]))
        {
            return Err("Нет служебного адреса шлюза контейнера на RouterOS");
        }
        Ok(())
    }
    fn complete(&self, p: &Policy) -> bool {
        self.count(p) == p.entries.len() && self.routes_active(p)
    }
    fn routes_active(&self, p: &Policy) -> bool {
        self.rows(ROUTE).iter()
            .filter(|r| s(r, "comment").starts_with(&p.tag))
            .all(|r| yes(&r["active"]))
    }
    // RouterOS can accept rows even when their position makes them unreachable.
    // Require the new rules to precede legacy traffic handling, in emitted order.
    fn ready(&self, p: &Policy) -> bool {
        self.check_ready(p).is_ok()
    }
    fn check_ready(&self, p: &Policy) -> Checked<()> {
        self.ready_after(p,None)
    }
    fn ready_after(&self,p:&Policy,retiring:Option<&Policy>)->Checked<()> {
        if self.count(p) != p.entries.len() {
            return Err("Не совпадает количество установленных правил клиентов");
        }
        if !self.routes_active(p) {
            return Err("Маршрут клиентов в RouterOS неактивен");
        }
        for path in [FILTER, NAT, MANGLE] {
            let mut actual = self.rows(path).iter()
                .filter(|r| !yes(&r["dynamic"]) && !yes(&r["disabled"])
                    && !guard::head(path,r)
                    && !retiring.is_some_and(|old|s(r,"comment").starts_with(&old.tag)));
            for entry in p.entries.iter().filter(|e| e.path == path) {
                if !actual.next().is_some_and(|r| r["comment"] == entry.fields["comment"]) {
                    return Err(match path {
                        FILTER => "Нарушен порядок правил в ip/firewall/filter",
                        NAT => "Нарушен порядок правил в ip/firewall/nat",
                        _ => "Нарушен порядок правил в ip/firewall/mangle",
                    });
                }
            }
        }
        Ok(())
    }
    fn remove(&self, api: &impl Rest, p: &Policy) -> Checked<()> {
        // Detach prerouting before removing the chain and all its dependencies.
        for path in PATHS.into_iter().rev() {
            let mut doomed = self
                .rows(path)
                .iter()
                .filter(|r| !yes(&r["dynamic"]) && s(r, "comment").starts_with(&p.tag))
                .collect::<Vec<_>>();
            doomed.sort_by_key(|r| r["action"] != "jump");
            for row in doomed {
                api.send(&format!("{path}/{}", rid(row)?), "DELETE", &Value::Null)?;
            }
        }
        Ok(())
    }
    // validate() has checked the owner, tag, fields and uniqueness. During
    // recovery leave matching rows in place and fill holes in original order.
    fn add(&self, api: &impl Rest, p: &Policy, retiring:Option<&Policy>) -> Checked<()> {
        let present:BTreeSet<_>=PATHS.into_iter().flat_map(|path|self.rows(path).iter())
            .filter(|r|!yes(&r["dynamic"])).map(|r|s(r,"comment")).collect();
        for (index,entry) in p.entries.iter().enumerate() {
            if present.contains(s(&entry.fields,"comment")) {continue;}
            let mut row = entry.fields.clone();
            if matches!(entry.path, FILTER | NAT | MANGLE) {
                if let Some(first) = self
                    .rows(entry.path)
                    .iter()
                    .find(|r| {
                        let tag=s(r,"comment");
                        !yes(&r["dynamic"]) && !guard::head(entry.path,r)
                            && !retiring.is_some_and(|old|tag.starts_with(&old.tag))
                            && tag.strip_prefix(&p.tag).is_none_or(|n|n.parse::<usize>().is_ok_and(|pos|pos>index))
                    })
                {
                    row["place-before"] = rid(first)?.into();
                }
            }
            api.send(entry.path, "PUT", &row).map_err(|e| {
                if e != "RouterOS отклонил запрос" {
                    e
                } else {
                    match entry.path {
                        TABLE => "RouterOS отклонил таблицу маршрутизации клиентов",
                        ROUTE => "RouterOS отклонил маршрут клиентов",
                        ACL => "RouterOS отклонил список адресов клиентов",
                        FILTER => "RouterOS отклонил исключение для соединений клиентов",
                        NAT => "RouterOS отклонил правило DNS клиентов",
                        _ => "RouterOS отклонил маркировку маршрутов клиентов",
                    }
                }
            })?;
        }
        Ok(())
    }
}

pub(super) fn plan(api: &impl Rest, old: &Value, data: &Value) -> Checked<Option<Delta>> {
    Ok(inspect(api, old, data)?.0)
}

// Startup only, after journal recovery. A per-row PATCH preserves IDs and order,
// and a retry after interruption only updates the remaining unguarded jumps.
pub(super) fn restore(api: &impl Rest, old: &Value, data: &Value) -> Checked<Option<Delta>> {
    let (delta, ids) = inspect(api, old, data)?;
    if !ids.is_empty() {
        api.check_write()?;
        for id in ids {
            api.send(&format!("{MANGLE}/{id}"), "PATCH", &json!({"connection-nat-state":"!dstnat"}))?;
        }
        let (pending, remaining) = inspect(api, old, data)?;
        if pending.is_some() || !remaining.is_empty() {
            return Err(NOT_READY);
        }
    }
    // Explicit overrides from older releases may have been local only.
    if old["scenario_capture"] != true && data["scenario_capture"] != true
        && !delta.as_ref().is_some_and(|d| !d.before_scoped || d.before_servers != d.after_servers
            || d.before_prefixes != d.after_prefixes) {
        return Ok(None);
    }
    Ok(delta)
}

// Only a complete generation can prove that a LAN prefix actually reaches
// the container. A matching route alone is insufficient without its jump.
pub(super) fn verified(api: &impl Rest, data: &Value) -> Checked<()> {
    let policy = Policy::build(&checked_sources(data)?, data["scenario_capture"] == true,
        &endpoints::read(&data["vpn_endpoints"])?, &exports(data)?, true)?;
    let live = Snapshot::read(api)?;
    live.validate(&policy,&policy)?;
    if !live.ready(&policy) || live.legacy_jumps(&policy).next().is_some() {
        return Err(NOT_READY);
    }
    Ok(())
}

fn inspect(api: &impl Rest, old: &Value, data: &Value) -> Checked<(Option<Delta>, Vec<String>)> {
    if !needed(old, data) {
        return Ok((None, vec![]));
    }
    let mut before_servers = endpoints::read(&old["vpn_endpoints"])?;
    let after_servers = endpoints::read(&data["vpn_endpoints"])?;
    let mut before = checked_sources(old)?;
    let after = checked_sources(data)?;
    let mut before_scenario = old["scenario_capture"] == true;
    let after_scenario = data["scenario_capture"] == true;
    let mut before_prefixes = exports(old)?;
    let after_prefixes = exports(data)?;
    if before_prefixes.is_empty() && after_prefixes.is_empty()
        && before.is_empty() && after.is_empty() && !before_scenario && !after_scenario
        && before_servers.is_empty() && after_servers.is_empty() {
        return Ok((None, vec![]));
    }
    let mut prev = Policy::build(&before, before_scenario, &before_servers, &before_prefixes, true)?;
    let next = Policy::build(&after, after_scenario, &after_servers, &after_prefixes, true)?;
    let live = Snapshot::read(api)?;
    let mut before_scoped = true;
    if live.count(&prev) == 0 {
        let legacy = Policy::build(&before, before_scenario, &before_servers, &Prefixes::new(), false)?;
        if live.count(&legacy) != 0 && legacy.name != prev.name {
            before_scoped = false;
            before_prefixes.clear();
            prev = legacy;
        }
    }
    live.validate(&prev, &next)?;
    live.prerequisites(api, &after, after_scenario, &after_servers, &after_prefixes)?;
    // A previous Rust version could persist local client overrides without ROS.
    if live.count(&prev) == 0 {
        before.clear();
        before_prefixes.clear();
        before_servers.clear();
        before_scenario = false;
    } else if !live.ready(&prev) {
        return Err(CONFLICT);
    }
    if before_scoped && before == after && before_scenario == after_scenario
        && before_servers == after_servers && before_prefixes == after_prefixes {
        let ids = live.legacy_jumps(&prev)
            .map(|r| rid(r).map(str::to_owned))
            .collect::<Checked<_>>()?;
        return Ok((None, ids));
    }
    if live.count(&next) > 0 {
        return Err(CONFLICT);
    }
    let delta = Delta {
        before,
        after,
        before_scenario,
        after_scenario,
        before_servers,
        after_servers,
        before_scoped,
        after_scoped: true,
        before_prefixes,
        after_prefixes,
    };
    Ok((Some(delta), vec![]))
}

pub(super) fn execute(api: &impl Rest, d: &Delta, undo: bool) -> Checked<()> {
    api.phase("подготовка правил");
    let before = (&d.before, d.before_scenario, &d.before_servers, &d.before_prefixes, d.before_scoped);
    let after = (&d.after, d.after_scenario, &d.after_servers, &d.after_prefixes, d.after_scoped);
    if before == after {
        return Ok(());
    }
    let (a, b) = if undo {
        (after, before)
    } else {
        (before, after)
    };
    let old = Policy::build(a.0, a.1, a.2, a.3, a.4)?;
    let target = Policy::build(b.0, b.1, b.2, b.3, b.4)?;
    api.phase("сверка правил");
    let mut live = Snapshot::read(api)?;
    live.validate(&old, &target)?;
    if !undo {
        live.check_ready(&old)?;
        if live.count(&target) > 0 {
            return Err("Часть новых правил уже существует в RouterOS");
        }
    }
    if !live.complete(&target) {
        api.phase("проверка условий перехвата");
        live.prerequisites(api, b.0, b.1, b.2, b.3)?;
        api.phase("добавление правил");
        live.add(api, &target,undo.then_some(&old))?;
        api.phase("проверка добавленных правил");
        for retry in 0..5 {
            if retry > 0 {
                std::thread::sleep(Duration::from_millis(120))
            }
            live = Snapshot::read(api)?;
            live.validate(&old, &target)?;
            if live.complete(&target) {
                break;
            }
        }
        live.ready_after(&target,undo.then_some(&old))?;
        if live.legacy_jumps(&target).next().is_some() {
            return Err("В новых правилах остался переход без исключения dstnat");
        }
    }
    if live.count(&old) > 0 {
        if undo { live.ready_after(&target,Some(&old))?; }
        api.phase("удаление заменённых правил");
        live.remove(api, &old)?;
        api.phase("проверка удаления правил");
        let done = Snapshot::read(api)?;
        done.validate(&old, &target)?;
        if done.count(&old) > 0 {
            return Err("RouterOS не удалил все заменённые правила клиентов");
        }
        done.check_ready(&target)?;
    } else if undo {
        // Even when the other generation has disappeared, an inactive
        // route or a misplaced restored chain is not a successful undo.
        live.check_ready(&target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
