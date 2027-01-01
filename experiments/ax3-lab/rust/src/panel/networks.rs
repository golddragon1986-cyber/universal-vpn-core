//! Network access is local to this router, independent of user roles.
//! The port is the accepted socket's local port, never the Host header.
use super::*;
use crate::router::panel_access;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, OnceLock, RwLock};

type Checked<T> = Result<T, &'static str>;
const PATH: &str = "/etc/mihomo/native/.panel-networks.json";
const INVALID: &str = "Проверьте адреса и порты доступа к панели";
const LOCKOUT: &str = "Оставьте вход с текущего IP и порта. Для смены порта сначала войдите через новый.";
const STALE: &str = "Правила доступа изменились. Обновите список.";
const PORT_BUSY: &str = "Внутренний порт панели занят";
const FIRST: u16 = 26000;
const DEFAULT: u16 = 19091;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Level {
    Login,
    Stats,
    Deny,
    #[serde(skip)]
    Hidden,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    source: String,
    port: u16,
    access: Level,
    #[serde(default, skip_serializing_if="std::ops::Not::not")]
    disabled: bool,
    #[serde(skip)]
    network: u32,
    #[serde(skip)]
    bits: u8,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    enabled: bool,
    revision: u64,
    rules: Vec<Rule>,
    #[serde(skip)]
    slots: BTreeMap<u16,u16>,
}

fn mask(bits:u8)->u32 { u32::MAX << (32 - bits) }

impl Rule {
    fn parse(&mut self) -> Checked<()> {
        let (host,bits) = self.source.split_once('/').unwrap_or((&self.source,"32"));
        self.bits=bits.parse().map_err(|_|INVALID)?;
        let ip:Ipv4Addr=host.parse().map_err(|_|INVALID)?;
        self.network=ip.into();
        if !(1..=32).contains(&self.bits) || self.network & mask(self.bits) != self.network
            || matches!(self.port,0|53) || ip.octets()[0]==0 || ip.is_loopback()
            || ip.is_link_local() || (self.network | !mask(self.bits)) >= 0xe0000000
        {
            return Err(INVALID);
        }
        self.source=if self.bits==32 {ip.to_string()} else {format!("{ip}/{}",self.bits)};
        Ok(())
    }
}

impl Config {
    fn parse(bytes:&[u8])->Checked<Self> {
        let mut next:Self=serde_json::from_slice(bytes).map_err(|_|INVALID)?;
        if next.rules.len()>32 || next.enabled && next.rules.iter().all(|r|r.disabled) {return Err(INVALID)}
        let mut unique=BTreeSet::new();
        for row in &mut next.rules {
            row.parse()?;
            if !unique.insert((row.network,row.bits,row.port)) {return Err(INVALID)}
        }
        next.assign_slots(&BTreeMap::new())?;
        Ok(next)
    }
    fn assign_slots(&mut self, old:&BTreeMap<u16,u16>) -> Checked<()> {
        self.slots.clear();
        if !self.enabled { return Ok(()) }
        let ports=self.rules.iter().filter(|r|!r.disabled).map(|r|r.port).collect::<BTreeSet<_>>();
        let mut free=(FIRST..FIRST+32).collect::<BTreeSet<_>>();
        for (&external,&local) in old {
            if ports.contains(&external) {
                if !free.remove(&local) { return Err(INVALID) }
                self.slots.insert(external,local);
            }
        }
        for ext in ports {
            if let std::collections::btree_map::Entry::Vacant(slot)=self.slots.entry(ext) {
                slot.insert(free.pop_first().ok_or(INVALID)?);
            }
        }
        Ok(())
    }
    fn stored(&self)->Value {
        json!({"config":self,"slots":self.slots})
    }
    fn load(bytes:&[u8])->Checked<Self>{
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Storage {config:Value, slots:BTreeMap<u16,u16>}
        let saved:Storage=serde_json::from_slice(bytes).map_err(|_|INVALID)?;
        let mut state=Self::parse(saved.config.to_string().as_bytes())?;
        state.assign_slots(&saved.slots)?;
        if state.slots!=saved.slots {return Err(INVALID)}
        Ok(state)
    }
    fn lookup(&self,peer:Ipv4Addr,port:u16)->Level {
        self.rules.iter()
            .filter(|r| !r.disabled && r.port==port && u32::from(peer)&mask(r.bits)==r.network)
            .max_by_key(|r|r.bits).map_or(Level::Hidden,|r|r.access)
    }
    fn forwards(&self)->Vec<panel_access::Port>{
        if !self.enabled {return vec![]}
        let mut rows=self.rules.iter().filter(|r|!r.disabled).collect::<Vec<_>>();
        rows.sort_by_key(|r|std::cmp::Reverse(r.bits));
        rows.into_iter().map(|r|{
            (r.source.clone(),r.port,self.slots[&r.port],r.access==Level::Deny)
        }).collect()
    }
    fn external(&self,local:u16)->Option<u16>{
        if !self.enabled {return (local==9091).then_some(DEFAULT)}
        self.slots.iter().find_map(|(&ext,&port)|(port==local).then_some(ext))
    }
    fn allows(&self,peer:IpAddr,local:u16)->Level {
        if !self.enabled && local==9091 {return Level::Login}
        match (peer,self.external(local)){
            (IpAddr::V4(ip),Some(port))=>self.lookup(ip,port),
            _=>Level::Hidden
        }
    }
    // Compare the actual grants, not just RouterOS forwards. Login and
    // statistics use the same DNAT target but grant different permissions.
    fn administrator(&self,next:&Self,remote:SocketAddrV4,local:u16)->Checked<panel_access::Admin>{
        let external=self.external(local).ok_or(STALE)?;
        let grants=|config:&Self|config.rules.iter()
            .filter(|r|!r.disabled && r.port==external)
            .map(|r|(r.network,r.bits,r.access)).collect::<BTreeSet<_>>();
        let keep_login=self.enabled && next.enabled && next.external(local)==Some(external)
            && self.lookup(*remote.ip(),external)==Level::Login && grants(self)==grants(next);
        Ok(panel_access::Admin{remote,local,external,keep_login})
    }
    fn change(&self,body:&[u8],peer:Ipv4Addr,local:u16)->Checked<Self>{
        let mut next=Self::parse(body)?;
        let current=self.external(local).ok_or(STALE)?;
        if self.revision!=next.revision {return Err(STALE)}
        if next.enabled && next.lookup(peer,current)!=Level::Login {return Err(LOCKOUT)}
        next.assign_slots(&self.slots)?;
        next.revision=self.revision.checked_add(1).ok_or(INVALID)?;
        Ok(next)
    }
}
static CURRENT:OnceLock<RwLock<Config>>=OnceLock::new();
static PORTS:Mutex<BTreeMap<u16,TcpListener>>=Mutex::new(BTreeMap::new());

pub(super) fn level(peer:IpAddr,local:u16)->Level{
    let Some(state)=CURRENT.get() else{return Level::Login};
    state.read().map_or(Level::Hidden,|s|s.allows(peer,local))
}

fn bind_missing(next:&Config)->Checked<BTreeMap<u16,TcpListener>>{
    let ports=PORTS.lock().map_err(|_|PORT_BUSY)?;
    let mut listeners=BTreeMap::new();
    for (_,_,port,_) in next.forwards(){
        if !ports.contains_key(&port) && !listeners.contains_key(&port) {
            let listener=TcpListener::bind(("0.0.0.0",port)).map_err(|_|PORT_BUSY)?;
            listener.set_nonblocking(true).map_err(|_|PORT_BUSY)?;
            listeners.insert(port,listener);
        }
    }
    Ok(listeners)
}

fn publish(next:Config, added:BTreeMap<u16,TcpListener>){
    let mut ports=PORTS.lock().unwrap_or_else(|e|e.into_inner());
    let keep=next.forwards().into_iter().map(|r|r.2).collect::<BTreeSet<_>>();
    ports.retain(|p,_|keep.contains(p));
    ports.extend(added);
    *CURRENT.get().unwrap().write().unwrap_or_else(|e|e.into_inner())=next;
}

pub(super) fn start(access:Arc<Access>)->io::Result<()>{
    let config=match fs::read(PATH){
        Ok(bytes)=>Config::load(&bytes).map_err(io::Error::other)?,
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Config::default(),
        Err(e)=>return Err(e),
    };
    let added=bind_missing(&config).map_err(io::Error::other)?;
    CURRENT.set(RwLock::new(Config::default())).map_err(|_|io::Error::other(STALE))?;
    publish(config,added);
    thread::Builder::new().name("panel-ports".into()).stack_size(256*1024).spawn(move||loop{
        let mut ready=Vec::new();
        let idle={
            let ports=PORTS.lock().unwrap_or_else(|e|e.into_inner());
            for listener in ports.values(){
                if let Ok((client,_))=listener.accept(){ready.push(client)}
            }
            ports.is_empty()
        };
        if ready.is_empty(){
            thread::sleep(Duration::from_millis(if idle {300}else{30}));
        }
        for client in ready {
            if client.set_nonblocking(false).is_ok(){dispatch(client,Some(access.clone()))}
        }
    })?;
    Ok(())
}

pub(crate) fn enabled()->bool{
    CURRENT.get().is_some_and(|p|p.read().map_or(true,|v| v.enabled))
}

fn read()->Checked<Config>{
    CURRENT.get().ok_or(STALE)?.read().map(|s|s.clone()).map_err(|_|STALE)
}

fn apply(body:&[u8],remote:SocketAddrV4,local:u16)->Checked<Config>{
    const BUSY:&str="Дождитесь завершения активных задач";
    let _guard=crate::native::CHANGE.try_lock().map_err(|_|BUSY)?;
    if crate::router::recovery::pending() || crate::veth::moving() || crate::upgrade::pending()
        || crate::router::image_update::busy() || crate::queue::busy() {return Err(BUSY)}
    let old=read()?;
    let next=old.change(body,*remote.ip(),local)?;
    let added=bind_missing(&next)?;
    if next.enabled || old.enabled {
        let admin=old.administrator(&next,remote,local)?;
        panel_access::sync(&next.forwards(), next.enabled.then_some(admin))?;
    }
    if let Err(e)=crate::native::save(PATH,&next.stored()) {
        if next.enabled || old.enabled {panel_access::sync(&old.forwards(),None)?;}
        return Err(e);
    }
    publish(next.clone(),added);
    Ok(next)
}

fn response(remote:SocketAddrV4,local:u16,body:Option<&[u8]>)->Checked<Value>{
    let peer=*remote.ip();
    let before=read()?;
    let port=before.external(local).ok_or(STALE)?;
    let configured=crate::router::configured();
    let defaults=if configured {panel_access::defaults().unwrap_or_default()} else {vec![]};
    let mut config=if let Some(body)=body {apply(body,remote,local)?} else {before};
    if config.revision==0 {
        for cidr in &defaults {
            let mut row=Rule{source:cidr.clone(),access:Level::Login,port:DEFAULT,disabled:false,network:0,bits:0};
            row.parse()?;
            config.rules.push(row);
        }
        if config.lookup(peer,port)!=Level::Login {
            config.rules.push(Rule{source:peer.to_string(),access:Level::Login,port,disabled:false,network:peer.into(),bits:32});
        }
    }
    Ok(json!({"ok":true,"peer":peer,"port":port,"configured":configured,"defaults":defaults,
        "revision":config.revision,"enabled":config.enabled,"rules":config.rules}))
}

pub(super) fn handle(w:&mut impl Write, remote:SocketAddr, local:u16, post:bool, body:&[u8])->io::Result<()>{
    let SocketAddr::V4(peer)=remote else{return failure(w,"403 Forbidden")};
    match response(peer,local,post.then_some(body)){
        Ok(reply)=>send_json(w,"200 OK",reply),
        Err(message)=>send_json(w,"400 Bad Request",json!({"ok":false,"message":message}))
    }
}

pub(super) fn stats(w:&mut impl Write, req:&Request, peer:IpAddr)->io::Result<()>{
    if req.post {return failure(w,"403 Forbidden")}
    match req.target {
        "/api/auth/stats"=>super::overview::respond(w,peer,false,"stats"),
        "/assets/client-stats.js"=>send(w,"200 OK","application/javascript; charset=utf-8",
            "Cache-Control: no-store\r\n",include_bytes!("client-stats.js")),
        page if page.split('?').next()==Some("/")=>send(w,"200 OK","text/html; charset=utf-8",
            "Cache-Control: no-store\r\nContent-Security-Policy: default-src 'self'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'none'\r\n",
            include_bytes!("client-stats.html")),
        _=>failure(w,"404 Not Found")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Explicit isolated hardware check. The authenticated operator supplies
    // a live TCP peer from the lab PC. Never save a policy to the data volume.
    #[cfg(all(target_os="linux",target_arch="aarch64"))]
    #[test]
    #[ignore="requires a dedicated RouterOS bench with unrestricted LAN sign-in"]
    fn ax3_routed_access() -> Checked<()> {
        assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(),Ok("routed-access"));
        #[allow(deprecated)]
        let _=rustls::crypto::ring::default_provider().install_default();
        let remote:SocketAddrV4=std::env::var("UVPNC_LAB_PEER").unwrap().parse().unwrap();
        let ip=*remote.ip();
        assert!(ip.is_private());
        assert!(matches!(fs::symlink_metadata(PATH),Err(e) if e.kind()==io::ErrorKind::NotFound));
        assert!(std::path::Path::new("/etc/mihomo/native/.panel-users.json").is_file());
        let defaults=panel_access::defaults()?;
        assert_eq!(defaults.len(),2);
        let mut rules=defaults.iter().map(|src|json!({"source":src,"port":19091,"access":"login"})).collect::<Vec<_>>();
        rules.push(json!({"source":ip,"port":19091,"access":"login"}));
        rules.push(json!({"source":ip,"port":8080,"access":"stats"}));
        let next=Config::default().change(json!({"enabled":true,"revision":0,"rules":rules}).to_string().as_bytes(),ip,9091)?;
        let admin=Config::default().administrator(&next,remote,9091)?;
        let access=Arc::new(Access::open().map_err(|_|INVALID)?);
        assert!(!access.pending());
        start(access).map_err(|_|PORT_BUSY)?;
        let added=bind_missing(&next)?;
        panel_access::bench_empty()?;
        panel_access::sync(&next.forwards(),Some(admin))?;
        publish(next,added);
        println!("ACL test active");
        std::thread::sleep(Duration::from_secs(40));
        // Only the statistics port changes. A fresh TCP connection must
        // time out, while the independent sign-in port remains usable.
        rules.last_mut().unwrap()["access"]="deny".into();
        let result=(||->Checked<()>{
            let previous=read()?;
            let local=previous.slots[&19091];
            let blocked=previous.change(json!({"enabled":true,"revision":1,"rules":rules}).to_string().as_bytes(),ip,local)?;
            let added=bind_missing(&blocked)?;
            let client_port=std::env::var("UVPNC_LAB_NEXT_PORT").map_err(|_|INVALID)?
                .parse().map_err(|_|INVALID)?;
            let second=previous.administrator(&blocked,SocketAddrV4::new(ip,client_port),local)?;
            panel_access::sync(&blocked.forwards(),Some(second))?;
            publish(blocked,added);
            println!("ACL test deny");
            std::thread::sleep(Duration::from_secs(26));
            Ok(())
        })();
        panel_access::sync(&[],None)?;
        publish(Config::default(),BTreeMap::new());
        panel_access::bench_empty()?;
        println!("ACL test restored");
        result
    }

    #[test]
    fn preserve_only_the_unchanged_published_login_port() {
        let remote:SocketAddrV4="192.168.8.134:42003".parse().unwrap();
        let mut policy=json!({"enabled":true,"revision":0,"rules":[
            {"source":"10.0.0.0/24","port":19091,"access":"login"},
            {"source":"192.168.88.0/24","port":19091,"access":"login"},
            {"source":"192.168.8.134","port":19091,"access":"login"},
            {"source":"192.168.8.134","port":8080,"access":"stats"}
        ]});
        let first=Config::default();
        let old=first.change(policy.to_string().as_bytes(),*remote.ip(),9091).unwrap();
        assert!(!first.administrator(&old,remote,9091).unwrap().keep_login);
        assert_eq!(old.slots[&19091],26001);
        policy["revision"]=old.revision.into();
        policy["rules"][3]["access"]="deny".into();
        let change=|doc:&Value|old.change(doc.to_string().as_bytes(),*remote.ip(),26001);
        let next=change(&policy).unwrap();
        assert!(old.administrator(&next,remote,26001).unwrap().keep_login);
        assert_eq!(next.lookup(*remote.ip(),8080),Level::Deny);
        assert_eq!(next.lookup(*remote.ip(),19091),Level::Login);
        assert!(old.administrator(&next,remote,9091).is_err());
        policy["rules"][0]["access"]="stats".into();
        let altered=change(&policy).unwrap();
        assert_eq!(altered.forwards(),next.forwards());
        assert!(!old.administrator(&altered,remote,26001).unwrap().keep_login);
        policy["rules"][2]["access"]="stats".into();
        assert_eq!(change(&policy).err(),Some(LOCKOUT));
    }

    #[test]
    fn disabled_rules_survive_reload_but_do_not_open_ports_or_override_subnets() {
        let mut data=settings();
        let ip="192.168.53.7".parse::<Ipv4Addr>().unwrap();
        data["rules"][1]["disabled"]=true.into();
        data["rules"][2]["disabled"]=true.into();
        let c=Config::default().change(data.to_string().as_bytes(),ip,9091).unwrap();
        let restored=Config::load(c.stored().to_string().as_bytes()).unwrap();
        assert!(restored.rules[1].disabled && restored.rules[2].disabled);
        assert_eq!(restored.lookup(ip,19091),Level::Login);
        assert_eq!(restored.lookup(ip,19092),Level::Hidden);
        assert_eq!(restored.forwards().len(),1);
        assert!(!restored.slots.contains_key(&19092));
        data["revision"]=restored.revision.into();
        data["rules"][1]["disabled"]=false.into();
        assert_eq!(restored.change(data.to_string().as_bytes(),ip,restored.slots[&19091]).err(),Some(LOCKOUT));
        data["rules"][1]["disabled"]=true.into();
        data["rules"][0]["disabled"]=true.into();
        assert!(restored.change(data.to_string().as_bytes(),ip,restored.slots[&19091]).is_err());
        data["rules"][2]["disabled"]=false.into();
        assert_eq!(restored.change(data.to_string().as_bytes(),ip,restored.slots[&19091]).err(),Some(LOCKOUT));
    }

    fn settings()->Value {
        json!({"revision":0,"enabled":true,"rules":[
            {"source":"192.168.53.0/24","port":19091,"access":"login"},
            {"source":"192.168.53.7","port":19091,"access":"stats"},
            {"source":"192.168.53.7/32","port":19092,"access":"login"}
        ]})
    }

    #[test]
    fn deny_can_overrule_a_subnet_or_be_overruled_by_an_enabled_host(){
        let ip="192.168.53.7".parse().unwrap();
        let mut data=settings();
        data["rules"][1]["access"]="deny".into();
        assert_eq!(Config::parse(data.to_string().as_bytes()).unwrap().lookup(ip,19091),Level::Deny);
        assert_eq!(Config::default().change(data.to_string().as_bytes(),ip,9091).err(),Some(LOCKOUT));
        data["rules"][0]["access"]="deny".into();
        data["rules"][1]["access"]="login".into();
        let c=Config::default().change(data.to_string().as_bytes(),ip,9091).unwrap();
        assert_eq!(c.lookup(ip,19091),Level::Login);
        assert_eq!(c.lookup("192.168.53.8".parse().unwrap(),19091),Level::Deny);
        data["rules"][1]["disabled"]=true.into();
        assert_eq!(Config::default().change(data.to_string().as_bytes(),ip,9091).err(),Some(LOCKOUT));
    }
    #[test]
    fn exact_client_overrides_subnet_only_on_one_port() {
        let config=Config::parse(settings().to_string().as_bytes()).unwrap();
        let host="192.168.53.7".parse::<IpAddr>().unwrap();
        let lan="192.168.53.8".parse::<IpAddr>().unwrap();
        assert_eq!(config.allows(host,config.slots[&19091]),Level::Stats);
        assert_eq!(config.allows(host,config.slots[&19092]),Level::Login);
        assert_eq!(config.allows(lan,config.slots[&19091]),Level::Login);
        assert_eq!(config.allows(lan,config.slots[&19092]),Level::Hidden);
        assert_eq!(config.allows(host,9091),Level::Hidden);
        assert_eq!(config.allows("192.0.2.1".parse().unwrap(),config.slots[&19091]),Level::Hidden);
        let mut next=settings();
        next["rules"].as_array_mut().unwrap().insert(0,json!({"source":"10.1.0.0/16","port":8080,"access":"login"}));
        let next=config.change(next.to_string().as_bytes(),"192.168.53.8".parse().unwrap(),config.slots[&19091]).unwrap();
        assert_eq!(config.slots[&19091],next.slots[&19091]);
        let reopened=Config::load(next.stored().to_string().as_bytes()).unwrap();
        assert_eq!(next.forwards(),reopened.forwards());
        assert_eq!(reopened.revision,1);
    }

    #[test]
    fn reject_lockout_stale_duplicate_injected_and_misaligned_inputs() {
        let current=Config::default();
        let who="192.168.53.7".parse().unwrap();
        assert!(current.change(settings().to_string().as_bytes(),who,9091).is_err());
        let mut duplicate=settings();
        duplicate["rules"][2]["port"]=19091.into();
        assert!(Config::parse(duplicate.to_string().as_bytes()).is_err());
        let mut bad=settings();
        bad["slots"]=json!({"19091":9091});
        assert!(Config::parse(bad.to_string().as_bytes()).is_err());
        for v in ["0.0.0.0/0","127.0.0.1","169.254.1.1","10.0.0.1/8","10.0.0.1/33","::1","10.0.0.2;print"] {
            let mut bad=settings();
            bad["rules"][0]["source"]=v.into();
            assert!(Config::parse(bad.to_string().as_bytes()).is_err(),"{v}");
        }
        let mut stale=settings();
        stale["revision"]=2.into();
        assert!(current.change(stale.to_string().as_bytes(),"192.168.53.8".parse().unwrap(),9091).is_err());
    }

    #[test]
    fn stats_port_ignores_cookies_and_never_accepts_an_ip_or_auth_operation() {
        let peer="192.168.53.7".parse().unwrap();
        for (method,target,expected) in [
            ("GET","/api/auth/stats",200), ("GET","/api/auth/stats?ip=192.168.53.8",404),
            ("GET","/api/native/status",404),("GET","/api/auth/overview",404),
            ("GET","/api/auth/users",404),("GET","/api/auth/session",404),
            ("POST","/api/auth/login",403),("POST","/api/native/edit",403),
            ("GET","/?tab=security",200)
        ] {
            let raw=format!("{method} {target} HTTP/1.1\r\nHost: panel:19091\r\nCookie: user=admin\r\nX-Forwarded-For: 192.168.53.8\r\nContent-Length: 0\r\n\r\n");
            let request=parse(raw.as_bytes(),peer).unwrap();
            let mut out=vec![];
            stats(&mut out,&request,peer).unwrap();
            let text=String::from_utf8(out).unwrap();
            assert!(text.starts_with(&format!("HTTP/1.1 {expected} ")), "{target}");
            assert!(!text.contains("192.168.53.8") && !text.contains("subscriptions"));
            if target=="/api/auth/stats" {
                assert!(text.contains("192.168.53.7") && !text.contains("\"clients\""));
            }
        }
    }
}
