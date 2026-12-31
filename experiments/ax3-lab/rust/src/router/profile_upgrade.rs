//! Refresh a stock installation's RouterOS worker without granting the panel
//! more rights. Only the files bundled at compile time may be staged.
use super::*;
use sha2::Sha512;
use std::io::Read;

const FILE: &str = "/etc/mihomo/native/.router-profile-update.json";
const CATALOG: &[u8] = include_bytes!("profile_catalog.gz");
const STEPS: [&str;3] = ["02-enable-routing.rsc","03-disable-routing.rsc","04-uninstall.rsc"];
const WRONG:&str="Проверка компонентов RouterOS не пройдена. Повторите проверку";
const CHANGED:&str="Файлы установки изменены или неполны. Автоматическая замена остановлена";
const STAGE:&str="RouterOS не подтвердила подготовку файлов. Проверьте место и права REST";
const BUSY:&str="В RouterOS уже выполняется операция. Повторите проверку после завершения";
const PROBE:&str=include_str!("profile_probe.rsc");

#[derive(Deserialize)]
struct Catalog { known: Vec<String>, worker:String, step:String, versions:BTreeMap<String, Kit> }
#[derive(Deserialize)]
struct Kit { old:Vec<Vec<String>>, files:Vec<String> }

fn catalog()->Checked<Catalog> {
    let unzip=flate2::read::GzDecoder::new(CATALOG);
    serde_json::from_reader(unzip.take(2*1024*1024)).map_err(|_|WRONG)
}
fn hash(data:&str)->String{format!("{:x}",Sha512::digest(data.as_bytes()))}
fn hex(s:&str,n:usize)->bool{s.len()==n && s.bytes().all(|b|b.is_ascii_hexdigit())}
fn render(text:&str)->String{
    let net=crate::veth::current();
    text.replace("@CIDR@",&net.cidr).replace("@IP@",&net.ip).replace("@GATEWAY@",&net.gateway)
}
fn run(api:&impl Rest,code:&str)->Checked<String>{
    if code.len()>60000{return Err(STAGE)}
    let result=api.send("execute","POST",&json!({"script":code,"as-string":""}))?;
    Ok(result["ret"].as_str().ok_or(STAGE)?.trim().to_owned())
}
fn inspect(api:&impl Rest)->Checked<String>{
    let out=run(api,&render(PROBE))?;
    match out.as_str(){
        "busy"=>Err(BUSY),
        "profile"=>Err("В RouterOS уже есть профиль. Проверьте переменные и перезапустите контейнер"),
        "shared"=>Err("Список монтирования или переменных используется другим контейнером"),
        "bindings"|"volume"=>Err("Не удалось подтвердить штатные привязки контейнера и тома данных"),
        "disk"=>Err("Для резервной копии и установки нужен 1 МиБ на диске контейнера"),
        "marker"=>Err("Не найден маркер установки UvpnC"),
        "files"=>Err(CHANGED),
        _ if out.starts_with('/')=>Ok(out),
        _=>Err(WRONG),
    }
}
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket{proof:String,job:String,manual:bool}
struct Plan{dir:String,version:String,files:Vec<(String,String)>,command:String}
fn plan(cat:&Catalog, ticket:&Ticket)->Checked<Plan>{
    let fields=ticket.proof.split('|').collect::<Vec<_>>();
    if fields.len()!=8 || !hex(&ticket.job,24) || !hex(fields[3],64) || !profile::data_path(fields[0],fields[1])
        || fields[0].len()>160 || fields[1].len()>160
        || !fields[0].bytes().chain(fields[1].bytes()).all(|b|b.is_ascii_alphanumeric()||b"/-._".contains(&b)){
        return Err(WRONG);
    }
    let kit=cat.versions.get(fields[2]).ok_or("Маркер установки не поддерживает встроенное обновление профиля")?;
    if !cat.known.iter().any(|h|h==fields[4]){
        return Err("Обработчик VETH отличается от штатного. Он оставлен без изменений")
    }
    if kit.files.len()!=3 || kit.old.len()!=3 || !kit.old.iter().zip(&fields[5..]).all(|(variants,h)|variants.iter().any(|v|v==h)){
        return Err(CHANGED)
    }
    let base=fields[1].trim_start_matches('/').rsplit_once('/').ok_or(WRONG)?.0;
    let folder=format!("{base}/");
    let dir=format!("{folder}profile-{}/",ticket.job);
    let list_hash=|values:&[&str]|{
        let rows=STEPS.iter().zip(values).map(|(n,h)|format!("\"{n}\"=\"{h}\"")).collect::<Vec<_>>().join(";");
        format!("{{{rows}}}")
    };
    let hashes:Vec<_>=kit.files.iter().map(|f|hash(f)).collect();
    let offset=cat.step.find(&cat.worker).ok_or(WRONG)?;
    let body=PROBE.trim().strip_prefix('{').and_then(|v|v.split_once(":put [$upInspect]")).ok_or(WRONG)?.0;
    let defaults=crate::install_profile::Profile::parse("universal-vpn-core,uvpn-main-veth,uvpn-main-br,uvpn-main,uvpn-main,uvpn-main-lan,uvpn-main-panel")?.csv();
    let action=render(&include_str!("profile_apply.rsc").replace("@PROBE@",body)
        .replace("@REGISTRY_DEFAULT@",include_str!("../../../veth/registry-default.rsc").trim())
        .replace("@PROOF@",&ticket.proof).replace("@FOLDER@",&folder).replace("@DIR@",&dir)
        .replace("@JOB@",&ticket.job).replace("@DEFAULTS@",&defaults)
        .replace("@OLD@",&list_hash(&fields[5..]))
        .replace("@NEW@",&list_hash(&hashes.iter().map(String::as_str).collect::<Vec<_>>()))
        .replace("@BEGIN@",&offset.to_string()).replace("@END@",&(offset+cat.worker.len()).to_string())
        .replace("@STEPHASH@",&hash(&cat.step)).replace("@WORKERHASH@",&hash(&cat.worker))
        .replace("@PFHASH@",&hash(&defaults)));
    if action.contains('@') || action.len()>=60000{return Err(WRONG)}
    let mut files=STEPS.iter().zip(&kit.files).map(|(k,v)|(k.to_string(),v.clone())).collect::<Vec<_>>();
    files.push(("05-profile.rsc".into(),cat.step.clone()));
    let command=format!(r#"{{ :local u [/file get [find where name="{dir}apply.rsc"] contents]; :if ([:convert $u from=raw to=hex transform=sha512]!="{sha}") do={{:error "UvpnC checksum mismatch"}}; :local job [:parse $u]; $job permit="{job}" }}"#,sha=hash(&action),job=ticket.job);
    files.push(("apply.rsc".into(),action));
    Ok(Plan{dir,version:fields[2].trim_start_matches("uvpnc-").into(),files,command})
}
fn store(t:&Ticket)->Checked<()>{
    let path=Path::new(FILE);
    let temp=path.with_extension("tmp");
    let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&temp).map_err(|_|STAGE)?;
    let ok=serde_json::to_writer(&mut f,t).is_ok() && f.sync_all().is_ok();
    drop(f);
    if !ok || std::fs::rename(&temp,path).is_err(){let _=std::fs::remove_file(temp);return Err(STAGE)}
    Ok(())
}
pub(crate) fn pending()->bool{Path::new(FILE).is_file() && !crate::install_profile::configured()}
fn load()->Checked<Option<Ticket>>{
    match std::fs::File::open(FILE){
        Ok(f)=>serde_json::from_reader(f.take(2048)).map(Some).map_err(|_|WRONG),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(None),
        _=>Err(WRONG)
    }
}
fn stage(api:&impl Rest,plan:&Plan)->Checked<()>{
    let dir=plan.dir.trim_end_matches('/');
    let init=format!(r#":if ([:len [/file find where name="{dir}"]]=0) do={{/file add name="{dir}" type=directory;:put "created"}}"#);
    if run(api,&init)?!="created"{return Err(STAGE)}
    for (name,data) in plan.files.iter().map(|(n,d)|(n.as_str(),d.as_str())).chain([("status.txt","ready")]){
        let file=format!("{}{name}",plan.dir);
        if !data.is_ascii() || data.len()>60000{return Err(STAGE)}
        for (i,chunk) in data.as_bytes().chunks(30000).enumerate(){
            let v=STANDARD.encode(chunk);
            let mut script=format!(r#":local path "{file}";:local value [:convert "{v}" from=base64 to=raw];"#);
            let start=i*30000;
            let end=start+chunk.len();
            if i==0 {
                script.push_str(r#":if ([:len [/file find where name=$path]]>0) do={:error "exists"}; /file add name=$path type=file contents=$value;"#)
            }else{
                script.push_str(&format!(r#":local x [/file find where name=$path];:local t [/file get $x contents];:if ([:convert $t from=raw to=hex transform=sha512]!="{}") do={{:error "changed"}}; /file set $x contents=($t . $value);"#,hash(&data[..start])))
            }
            script.push_str(r#":put [:convert [/file get [find where name=$path] contents] from=raw to=hex transform=sha512]"#);
            if run(api,&script)?!=hash(&data[..end]) {return Err(STAGE)}
        }
    }
    Ok(())
}
fn status(api:&impl Rest,t:&Ticket)->Checked<Value>{
    let p=plan(&catalog()?,t)?;
    let mut phase=run(api,&format!(r#":put [/file get [find where name="{}status.txt"] contents]"#,p.dir))?;
    if !matches!(phase.as_str(),"ready"|"running"|"restored-install"|"restored-restart"|"manual"|"ok"){return Err(WRONG)}
    if phase=="ok" && !crate::install_profile::configured(){phase="manual".into()}
    let mut result=json!({"ok":true,"phase":phase,"dir":p.dir,"version":p.version});
    // The automatic path can be denied despite a group policy check.
    // Do not resend a write. Offer the same single-use operation in WinBox.
    if phase=="ready"{result["command"]=p.command.into()}
    Ok(result)
}
pub(crate) fn result(args:&Value)->Checked<Value>{
    if args!=&json!({}){return Err(WRONG)}
    match load()?{
        Some(t)=>status(&Session::new()?,&t),
        None=>Ok(json!({"ok":true,"phase":if crate::install_profile::configured(){"ok"}else{"idle"}})),
    }
}
fn may_run(api:&impl Rest)->bool{
    let Ok(group)=api.get("user/group?name=uvpn-main-rest&.proplist=name,policy") else{return false};
    let Some(policy)=group[0]["policy"].as_str() else{return false};
    ["read","write","policy","test","sensitive","rest-api"].iter().all(|key|policy.split([',',';']).any(|s|s.trim()==*key))
}
pub(crate) fn action(action:&str,args:&Value)->Checked<Value>{
    use ring::rand::{SecureRandom,SystemRandom};
    if crate::install_profile::configured(){return Err("Профиль RouterOS уже установлен")}
    let api=Session::new()?;
    if let Some(t)=load()?{
        let old=status(&api,&t)?;
        if !matches!(old["phase"].as_str(),Some("restored-install"|"restored-restart")){return Ok(old)}
    }
    let proof=inspect(&api)?;
    let manual=!may_run(&api);
    let token=format!("{:x}",Sha256::digest(format!("{proof}/{manual}")));
    let mut bytes=[0u8;16];
    SystemRandom::new().fill(&mut bytes).map_err(|_|WRONG)?;
    let t=Ticket{proof,manual,job:format!("{:032x}",u128::from_be_bytes(bytes))[..24].to_owned()};
    let p=plan(&catalog()?,&t)?;
    if action=="profile-check" && args==&json!({}){
        return Ok(json!({"ok":true,"phase":"preview","manual":manual,"token":token,"version":p.version}));
    }
    if action!="profile-prepare" || args!=&json!({"token":token,"confirm":true}){return Err(WRONG)}
    api.check_write()?;
    stage(&api,&p)?;
    if inspect(&api)?!=t.proof{return Err(WRONG)}
    store(&t)?;
    let mut response=json!({"ok":true,"phase":"ready","version":p.version,"dir":p.dir});
    if manual{response["command"]=p.command.into()}
    else{
        let command=format!(":put [:execute {}]",p.command);
        let _ack=run(&api,&command);
        // Never replay even if the request disconnected at restart.
        response["phase"]="running".into();
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ticket(cat:&Catalog,marker:&str)->Ticket{
        let files=cat.versions[marker].old.iter().map(|row|row[0].as_str()).collect::<Vec<_>>().join("|");
        Ticket{job:"b".repeat(24),manual:true,
            proof:format!("/usb1-part1/universal-vpn/rootfs-usb-a|/usb1-part1/universal-vpn/data|{marker}|{}|{}|{files}","a".repeat(64),cat.known[0])}
    }

    #[test]
    fn supports_only_verified_routeros_installations(){
        let cat=catalog().unwrap();
        assert_eq!(cat.versions.len(),8);
        for marker in cat.versions.keys(){
            let t=ticket(&cat,marker);
            let p=plan(&cat,&t).unwrap();
            assert_eq!(p.files.len(),5);
            assert!(p.files.iter().all(|(_,body)|body.is_ascii()&&body.len()<60000));
            let program=&p.files[4].1;
            assert!(p.command.contains(&hash(program)));
            assert!(!p.command.contains("/import"));
            assert!(program.contains(&t.proof));
            assert!(program.contains("worker.bak")&&program.contains("restored-"));
            let defaults=include_str!("../../../veth/registry-default.rsc").trim();
            assert!(program.trim_end().ends_with(defaults));
            assert!(program.find("Profile update failed. Check UvpnC.").unwrap() < program.find(defaults).unwrap());
            assert!(p.files[..3].iter().all(|(_,file)|file.contains(marker)&&file.contains("UVPNC_INSTALL_PROFILE")));
            assert!(p.dir.starts_with("usb1-part1/universal-vpn/profile-"));
        }
    }
    #[test]
    fn rejects_drift_untrusted_paths_and_forged_receipts(){
        let cat=catalog().unwrap();
        let marker="uvpnc-0.97b";
        for (old,new) in [("rootfs-usb-a","rootfs-\"; :put 1"),("usb1-part1",".."),("/data|","/other|"),(marker,"uvpnc-0.83b"),(&cat.known[0],"f"),(&cat.versions[marker].old[1][0],"modified")]{
            let mut t=ticket(&cat,marker);t.proof=t.proof.replace(old,new);
            assert!(plan(&cat,&t).is_err());
        }
        let mut t=ticket(&cat,marker);t.job="x".repeat(24);
        assert!(plan(&cat,&t).is_err());
    }
}
