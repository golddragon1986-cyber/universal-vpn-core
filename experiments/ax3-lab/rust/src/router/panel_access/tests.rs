use super::*;
use std::cell::{Cell,RefCell};

fn sources() -> Vec<Port> {
    vec![("192.168.53.0/24".into(),19091,26000,false),("192.168.53.7".into(),19092,26001,false)]
}

#[cfg(all(target_os="linux", target_arch="x86_64"))]
#[test]
#[ignore="isolated CHR with a clean UvpnC installation"]
fn chr_panel_networks()->Checked<()> {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(),Ok("panel-networks"));
    let _=rustls::crypto::ring::default_provider().install_default();
    crate::router::assert_backup_lab()?;
    let api=Session::new()?;
    assert!(Snapshot::read(&api)?.owned().next().is_none());
    assert!(defaults()?.contains(&"192.168.53.0/24".to_owned()));
    let admin=Some("192.168.53.7".parse().unwrap());
    let result=(||->Checked<()>{
        let mut rows=sources();
        let peer=std::env::var("UVPNC_TEST_IPSEC_PEER").ok()
            .map(|s|s.parse::<Ipv4Addr>().map_err(|_|BAD)).transpose()?;
        if let Some(ip)=peer {rows.push((ip.to_string(),19091,26000,false))}
        let admin=peer.or(admin).map(from_ip);
        sync_with(&api,&rows,admin)?;
        let first=wait(&api)?;
        let expected=if peer.is_some(){8}else{4};
        if first.owned().count()!=expected {return Err("unexpected number of access rules")}
        if peer.is_some() && first.owned().filter(|e|e.rule.ipsec).count()!=2 {return Err(ADMIN)}
        sync_with(&api,&rows,admin)?;
        if !wait(&api)?.owned().eq(first.owned()) {return Err("unexpected ACL rewrite")}
        rows.push(("192.168.53.8".into(),53,26002,false));
        if sync_with(&api,&rows,admin).is_ok() || !wait(&api)?.owned().eq(first.owned()) {
            return Err("invalid policy was not rejected");
        }
        println!("verified {} rules, idempotency and rejection",expected);
        Ok(())
    })();
    sync_with(&api,&[],None)?;
    if Snapshot::read(&api)?.owned().next().is_some(){return Err(PARTIAL)}
    result
}

struct Lab {
    rows: RefCell<Value>,
    writes: Cell<usize>,
    fail: Cell<usize>,
    lost: Cell<usize>,
}
impl Rest for Lab {
    fn send(&self,path:&str,method:&str,body:&Value)->Checked<Value>{
        if select::is_print(path,method,body){return select::mock_print(self,path,body)}
        let path=path.split('?').next().unwrap();
        if method=="GET" {
            let rows=self.rows.borrow();
            if let Some((table,id))=path.rsplit_once('/') {
                if id.starts_with('*') {
                    return rows[table].as_array().unwrap().iter().find(|r|r[".id"]==id).cloned().ok_or(STALE)
                }
            }
            return Ok(rows[path].clone())
        }
        let n=self.writes.get()+1;
        self.writes.set(n);
        if self.fail.get()==n {return Err("refused")}
        let mut rows=self.rows.borrow_mut();
        match method {
            "PUT"=>{
                let mut row=body.clone();
                let before=row.as_object_mut().unwrap().remove("place-before").unwrap();
                row[".id"]=format!("*{:X}",0x100+n).into();
                assert!(owned(path,&row)?.is_some());
                let table=rows[path].as_array_mut().unwrap();
                let at=table.iter().position(|v|v[".id"]==before).unwrap();
                table.insert(at,row);
            }
            "DELETE"=>{
                let (table,id)=path.rsplit_once('/').unwrap();
                let data=rows[table].as_array_mut().unwrap();
                let pos=data.iter().position(|r|r[".id"]==id).unwrap();
                assert!(owned(table,&data[pos])?.is_some());
                data.remove(pos);
            }
            _=>panic!("invalid write")
        }
        if self.lost.get()==n {return Err("reply lost")}
        Ok(Value::Null)
    }
}

fn lab()->Lab{
    let net=crate::veth::current();
    let mut nat=clients::panel_ports::payload("192.168.53.1".parse().unwrap());
    nat[".id"]="*8".into();
    let rows=json!({
        "interface/veth":[{"name":"uvpn-main-veth","address":net.cidr,"gateway":net.gateway}],
        "container":[{".id":"*1","name":"universal-vpn-core","interface":"uvpn-main-veth","running":"true"}],
        "interface/list/member":[{"list":"LAN","interface":"bridge"},{"list":"WAN","interface":"ether1"}],
        "ip/address":[{"interface":"bridge","address":"192.168.53.1/24"},{"interface":"ether1","address":"203.0.113.1/24"}],
        "ip/service":[{"proto":"tcp","port":"443"},{"proto":"udp","port":"19091"}],
        "ip/firewall/nat":[nat],
        "ip/firewall/filter":[
            {".id":"*1","chain":"forward","action":"jump","dst-address":veth_ip(),"jump-target":SERVICE,"comment":BASE},
            {".id":"*2","chain":SERVICE,"action":"accept","connection-state":"established,related","comment":BASE},
            {".id":"*3","chain":SERVICE,"action":"drop","comment":BASE}
        ]
    });
    Lab{rows:RefCell::new(rows), writes:Cell::new(0), fail:Cell::new(0),lost:Cell::new(0)}
}

fn from_ip(ip:Ipv4Addr)->Admin {
    Admin{remote:std::net::SocketAddrV4::new(ip,42001),external:19091,local:9091,keep_login:false}
}
fn admin()->Option<Admin>{Some(from_ip("192.168.53.7".parse().unwrap()))}

const TRACK:&str="ip/firewall/connection";
fn routed()->(Lab,Admin,Vec<Port>){
    let api=lab();
    let ip="192.168.8.134";
    let client=from_ip(ip.parse().unwrap());
    {
        let mut rows=api.rows.borrow_mut();
        rows[TRACK]=json!([{"protocol":"tcp","src-address":ip,"src-port":"42001",
            "dst-address":"192.168.53.1","dst-port":"19091","reply-src-address":veth_ip(),
            "reply-src-port":"9091","reply-dst-address":ip,"reply-dst-port":"42001",
            "tcp-state":"established","seen-reply":"true","dstnat":"true","srcnat":"false"}]);
        rows[FILTER].as_array_mut().unwrap().insert(2,json!({".id":"*C","chain":SERVICE,
            "comment":BASE,"action":"accept","protocol":"tcp","in-interface-list":"LAN",
            "connection-state":"new","connection-nat-state":"dstnat","dst-address":veth_ip(),"dst-port":"9091"}));
    }
    (api,client,vec![(ip.into(),19091,26001,false),(ip.into(),8080,26000,false)])
}

#[test]
fn routed_admin_initial_save_and_managed_listener_require_real_lan_path() {
    let (api,mut client,mut ports)=routed();
    sync_with(&api,&ports,Some(client)).unwrap();
    let snapshot=Snapshot::read(&api).unwrap();
    assert!(snapshot.owned().all(|r|r.rule.fields()["in-interface-list"]=="LAN"));
    client.local=26001;
    assert_eq!(sync_with(&api,&ports,Some(client)),Err(FLOW));
    api.rows.borrow_mut()[TRACK][0]["reply-src-port"]="26001".into();
    ports[1].3=true;
    sync_with(&api,&ports,Some(client)).unwrap();
    let snapshot=Snapshot::read(&api).unwrap();
    assert_eq!(snapshot.filter.owned.iter().filter(|r|r.rule.deny).count(),1);
    assert!(snapshot.filter.owned.iter().filter(|r|r.rule.deny).all(|r|r.rule.internal==26000));
    let writes=api.writes.get();
    sync_with(&api,&ports,Some(client)).unwrap();
    assert_eq!(writes,api.writes.get());
    sync_with(&api,&[],None).unwrap();
    assert!(Snapshot::read(&api).unwrap().owned().next().is_none());
}

#[test]
fn routed_access_rejects_wan_stale_and_ambiguous_connections_before_writes() {
    for (field,bad) in [("src-address","192.168.8.11"),("src-port","42002"),("protocol","udp"),
        ("dst-port","8080"),("dst-address","203.0.113.1"),("reply-src-address","10.99.0.1"),
        ("reply-src-port","26000"),("reply-dst-address","192.168.8.12"),("reply-dst-port","1111"),
        ("tcp-state","close"),("dstnat","false"),("srcnat","true"),("seen-reply","false")] {
        let (api,who,ports)=routed();
        api.rows.borrow_mut()[TRACK][0][field]=bad.into();
        assert!(sync_with(&api,&ports,Some(who)).is_err(),"{field}");
        assert_eq!(api.writes.get(),0);
    }
    for change in [
        |r:&mut Value|r[TRACK]=json!([]),
        |r:&mut Value|r[TRACK]=json!([r[TRACK][0],r[TRACK][0]]),
        |r:&mut Value|r[FILTER][2]["in-interface-list"]="WAN".into(),
        |r:&mut Value|r[NAT][0]["in-interface-list"]="WAN".into(),
        |r:&mut Value|{
            let mut other=r[NAT][0].clone();
            other[".id"]="*99".into();other["in-interface-list"]="WAN".into();other["comment"]="foreign".into();
            r[NAT].as_array_mut().unwrap().insert(0,other)
        }
    ] {
        let (api,who,ports)=routed();
        change(&mut api.rows.borrow_mut());
        assert!(sync_with(&api,&ports,Some(who)).is_err());
        assert_eq!(api.writes.get(),0)
    }
}

#[test]
fn repeat_edit_of_stats_port_keeps_admin_mapping_without_transient_flow() {
    let (api,mut client,mut ports)=routed();
    ports.push(("192.168.53.0/24".into(),19091,26001,false));
    ports.push(("10.0.0.0/24".into(),19091,26001,false));
    sync_with(&api,&ports,Some(client)).unwrap();
    let before=Snapshot::read(&api).unwrap();
    let writes=api.writes.get();
    client.local=26001;
    client.keep_login=true;
    api.rows.borrow_mut()[TRACK]=json!([]);
    ports[1].3=true;
    assert_eq!(sync_with(&api,&ports,Some(client)),Ok(()));
    let after=Snapshot::read(&api).unwrap();
    assert_eq!(after.nat.owned,before.nat.owned);
    for r in before.filter.owned.iter().filter(|r|r.rule.internal==26001) {
        assert!(after.filter.owned.contains(r));
    }
    assert_eq!(api.writes.get()-writes,2);
    assert!(after.filter.owned.iter().any(|r|r.rule.internal==26000&&r.rule.deny));
    // The pair is still provable when NAT and filter generations differ.
    let updated=api.writes.get();
    sync_with(&api,&ports,Some(client)).unwrap();
    assert_eq!(api.writes.get(),updated);
    ports[1].3=false;
    sync_with(&api,&ports,Some(client)).unwrap();
    assert_eq!(Snapshot::read(&api).unwrap().signatures(),before.signatures());
}

#[test]
fn keeping_login_requires_an_intact_lan_pair_and_no_conflicting_wan_forward() {
    for change in [
        |rows:&mut Value| {rows[NAT].as_array_mut().unwrap().retain(|r|r["to-ports"]!="26001");},
        |rows:&mut Value| {rows[FILTER].as_array_mut().unwrap().retain(|r|r["dst-port"]!="26001");},
        |rows:&mut Value| {rows["interface/list/member"][1]["interface"]="bridge".into();},
        |rows:&mut Value| {rows[NAT].as_array_mut().unwrap().push(json!({
            ".id":"*77","action":"dst-nat","chain":"dstnat","protocol":"tcp","in-interface-list":"WAN",
            "dst-port":"19091","to-addresses":veth_ip(),"to-ports":"26001"}));}
    ] {
        let (api,mut client,mut ports)=routed();
        sync_with(&api,&ports,Some(client)).unwrap();
        let writes=api.writes.get();
        client.local=26001;
        client.keep_login=true;
        ports[1].3=true;
        api.rows.borrow_mut()[TRACK]=json!([]);
        change(&mut api.rows.borrow_mut());
        assert!(sync_with(&api,&ports,Some(client)).is_err());
        assert_eq!(api.writes.get(),writes);
    }
}

#[test]
fn stats_to_deny_rollback_preserves_other_listeners() {
    for failure in 1..=2 {
        let (api,mut client,mut ports)=routed();
        sync_with(&api,&ports,Some(client)).unwrap();
        let before=Snapshot::read(&api).unwrap();
        client.local=26001;
        client.keep_login=true;
        api.rows.borrow_mut()[TRACK]=json!([]);
        ports[1].3=true;
        api.lost.set(api.writes.get()+failure);
        assert!(sync_with(&api,&ports,Some(client)).is_err());
        let after=Snapshot::read(&api).unwrap();
        assert_eq!(before.signatures(),after.signatures());
        assert_eq!(before.nat.owned,after.nat.owned);
        assert!(before.filter.owned.iter().filter(|e|e.rule.internal==26001)
            .all(|e|after.filter.owned.contains(e)));
    }
}

#[test]
fn narrowest_rule_is_first_for_drop_and_accept_even_after_rollback() {
    for narrow_deny in [true,false] {
        let api=lab();
        let group=("10.10.0.0/16".into(),8080,26002,!narrow_deny);
        let host=("10.10.1.5".into(),8080,26002,narrow_deny);
        let mut rows=vec![sources()[0].clone(),group,host];
        sync_with(&api,&rows,admin()).unwrap();
        let check=||{
            let snap=Snapshot::read(&api).unwrap();
            let order:Vec<_>=snap.filter.owned.iter().filter(|r|r.rule.internal==26002)
                .map(|r|r.rule.fields()["action"].clone()).collect();
            assert_eq!(order,if narrow_deny {vec![json!("drop"),json!("accept")]} else {vec![json!("accept"),json!("drop")]});
            ordered(&snap).unwrap();
        };
        check();
        rows[2].3=!narrow_deny;
        // Two new filters, then the first old filter. DNAT is unchanged.
        api.lost.set(api.writes.get()+3);
        assert!(sync_with(&api,&rows,admin()).is_err());
        check();
        sync_with(&api,&[],None).unwrap();
    }
}

#[test]
fn scoped_dnat_filter_reapply_and_cleanup(){
    let api=lab();
    let pristine=api.rows.borrow().clone();
    let ports=sources();
    sync_with(&api,&ports,admin()).unwrap();
    let before=Snapshot::read(&api).unwrap();
    assert_eq!(before.owned().count(),4);
    assert_eq!(before.nat.rows[2][".id"],"*8");
    assert_eq!(before.filter.rows.last().unwrap()[".id"],"*3");
    assert!(before.nat.rows[..2].iter().all(|r|r["in-interface-list"]=="LAN" && r["dst-address"]=="192.168.53.1"));
    assert!(before.filter.owned.iter().all(|r|r.rule.fields()["connection-nat-state"]=="dstnat"));
    sync_with(&api,&ports,admin()).unwrap();
    assert_eq!(api.writes.get(),4);
    sync_with(&api,&ports[..1],admin()).unwrap();
    assert_eq!(Snapshot::read(&api).unwrap().owned().count(),2);
    sync_with(&api,&[],None).unwrap();
    assert_eq!(*api.rows.borrow(),pristine);
}

#[test]
fn reject_busy_ports_unowned_entries_and_missing_admin_without_writes(){
    for change in [
        |rows:&mut Value| rows["ip/service"][0]["port"]="19092".into(),
        |rows:&mut Value| rows["ip/firewall/nat"].as_array_mut().unwrap().push(json!({
            ".id":"*9","chain":"dstnat","protocol":"tcp","dst-port":"19090-19095","action":"redirect"})),
        |rows:&mut Value| rows["ip/firewall/filter"][2]["src-address"]="10.0.0.1".into(),
        |rows:&mut Value| rows["interface/list/member"][1]["interface"]="bridge".into(),
        |rows:&mut Value| rows["ip/firewall/nat"][0]["comment"]="uvpn-access/v1 bad".into(),
        |rows:&mut Value| rows["container"][0]["name"]="unrelated".into(),
    ] {
        let api=lab();
        change(&mut api.rows.borrow_mut());
        assert!(sync_with(&api,&sources(),admin()).is_err());
        assert_eq!(api.writes.get(),0);
    }
    let api=lab();
    for invalid in [("192.168.53.7",53,26000),("192.168.53.7",19091,9091),
        ("192.168.53.7;bad",19091,26000),("192.168.53.8",19091,26000)]{
        assert!(sync_with(&api,&[(invalid.0.into(),invalid.1,invalid.2,false)],admin()).is_err());
    }
    assert_eq!(api.writes.get(),0);
}

#[test]
fn remote_access_requires_a_complete_authorized_pair(){
    let api=lab();
    let src="192.168.8.134";
    let peer=Some(from_ip(src.parse().unwrap()));
    let ports=[("192.168.8.0/24".into(),19091,26000,false)];
    assert!(sync_with(&api,&ports,peer).is_err());
    let nat=Rule{src:src.into(),internal:9091,ipsec:true,deny:false,
        destination:Some(("192.168.53.1".parse().unwrap(),19091))};
    let mut binding=nat.fields();binding[".id"]="*B5".into();binding["comment"]="local panel".into();
    api.rows.borrow_mut()[NAT].as_array_mut().unwrap().insert(0,binding);
    assert!(sync_with(&api,&ports,peer).is_err());
    assert_eq!(api.writes.get(),0);
    let mut allow=Rule{destination:None,..nat}.fields();
    allow[".id"]="*D9".into();allow["comment"]="local panel".into();
    api.rows.borrow_mut()[FILTER].as_array_mut().unwrap().insert(2,allow);
    let pristine=api.rows.borrow().clone();
    sync_with(&api,&ports,peer).unwrap();
    let snapshot=Snapshot::read(&api).unwrap();
    assert_eq!(snapshot.owned().filter(|e|e.rule.ipsec && e.rule.src==src).count(),2);
    sync_with(&api,&[],None).unwrap();
    assert_eq!(*api.rows.borrow(),pristine);
}

#[test]
fn partial_operation_is_undone_even_when_router_acknowledgment_was_lost(){
    for fail in 1..=6 {
        let api=lab();
        // Change the old listener's source as well as adding a second
        // port so that all six write/rollback boundaries are exercised.
        sync_with(&api,&[("192.168.53.0/25".into(),19091,26000,false)],admin()).unwrap();
        let original=Snapshot::read(&api).unwrap().signatures();
        api.lost.set(api.writes.get()+fail);
        assert!(sync_with(&api,&sources(),admin()).is_err());
        assert_eq!(Snapshot::read(&api).unwrap().signatures(),original);
    }
    let api=lab();
    api.fail.set(2);
    assert!(sync_with(&api,&sources(),admin()).is_err());
    assert!(Snapshot::read(&api).unwrap().owned().next().is_none());
}


#[test]
fn emergency_dns_precedes_the_acl_and_cannot_capture_panel_ports() {
    let api=lab();
    let mut rows=api.rows.borrow_mut();
    let nat=rows[NAT].as_array_mut().unwrap();
    nat.insert(0,json!({".id":"*9","action":"jump","chain":"dstnat","in-interface-list":"LAN",
        "src-address-list":"uvpn-main-lan","dst-address-list":"!uvpn-guard-ok","jump-target":"uvpn-guard-dns",
        "comment":"uvpn-guard/v1 dns"}));
    for (id,protocol) in [("*A","tcp"),("*B","udp")] {
        nat.push(json!({".id":id,"action":"redirect","chain":"uvpn-guard-dns","protocol":protocol,
            "dst-port":"53","comment":"uvpn-guard/v1"}));
    }
    nat.push(json!({".id":"*C","action":"return","chain":"uvpn-guard-dns","comment":"uvpn-guard/v1"}));
    drop(rows);
    sync_with(&api,&sources(),admin()).unwrap();
    assert_eq!(api.rows.borrow()[NAT][0][".id"],"*9");
    let prior=api.writes.get();
    api.rows.borrow_mut()[NAT].as_array_mut().unwrap().iter_mut()
        .find(|r|r[".id"]=="*A").unwrap()["dst-port"]="19091".into();
    assert_eq!(sync_with(&api,&sources(),admin()),Err(BUSY));
    assert_eq!(api.writes.get(),prior);
}

#[test]
fn modified_source_of_a_tagged_rule_is_never_deleted(){
    let api=lab();
    sync_with(&api,&sources(),admin()).unwrap();
    let prior=api.writes.get();
    api.rows.borrow_mut()[NAT][0]["src-address"]="10.77.0.3".into();
    assert!(sync_with(&api,&[],None).is_err());
    assert_eq!(api.writes.get(),prior);
}
