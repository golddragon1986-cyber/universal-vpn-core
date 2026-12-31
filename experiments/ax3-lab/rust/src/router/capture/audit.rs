//! Compare only the committed generation. Restore accepts a preview fingerprint,
//! never a REST path, a row ID, a firewall expression or an address from the UI.
use super::*;
mod conflicts;
pub(crate) use conflicts::disable;

const BASE: &str = "uvpn-main: base";
const ROUTING: &str = "uvpn-main: routing";
const STALE: &str = "Состояние RouterOS изменилось. Повторите проверку";
const SERVICE: &str = "uvpn-main-in";

fn installation(iface: &str, hosts: &BTreeSet<Ipv4Addr>) -> Vec<Entry> {
    let ip = veth_ip();
    let gw = &crate::veth::current().gateway;
    let mut entries = Vec::new();
    let mut add = |path, tag: &str, mut fields: Value| {
        fields["comment"] = tag.into();
        entries.push(Entry {path, fields});
    };
    add(ROUTE,ROUTING,json!({"dst-address":"198.18.0.0/16","gateway":ip,"routing-table":"main","distance":"1"}));
    add(FILTER,ROUTING,json!({"chain":"forward","action":"accept","src-address-list":crate::install_profile::lan(),
        "dst-address":format!("!{ip}"),"in-interface-list":"LAN","out-interface":iface}));
    add(FILTER,ROUTING,json!({"chain":"forward","action":"accept","dst-address-list":crate::install_profile::lan(),
        "connection-state":"established,related","in-interface":iface,"out-interface-list":"LAN"}));
    add(FILTER,ROUTING,json!({"chain":"forward","action":"drop","dst-address":"198.18.0.0/16","out-interface":iface}));
    add(FILTER,BASE,json!({"chain":"forward","action":"jump","dst-address":ip,"jump-target":SERVICE}));
    for (proto,port) in [("tcp","8443"),("udp","53"),("tcp","53")] {
        add(FILTER,BASE,json!({"chain":"input","action":"accept","in-interface":iface,
            "src-address":ip,"dst-address":gw,"protocol":proto,"dst-port":port}));
    }
    add(FILTER,BASE,json!({"chain":"input","action":"drop","protocol":"tcp","dst-port":"8443"}));
    add(FILTER,BASE,json!({"chain":SERVICE,"action":"accept","connection-state":"established,related"}));
    add(FILTER,BASE,json!({"chain":SERVICE,"action":"accept","in-interface-list":"LAN","dst-address":ip,
        "protocol":"tcp","dst-port":"9091","connection-state":"new","connection-nat-state":"dstnat"}));
    for (proto,port) in [("tcp","9091"),("udp","53"),("tcp","53")] {
        add(FILTER,BASE,json!({"chain":SERVICE,"action":"accept","in-interface-list":"LAN",
            "src-address-list":crate::install_profile::lan(),"protocol":proto,"dst-port":port}));
    }
    add(FILTER,BASE,json!({"chain":SERVICE,"action":"drop"}));
    for proto in ["udp","tcp"] {
        add(NAT,ROUTING,json!({"chain":"dstnat","action":"dst-nat","in-interface-list":"LAN",
            "src-address-list":crate::install_profile::lan(),"protocol":proto,"dst-port":"53","to-addresses":ip,"to-ports":"53"}));
    }
    for host in hosts {
        add(NAT,BASE,clients::panel_ports::payload(*host));
    }
    add(NAT,BASE,json!({"chain":"srcnat","action":"masquerade","src-address":ip,
        "out-interface-list":"WAN","ipsec-policy":"out,none"}));
    entries
}

fn label(e:&Entry) -> String {
    let f=&e.fields;
    match e.path {
        ROUTE=>format!("{} · {}",s(f,"dst-address"),s(f,"routing-table")),
        TABLE=>s(f,"name").to_owned(),
        ACL=>format!("{} · {}",s(f,"list"),s(f,"address")),
        _=>["chain","action","protocol","dst-address","dst-port","src-address-list","dst-address-list"]
            .iter().map(|k|s(f,k)).filter(|v|!v.is_empty()).collect::<Vec<_>>().join(" · ")
    }
}
fn same(field:&str,want:&Value,row:&Value)->bool {
    let got=&row[field];
    if field=="connection-nat-state" && got!=want {return false}
    if matches!(field,"dst-address"|"src-address"|"address") {
        return want.as_str().unwrap_or("").trim_end_matches("/32")==s(row,field).trim_end_matches("/32")
    }
    if field=="distance" && want=="1" && got.is_null() {return true}
    let mut clean=row.clone();
    clean["disabled"]=false.into();
    matches_entry(&json!({(field):want}),&clean)
}
fn different(e:&Entry,r:&Value)->Vec<String>{
    e.fields.as_object().unwrap().iter().filter(|(k,v)|!same(k,v,r))
        .map(|(k,_)|k.clone()).collect()
}
fn owned(e:&Entry,row:&Value)->bool{
    !yes(&row["dynamic"]) && row["comment"]==e.fields["comment"]
}
fn conflict(e:&Entry,row:&Value)->bool{
    let f=&e.fields;
    if yes(&row["dynamic"]) {return false}
    match e.path{
        ROUTE=>f["dst-address"]==row["dst-address"] && f["routing-table"]==row["routing-table"],
        ACL=>f["list"]==row["list"] && same("address",&f["address"],row),
        TABLE=>f["name"]==row["name"],
        NAT if f["dst-port"]=="19091"=>s(f,"dst-address").parse().is_ok_and(|host|clients::panel_ports::overlaps_panel(row,host)),
        _=>different(e,row).iter().all(|k| k=="comment"),
    }
}
pub(super) fn additional(e:&Entry,r:&Value)->bool{
    const MATCHERS:&[&str]=&["src-address","dst-address","src-address-list","dst-address-list",
        "src-port","dst-port","protocol","connection-state","connection-nat-state","connection-mark",
        "routing-mark","in-interface","in-interface-list","out-interface","out-interface-list",
        "dst-address-type","src-address-type","ipsec-policy","packet-mark","tcp-flags","time",
        "connection-type","content","layer7-protocol","tls-host","src-mac-address","port","address-list",
        "in-bridge-port","out-bridge-port","src-address-type","dst-limit","limit","random","per-connection-classifier"];
    matches!(e.path,NAT|FILTER|MANGLE) && MATCHERS.iter().any(|k|e.fields.get(*k).is_none()&&!s(r,k).is_empty())
}

struct Fix {
    path:&'static str, current:Option<Value>, fields:Value, before:Option<String>,
}
#[derive(Default)]
struct Report {
    rows:Vec<Value>, changes:Vec<Fix>, total:usize, fingerprint:String,
    conflicts:Vec<conflicts::Rule>,
}
impl Report {
    fn issue(&mut self,path:&str,key:String,problem:&str,fields:Vec<String>,can:bool) {
        self.rows.push(json!({"path":path,"key":key,"problem":problem,"fields":fields,"repairable":can}));
    }
    #[cfg(test)]
    fn blocked(&self)->bool { self.rows.iter().any(|r| r["repairable"]!=true) }
    fn public(&self)->Value {
        json!({"ok":true,"checked":self.total,"changes":self.rows,"token":self.fingerprint,
            "can_restore":!self.changes.is_empty(),
            "conflicts":self.conflicts.iter().map(|r|&r.public).collect::<Vec<_>>()})
    }
}

fn expected(api:&impl Rest,state:&Value)->Checked<(Policy,Vec<Entry>)>{
    let data=published(state)?;
    let policy=Policy::build(&checked_sources(&data)?,data["scenario_capture"]==true,
        &endpoints::read(&data["vpn_endpoints"])?,&exports(&data)?,true)?;
    let addresses=select::fields(api,select::ADDRESS,select::IP_FIELDS)?;
    let mut gateway=list(&addresses)?.iter().filter(|r|r["address"]==crate::veth::current().bridge
        && !yes(&r["disabled"]) && !yes(&r["invalid"]));
    let iface=gateway.next().map(|r|s(r,"interface")).ok_or("Не найден адрес шлюза контейнера на RouterOS")?;
    if gateway.next().is_some()||!crate::install_profile::current().service_link(iface){
        return Err("Проверьте интерфейс сети контейнера на RouterOS")
    }
    let hosts=clients::lan_sync::panel_hosts(api)?;
    Ok((policy,installation(iface,&hosts)))
}

// Prefer exact records, then allow one uniquely identifiable edited installer
// field. Indexed client rows have a unique generation tag. Never adopt a
// foreign, dynamic, duplicate or unrecognised record by IP address.
// Keep only expected fields generated by the panel, plus differences in
// those fields. Never expose raw REST rows, ownership tags or repair tokens.
fn record(e:&Entry, actual:Option<&Value>, issues:&[Value])->Value {
    let mut fields=Vec::new();
    for (key,value) in e.fields.as_object().unwrap() {
        if key=="comment" {continue}
        let mut line=format!("{key}={}",value.as_str().unwrap_or_default());
        if let Some(row)=actual {
            if !same(key,value,row) {
                let v=s(row,key);
                let safe=if v.is_empty() || v.contains("://") || v.contains('@') || v.chars().any(char::is_control) {
                    "—".to_string()
                } else {v.chars().take(128).collect()};
                line.push_str(&format!(" → {safe}"));
            }
        }
        fields.push(line);
    }
    let problems=issues.iter().map(|r|&r["problem"]).collect::<Vec<_>>();
    json!({"path":e.path,"fields":fields,"problems":problems})
}

#[cfg(test)]
fn assess(live:&Snapshot,policy:&Policy,base:&[Entry],revision:&Value)->Checked<Report>{
    assess_records(live,policy,base,revision,None)
}
fn assess_records(live:&Snapshot,policy:&Policy,base:&[Entry],revision:&Value,mut records:Option<&mut Vec<Value>>)->Checked<Report>{
    let mut report=Report{total:policy.entries.len()+base.len(),changes:vec![],rows:vec![],fingerprint:String::new(),conflicts:vec![]};
    let mut evidence=vec![revision.clone()];
    for path in PATHS {
        let rows=live.rows(path);
        let all:Vec<_>=policy.entries.iter().chain(base).filter(|e|e.path==path).collect();
        let mut matched=vec![None;all.len()];
        let mut used=BTreeSet::new();
        let installer=|r:&Value| matches!(s(r,"comment"),BASE|ROUTING)&&matches!(path,FILTER|NAT|ROUTE);
        for exact in [true,false] {
            for (i,e) in all.iter().enumerate(){
                if matched[i].is_some(){continue}
                let indexed=s(&e.fields,"comment").starts_with(TAG);
                let candidates=rows.iter().enumerate()
                    .filter(|(n,r)|!used.contains(n)&&owned(e,r))
                    .filter(|(_,r)|if indexed {true} else if exact {different(e,r).is_empty()} else {
                        r["chain"]==e.fields["chain"] && different(e,r).len()==1
                    })
                    .collect::<Vec<_>>();
                let best=if candidates.len()==1 {candidates.first()} else {
                    // A disabled duplicate must never be restored instead of the active original.
                    candidates.iter().find(|(_,r)|!yes(&r["disabled"]) && !yes(&r["invalid"])
                        && different(e,r).is_empty() && !additional(e,r))
                };
                if let Some((n,r))=best{
                    rid(r)?;
                    matched[i]=Some(*n);
                    used.insert(*n);
                }
            }
        }
        let mut last=None;
        let mut chains=BTreeMap::new();
        for (i,e) in all.iter().enumerate(){
            let indexed=s(&e.fields,"comment").starts_with(TAG);
            let name=label(e);
            let start=report.rows.len();
            evidence.push(e.fields.clone());
            let Some(n)=matched[i] else {
                let mut clash=false;
                for (n,row) in rows.iter().enumerate() {
                    let ambiguous = owned(e,row) && (indexed || (!used.contains(&n)
                        && matches!(path,FILTER|NAT|MANGLE) && row["chain"]==e.fields["chain"]
                        && different(e,row).len()==1));
                    if !conflict(e,row) && !ambiguous {continue}
                    clash=true;
                    if !owned(e,row) && !used.contains(&n) {
                        report.review(path,rows,n,"conflict","foreign")?;
                    }
                }
                report.issue(path,name,if clash{"conflict"}else{"missing"},vec![],!clash);
                if !clash {
                    let before=if matches!(path,FILTER|NAT|MANGLE) {
                        let next=matched[i+1..].iter().flatten().copied().next();
                        let anchor=if indexed {
                            rows.iter().position(|r| !yes(&r["dynamic"])&&!guard::head(path,r)&&!s(r,"comment").starts_with(&policy.tag))
                                .into_iter().chain(next).min()
                        } else {
                            let chain=&e.fields["chain"];
                            all.iter().enumerate().skip(i+1).find_map(|(j,later)|
                                (later.fields["chain"]==*chain).then_some(matched[j]).flatten())
                                .or_else(|| {
                                    let start=all.iter().enumerate().take(i).rev().find_map(|(j,prior)|
                                        (prior.fields["chain"]==*chain).then_some(matched[j]).flatten());
                                    if let Some(at)=start{(at+1<rows.len()).then_some(at+1)}
                                    else{rows.iter().position(|r|!yes(&r["dynamic"])&&!guard::head(path,r)&&r["chain"]==*chain&&!s(r,"comment").starts_with(&policy.tag))}
                                })
                        };
                        anchor.map(|p|rid(&rows[p]).map(str::to_owned)).transpose()?
                    } else {None};
                    report.changes.push(Fix{path,current:None,fields:e.fields.clone(),before});
                }
                if let Some(out)=&mut records {out.push(record(e,None,&report.rows[start..]));}
                continue;
            };
            let r=&rows[n];
            let mut delta=different(e,r);
            let disabled=yes(&r["disabled"]);
            if disabled{delta.push("disabled".into());}
            evidence.push(json!([rid(r)?,n,delta,delta.iter().map(|k|&r[k]).collect::<Vec<_>>()]));
            if matches!(path,FILTER|NAT|MANGLE) {
                let prev=if indexed {last.replace(n)} else {chains.insert(s(&e.fields,"chain"),n)};
                if prev.is_some_and(|p|p>n)||indexed&&rows[..n].iter().any(|r|
                    !yes(&r["dynamic"])&&!yes(&r["disabled"])&&!guard::head(path,r)&&!s(r,"comment").starts_with(&policy.tag)){
                    report.issue(path,name.clone(),"order",vec![],false);
                    report.review(path,rows,n,"order","order")?;
                }
            }
            if additional(e,r) || (path==TABLE && !delta.is_empty() && delta.iter().any(|k|k=="name")){
                report.issue(path,name,"conflict",delta,false);
                report.review(path,rows,n,"conflict","ambiguous")?;
            }else if !delta.is_empty() && report.rows.len()==start {
                let mut patch=json!({});
                for k in &delta{patch[k]=if k=="disabled" {json!("false")} else {e.fields[k].clone()};}
                report.issue(path,name,if disabled{"disabled"}else{"changed"},delta,true);
                report.changes.push(Fix{path,current:Some(r.clone()),fields:patch,before:None});
            }else if (path==ROUTE&&!yes(&r["active"])||yes(&r["invalid"]))&&
                !rows.iter().any(|r|yes(&r["disabled"])&&s(r,"comment").starts_with(&policy.tag)){
                report.issue(path,name,"inactive",vec![],false);
                report.review(path,rows,n,"inactive","inactive")?;
            }
            if let Some(out)=&mut records {out.push(record(e,Some(r),&report.rows[start..]));}
        }
        for (i,row) in rows.iter().enumerate(){
            if used.contains(&i)||yes(&row["dynamic"]){continue}
            if s(row,"comment").starts_with(TAG)||installer(row)||
                ["routing-table","name","list","src-address-list","dst-address-list","address-list","routing-mark","chain","jump-target","new-routing-mark"].iter()
                    .any(|k|s(row,k).trim_start_matches('!').starts_with(&policy.name)){
                // An explicitly disabled extra firewall rule stays disabled. Missing
                // expected entries and changes to their fields are checked above.
                if matches!(path,FILTER|NAT|MANGLE) && yes(&row["disabled"]) {continue}
                report.issue(path,format!("RouterOS · {}",rid(row)?),"conflict",vec![],false);
                report.review(path,rows,i,"conflict","")?;
            }
        }
    }
    for rule in &report.conflicts { evidence.push(rule.binding.clone()); }
    for fix in &report.changes {
        evidence.push(json!([fix.path,fix.before,fix.fields,fix.current.as_ref()
            .filter(|_| matches!(fix.path,FILTER|NAT|MANGLE)).map(conflicts::stable)]));
    }
    report.fingerprint=format!("{:x}",Sha256::digest(serde_json::to_vec(&evidence).map_err(|_|STALE)?));
    Ok(report)
}

fn inspect(api:&impl Rest,state:&Value)->Checked<Report>{
    inspect_records(api,state,None)
}
fn inspect_records(api:&impl Rest,state:&Value,records:Option<&mut Vec<Value>>)->Checked<Report>{
    let (policy,base)=expected(api,state)?;
    let live=Snapshot::snapshot(api, true)?;
    let mut report=assess_records(&live,&policy,&base,&state["view"]["revision"],records)?;
    if report.changes.iter().any(|d|d.path==NAT&&d.fields["dst-port"]=="19091")
        && clients::panel_ports::port_busy(api)?{
        report.changes.retain(|d| !(d.path==NAT && d.fields["dst-port"]=="19091"));
        report.rows.retain(|r| !(r["path"]==NAT && r["repairable"]==true
            && s(r,"key").ends_with(" · 19091")));
        report.issue(NAT,"TCP 19091".into(),"conflict",vec![],false);
        report.port_conflict();
        report.fingerprint=format!("{:x}",Sha256::digest(format!("{}-port-in-use",report.fingerprint)));
    }
    Ok(report)
}

fn apply_one(api:&impl Rest,change:&Fix)->Checked<()>{
    if let Some(old)=&change.current{
        let id=rid(old)?;
        let path=format!("{}/{id}",change.path);
        let fresh=api.get(&path)?;
        let row=fresh.as_array().and_then(|a|a.first()).unwrap_or(&fresh);
        if rid(row)?!=id||row["comment"]!=old["comment"]||yes(&row["dynamic"])||
            (matches!(change.path, FILTER|NAT|MANGLE) && conflicts::stable(row)!=conflicts::stable(old)) ||
            old.as_object().ok_or(STALE)?.iter().any(|(k,v)|
                !matches!(k.as_str(),"packets"|"bytes"|"last-seen"|"last-logged"|".nextid"|"active"|"inactive"|"invalid"|"immediate-gw") && &row[k]!=v){
            return Err(STALE)
        }
        api.send(&path,"PATCH",&change.fields)?;
    }else{
        let current=Snapshot::read_table(api,change.path,true)?;
        let item=Entry{path:change.path,fields:change.fields.clone()};
        if list(&current)?.iter().any(|r|conflict(&item,r)||
            s(&change.fields,"comment").starts_with(TAG)&&owned(&item,r)){
            return Err(STALE)
        }
        let mut fields=change.fields.clone();
        if let Some(id)=&change.before{
            if !list(&current)?.iter().any(|r|r[".id"]==*id){return Err(STALE)}
            fields["place-before"]=id.clone().into();
        }
        api.send(change.path,"PUT",&fields)?;
    }
    Ok(())
}

pub(crate) fn diagnostics(state:&Value)->Checked<Value>{
    let mut records=vec![];
    let mut result=check_inner(state,None,Some(&mut records))?;
    result["records"]=Value::Array(records);
    Ok(result)
}
pub(crate) fn check(state:&Value,token:Option<&str>)->Checked<Value>{
    check_inner(state,token,None)
}
fn check_inner(state:&Value,token:Option<&str>,records:Option<&mut Vec<Value>>)->Checked<Value>{
    if super::super::recovery::pending() {
        return super::super::recovery::audit(state,token);
    }
    if token.is_some_and(|s|s.starts_with("undo-")) {return Err(STALE)}
    if !configured(){return Err("Нет подключения к RouterOS")}
    if Path::new(JOURNAL).try_exists().map_err(|_|STALE)?||crate::veth::moving(){
        return Err("Дождитесь завершения изменений RouterOS")
    }
    let api=Session::new()?;
    let profile = crate::veth::managed().then(|| crate::router::profile::audit(&api));
    if let Some(names) = &profile {
        if names["matches"] != true {
            if token.is_some() { return Err(STALE); }
            // Interface and list names determine the rule selectors. Do not
            // classify rules as missing or recreate them under stale names.
            return Ok(json!({"ok":true,"checked":0,"profile":names,"can_restore":false,
                "changes":[{"path":"RouterOS","key":"Профиль установки","problem":"conflict","repairable":false}],
                "conflicts":[]}));
        }
    }
    let before=inspect_records(&api,state,records)?;
    let Some(token)=token else{
        let mut result=before.public();
        if let Some(names)=profile { result["profile"]=names; }
        return Ok(result);
    };
    if token!=before.fingerprint {return Err(STALE)}
    if crate::upgrade::pending() || crate::router::image_update::busy() {
        return Err("Дождитесь завершения активных задач");
    }
    if !before.changes.is_empty() { api.check_write()?; }
    let mut count=0;
    for change in &before.changes{
        if apply_one(&api,change).is_err(){
            return Err("Восстановление прервано. Проверьте уже выполненные изменения повторной сверкой")
        }
        count+=1;
    }
    let mut after=inspect(&api,state)?;
    if count!=0 && after.rows.iter().any(|r|r["repairable"]==true || r["problem"]=="inactive"){
        std::thread::sleep(Duration::from_millis(400));
        after=inspect(&api,state)?;
    }
    let mut result=after.public();
    if let Some(names)=profile { result["profile"]=names; }
    result["restored"]=count.into();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "opt-in read-only test inside the lab panel container"]
    fn live_rest_read_only() -> Checked<()> {
        assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("rest-readonly"));
        let _ = rustls::crypto::ring::default_provider().install_default();
        struct ReadOnly(Session, std::cell::Cell<(usize, usize)>);
        impl Rest for ReadOnly {
            fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
                if !select::is_print(path,method,body) {
                    return Err("Only scoped print operations allowed");
                }
                let result = self.0.send(path,method,body).inspect_err(|_| {
                    println!("failed {path} HTTP {:?}",self.0.status_code());
                })?;
                let (count, peak) = self.1.get();
                self.1.set((count+1, peak.max(serde_json::to_vec(&result).unwrap().len())));
                Ok(result)
            }
        }
        let state = crate::native::read(crate::native::ACTIVE)?;
        let api = ReadOnly(Session::new()?, Default::default());
        let report = inspect(&api, &state)?;
        println!("audit checked={} differences={} safe={} conflicts={} selectable={}",
            report.total, report.rows.len(),report.changes.len(),report.conflicts.len(),
            report.conflicts.iter().filter(|r|r.public["choice"].is_string()).count());
        let count = clients::group_count(&api)?;
        diagnose::inspect_flow(&api, "192.0.2.2", "203.0.113.1", 443, "tcp")?;
        let (reads, peak) = api.1.get();
        println!("groups={count} reads={reads} peak_json_bytes={peak}");
        assert!(reads > 0 && report.total > 0 && count > 0);
        Ok(())
    }

    fn fixture()->(Policy,Vec<Entry>,Snapshot){
        let p=Policy::build(&Sources::from([("10.0.0.35/32".to_string(),false)]),false,
            &Servers::new(),&Prefixes::from([("9.9.9.0/24".to_string(),100)]),true).unwrap();
        let base=installation("uvpn-main-veth",&BTreeSet::from(["192.168.88.1".parse().unwrap()]));
        let mut data=Snapshot(PATHS.into_iter().map(|k|(k,json!([]))).collect());
        for (i,item) in p.entries.iter().chain(&base).enumerate(){
            let mut r=item.fields.clone();
            r[".id"]=format!("*{i:X}").into();
            if item.path==ROUTE{r["active"]="true".into();}
            data.0.get_mut(item.path).unwrap().as_array_mut().unwrap().push(r);
        }
        (p,base,data)
    }
    #[test]
    fn foreign_copies_with_removed_tag_still_block_repair_after_projection() {
        struct Foreign(Value);
        impl Rest for Foreign {
            fn send(&self,path:&str,method:&str,body:&Value)->Checked<Value>{
                if select::is_print(path,method,body) {return select::mock_print(self,path,body)}
                assert_eq!(method, "GET");
                Ok(self.0.clone())
            }
        }
        let (p,b,_) = fixture();
        for path in [NAT,FILTER,MANGLE] {
            let entries = p.entries.iter().chain(&b).filter(|e|e.path==path).collect::<Vec<_>>();
            let foreign = entries.iter().enumerate().map(|(i,e)| {
                let mut row=e.fields.clone();
                row[".id"]=format!("*{i:X}").into();
                row.as_object_mut().unwrap().remove("comment");
                row
            }).collect::<Vec<_>>();
            let data=select::firewall(&Foreign(Value::Array(foreign)),path,true).unwrap();
            assert!(!entries.is_empty());
            for (e,row) in entries.iter().zip(list(&data).unwrap()) {
                assert!(conflict(e,row), "lost matcher on {path}: {}",label(e));
            }
        }
    }
    #[test]
    fn details_cover_every_expected_entry_without_foreign_metadata(){
        let (p,b,mut snap)=fixture();
        let data=snap.0.get_mut(FILTER).unwrap().as_array_mut().unwrap();
        data[0]["disabled"]="true".into();
        data[0]["private"]="secret".into();
        data.remove(1);
        let mut records=vec![];
        let full=assess_records(&snap,&p,&b,&json!(1),Some(&mut records)).unwrap();
        assert_eq!(full.total,records.len());
        assert_eq!(full.public(),assess(&snap,&p,&b,&json!(1)).unwrap().public());
        assert!(records.iter().any(|r|r["problems"]==json!(["disabled"])));
        assert!(records.iter().any(|r|r["problems"]==json!(["missing"])));
        let payload=json!(records).to_string();
        assert!(!payload.contains("secret") && !payload.contains("comment="));
    }

    #[test]
    fn disabled_changed_missing_and_stale_preview(){
        let (p,b,mut snap)=fixture();
        let first=assess(&snap,&p,&b,&json!(1)).unwrap();
        assert!(first.rows.is_empty());
        snap.0.get_mut(ROUTE).unwrap()[1]["distance"]="101".into();
        snap.0.get_mut(FILTER).unwrap()[0]["disabled"]="true".into();
        let nat=snap.0.get_mut(NAT).unwrap().as_array_mut().unwrap();
        let removed=nat.remove(1);
        let anchor=nat[1][".id"].as_str().unwrap().to_owned();
        let audit=assess(&snap,&p,&b,&json!(1)).unwrap();
        assert!(!audit.blocked());
        assert_ne!(audit.fingerprint,first.fingerprint);
        assert_eq!(audit.changes.len(),3);
        assert_eq!(audit.changes[0].fields,json!({"distance":"100"}));
        assert_eq!(audit.changes[1].fields,json!({"disabled":"false"}));
        assert_eq!(audit.changes[2].fields["comment"],removed["comment"]);
        assert_eq!(audit.changes[2].before,Some(anchor));
    }
    #[test]
    fn never_adopt_an_unowned_route_or_foreign_filter(){
        let (p,b,mut snap)=fixture();
        snap.0.get_mut(ROUTE).unwrap()[1]["comment"]="manual".into();
        assert!(assess(&snap,&p,&b,&json!(1)).unwrap().blocked());
        let (p,b,mut snap)=fixture();
        snap.0.get_mut(FILTER).unwrap()[0]["src-address"]="10.1.1.1".into();
        assert!(assess(&snap,&p,&b,&json!(1)).unwrap().blocked());
        let (p,b,mut snap)=fixture();
        snap.0.get_mut(MANGLE).unwrap().as_array_mut().unwrap().swap(1,2);
        assert!(assess(&snap,&p,&b,&json!(1)).unwrap().blocked());
    }
    #[test]
    fn installer_nat_and_filter_edits_do_not_touch_custom_rows(){
        let (p,b,mut snap)=fixture();
        let nat=snap.0.get_mut(NAT).unwrap().as_array_mut().unwrap();
        nat.iter_mut().find(|r|r["dst-port"]=="19091").unwrap()["to-ports"]="9092".into();
        nat.push(json!({".id":"*CAFE","action":"accept","chain":"dstnat","comment":"unrelated"}));
        let filter=snap.0.get_mut(FILTER).unwrap().as_array_mut().unwrap();
        filter.iter_mut().find(|r|r["jump-target"]==SERVICE).unwrap()["disabled"]=true.into();
        let report=assess(&snap,&p,&b,&json!(1)).unwrap();
        assert_eq!(report.changes.len(),2);
        assert!(!report.blocked());
        assert_eq!(report.changes[1].fields,json!({"to-ports":"9091"}));
    }

    fn pair(path: &str) -> (Value, Value) {
        let mut local = json!({".id":"*CAFE","action":"accept","chain":SERVICE,"comment":"local management",
            "src-address":"192.168.53.7","dst-address":"172.31.41.2","protocol":"tcp","dst-port":"9091",
            "connection-state":"new","connection-nat-state":"dstnat","ipsec-policy":"in,ipsec","out-interface":"uvpn-main-br"});
        if path==NAT {
            local = json!({".id":"*CAFE","action":"dst-nat","chain":"dstnat","comment":"local management",
                "src-address":"192.168.53.7","dst-address":"192.168.53.1","protocol":"tcp","dst-port":"19091",
                "to-addresses":"172.31.41.2","to-ports":"9091","ipsec-policy":"in,ipsec"});
        }
        let mut duplicate=local.clone();
        duplicate[".id"]="*F00".into();
        duplicate["comment"]=BASE.into();
        (local,duplicate)
    }

    #[test]
    fn separate_conflicts_and_repairs_and_never_reenable_disabled_extras() {
        let (p,b,mut snap)=fixture();
        for path in [NAT,FILTER] {
            let (local,extra)=pair(path);
            snap.0.get_mut(path).unwrap().as_array_mut().unwrap().extend([local,extra]);
        }
        let filters=snap.0.get_mut(FILTER).unwrap().as_array_mut().unwrap();
        filters.iter_mut().find(|r|r["comment"]==ROUTING && r["src-address-list"]==crate::install_profile::lan())
            .unwrap().as_object_mut().unwrap().remove("dst-address");
        filters.iter_mut().find(|r|r["dst-port"]=="9091" && r["src-address-list"]==crate::install_profile::lan())
            .unwrap()["dst-port"]="9091,9090,1080".into();
        let report=assess(&snap,&p,&b,&json!(9)).unwrap();
        assert_eq!(report.changes.len(),2);
        let view=report.public();
        assert_eq!(view["can_restore"],true);
        assert_eq!(report.conflicts.len(),2);
        let choices=report.conflicts.iter().map(|r|r.public["choice"].clone()).collect::<Vec<_>>();
        assert!(choices.iter().all(Value::is_string));
        assert_ne!(choices[0],choices[1]);
        assert!(!view.to_string().contains("local management"));
        for path in [NAT,FILTER] {
            let rows=snap.0.get_mut(path).unwrap().as_array_mut().unwrap();
            rows.last_mut().unwrap()["packets"]="120".into();
        }
        assert_eq!(assess(&snap,&p,&b,&json!(9)).unwrap().fingerprint,report.fingerprint);
        for path in [NAT,FILTER] {
            let rows=snap.0.get_mut(path).unwrap().as_array_mut().unwrap();
            rows.last_mut().unwrap()["disabled"]="true".into();
        }
        let remaining=assess(&snap,&p,&b,&json!(9)).unwrap();
        assert!(remaining.conflicts.is_empty());
        assert_eq!(remaining.changes.len(),2);
        assert_ne!(remaining.fingerprint,report.fingerprint);
    }

    #[test]
    fn management_path_must_survive_and_selections_must_be_fresh() {
        let (p,b,mut snap)=fixture();
        let (local,extra)=pair(NAT);
        let nat=snap.0.get_mut(NAT).unwrap().as_array_mut().unwrap();
        nat.extend([local,extra]);
        let report=assess(&snap,&p,&b,&json!(1)).unwrap();
        let choice=report.public()["conflicts"][0]["choice"].clone();
        assert!(choice.is_string());
        for mutation in ["disabled","protocol","src-address","ipsec-policy","comment"] {
            let mut changed=Snapshot(snap.0.clone());
            let backup=changed.0.get_mut(NAT).unwrap().as_array_mut().unwrap().iter_mut().rev().nth(1).unwrap();
            backup[mutation]=if mutation=="comment"{BASE.into()}else{"true".into()};
            let new=assess(&changed,&p,&b,&json!(1)).unwrap();
            assert_ne!(new.fingerprint,report.fingerprint);
            assert!(new.conflicts.iter().all(|r|r.public["choice"].is_null()));
        }
        struct NoWrite;
        impl Rest for NoWrite {
            fn check_write(&self)->Checked<()> { panic!("no writes permitted") }
            fn send(&self,_:&str,_:&str,_:&Value)->Checked<Value>{panic!("no requests permitted")}
        }
        for args in [
            json!({"confirm":false,"token":report.fingerprint,"choices":[choice]}),
            json!({"confirm":true,"token":report.fingerprint,"choices":[choice,choice]}),
            json!({"confirm":true,"token":report.fingerprint,"choices":[choice,"*F00"]}),
            json!({"confirm":true,"token":report.fingerprint,"choices":[]}),
            json!({"confirm":true,"token":"old","choices":[choice]}),
            json!({"confirm":true,"token":report.fingerprint,"choices":[choice],"path":NAT}),
        ] {
            assert!(conflicts::apply(&NoWrite,&report,&args).is_err());
        }
    }

    #[test]
    #[ignore="throwaway CHR with the duplicate IPsec fixture only"]
    fn chr_conflict_review()->Checked<()> {
        let api=super::super::tests::isolated_chr("uvpnc-guard-lab")?;
        let policy=Policy{name:"uvpn-rc-123456abcdef".into(),tag:"uvpn-main: rust clients 123456abcdef:".into(),entries:vec![]};
        let base=installation("uvpn-main-br",&BTreeSet::from(["192.168.53.1".parse().unwrap()]));
        let audit=||assess(&Snapshot::snapshot(&api,true)?,&policy,&base,&json!(1));
        let initial=audit()?;
        assert_eq!(initial.changes.len(),2,"{}",initial.public());
        assert_eq!(initial.conflicts.len(),2);
        for fix in &initial.changes {apply_one(&api,fix)?}
        let mut now=audit()?;
        assert_eq!(now.changes.len(),0);
        for path in [FILTER,NAT] {
            let selected=now.conflicts.iter().find(|r|r.public["path"]==path).unwrap();
            let args=json!({"confirm":true,"token":now.fingerprint,"choices":[selected.public["choice"]]});
            assert_eq!(conflicts::apply(&api,&now,&args)?,1);
            let fresh=audit()?;
            assert_eq!(fresh.conflicts.len(),now.conflicts.len()-1);
            assert!(conflicts::apply(&api,&fresh,&args).is_err());
            assert!(fresh.changes.is_empty());
            now=fresh;
        }
        assert!(now.rows.is_empty());
        Ok(())
    }
}
