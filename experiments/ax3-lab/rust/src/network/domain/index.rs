//! A single bounded in-memory index, replaced on revision, scope or explicit refresh.
//! Files and branch names come only from the compiled candidate.
use super::*;

const LIMIT: usize = 262_144;
const MAX_NAMES: usize = 8 * 1024 * 1024;
const PAGE: usize = 25;
const BUSY: &str = "Список доменов уже обновляется";
const INVALID: &str = "Проверьте параметры списка доменов";
static CURRENT: Mutex<Option<Index>> = Mutex::new(None);

#[derive(Clone,Copy,PartialEq,Eq)]
enum Match { Exact, Suffix, Subdomain, Pattern }
#[derive(Clone,Copy)]
struct Entry { start:u32, len:u16, owner:u16, kind:Match }
impl Entry {
    fn host(self, data:&str)->&str {
        let start=self.start as usize;
        &data[start..start+self.len as usize]
    }
}
struct Owner {
    key:String,
    uid:String,
    source:bool,
    editable:bool,
}
#[derive(Default)]
struct Index {
    version:(u64,String,String),
    data:String,
    rows:Vec<Entry>,
    owners:Vec<Owner>,
    sets:BTreeSet<String>,
    warnings:BTreeSet<String>,
    overrides:Domains,
    filtered:usize,
    truncated:bool,
}
fn text(v:&Value)->&str {v.as_str().unwrap_or_default()}
fn list(v:&Value)->&[Value] {v.as_array().map(Vec::as_slice).unwrap_or_default()}
fn literal(kind:&str)->Option<Match>{
    match kind {
        "DOMAIN"=>Some(Match::Exact),
        "DOMAIN-SUFFIX"=>Some(Match::Suffix),
        "DOMAIN-REGEX"|"DOMAIN-WILDCARD"|"DOMAIN-KEYWORD"=>Some(Match::Pattern),
        _=>None,
    }
}
impl Index {
    fn owner(&mut self,key:&str,uid:&str,source:bool,editable:bool)->Checked<u16>{
        let id=self.owners.len().try_into().map_err(|_|"Слишком много источников доменов")?;
        self.owners.push(Owner {key:key.to_owned(),uid:uid.to_owned(),source,editable});
        Ok(id)
    }
    fn add(&mut self, raw:&str, mut kind:Match, owner:u16) {
        let mut host=raw.trim();
        if self.truncated||host.is_empty()||host.starts_with('#')||host.starts_with("//"){return}
        if kind!=Match::Pattern {
            host=host.trim_end_matches('.');
            if let Some(base)=host.strip_prefix("+."){kind=Match::Suffix;host=base}
            else if let Some(base)=host.strip_prefix('.') {kind=Match::Subdomain;host=base}
            if host.contains('*'){kind=Match::Pattern}
        }
        if host.is_empty()||host.len()>1024||host.chars().any(char::is_control)||host.contains("://"){return}
        if self.rows.len()>=LIMIT || self.data.len()+host.len()>MAX_NAMES {
            self.truncated=true;
            return
        }
        let start=self.data.len();
        self.data.push_str(host);
        if kind!=Match::Pattern {self.data[start..].make_ascii_lowercase()}
        self.rows.push(Entry{start:start as u32,len:host.len() as u16,owner,kind});
    }
    fn source(&mut self,cfg:&Value,key:&str,uid:&str,blocked:bool)->Checked<()>{
        if matches!(key,LOCAL|EXCLUDED)|| !self.sets.insert(key.to_owned()){return Ok(())}
        let provider=&cfg["rule-providers"][key];
        let kind=text(&provider["behavior"]);
        if kind=="ipcidr"{return Ok(())}
        let owner=self.owner(key,uid,true,blocked&&matches!(key,"blocked-from-ru"|"blocked-for-ru"))?;
        let initial=(self.rows.len(),self.data.len(),self.truncated);
        let ok=crate::rule_lookup::visit_domains(provider,|line|{
            if kind=="domain" { self.add(line,Match::Exact,owner); }
            else if let Some((op,value))=line.split_once(',') {
                if let Some(m)=literal(op.trim()){self.add(value,m,owner)}
                else if matches!(op,"AND"|"OR"|"NOT") {
                    if let Ok(tree)=crate::scenario::parse(line){self.classical(&tree,owner,false)}
                }
            }
        });
        if ok.is_none() {
            self.rows.truncate(initial.0);self.data.truncate(initial.1);self.truncated=initial.2;
            self.warnings.insert(key.to_owned());
        }
        Ok(())
    }
    fn classical(&mut self,node:&Value,owner:u16,negative:bool) {
        let kind=text(&node["kind"]);
        if !negative {
            if let Some(k)=literal(kind){self.add(text(&node["value"]),k,owner)}
        }
        for child in list(&node["children"]){self.classical(child,owner,negative^(kind=="NOT"))}
    }
    fn walk(&mut self,cfg:&Value,node:&Value,uid:&str,blocked:bool,negative:bool)->Checked<()> {
        let kind=text(&node["kind"]);
        if matches!(kind,"AND"|"OR"|"NOT"){
            for c in list(&node["children"]){self.walk(cfg,c,uid,blocked,negative^(kind=="NOT"))?}
        }else if !negative{
            let value=text(&node["value"]);
            if kind=="RULE-SET"{self.source(cfg,value,uid,blocked)?}
            else if let Some(k)=literal(kind){
                let owner=self.owner(kind,uid,false,false)?;
                self.add(value,k,owner);
            }else if kind=="GEOSITE"{
                self.warnings.insert(format!("GEOSITE · {value}"));
            }
        }
        Ok(())
    }
    fn build(cfg:&Value, view:&Value, table:&str, data:&Value)->Checked<Self>{
        let mut index=Self::default();
        let rules=if table.is_empty(){&cfg["rules"]}else{&cfg["sub-rules"][table]};
        let ids=&cfg["uvpnc-rule-ids"][table];
        let blocked=table.is_empty()&&list(&view["scenarios"]).iter().any(|r|r["id"]==view["active"]&&r["kind"]=="blocked");
        let body=rules.as_array().ok_or("Нет таблицы правил клиента")?;
        for (i,line) in body.iter().enumerate(){
            let line=text(line);
            if line.starts_with("MATCH,"){break}
            if !line.contains("DOMAIN")&&!line.contains("RULE-SET,")&&!line.contains("GEOSITE,"){continue}
            let (expr,_,_)=crate::scenario::pieces(line)?;
            if expr.starts_with("SUB-RULE,"){continue}
            match crate::scenario::parse(expr) {
                Ok(node)=>index.walk(cfg,&node,text(&ids[i]),blocked,false)?,
                Err(_)=>{index.warnings.insert(format!("Правило №{}",i+1));}
            }
            if index.truncated{break}
        }
        if table.is_empty(){
            let d=if data["domains"].is_null(){Domains::default()}else{stored(data)?};
            let filters=patterns(&d.filters)?;
            let names=&index.data;
            if !filters.is_empty(){
                let before=index.rows.len();
                index.rows.retain(|row|!index.owners[row.owner as usize].source||
                    !filters.iter().any(|re|re.is_match(row.host(names))));
                index.filtered=before-index.rows.len();
            }
            let owner=index.owner(LOCAL,"",false,true)?;
            for name in d.adds.iter().chain(&d.disabled).chain(&d.deleted).chain(d.answers.keys()){
                index.add(name,Match::Suffix,owner);
            }
            index.overrides=d;
        }
        let names=&index.data;
        index.rows.sort_unstable_by(|a,b|a.host(names).cmp(b.host(names)).then_with(||a.owner.cmp(&b.owner)));
        index.rows.dedup_by(|a,b|{
            if a.host(names)!=b.host(names){return false}
            if a.kind==Match::Suffix && a.owner==b.owner {b.kind=Match::Suffix}
            true
        });
        Ok(index)
    }
    fn query(&self,args:&Value)->Checked<Value>{
        let q=text(&args["query"]).trim().trim_end_matches('.').to_ascii_lowercase();
        let origin=args["origin"].as_str().unwrap_or("all");
        let status=args["status"].as_str().unwrap_or("all");
        if q.len()>1024||!matches!(origin,"all"|"source"|"service"|"local"|"deleted")||
            !matches!(status,"all"|"enabled"|"disabled"){return Err(INVALID)}
        let page=args["page"].as_u64().unwrap_or(0).min(100_000) as usize;
        let d=&self.overrides;
        let mut rows=Vec::new();
        let (mut total,mut enabled,mut found,mut source,mut direct)=(0,0,0usize,0,0);
        for row in &self.rows{
            let host=row.host(&self.data);
            let owner=&self.owners[row.owner as usize];
            let local=owner.key==LOCAL;
            let hidden=owner.editable&&d.deleted.contains(host);
            let on=!hidden&&(!owner.editable||!d.disabled.contains(host));
            let kind=if hidden{"deleted"}else if local{"local"}else if owner.source{"source"}else{"service"};
            if !hidden{
                total+=1;enabled+=usize::from(on);
                source+=usize::from(owner.source);direct+=usize::from(!local&&!owner.source);
            }
            if hidden&&origin!="deleted" || origin!="all"&&origin!=kind ||
                status=="enabled"&&!on||status=="disabled"&&on{continue}
            if !q.is_empty()&&!host.contains(&q)&&!(matches!(row.kind,Match::Suffix|Match::Subdomain)&&
                q.strip_suffix(host).is_some_and(|p|p.ends_with('.'))){continue}
            if found>=page*PAGE && rows.len()<PAGE{
                let pattern=row.kind==Match::Pattern;
                rows.push(json!({"domain":host,"origin":kind,"service":owner.key,"rule_uid":owner.uid,
                    "enabled":on,"from_set":owner.source,"editable":owner.editable && !pattern,
                    "pattern":pattern,"valid":!pattern&&name(host).is_ok(),
                    "mode":d.answers.get(host).map_or("inherit",String::as_str)}));
            }
            found+=1;
        }
        Ok(json!({"ok":true,"total":total,"enabled":enabled,"found":found,"rows":rows,"page":page,
            "source":source,"direct":direct,"filtered":self.filtered,"local":d.adds.len(),"disabled":d.disabled.len(),
            "deleted":d.deleted.len(),"filters":d.filters,"truncated":self.truncated,
            "unavailable":self.warnings.iter().take(20).collect::<Vec<_>>()}))
    }
}
pub(crate) fn search<F>(args:&Value,revision:u64,scenario:&str,client:&str,prepare:F)->Checked<Value>
where F: FnOnce()->Checked<(Value,Value,String,Value)> {
    if client.is_empty()||client.len()>80||scenario.len()!=16{return Err(INVALID)}
    let mut slot=CURRENT.lock().map_err(|_|BUSY)?;
    let version=(revision,scenario.to_string(),client.to_string());
    if args["refresh"]==true||slot.as_ref().is_none_or(|i|i.version!=version){
        *slot=None;
        let (cfg,view,table,net)=prepare()?;
        let mut next=Index::build(&cfg,&view,&table,&net)?;
        next.version=version;
        *slot=Some(next);
    }
    slot.as_ref().ok_or(INVALID)?.query(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture()->Value{
        json!({
            "rules":[
                "SUB-RULE,(SRC-IP-CIDR,10.0.0.35/32),pc",
                "DOMAIN,manual.example,DIRECT",
                "AND,((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),(RULE-SET,blocked-from-ru)),SELECTOR",
                "RULE-SET,other,DIRECT",
                "RULE-SET,ips,SELECTOR",
                "MATCH,DIRECT"
            ],
            "sub-rules":{"pc":[
                "DOMAIN-SUFFIX,laptop.example,DIRECT",
                "OR,((DOMAIN,one.example),(RULE-SET,personal)),SELECTOR",
                "NOT,((DOMAIN,negative.example)),REJECT",
                "MATCH,DIRECT"
            ]},
            "uvpnc-rule-ids":{"":["branch","manual","blocked","other","ip","fallback"],"pc":["laptop","group","not","default"]},
            "rule-providers":{
                "blocked-from-ru":{"type":"inline","behavior":"domain","payload":["+.shop.example","manual.example","off.example"]},
                "RU-BLOCKED-EXCLUDED":{"type":"inline","behavior":"domain","payload":["+.hidden.example"]},
                "other":{"type":"inline","behavior":"domain","payload":["+.shop.example","test.example"]},
                "personal":{"type":"inline","behavior":"classical","payload":["DOMAIN,sales.example","IP-CIDR,9.9.9.0/24","DOMAIN-KEYWORD,client-tag"]},
                "unused":{"type":"inline","behavior":"domain","payload":["unused.example"]},
                "ips":{"type":"inline","behavior":"ipcidr","payload":["1.1.1.0/24"]}
            }
        })
    }
    fn view()->Value{json!({"active":"root","scenarios":[{"id":"root","kind":"blocked"}]})}
    fn locals()->Value{json!({"domains":{"adds":["local.example"],"disabled":["off.example"],"answers":{"shop.example":"FakeIP"}}})}
    #[test]
    fn only_rules_in_selected_table_supply_domains(){
        let root=Index::build(&fixture(),&view(),"",&locals()).unwrap();
        let data=root.query(&json!({})).unwrap();
        assert_eq!(data["total"],5);
        assert_eq!(data["enabled"],4);
        assert_eq!(data["source"],3);
        assert_eq!(data["direct"],1);
        assert!(!data.to_string().contains("hidden.example"));
        let hit=root.query(&json!({"query":"cdn.shop.example"})).unwrap();
        assert_eq!(hit["found"],1);
        assert_eq!(hit["rows"][0]["mode"],"FakeIP");
        assert_eq!(hit["rows"][0]["rule_uid"],"blocked");
        assert_eq!(root.query(&json!({"query":"cdn.manual.example"})).unwrap()["found"],0);
        let personal=Index::build(&fixture(),&view(),"pc",&locals()).unwrap();
        let result=personal.query(&json!({})).unwrap();
        assert_eq!(result["total"],4);
        assert_eq!(result["local"],0);
        assert_eq!(result["source"],2);
        assert!(!result.to_string().contains("negative.example"));
        assert!(!result.to_string().contains("shop.example"));
        assert!(Index::build(&fixture(),&view(),"unknown",&locals()).is_err());
    }
    #[test]
    fn pagination_filters_and_unavailable_provider(){
        let mut cfg=fixture();
        cfg["rule-providers"]["other"]=json!({"behavior":"domain","type":"http","url":"https://invalid.invalid/private"});
        cfg["rule-providers"]["blocked-from-ru"]["payload"]=(0..60).map(|i|json!(format!("+.host{i}.org"))).collect::<Vec<_>>().into();
        let net=json!({"domains":{"filters":"host1.org;re:^host2[.]org$","deleted":["host3.org"]}});
        let index=Index::build(&cfg,&view(),"",&net).unwrap();
        let page=index.query(&json!({"page":2,"origin":"source"})).unwrap();
        assert_eq!(page["found"],57);
        assert_eq!(page["filtered"],2);
        assert_eq!(list(&page["rows"]).len(),7);
        assert_eq!(page["unavailable"],json!(["other"]));
        assert!(!page.to_string().contains("private"));
        assert_eq!(index.query(&json!({"origin":"deleted"})).unwrap()["found"],1);
    }
    #[test]
    fn refresh_and_scope_and_revision_invalidate_the_index(){
        let request=|rev:u64,client:&str,refresh:bool|search(&json!({"refresh":refresh}),rev,"0000000000000001",client,||{
            Ok((fixture(),view(),if client=="*" {String::new()} else {"pc".into()},locals()))
        }).unwrap();
        assert_eq!(request(42,"*",true)["total"],5);
        assert_eq!(search(&json!({}),42,"0000000000000001","*",||panic!("cache miss")).unwrap()["total"],5);
        assert_eq!(request(42,"pc",false)["total"],4);
        assert_eq!(request(43,"*",false)["total"],5);
        assert!(search(&json!({"refresh":true}),43,"0000000000000001","*",||Err("refresh")).is_err());
        assert_eq!(request(43,"*",false)["total"],5);
    }
}
