//! Select USB or RAM on the router. Keep the older USB pilot only for administrators
//! explicitly selecting it in the mounted catalog, never from browser input.
use super::*;
#[path="cleanup_tar.rs"]
pub(crate) mod cleanup_tar;
#[path="image_ram.rs"]
mod ram;
pub(crate) use ram::diagnostics::{diagnose, error_issue};
#[path="image_probe.rs"]
pub(crate) mod probe;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::sync::{Mutex, atomic::{AtomicBool, Ordering}};
use std::thread;

const STORE:&str="/mnt/uvpnc-images";
const MOUNT:&str="/usb1-part1/universal-vpn/images";
const BAD:&str="Проверьте каталог образов ARM64 и резервный TAR на USB";
const STALE:&str="Состав образов изменился. Повторите проверку";
const HOST:&str="Обновление образа доступно на подготовленном hAP ax³ с USB";
const STATE:&str="Не удалось подтвердить задание RouterOS. Проверьте контейнер в WinBox";
const READ:&str=r#":local ux [/container find where name="universal-vpn-core" and interface="uvpn-main-veth"]; :local uxSlot [/ip firewall address-list find where list="uvpn-main-image-request" and address="192.0.2.92" and disabled=yes and dynamic=no]; :if (([:len $ux]=1) && ([:len $uxSlot]=1)) do={:put ([:tostr [/container get $ux image-id]] . "|" . [:tostr [/ip firewall address-list get $uxSlot comment]])}"#;
static ACTIVE:AtomicBool=AtomicBool::new(false);
static LAST:Mutex<Option<Value>>=Mutex::new(None);
pub(crate) fn busy()->bool{ACTIVE.load(Ordering::Acquire)}
fn hex(v:&str,n:usize)->bool{v.len()==n && v.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f'))}
fn name(v:&str)->bool{(1..=64).contains(&v.len())&&v.bytes().all(|b|b.is_ascii_alphanumeric()||b".-_".contains(&b))}
fn enabled()->bool{
    cfg!(target_arch="aarch64") && Path::new(STORE).join("catalog.json").is_file()
}
fn legacy()->bool{
    enabled() && load::<Value>("catalog.json").is_ok_and(|v| v["method"]=="legacy-usb")
}
#[derive(Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Image{
    build:String, id:String, sha:String, size:u64,
    #[serde(default)] remote:Option<String>,
    #[serde(skip)] url:Option<String>,
}
impl Image{
 fn valid(&self)->bool{
    name(&self.build)&&hex(&self.id,64)&&hex(&self.sha,64)&&(1024*1024..=96*1024*1024).contains(&self.size)
       &&self.remote.as_deref().is_none_or(|v|v.split_once(':').is_some_and(|(repo,tag)|{
          let parts=repo.split('/').collect::<Vec<_>>();
          parts.len()==2&&parts.iter().all(|p|name(p)&&p.starts_with(|c:char|c.is_ascii_alphanumeric()))&&name(tag)
       }))
 }
 fn path(&self)->std::path::PathBuf{Path::new(STORE).join(format!("{}.tar",self.id))}
 fn verify(&self)->Checked<()>{
    let path=self.path();
    let m=fs::symlink_metadata(&path).map_err(|_|BAD)?;
    if !m.is_file()||m.len()!=self.size{return Err(BAD)}
    let mut sha=Sha256::new();
    let mut input=File::open(path).map_err(|_|BAD)?;
    std::io::copy(&mut input,&mut sha).map_err(|_|BAD)?;
    if format!("{:x}",sha.finalize())!=self.sha{return Err("Контрольная сумма образа не совпала")}
    Ok(())
 }
 fn fetch(&self)->Checked<()>{
    if self.path().exists(){return self.verify()}
    let url=self.url.as_deref().ok_or(BAD)?;
    let tmp=self.path().with_extension("partial");
    let mut reply=crate::components::release_response(url,180)?;
    let mut f=File::create_new(&tmp).map_err(|_|BAD)?;
    let result=(||{
      let mut sha=Sha256::new();
      let mut data=reply.body_mut().as_reader().take(self.size+1);
      let mut buf=[0u8;32768];
      let mut total=0;
      loop{let n=data.read(&mut buf).map_err(|_|BAD)?;if n==0{break}
        f.write_all(&buf[..n]).map_err(|_|BAD)?;sha.update(&buf[..n]);total+=n as u64;}
      if total!=self.size||format!("{:x}",sha.finalize())!=self.sha{return Err(BAD)}
      f.sync_all().map_err(|_|BAD)?;
      fs::rename(&tmp,self.path()).map_err(|_|BAD)?;
      save(&format!("{}.json",self.id),self)
    })();
    if result.is_err(){let _=fs::remove_file(tmp);}
    result
 }
}
#[derive(Serialize,Deserialize)]
struct Operation{id:String,previous:String,target:String}
fn load<T:serde::de::DeserializeOwned>(key:&str)->Checked<T>{
    let f=File::open(Path::new(STORE).join(key)).map_err(|_|BAD)?;
    serde_json::from_reader(f.take(8192)).map_err(|_|BAD)
}
fn save(key:&str,obj:&impl Serialize)->Checked<()>{
    let path=Path::new(STORE).join(key);
    let temp=path.with_extension("tmp");
    let mut f=File::create_new(&temp).map_err(|_|BAD)?;
    serde_json::to_writer(&mut f,obj).map_err(|_|BAD)?;
    f.sync_all().and_then(|_|fs::rename(temp,path)).map_err(|_|BAD)
}
fn execute(api:&Session,script:&str,wait:bool)->Checked<String>{
    let script=crate::install_profile::script(script);
    if script.len() >= 60000 { return Err(STATE); }
    let mut body=json!({"script":script});
    if wait{body["as-string"]="".into();}
    let result=api.send("execute","POST",&body)?;
    Ok(result["ret"].as_str().ok_or(STATE)?.trim().to_owned())
}
fn inspect(api:&Session)->Checked<(String,String)>{
    let text=execute(api,READ,true)?;
    let (id,phase)=text.split_once('|').ok_or(STATE)?;
    if !hex(id,64){return Err(STATE)}
    Ok((id.into(),phase.into()))
}
fn offer()->Checked<(Image,Option<Image>)>{
    if !enabled(){return Err(HOST)}
    let api=Session::new()?;
    let hw=api.get("system/resource")?;
    if hw["board-name"]!="hAP ax^3" || hw["architecture-name"]!="arm64"{return Err(HOST)}
    let (id,_)=inspect(&api)?;
    let current:Image=load(&format!("{id}.json"))?;
    if !current.valid()||current.id!=id{return Err(BAD)}
    let catalog:Value=load("catalog.json")?;
    let target=catalog["target"].as_str().filter(|x|hex(x,64)).ok_or(BAD)?;
    let candidate=if target!=id && !Path::new(STORE).join(format!("{}.installed",target)).exists(){
        let next:Image=load(&format!("{target}.json"))?;
        if next.id!=target{return Err(BAD)}
        Some(next)
    }else{
        crate::upgrade::github::image_offer()?.map(|(build,id,sha,size,url)|Image{build,id,sha,size,url:Some(url),remote:None})
    };
    if let Some(next)=&candidate{
        if !next.valid()||next.id==current.id{return Err(BAD)}
        current.verify()?;
        if next.url.is_none()&&next.remote.is_none(){next.verify()?;}
    }
    Ok((current,candidate))
}
pub(crate) fn check(args:&Value)->Checked<Value>{
    if !legacy(){return ram::check(args)}
    if args.get("release").is_some(){return Err("На USB закреплён локальный образ")}
    let (cur,next)=offer()?;
    let origin=next.as_ref().map(|n|if n.remote.is_some(){"Registry"}else if n.url.is_some(){"GitHub Releases"}else{"USB"});
    Ok(json!({"ok":true,"current":cur.build,"previous":cur.id,"source":origin,"candidate":next}))
}
fn worker(op:&Operation,next:&Image)->Checked<String>{
    if !hex(&op.previous,64)||!hex(&op.target,64)||!hex(&op.id,32)||op.target==op.previous||next.id!=op.target||!next.valid(){return Err(STALE)}
    let source=match &next.remote{
       Some(reference)=>format!(r#"remote-image="{reference}""#),
       None=>format!(r#"file="{}/{}.tar""#,&MOUNT[1..],next.id)
    };
    Ok(include_str!("image_update.rsc").replace("@JOB@",&op.id).replace("@OLD@",&op.previous)
       .replace("@NEW@",&op.target).replace("@SOURCE@",&source))
}
pub(crate) fn install(args:&Value)->Checked<Value>{
    if !legacy(){return ram::install(args)}
    if busy()||args["confirm"]!=true||args.get("release").is_some(){return Err(STALE)}
    let (current,next)=offer()?;
    let next=next.ok_or(STALE)?;
    if args["previous"]!=current.id||args["target"]!=next.id{return Err(STALE)}
    let op=Operation{id:s(args,"id").into(),previous:current.id,target:next.id.clone()};
    let command=worker(&op,&next)?;
    let _writer=crate::storage::writer()?;
    crate::storage::Target::Data.check(200*1024*1024)?;
    if next.remote.is_none(){next.fetch()?;}
    let api=Session::new()?;
    let (observed,phase)=inspect(&api)?;
    if observed!=op.previous || !(phase=="idle" || phase.ends_with("/ready") || phase.ends_with("/rollback") || phase.ends_with("/failed")){return Err(STALE)}
    if crate::migrate083::health()["ready"]!=true{return Err("Проверьте состояние ядра перед обновлением")}
    save("operation.json",&op)?;
    *LAST.lock().unwrap()=None;
    ACTIVE.store(true,Ordering::Release);
    let receipt=execute(&api,&command,false);
    monitor(op);
    match receipt{
        Ok(job) if job.starts_with('*')=>Ok(json!({"ok":true,"job":job})),
        _=>Ok(json!({"ok":true,"uncertain":true}))
    }
}
pub(crate) fn status()->Value{
    if !legacy(){return ram::status()}
    let mut value=LAST.lock().unwrap().clone().unwrap_or_else(||json!({"state":"idle"}));
    value["enabled"]=enabled().into();
    value["build"]=fs::read_to_string("/usr/local/lib/mihomo-panel/IMAGE_BUILD").unwrap_or_default().trim().into();
    value
}
pub(crate) fn resume(){
    if !legacy(){return ram::resume()}
    if enabled(){
        if let Ok(op)=load::<Operation>("operation.json"){
            if hex(&op.id,32)&&hex(&op.previous,64)&&hex(&op.target,64){
                ACTIVE.store(true,Ordering::Release);monitor(op);
            }
        }
    }
}
fn monitor(op:Operation){
 thread::spawn(move||{
    let start=std::time::Instant::now();
    loop{
        let result=observe(&op);
        match result{
            Ok(Some(v))=>{
                let terminal=matches!(s(&v,"state"),"ready"|"rollback"|"failed");
                *LAST.lock().unwrap()=Some(v);
                if terminal{break}
            }
            Ok(None) if start.elapsed().as_secs()>18=>{
                *LAST.lock().unwrap()=Some(json!({"id":op.id,"state":"failed"}));
                break
            }
            _=>{}
        }
        if start.elapsed().as_secs()>700{break}
        thread::sleep(Duration::from_secs(2));
    }
    ACTIVE.store(false,Ordering::Release);
 });
}
fn observe(op:&Operation)->Checked<Option<Value>>{
    let api=Session::new()?;
    let (id,state)=inspect(&api)?;
    let Some(phase)=state.strip_prefix(&format!("{}/",op.id)) else {return Ok(None)};
    let expected=match phase{
        "trial"|"ready"=>&op.target,
        "restoring"|"rollback"=>&op.previous,
        "starting"|"failed"=>&id,
        _=>return Ok(None)
    };
    let healthy=&id==expected && phase!="starting" && crate::migrate083::health()["ready"]==true;
    if healthy && matches!(phase,"trial"|"restoring"){
        let ack=format!(r#":local uxSlot [/ip firewall address-list find where list="uvpn-main-image-request" and address="192.0.2.92" and disabled=yes and dynamic=no and comment="{state}"]; :if ([:len $uxSlot]=1) do={{/ip firewall address-list set $uxSlot comment="{state}-ok"}}; :put "ok""#);
        execute(&api,&ack,true)?;
    }
    if matches!(phase,"ready"|"rollback")&&!healthy{return Err(STATE)}
    if phase=="ready"{let _=File::create_new(Path::new(STORE).join(format!("{id}.installed")));}
    Ok(Some(json!({"id":op.id,"state":phase,"digest":id,"healthy":healthy,"previous":op.previous,"target":op.target})))
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn bind_receipt_and_source(){
    let mut img=Image{build:"0.92b-ax3.2".into(),id:"a".repeat(64),sha:"c".repeat(64),size:27000000,remote:None,url:None};
    let mut op=Operation{id:"f".repeat(32),previous:"b".repeat(64),target:img.id.clone()};
    let script=worker(&op,&img).unwrap();
    assert!(script.contains("repull")&&!script.contains('@')&&!script.contains("scheduler")&&!script.contains("/tool fetch"));
    img.remote=Some("test/image:0.92".into());assert!(worker(&op,&img).unwrap().contains("remote-image="));
    img.remote=Some("x/y:z\"; /system reboot".into());assert!(worker(&op,&img).is_err());
    img.remote=None;op.id="a".repeat(33);assert!(worker(&op,&img).is_err());
    op.id="d".repeat(32);op.previous=img.id.clone();assert!(worker(&op,&img).is_err());
 }
}
