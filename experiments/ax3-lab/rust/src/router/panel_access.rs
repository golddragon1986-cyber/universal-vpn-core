//! Additional panel listeners are published only on RouterOS LAN addresses.
//! Existing installer and IPsec rules are immutable anchors. Never accept a
//! RouterOS path, rule ID, interface name or arbitrary command from the UI.
use super::*;
use ring::rand::{SecureRandom, SystemRandom};
use select::{FILTER, NAT};

#[cfg(test)]
mod tests;

const TAG: &str = "uvpn-access/v1 ";
const BASE: &str = "uvpn-main: base";
const SERVICE: &str = "uvpn-main-in";
const BAD: &str = "Проверьте адреса и порты доступа к панели";
const OWNER: &str = "Проверьте штатные правила доступа к панели в RouterOS";
const BUSY: &str = "Порт пересекается со службой или другим пробросом RouterOS";
const ADMIN: &str = "Не удалось подтвердить доступ администратора через LAN или существующую пару правил IPsec";
const FLOW: &str = "RouterOS не подтвердил текущее TCP-соединение с панелью. Повторите вход через LAN и примените правила снова";
const STALE: &str = "Правила доступа изменились. Повторите проверку RouterOS";
const PARTIAL: &str = "Не удалось подтвердить откат. Проверьте правила uvpn-access в RouterOS";

// Source, external port, local listener, drop new connections.
pub(crate) type Port = (String, u16, u16, bool);
type Ports = [Port];
type Inventory = (BTreeSet<String>, BTreeSet<Ipv4Addr>, BTreeSet<String>);

// Only the accepted TCP socket and the previously published port map
// supply these fields. Never trust a browser-supplied host or source port.
#[derive(Clone, Copy)]
pub(crate) struct Admin {
    pub remote: std::net::SocketAddrV4,
    pub local: u16,
    pub external: u16,
    // Computed from the current socket, saved policy and validated next
    // policy. This is never an API parameter.
    pub keep_login: bool,
}

pub(crate) fn defaults() -> Checked<Vec<String>> {
    let (active, _, _) = clients::lan_sync::access_inventory(&Session::new()?)?;
    Ok(active.into_iter().collect())
}

#[cfg(all(test,target_os="linux",target_arch="aarch64"))]
pub(crate) fn bench_empty() -> Checked<()> {
    if Snapshot::read(&Session::new()?)?.owned().next().is_some() {return Err(STALE)}
    Ok(())
}

pub(crate) fn sync(ports: &Ports, administrator: Option<Admin>) -> Checked<()> {
    if !configured() && ports.is_empty() { return Ok(()); }
    sync_with(&Session::new()?, ports, administrator)
}

fn source(raw: &str) -> Checked<String> {
    let (lo, hi) = net_parts(raw, true).map_err(|_| BAD)?;
    let address = Ipv4Addr::from(lo);
    if address.octets()[0] == 0 || Ipv4Addr::from(hi).octets()[0] >= 224
        || address.is_loopback() || address.is_link_local()
    {
        return Err(BAD);
    }
    Ok(if lo == hi { address.to_string() } else { canonical_destination(raw)? })
}

fn contains(raw: &str, host: Ipv4Addr) -> bool {
    net_parts(raw, true).is_ok_and(|(lo, hi)| (lo..=hi).contains(&u32::from(host)))
}

fn validate(ports: &Ports) -> Checked<()> {
    let mut keys = BTreeSet::new();
    let mut external = BTreeMap::new();
    let mut internal = BTreeMap::new();
    if ports.len() > 32 { return Err(BAD); }
    for (src, outer, inner, _) in ports {
        if *outer == 0 || *outer == 53 || !(26000..=26031).contains(inner)
            || !keys.insert((source(src)?, outer))
            || external.insert(outer, inner).is_some_and(|p| p != inner)
            || internal.insert(inner, outer).is_some_and(|p| p != outer)
        {
            return Err(BAD);
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Rule {
    src: String,
    internal: u16,
    ipsec: bool,
    deny: bool,
    // Only the NAT rule has a router LAN destination address and public port.
    destination: Option<(Ipv4Addr, u16)>,
}

impl Rule {
    fn path(&self) -> &'static str {
        if self.destination.is_some() { NAT } else { FILTER }
    }

    fn fields(&self) -> Value {
        let mut row = if let Some((host, port)) = self.destination {
            json!({"chain":"dstnat","action":"dst-nat","dst-address":host,"dst-port":port.to_string(),
                   "to-addresses":veth_ip(),"to-ports":self.internal.to_string()})
        } else {
            json!({"chain":SERVICE,"action":if self.deny {"drop"} else {"accept"},"dst-address":veth_ip(),
                   "connection-state":"new","connection-nat-state":"dstnat","dst-port":self.internal.to_string()})
        };
        row["src-address"] = self.src.clone().into();
        row["protocol"] = "tcp".into();
        if self.ipsec {
            row["ipsec-policy"] = "in,ipsec".into();
            if self.destination.is_none() {
                row["out-interface"] = crate::install_profile::current().bridge.clone().into();
            }
        } else {
            row["in-interface-list"] = "LAN".into();
        }
        row
    }

    fn payload(&self, nonce: &str) -> Value {
        let mut row = self.fields();
        let fingerprint = Sha256::digest(serde_json::to_vec(&(nonce, &row)).unwrap());
        row["comment"] = format!("{TAG}{nonce} {:.32}",format!("{fingerprint:x}")).into();
        row
    }
}

fn host(row: &Value, key: &str) -> Option<Ipv4Addr> {
    let raw = s(row, key);
    raw.strip_suffix("/32").unwrap_or(raw).parse().ok()
}

fn port(row: &Value, key: &str) -> Option<u16> {
    let value = &row[key];
    value.as_u64().and_then(|v| v.try_into().ok()).or_else(|| value.as_str()?.parse().ok())
}

fn active(row: &Value) -> bool {
    !yes(&row["disabled"]) && !yes(&row["dynamic"]) && !yes(&row["invalid"])
}

fn matches(row: &Value, want: &Value) -> bool {
    let Some(fields) = row.as_object() else { return false };
    want.as_object().unwrap().iter().all(|(k, value)| {
        *value == row[k] || match k.as_str() {
            "src-address" | "dst-address" => s(row, k).trim_end_matches("/32") == s(want, k),
            "dst-port" | "to-ports" => port(row,k).is_some_and(|v| Some(v) == port(want,k)),
            _ => false,
        }
    }) && fields.iter().all(|(k, value)| {
        want.get(k).is_some() || value.is_null() || value==""
            || matches!(k.as_str(), ".id"|".nextid"|"bytes"|"packets"|"last-seen"|"last-logged"|"comment"|"invalid")
            || matches!(k.as_str(), "log"|"disabled"|"dynamic") && (value==false||value=="false"||value=="no")
    })
}

#[derive(Clone, Debug, PartialEq)]
struct Owned {
    id: String,
    nonce: String,
    rule: Rule,
}

fn owned(path: &str, row: &Value) -> Checked<Option<Owned>> {
    let Some(tag) = s(row,"comment").strip_prefix(TAG) else { return Ok(None) };
    let (nonce, _) = tag.split_once(' ').ok_or(STALE)?;
    if nonce.len()!=16 || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {return Err(STALE)}
    let rule = Rule {
        src:source(s(row,"src-address"))?,
        internal:port(row, if path==NAT {"to-ports"}else{"dst-port"}).ok_or(STALE)?,
        ipsec:row["ipsec-policy"]=="in,ipsec",
        deny:path==FILTER && row["action"]=="drop",
        destination:if path==NAT {
            Some((host(row,"dst-address").ok_or(STALE)?,port(row,"dst-port").ok_or(STALE)?))
        }else{None}
    };
    if !(26000..=26031).contains(&rule.internal) || rule.ipsec && rule.src.parse::<Ipv4Addr>().is_err()
        || !matches(row,&rule.payload(nonce))
    {
        return Err(STALE);
    }
    Ok(Some(Owned{id:rid(row)?.into(),nonce:nonce.into(),rule}))
}

#[derive(Default, Debug)]
struct Table {
    rows: Vec<Value>,
    owned: Vec<Owned>,
    pending: bool,
}

impl Table {
    fn read(api: &impl Rest, path: &str) -> Checked<Self> {
        let prefix = || vec![format!("<comment={TAG}"),"#!".into(),
            "<comment=uvpn-access/v1!".into(),"#&".into()];
        let query = if path==FILTER {
            select::any([select::eq("chain",SERVICE),select::eq("jump-target",SERVICE),prefix()])
        } else {
            select::any([select::eq("chain","dstnat"),prefix()])
        };
        let data = if path==FILTER {
            select::rows(api,path,"",query)?
        }else{
            // Preserve NAT order and wildcard/range matchers. Full metadata is
            // needed only for installer, IPsec and access-rule ownership.
            let index = select::rows(api,path,
                ".id,chain,disabled,protocol,action,dst-address,dst-port,src-address,in-interface-list,in-interface,to-addresses,to-ports",
                query)?;
            let full = select::rows(api,path,"",select::any([prefix(),
                select::eq("comment","uvpn-guard/v1 dns"),
                vec![format!("comment={BASE}"),"chain=dstnat".into(),"#&".into()],
                vec!["ipsec-policy=in,ipsec".into(),"chain=dstnat".into(),"#&".into()]]))?;
            select::merge(index,full)?
        };
        let Value::Array(rows)=data else{return Err(STALE)};
        let mut seen=BTreeSet::new();
        let mut owned_rows=vec![];
        let mut pending=false;
        for row in &rows {
            if !seen.insert(rid(row)?) {return Err(STALE)}
            if let Some(item)=owned(path,row)? {
                pending |= yes(&row["invalid"]);
                owned_rows.push(item);
            }
        }
        Ok(Self{rows,owned:owned_rows,pending})
    }

    fn anchor(&self, path: &str) -> Checked<&str> {
        let row=self.rows.iter().find(|r| {
            if path==FILTER {r["chain"]==SERVICE && r["comment"]==BASE && r["action"]=="drop"}
            else {r["chain"]=="dstnat" && port(r,"dst-port")==Some(19091) && r["to-addresses"]==veth_ip()
                && port(r,"to-ports")==Some(9091)}
        }).ok_or(OWNER)?;
        rid(row)
    }
}

#[derive(Debug)]
struct Snapshot {
    nat: Table,
    filter: Table,
}

impl Snapshot {
    fn read(api:&impl Rest)->Checked<Self> {
        Ok(Self{nat:Table::read(api,NAT)?,filter:Table::read(api,FILTER)?})
    }

    fn table(&self,path:&str)->&Table {if path==NAT {&self.nat}else{&self.filter}}

    fn owned(&self)->impl Iterator<Item=&Owned> {
        self.nat.owned.iter().chain(&self.filter.owned)
    }

    fn signatures(&self)->BTreeSet<Rule>{
        self.owned().map(|r|r.rule.clone()).collect()
    }
}


fn includes(value: &Value, port: u16) -> bool {
    if let Some(n)=value.as_u64() {return u64::from(port)==n}
    let raw=value.as_str().unwrap_or("");
    if raw.is_empty() || raw.starts_with('!') {return true}
    raw.split(',').any(|p| {
        let p=p.trim();
        let (a,b)=p.split_once('-').unwrap_or((p,p));
        match (a.parse::<u16>(),b.parse::<u16>()) {
            (Ok(lo),Ok(hi)) => (lo..=hi).contains(&port),
            _ => true,
        }
    })
}

fn intersects(raw:&str, src:&str)->bool {
    let foreign=if let Some((a,b))=raw.split_once('-'){
        a.parse::<Ipv4Addr>().ok().zip(b.parse::<Ipv4Addr>().ok()).map(|(x,y)|(u32::from(x),u32::from(y)))
    }else{
        net_parts(raw,false).ok()
    };
    foreign.zip(net_parts(src,true).ok()).is_none_or(|(a,b)|overlaps(a,b))
}

fn check_services(api:&impl Rest, ports:&Ports)->Checked<()> {
    let entries=select::fields(api,"ip/service","proto,port,disabled,dynamic")?;
    for service in list(&entries)? {
        if yes(&service["disabled"]) || service["proto"]=="udp" || yes(&service["dynamic"]){continue}
        if ports.iter().any(|(_,p,_,_)|includes(&service["port"],*p)){return Err(BUSY)}
    }
    Ok(())
}

// The emergency DNS hook intentionally precedes every panel mapping.
// It has no port matcher itself, so also check the destination chain.
fn dns_only(api:&impl Rest) -> Checked<()> {
    let rows=select::rows(api,NAT,"",select::eq("chain","uvpn-guard-dns"))?;
    let [tcp,udp,end]=list(&rows)?.as_slice() else{return Err(BUSY)};
    if [tcp,udp,end].iter().any(|r|!active(r)||r["comment"]!="uvpn-guard/v1")
        || tcp["protocol"]!="tcp" || udp["protocol"]!="udp" || end["action"]!="return"
        || [tcp,udp].iter().any(|r| port(r,"dst-port")!=Some(53)
            || !matches!(s(r,"action"),"redirect"|"dst-nat"))
    {
        return Err(BUSY);
    }
    Ok(())
}

fn stock(row:&Value, fields:&Value)->bool {
    active(row) && row["comment"]==BASE && matches(row,fields)
}

fn check_filter(table:&Table)->Checked<()> {
    let mut jump=false;
    let mut established=false;
    let mut drop=false;
    for row in &table.rows {
        if !active(row) {continue}
        if row["jump-target"]==SERVICE {
            if jump || !stock(row,&json!({"chain":"forward","action":"jump",
                    "jump-target":SERVICE,"dst-address":veth_ip()})) {return Err(OWNER)}
            jump=true;
        }
        if row["chain"]!=SERVICE || s(row,"comment").starts_with(TAG) {continue}
        if row["action"]=="drop" {
            if drop || !established || !stock(row,&json!({"chain":SERVICE,"action":"drop"})) {
                return Err(OWNER);
            }
            drop=true;
        }else if row["action"]!="accept" {
            return Err(OWNER);
        }else if stock(row,&json!({"chain":SERVICE,"action":"accept","connection-state":"established,related"})){
            established=true;
        }
    }
    if jump && drop {Ok(())}else{Err(OWNER)}
}

// IPsec is a separate, source-pinned management path. Require both active
// rules in their exact original form. Never widen a remote /32 to the ACL
// prefix or infer permission from a remote address alone.
fn ipsec_pair(row:&Value, filters:&Table, dst:Ipv4Addr)->Option<Ipv4Addr>{
    let peer=host(row,"src-address")?;
    let rule=Rule{src:peer.to_string(), internal:9091, ipsec:true, deny:false, destination:Some((dst,19091))};
    if !active(row) || !matches(row,&rule.fields()) {return None}
    let filter=Rule{destination:None,..rule}.fields();
    for r in &filters.rows {
        if !active(r) || r["chain"]!=SERVICE {continue}
        if r["action"]=="drop" && !s(r,"comment").starts_with(TAG) {break}
        if matches(r,&filter) {return Some(peer)}
    }
    None
}

fn insert_pair(desired:&mut BTreeSet<Rule>,src:String,ext:u16,internal:u16,ipsec:bool,dst:Ipv4Addr,deny:bool) {
    let filter=Rule{src,internal,ipsec,deny,destination:None};
    desired.insert(filter.clone());
    desired.insert(Rule{destination:Some((dst,ext)),deny:false,..filter});
}

fn prefix_length(src:&str)->u8 {
    src.split_once('/').and_then(|(_,bits)|bits.parse().ok()).unwrap_or(32)
}

fn routed_lan(api:&impl Rest, snap:&Snapshot, hosts:&BTreeSet<Ipv4Addr>, admin:Admin) -> Checked<()> {
    let ip = *admin.remote.ip();
    let peer_port = admin.remote.port();
    if !ip.is_private() || peer_port == 0 {
        return Err(ADMIN);
    }
    // Match both directions of this exact established connection. A client
    // routed through a LAN gateway retains its original source address.
    let rows = select::rows(api, "ip/firewall/connection",
        "protocol,src-address,src-port,dst-address,dst-port,reply-src-address,reply-src-port,reply-dst-address,reply-dst-port,tcp-state,dstnat,srcnat,seen-reply",
        vec!["protocol=tcp".into(),format!("src-address={ip}"),"#&".into(),
            format!("src-port={peer_port}"),"#&".into(),format!("dst-port={}",admin.external),"#&".into()])?;
    let [flow] = list(&rows)?.as_slice() else { return Err(FLOW) };
    let dst = host(flow,"dst-address").filter(|h|hosts.contains(h)).ok_or(ADMIN)?;
    if flow["protocol"]!="tcp" || flow["tcp-state"]!="established"
        || !yes(&flow["seen-reply"]) || !yes(&flow["dstnat"]) || yes(&flow["srcnat"])
        || host(flow,"src-address")!=Some(ip) || port(flow,"src-port")!=Some(peer_port)
        || port(flow,"dst-port")!=Some(admin.external) || flow["reply-src-address"]!=veth_ip()
        || port(flow,"reply-src-port")!=Some(admin.local) || host(flow,"reply-dst-address")!=Some(ip)
        || port(flow,"reply-dst-port")!=Some(peer_port) {
        return Err(FLOW);
    }
    // Conntrack alone does not identify the ingress interface. Require a
    // complete LAN-only pair, reject other possible mappings to this socket.
    let mut mapped=false;
    for row in &snap.nat.rows {
        if !active(row) || row["chain"]!="dstnat" || !includes(&row["dst-port"],admin.external)
            || !intersects(s(row,"dst-address"),&dst.to_string())
            || !intersects(s(row,"src-address"),&ip.to_string())
            || matches!(s(row,"protocol"),"udp"|"17"|"icmp"|"icmpv6") || guard::head(NAT,row) {
            continue;
        }
        let managed = s(row,"comment").starts_with(TAG);
        if managed && port(row,"to-ports")!=Some(admin.local) {continue}
        if !managed && stock(row,&clients::panel_ports::payload(dst)) && admin.local!=9091 {continue}
        if row["in-interface-list"]!="LAN" || !(managed || stock(row,&clients::panel_ports::payload(dst))) {
            return Err(ADMIN);
        }
        mapped=true;
    }
    if !mapped {return Err(ADMIN)}
    if admin.local==9091 {
        let stock_filter=json!({"chain":SERVICE,"action":"accept","dst-address":veth_ip(),
            "connection-state":"new","connection-nat-state":"dstnat","dst-port":"9091",
            "protocol":"tcp","in-interface-list":"LAN"});
        if !snap.filter.rows.iter().take_while(|r|!(r["action"]=="drop"&&r["comment"]==BASE))
            .any(|r|stock(r,&stock_filter)) {return Err(ADMIN)}
    } else {
        let matched=snap.filter.owned.iter().find(|r|!r.rule.ipsec && r.rule.internal==admin.local
            && contains(&r.rule.src,ip)).ok_or(ADMIN)?;
        if matched.rule.deny {return Err(ADMIN)}
    }
    Ok(())
}

fn plan(api:&impl Rest,snapshot:&Snapshot, inventory:&Inventory, ports:&Ports, admin:Option<Admin>) -> Checked<BTreeSet<Rule>> {
    let (networks,hosts,interfaces)=inventory;
    check_filter(&snapshot.filter)?;
    let mut desired=BTreeSet::new();
    let mut peers=BTreeSet::new();
    let mut standard=BTreeSet::new();
    let mut foreign=vec![];
    for row in &snapshot.nat.rows {
        if yes(&row["disabled"]) || s(row,"comment").starts_with(TAG) || guard::head(NAT,row){continue}
        if let Some(dst)=host(row,"dst-address").filter(|h|hosts.contains(h)) {
            if stock(row,&clients::panel_ports::payload(dst)) {
                if !standard.insert(dst) {return Err(OWNER)}
                continue
            }
            if let Some(peer)=ipsec_pair(row,&snapshot.filter,dst) {
                peers.insert((peer,dst));
                continue
            }
        }
        if !matches!(s(row,"protocol"),"udp"|"17"|"icmp"|"icmpv6") {
            foreign.push(row);
        }
    }
    if standard != *hosts {return Err(OWNER)}
    let mut routed=None;
    if let Some(admin)=admin {
        let ip=*admin.remote.ip();
        if !ports.iter().filter(|(src,ext,_,_)| *ext==admin.external && contains(src,ip))
            .max_by_key(|(src,_,_,_)|prefix_length(src)).is_some_and(|p|!p.3) {
            return Err(ADMIN);
        }
        if !networks.iter().any(|s|contains(s,ip)) && !peers.iter().any(|(peer,_)|*peer==ip) {
            routed=Some(admin);
        }
    }
    let mut by_prefix=ports.iter().collect::<Vec<_>>();
    by_prefix.sort_by_key(|p|std::cmp::Reverse(prefix_length(&p.0)));
    let mut pinned=BTreeSet::new();
    for (src,ext,inner,deny) in by_prefix {
        let canonical=source(src)?;
        for dst in hosts {
            insert_pair(&mut desired,canonical.clone(),*ext,*inner,false,*dst,*deny);
        }
        for (peer,dst) in &peers {
            if contains(&canonical,*peer) && pinned.insert((*peer,*dst,*ext)) {
                insert_pair(&mut desired,peer.to_string(),*ext,*inner,true,*dst,*deny);
            }
        }
    }
    for rule in desired.iter().filter(|r| r.deny) {
        // A pre-existing accept for this listener could turn a silent
        // drop into a completed TCP handshake. Do not edit foreign rules.
        if snapshot.filter.rows.iter().any(|r|active(r) && r["chain"]==SERVICE && r["action"]=="accept"
            && !s(r,"comment").starts_with(TAG) && r["connection-state"]!="established,related"
            && !matches!(s(r,"protocol"),"udp"|"17"|"icmp"|"icmpv6")
            && includes(&r["dst-port"],rule.internal) && intersects(s(r,"src-address"),&rule.src)) {
            return Err(BUSY);
        }
    }
    for rule in &desired {
        let Some((dst,ext))=rule.destination else {continue};
        for r in &foreign {
            if !intersects(s(r,"src-address"),&rule.src){continue}
            // A foreign NAT targeting the same internal listener could
            // bypass its intended public port or WAN restriction.
            if r["action"]=="dst-nat" && intersects(s(r,"to-addresses"),veth_ip())
                && includes(if r["to-ports"].is_null(){&r["dst-port"]}else{&r["to-ports"]},rule.internal) {
                return Err(BUSY)
            }
            let input=s(r,"in-interface");
            if !rule.ipsec && (r["in-interface-list"]=="WAN"
                || !input.is_empty() && !input.starts_with('!') && !interfaces.contains(input)) {continue}
            if includes(&r["dst-port"],ext) && intersects(s(r,"dst-address"),&dst.to_string()){
                return Err(BUSY)
            }
        }
    }
    if let Some(admin)=routed {
        if admin.keep_login && (26000..=26031).contains(&admin.local) && admin.remote.ip().is_private() {
            // This edit cannot move or change the administrator's listener.
            // Require every existing LAN mapping and accept on that listener
            // to match the current inventory, including every LAN destination.
            // Conntrack is transient and is not needed to preserve an intact
            // path that the authenticated request is already using.
            let expected=desired.iter().filter(|r|r.internal==admin.local).collect::<BTreeSet<_>>();
            let existing=snapshot.owned().filter(|e|e.rule.internal==admin.local)
                .map(|e|&e.rule).collect::<BTreeSet<_>>();
            if expected!=existing || !expected.iter().any(|r|!r.ipsec &&
                r.destination.is_some_and(|(_,port)|port==admin.external)
                && contains(&r.src,*admin.remote.ip())) {
                return Err(STALE);
            }
        } else {
            routed_lan(api,snapshot,hosts,admin)?;
        }
    }
    Ok(desired)
}


fn add(api:&impl Rest, rule:&Rule, nonce:&str, before:&str)->Checked<()> {
    let mut fields=rule.payload(nonce);
    fields["place-before"]=before.into();
    api.send(rule.path(),"PUT",&fields)?;
    Ok(())
}

fn remove(api:&impl Rest, entry:&Owned)->Checked<()> {
    let path=entry.rule.path();
    let target=format!("{path}/{}",entry.id);
    let response=api.get(&target)?;
    let row=match response.as_array().map(Vec::as_slice) {
        None => &response,
        Some([row]) => row,
        _ => return Err(STALE),
    };
    if owned(path,row)?.as_ref()!=Some(entry){return Err(STALE)}
    api.send(&target,"DELETE",&Value::Null)?;
    Ok(())
}

fn wait(api:&impl Rest)->Checked<Snapshot> {
    let mut snap=Snapshot::read(api)?;
    for delay in [100,200,400,800,1000] {
        if !snap.nat.pending && !snap.filter.pending {return Ok(snap)}
        std::thread::sleep(Duration::from_millis(delay));
        snap=Snapshot::read(api)?;
    }
    if snap.nat.pending || snap.filter.pending {Err(STALE)}else{Ok(snap)}
}

fn ordered(snap:&Snapshot)->Checked<()> {
    for path in [NAT,FILTER] {
        let table=snap.table(path);
        if table.owned.is_empty(){continue}
        let anchor=table.anchor(path)?;
        if table.rows.iter().skip_while(|r| r[".id"]!=anchor)
            .any(|r|s(r,"comment").starts_with(TAG)) {return Err(STALE)}
    }
    // RouterOS uses first match. A broad allow must never shadow a deny,
    // and a broad deny must never lock out a more specific sign-in rule.
    for (i,item) in snap.filter.owned.iter().enumerate() {
        let r=&item.rule;
        if snap.filter.owned[..i].iter().any(|earlier| {
            let a=&earlier.rule;
            earlier.nonce==item.nonce && a.internal==r.internal && a.ipsec==r.ipsec
                && a.deny!=r.deny && prefix_length(&a.src)<prefix_length(&r.src)
                && intersects(&a.src,&r.src)
        }) {return Err(STALE)}
    }
    Ok(())
}

fn verify(snap:&Snapshot, wanted:&BTreeSet<Rule>, nonce:&str, kept:&[&Owned])->Checked<()> {
    let fresh=snap.owned().filter(|e|e.nonce==nonce).map(|e|e.rule.clone()).collect::<BTreeSet<_>>();
    if &fresh!=wanted || snap.owned().count()!=wanted.len()+kept.len()
        || !kept.iter().all(|e|snap.owned().any(|r|r==*e)) {
        return Err(STALE);
    }
    ordered(snap)
}

fn rollback(api:&impl Rest, before:&Snapshot, wanted:&BTreeSet<Rule>, nonce:&str,
            attempted:&[&Owned])->Checked<()> {
    let snap=Snapshot::read(api)?;
    // Refuse to take over a new operator edit, even if its comment looks familiar.
    if snap.owned().any(|r| if r.nonce==nonce {!wanted.contains(&r.rule)}
        else {!before.owned().any(|b|b==r)}) {return Err(STALE)}
    // Restore only old records removed by this operation. Restore accept
    // rules before their NAT mappings. Keep the new path up until verified.
    for path in [FILTER,NAT] {
        let table=snap.table(path);
        let anchor=table.owned.iter().find(|r|r.nonce!=nonce).map(|r|r.id.as_str())
            .unwrap_or(table.anchor(path)?);
        // Deletions run in table order. Reinsert the missing prefix in
        // that same order, ahead of the first surviving old rule.
        for old in attempted.iter().filter(|r|r.rule.path()==path) {
            if !snap.owned().any(|r|r==*old) {
                add(api,&old.rule,&old.nonce,anchor)?;
            }
        }
    }
    let restored=wait(api)?;
    let originals=|snap:&Snapshot| snap.owned().filter(|r|r.nonce!=nonce)
        .map(|r|(r.nonce.clone(),r.rule.clone())).collect::<BTreeSet<_>>();
    if originals(&restored)!=originals(before) {return Err(STALE)}
    ordered(&restored)?;
    for entry in restored.owned().filter(|e|e.nonce==nonce){
        if !wanted.contains(&entry.rule){return Err(STALE)}
        remove(api,entry)?;
    }
    let result=Snapshot::read(api)?;
    if originals(&result)!=originals(before) || result.owned().count()!=before.owned().count() {
        return Err(STALE)
    }
    Ok(())
}

// The caller holds the panel policy transaction lock. All acceptance
// predicates are in place and active before publishing the new NAT targets.
fn sync_with(api:&impl Rest, ports:&Ports, admin:Option<Admin>)->Checked<()> {
    validate(ports)?;
    let before=Snapshot::read(api)?;
    if ports.is_empty() && before.owned().next().is_none(){return Ok(())}
    let owner=limits::owner(api)?.0;
    let desired=|snap:&Snapshot| -> Checked<BTreeSet<Rule>> {
        if ports.is_empty(){return Ok(BTreeSet::new())}
        check_services(api,ports)?;
        if snap.nat.rows.iter().any(|r|guard::head(NAT,r)){dns_only(api)?;}
        let inventory=clients::lan_sync::access_inventory(api)?;
        plan(api,snap,&inventory,ports,admin)
    };
    let wanted=desired(&before)?;
    ordered(&before)?;
    let old:Vec<_>=before.owned().collect();
    let original=before.signatures();
    if original.len()!=old.len() || before.nat.pending || before.filter.pending {return Err(STALE)}
    if wanted==original {return Ok(())}
    // Replace a complete set for one listener within one table so
    // overlapping prefixes keep their relative priority. Changing a
    // statistics port to a drop needs only its filter, not any DNAT edits.
    let changed=original.symmetric_difference(&wanted)
        .map(|r|(r.path(),r.internal)).collect::<BTreeSet<_>>();
    let replace=|r:&Rule|changed.contains(&(r.path(),r.internal));
    let retained=old.iter().copied().filter(|e|!replace(&e.rule)).collect::<Vec<_>>();
    api.check_write()?;
    let mut bytes=[0u8;8];
    SystemRandom::new().fill(&mut bytes).map_err(|_|STALE)?;
    let nonce=format!("{:016x}",u64::from_be_bytes(bytes));
    let validate_again=|snap:&Snapshot| -> Checked<()> {
        if limits::owner(api)?.0!=owner || desired(snap)?!=wanted {return Err(STALE)}
        Ok(())
    };
    let fresh=Snapshot::read(api)?;
    validate_again(&fresh)?;
    if !fresh.owned().eq(before.owned()) || old.iter().any(|e|e.nonce==nonce) {
        return Err(STALE)
    }
    let mut attempted=Vec::new();
    let mut commit=|| -> Checked<()> {
        let mut staged=BTreeSet::new();
        for path in [FILTER,NAT] {
            let mut rows=wanted.iter().filter(|r|r.path()==path && replace(r)).collect::<Vec<_>>();
            if rows.is_empty(){continue}
            let table=fresh.table(path);
            let anchor:&str=match table.owned.first(){
                Some(first)=>&first.id,
                None=>table.anchor(path)?,
            };
            rows.sort_by_key(|r|std::cmp::Reverse(prefix_length(&r.src)));
            for rule in rows {
                add(api,rule,&nonce,anchor)?;
                staged.insert(rule.clone());
            }
            let check=wait(api)?;
            verify(&check,&staged,&nonce,&old)?;
            validate_again(&check)?;
        }
        // Old NAT mappings are retired before removing old accepts.
        for item in old.iter().filter(|e|replace(&e.rule)) {
            attempted.push(*item);
            remove(api,item)?;
        }
        let result=wait(api)?;
        verify(&result,&staged,&nonce,&retained)?;
        validate_again(&result)
    };
    if let Err(e)=commit() {
        rollback(api,&before,&wanted,&nonce,&attempted).map_err(|_|PARTIAL)?;
        return Err(e);
    }
    Ok(())
}
