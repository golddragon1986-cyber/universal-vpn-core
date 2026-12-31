//! Resolve the running installation from its tagged network and data volume.
//! A requested name alone is never evidence of ownership. All REST projections
//! exclude environment values, account secrets and script sources.
use super::*;
use crate::install_profile::{self, Profile};

const TAG: &str = "uvpn-main: base";
const STALE: &str = "Состояние RouterOS изменилось. Повторите проверку";
const KEYS: [&str; 7] = ["container", "veth", "bridge", "mount", "env", "lan", "user"];

fn one<'a>(rows: &'a Value, accept: impl Fn(&Value) -> bool) -> Option<&'a Value> {
    let mut matching = rows.as_array()?.iter().filter(|r| accept(r));
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}

fn single<'a>(row: &'a Value, key: &str) -> &'a str {
    match row[key].as_array().map(Vec::as_slice) {
        Some([value]) => value.as_str().unwrap_or(""),
        _ => s(row, key),
    }
}

fn label(name: &str) -> bool {
    (1..=31).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn read(api: &impl Rest) -> Checked<Value> {
    let cidr = crate::veth::current();
    let ports = api.get("interface/veth?.proplist=.id,name,comment,address,gateway,disabled")?;
    let port = one(&ports, |r| r["comment"] == TAG && !yes(&r["disabled"])
        && single(r,"address") == cidr.cidr && r["gateway"] == cidr.gateway);
    let name = port.map(|r| s(r,"name")).unwrap_or("");
    let bridges = api.get("interface/bridge?.proplist=.id,name,comment,disabled")?;
    let links = select::fields(api,"interface/bridge/port",".id,interface,bridge,comment,disabled")?;
    let link = one(&links, |r| r["comment"] == TAG && r["interface"] == name);
    let bridge = one(&bridges, |r| r["comment"] == TAG && !yes(&r["disabled"])
        && link.is_some_and(|l| l["bridge"] == r["name"]));
    let containers = api.get("container?.proplist=.id,name,interface,running,root-dir,mountlists,envlists")?;
    let core = one(&containers, |r| port.is_some() && yes(&r["running"]) && single(r,"interface") == name);
    let mounts = api.get("container/mounts?.proplist=.id,list,src,dst,mode")?;
    let volume = one(&mounts, |r| {
        let Some((base, slot)) = core.and_then(|c|s(c,"root-dir").rsplit_once('/')) else { return false };
        (base=="/universal-vpn" || base.ends_with("/universal-vpn"))
            && (slot=="rootfs" || slot.starts_with("rootfs-"))
            && r["src"] == format!("{base}/data") && r["dst"] == "/etc/mihomo" && r["mode"] == "rw"
    });
    let key = if install_profile::configured() { "UVPNC_INSTALL_PROFILE" } else { "UVPNC_VETH_CIDR" };
    let envs = api.get(&format!("container/envs?key={key}&.proplist=.id,list,key"))?;
    let env = one(&envs, |r| r["key"] == key);
    let users = api.get("user?group=uvpn-main-rest&.proplist=.id,name,group,disabled")?;
    let user = one(&users, |r| r["group"] == "uvpn-main-rest" && !yes(&r["disabled"]));
    let lists = select::rows(api, ACL, ".id,list,comment,dynamic", select::any([
        select::eq("comment",TAG), select::eq("comment","uvpn-main: clients list marker")
    ]))?;
    let lan = list(&lists)?.iter().filter(|r| !yes(&r["dynamic"])
        && matches!(s(r,"comment"),TAG | "uvpn-main: clients list marker"))
        .map(|r| s(r,"list")).collect::<BTreeSet<_>>();
    let scope = if lan.len()==1 { lan.first().copied() } else { None };
    let actual = [
        core.map(|r|s(r,"name")), port.map(|r|s(r,"name")), bridge.map(|r|s(r,"name")),
        volume.map(|r|s(r,"list")), env.map(|r|s(r,"list")), scope, user.map(|r|s(r,"name")),
    ];
    let ids = [core,port,bridge,volume,env,user,link].map(|r|r.and_then(|r|rid(r).ok()));
    let bindings = core.map(|c| [single(c,"mountlists"),single(c,"envlists")]).unwrap_or_default();
    let expected = install_profile::current();
    let mut report = compare(expected, actual, bindings, install_profile::configured() && ids.iter().all(Option::is_some));
    if report["repairable"] == true {
        // Check the destination names as well. A manually renamed installation
        // can have an unrelated object occupying an expected name.
        for (i,(table,field)) in [("container","name"),("interface","name"),("interface","name"),
            ("container/mounts","list"),("container/envs","list"),(ACL,"list"),("user","name")].iter().enumerate() {
            if report["rows"][i]["match"] == true { continue; }
            let target = expected.fields()[i];
            let occupied = api.get(&format!("{table}?{field}={target}&.proplist={field}"))?;
            if !list(&occupied)?.is_empty() {
                report["rows"][i]["occupied"]=true.into();
                report["repairable"]=false.into();
            }
        }
    }
    if report["repairable"] == true {
        let proof = json!([report,ids,bindings,cidr.cidr,cidr.gateway]);
        report["token"] = format!("{:x}", Sha256::digest(proof.to_string())).into();
    }
    Ok(report)
}

fn compare(expected: &Profile, actual: [Option<&str>; 7], bindings: [&str;2], managed: bool) -> Value {
    let mut rows = vec![];
    let mut mismatch = false;
    let mut safe = managed;
    for (i, key) in KEYS.iter().enumerate() {
        let wanted = expected.fields()[i];
        let found = actual[i].filter(|name| label(name));
        let binding = if i==3 || i==4 { Some(bindings[i-3]) } else { None };
        let bound = binding.is_none_or(|b| Some(b)==found);
        let matches = found == Some(wanted) && bound;
        mismatch |= !matches;
        // RouterOS can rename the list rows without updating the container's
        // binding. A reference to the original name is safe to put back.
        safe &= found.is_some() && (bound || binding==Some(wanted)) && (i!=6 || matches);
        rows.push(json!({"key":key,"expected":wanted,"actual":found,"match":matches,
            "binding":binding.filter(|b|!bound && label(b))}));
    }
    let names = actual.map(|v|v.unwrap_or("")).join(",");
    safe &= Profile::parse(&names).is_ok();
    json!({"matches":!mismatch,"rows":rows,"repairable":mismatch && safe})
}

pub(super) fn audit(api: &impl Rest) -> Value {
    read(api).unwrap_or_else(|e|json!({"matches":false,"repairable":false,"rows":[],"error":e}))
}

// Browser sends only the fingerprint. Rebuild both profiles from authenticated
// evidence while the native change lock is held, never from browser fields.
pub(crate) fn repair_source(token: &str) -> Checked<Profile> {
    if !install_profile::configured() || token.len()!=64 { return Err(STALE); }
    let api = Session::new()?;
    let report = read(&api)?;
    if report["repairable"]!=true || report["token"]!=token { return Err(STALE); }
    let values = list(&report["rows"])?.iter().map(|r|s(r,"actual")).collect::<Vec<_>>();
    Profile::parse(&values.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repair_requires_one_coherent_live_identity() {
        let names=install_profile::current();
        let mut actual=names.fields().map(Some);
        let bindings=[names.mount.as_str(),names.env.as_str()];
        assert_eq!(compare(names,actual,bindings,true)["matches"],true);
        actual[0]=Some("renamed");
        assert_eq!(compare(names,actual,bindings,true)["repairable"],true);
        assert_eq!(compare(names,actual,bindings,false)["repairable"],false);
        actual[1]=None;
        assert_eq!(compare(names,actual,bindings,true)["repairable"],false);
        actual[1]=Some("other");
        assert_eq!(compare(names,actual,["foreign",bindings[1]],true)["repairable"],false);
        actual[3]=Some("renamed-mount");
        assert_eq!(compare(names,actual,bindings,true)["repairable"],true);
        actual[0]=Some("unsafe/entry");
        assert!(compare(names,actual,bindings,true)["rows"][0]["actual"].is_null());
        assert!(one(&json!([{},{}]), |_|true).is_none());
    }
}
