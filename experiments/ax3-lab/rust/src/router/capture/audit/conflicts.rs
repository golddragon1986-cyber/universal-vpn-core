//! Decisions refer to one exact, freshly rechecked extra rule. The client
//! never supplies a RouterOS ID, table name, condition or patch.
use super::*;

const SELECT: &str = "Отметьте правила для отключения и подтвердите выбор";
const UNCONFIRMED: &str = "Не удалось подтвердить отключение. Повторите проверку RouterOS";

pub(super) struct Rule {
    path: &'static str,
    id: String,
    choice: Option<String>,
    pub(super) binding: Value,
    pub(super) public: Value,
}

pub(super) fn stable(row: &Value) -> Value {
    let mut value = row.clone();
    if let Some(fields) = value.as_object_mut() {
        for k in ["bytes", "packets", ".nextid", "last-logged", "last-seen", "creation-time"] {
            fields.remove(k);
        }
    }
    value
}

fn equivalent(a: &Value, b: &Value) -> bool {
    let shape = |row: &Value| {
        let mut value = stable(row);
        if let Some(fields) = value.as_object_mut() {
            fields.remove(".id");
            fields.remove("comment");
        }
        value
    };
    shape(a) == shape(b)
}

fn tagged(row: &Value) -> bool {
    matches!(s(row,"comment"), BASE | ROUTING) || s(row,"comment").starts_with(TAG)
}

fn visible_fields(row: &Value) -> Vec<String> {
    // Whitelist matchers. Do not copy router comments, scripts or log data.
    ["chain", "action", "protocol", "src-address", "src-address-list", "src-port",
     "dst-address", "dst-address-list", "dst-port", "to-addresses", "to-ports",
     "in-interface", "in-interface-list", "out-interface", "out-interface-list",
     "ipsec-policy", "connection-state", "connection-nat-state", "connection-mark",
     "routing-mark", "new-routing-mark", "jump-target", "address-list", "list",
     "address", "gateway", "routing-table", "distance", "name"]
        .into_iter().filter_map(|k| {
            let v=s(row,k);
            if v.is_empty() || v.contains("://") || v.contains('@') || v.chars().any(char::is_control) {
                None
            } else {
                Some(format!("{k}={}",v.chars().take(128).collect::<String>()))
            }
        }).collect()
}

fn access_path(row: &Value) -> bool {
    matches!(s(row,"chain"),"input"|"output"|SERVICE)
        || s(row,"jump-target")==SERVICE
        || !s(row,"ipsec-policy").is_empty()
        || [s(row,"src-address"),s(row,"dst-address"),s(row,"to-addresses")].iter()
            .any(|v|v.trim_start_matches('!').trim_end_matches("/32")==veth_ip())
        || ["dst-port","to-ports"].iter().any(|key|s(row,key).split(',').any(|p|
            matches!(p, "22"|"80"|"443"|"8291"|"8443"|"9091"|"19091") || p.contains('-')))
}

impl Report {
    pub(super) fn port_conflict(&mut self) {
        let binding = json!(["ip/service", "19091"]);
        self.conflicts.push(Rule {
            path:"ip/service", id:String::new(), choice:None, binding,
            public:json!({"path":"ip/service","key":"TCP 19091","problem":"conflict","reason":"protected",
                          "choice":null,"fields":["port=19091"]}),
        });
    }

    pub(super) fn review(&mut self, path: &'static str, rows: &[Value], n: usize,
                         problem: &str, reason: &str) -> Checked<()> {
        let row=&rows[n];
        let id=rid(row)?;
        if self.conflicts.iter().any(|r|r.path==path && r.id==id) {return Ok(())}
        // Permit an IPsec management duplicate only if the independent,
        // identical earlier rule is active and cannot itself be selected.
        let survivor=if matches!(path, FILTER|NAT) && row["ipsec-policy"]=="in,ipsec" {
            rows[..n].iter().find(|r| !tagged(r) && !yes(&r["dynamic"]) && !yes(&r["disabled"])
                && !yes(&r["invalid"]) && rid(r).is_ok_and(|i|i!=id) && equivalent(row,r))
        }else{None};
        let reason=if !reason.is_empty(){reason}
            else if !matches!(path,FILTER|NAT|MANGLE) {"unsupported"}
            else if !tagged(row) || yes(&row["dynamic"]) {"foreign"}
            else if yes(&row["disabled"]) {"disabled"}
            else if yes(&row["invalid"]) {"inactive"}
            else if access_path(row) && survivor.is_none()
                || matches!(s(row,"action"),"drop"|"reject"|"jump"|"return")
                || s(row,"chain").starts_with("uvpn-guard-") {"protected"}
            else {""};
        let binding=json!([path,n,stable(row),reason,survivor.map(stable)]);
        let choice=reason.is_empty().then(||format!("{:x}",Sha256::digest(binding.to_string())));
        let key=format!("RouterOS · {id}");
        let public=json!({"path":path,"key":key,"problem":problem,"fields":visible_fields(row),
                          "reason":reason,"choice":choice,"duplicate":survivor.is_some()});
        self.conflicts.push(Rule{path,id:id.into(),choice,binding,public});
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    confirm: bool,
    token: String,
    choices: Vec<String>,
}

fn selected<'a>(preview:&'a Report,args:&Value) -> Checked<Vec<&'a Rule>> {
    let request:Selection=serde_json::from_value(args.clone()).map_err(|_|SELECT)?;
    if !request.confirm || request.choices.is_empty() || request.choices.len()>128 {
        return Err(SELECT)
    }
    if request.token!=preview.fingerprint {return Err(STALE)}
    let mut seen=BTreeSet::new();
    request.choices.into_iter().map(|key|{
        if !seen.insert(key.clone()) {return Err(SELECT)}
        preview.conflicts.iter().find(|r|r.choice.as_ref()==Some(&key)).ok_or(STALE)
    }).collect()
}

pub(super) fn apply(api:&impl Rest,preview:&Report,args:&Value)->Checked<usize>{
    let rules=selected(preview,args)?;
    api.check_write()?;
    for (i,rule) in rules.iter().enumerate() {
        let result=(||->Checked<()>{
            // Reread the table immediately before each PATCH. Check order,
            // ownership and the independent management path again.
            let table=Snapshot::read_table(api,rule.path,true)?;
            let rows=list(&table)?;
            let n=rows.iter().position(|r|r[".id"]==rule.id).ok_or(STALE)?;
            let mut fresh=Report::default();
            fresh.review(rule.path,rows,n,"conflict","")?;
            if fresh.conflicts[0].binding!=rule.binding {return Err(STALE)}
            let path=format!("{}/{}",rule.path,rule.id);
            api.send(&path,"PATCH",&json!({"disabled":"true"})).map_err(|_|UNCONFIRMED)?;
            let data=api.get(&path).map_err(|_|UNCONFIRMED)?;
            let after=match data.as_array().map(Vec::as_slice) {
                None=>&data,Some([one])=>one,_=>return Err(UNCONFIRMED)
            };
            let mut expected=stable(&rows[n]);
            expected["disabled"]="true".into();
            let mut got=stable(after);
            if !yes(&got["disabled"]) {return Err(UNCONFIRMED)}
            got["disabled"]="true".into();
            if got!=expected {return Err(UNCONFIRMED)}
            Ok(())
        })();
        if let Err(e)=result {return Err(if i==0 {e} else {UNCONFIRMED})}
    }
    Ok(rules.len())
}

pub(crate) fn disable(state:&Value,args:&Value)->Checked<Value>{
    if super::super::super::recovery::pending() || Path::new(JOURNAL).try_exists().map_err(|_|STALE)?
        || crate::veth::moving() || crate::upgrade::pending() || crate::router::image_update::busy() {
        return Err("Дождитесь завершения активных задач")
    }
    let api=Session::new()?;
    if crate::veth::managed() && crate::router::profile::audit(&api)["matches"]!=true { return Err(STALE); }
    let preview=inspect(&api,state)?;
    let count=apply(&api,&preview,args)?;
    let mut result=inspect(&api,state).map_err(|_|UNCONFIRMED)?.public();
    result["disabled"]=count.into();
    Ok(result)
}
