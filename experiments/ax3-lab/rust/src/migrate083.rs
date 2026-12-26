//! An upgrade always boots on a private copy. Never write into the 0.83b mount.
use crate::{native, tcp_ingress};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{fs, io::{self, Read}, path::Path};

const SOURCE: &str = "/mnt/uvpnc-from-083";
const DEST: &str = "/etc/mihomo";
const RECEIPT: &str = "uvpnc-09-pending";
const INVALID: &str = "Не удалось проверить копию данных 0.83b";
const BUSY: &str = "Завершите действия и черновики до обновления";
type Checked<T> = Result<T, &'static str>;

pub fn pending() -> bool {
    Path::new(DEST).join(RECEIPT).try_exists().unwrap_or(true)
}

fn settings(s: &Value) -> Value {
    json!([s["id"], s["channel"], s["modules"], s["edits"], s["overrides"],
        s["published_scenario_routes"], s["published_scenario_capture"]])
}

fn clean(s: &Value) -> Checked<()> {
    if !s["id"].is_string() || !s["channel"].is_string() || !s["view"].is_object()
        || !s["modules"].is_object() { return Err(INVALID); }
    if ["staged","staged_overrides","restore","planned","preview"].iter().any(|k| !s[k].is_null())
        || !s["view"]["draft"].is_null() { return Err(BUSY); }
    Ok(())
}

pub fn check_state(old: &Value, next: &Value) -> Checked<()> {
    clean(old)?;
    if settings(old) != settings(next) { return Err(INVALID); }
    Ok(())
}

fn hash(path: &Path) -> io::Result<[u8;32]> {
    let mut f=fs::File::open(path)?;
    let mut digest=Sha256::new();
    let mut buf=[0;16384];
    loop {
        let n=f.read(&mut buf)?;
        if n==0 {break;}
        digest.update(&buf[..n]);
    }
    Ok(digest.finalize().into())
}

fn copy_tree(from:&Path,to:&Path,depth:u32)->io::Result<()> {
    if depth>64 {return Err(io::Error::other(INVALID));}
    for item in fs::read_dir(from)? {
        let item=item?;
        let ty=item.file_type()?;
        let src=item.path();
        let dst=to.join(item.file_name());
        if ty.is_dir() {
            fs::create_dir(&dst)?;
            copy_tree(&src,&dst,depth+1)?;
        } else if ty.is_file() {
            let mut out=fs::File::create_new(&dst)?;
            let n=io::copy(&mut fs::File::open(&src)?,&mut out)?;
            out.sync_all()?;
            if n!=fs::metadata(&src)?.len() || hash(&src)?!=hash(&dst)? {
                return Err(io::Error::other(INVALID));
            }
            fs::set_permissions(&dst,fs::metadata(&src)?.permissions())?;
        } else {
            return Err(io::Error::other("link or special file"));
        }
    }
    #[cfg(unix)]
    fs::File::open(to)?.sync_all()?;
    Ok(())
}

fn load(from:&Path)->Checked<Value>{
    let v:Value=serde_json::from_slice(&fs::read(from.join("native/active.json")).map_err(|_|INVALID)?)
        .map_err(|_|INVALID)?;
    clean(&v)?;
    Ok(v)
}

fn copy(from:&Path,to:&Path)->Checked<()> {
    for path in [from.to_path_buf(),from.join("native"),to.to_path_buf()] {
        if !fs::symlink_metadata(path).map_err(|_|INVALID)?.is_dir() {return Err(INVALID);}
    }
    if fs::read_dir(to).map_err(|_|INVALID)?.next().is_some() {return Err(INVALID);}
    for k in ["native/router-pending.json",RECEIPT] {
        if from.join(k).try_exists().map_err(|_|INVALID)? {return Err(BUSY);}
    }
    for k in ["native/active.json","native/catalog.json","native/run.json"] {
        if !fs::symlink_metadata(from.join(k)).map_err(|_|INVALID)?.is_file(){return Err(INVALID);}
    }
    let old=load(from)?;
    copy_tree(from,to,0).map_err(|_|INVALID)?;
    if old!=load(to)? {return Err(INVALID);}
    let proof=format!("verified-083-{:x}",Sha256::digest(settings(&old).to_string()));
    use std::io::Write;
    let mut f=fs::File::create_new(to.join(RECEIPT)).map_err(|_|INVALID)?;
    f.write_all(proof.as_bytes()).and_then(|_|f.sync_all()).map_err(|_|INVALID)?;
    #[cfg(unix)]
    fs::File::open(to).and_then(|d| d.sync_all()).map_err(|_|INVALID)?;
    Ok(())
}

pub fn copy_volume()->Checked<()> {
    if std::env::var("UVPNC_COPY_083").as_deref()!=Ok("1"){return Err(INVALID);}
    let mounts=fs::read_to_string("/proc/self/mountinfo").map_err(|_|INVALID)?;
    for path in [SOURCE,DEST] {
        if !mounts.lines().any(|l| l.split_whitespace().nth(4)==Some(path)) {return Err(INVALID);}
    }
    copy(Path::new(SOURCE),Path::new(DEST))
}

fn ready()->Checked<()> {
    if !tcp_ingress::enabled(){return Err(INVALID);}
    let state=native::read(native::ACTIVE)?;
    if pending(){
        let proof=fs::read_to_string(Path::new(DEST).join(RECEIPT)).map_err(|_|INVALID)?;
        if proof!=format!("verified-083-{:x}",Sha256::digest(settings(&state).to_string())){return Err(INVALID);}
    }
    let cfg=native::query("/configs")?;
    if cfg["tun"]["gso"]!=true || cfg["tun"]["enable"]!=true ||
        native::query("/proxies/SELECTOR")?["now"]!=state["channel"] ||
        !native::query("/connections/uvpnc-meter")?["session"].is_string(){
        return Err(INVALID);
    }
    let flags=fs::read_to_string("/sys/class/net/Meta/tun_flags").map_err(|_|INVALID)?;
    if u32::from_str_radix(flags.trim().trim_start_matches("0x"),16).unwrap_or(0)&0x4000==0 {return Err(INVALID);}
    Ok(())
}

pub fn health()->Value{
    json!({"version":native::PANEL_VERSION,"trial":pending(),"ready":ready().is_ok(),
        "mode":std::env::var("UVPNC_TCP_INGRESS").unwrap_or_default()})
}
pub fn accept()->Checked<()> {
    if !pending(){return Err(INVALID);}
    ready()?;
    fs::remove_file(Path::new(DEST).join(RECEIPT)).map_err(|_|INVALID)?;
    #[cfg(unix)]
    fs::File::open(DEST).and_then(|d|d.sync_all()).map_err(|_|INVALID)?;
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn clone_preserves_data_and_refuses_dirty_or_nonempty_volumes(){
        let root=std::env::temp_dir().join(format!("uvpnc-clone-{}",std::process::id()));
        let src=root.join("old");
        let dst=root.join("new");
        fs::create_dir_all(src.join("native")).unwrap();
        fs::create_dir(&dst).unwrap();
        let mut s=json!({"id":"lab","channel":"DIRECT","view":{},"modules":{"vpn":{"nodes":["test"]}}});
        let active=src.join("native/active.json");
        for file in ["native/run.json","native/catalog.json","native/traffic.json","cache.db"]{
            fs::write(src.join(file),b"test data").unwrap();
        }
        s["staged"]=json!({});
        fs::write(&active,s.to_string()).unwrap();
        assert_eq!(copy(&src,&dst),Err(BUSY));
        s["staged"]=Value::Null;
        fs::write(&active,s.to_string()).unwrap();
        copy(&src,&dst).unwrap();
        assert_eq!(fs::read(dst.join("native/traffic.json")).unwrap(),b"test data");
        assert!(dst.join(RECEIPT).is_file());
        assert!(!src.join(RECEIPT).exists());
        assert!(copy(&src,&dst).is_err());
        let mut changed=s.clone();
        changed["modules"]["vpn"]=Value::Null;
        assert!(check_state(&s,&changed).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
