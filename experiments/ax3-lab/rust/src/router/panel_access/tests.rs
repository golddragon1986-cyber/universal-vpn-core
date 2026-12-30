use super::*;
use std::cell::{Cell,RefCell};

fn sources() -> Vec<(String,u16,u16)> {
    vec![("192.168.53.0/24".into(),19091,26000),("192.168.53.7".into(),19092,26001)]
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
        if let Some(ip)=peer {rows.push((ip.to_string(),19091,26000))}
        let admin=peer.or(admin);
        sync_with(&api,&rows,admin)?;
        let first=wait(&api)?;
        let expected=if peer.is_some(){8}else{4};
        if first.owned().count()!=expected {return Err("unexpected number of access rules")}
        if peer.is_some() && first.owned().filter(|e|e.rule.ipsec).count()!=2 {return Err(ADMIN)}
        sync_with(&api,&rows,admin)?;
        if !wait(&api)?.owned().eq(first.owned()) {return Err("unexpected ACL rewrite")}
        rows.push(("192.168.53.8".into(),53,26002));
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

fn admin()->Option<Ipv4Addr>{Some("192.168.53.7".parse().unwrap())}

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
        assert!(sync_with(&api,&[(invalid.0.into(),invalid.1,invalid.2)],admin()).is_err());
    }
    assert_eq!(api.writes.get(),0);
}

#[test]
fn remote_access_requires_a_complete_authorized_pair(){
    let api=lab();
    let src="192.168.8.134";
    let peer=Some(src.parse().unwrap());
    let ports=[("192.168.8.0/24".into(),19091,26000)];
    assert!(sync_with(&api,&ports,peer).is_err());
    let nat=Rule{src:src.into(),internal:9091,ipsec:true,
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
        sync_with(&api,&sources()[..1],admin()).unwrap();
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
