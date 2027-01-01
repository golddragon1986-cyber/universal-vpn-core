//! Inactive profile members are reachable only through the local provider API.
//! They do not enter SELECTOR or LOADBALANCE and do not schedule checks.
use super::*;

const TESTS: &str = "PROFILE-CHECK";
const NEW: &str = "Это соединение доступно только в черновике. Примените изменения для проверки";

fn key(n: &Value, member: &str) -> String {
    format!(
        "CHECK-{}-{}",
        profiles::digest(node_name(n)),
        profiles::digest(member)
    )
}

pub(super) fn configure(db: &Value, cfg: &mut Value, view: &Value) -> Checked<()> {
    let mut payload = Vec::new();
    let enabled: BTreeSet<_> = list(&view["nodes"]).iter()
        .filter(|r| r["enabled"] == true).map(|r| s(&r["name"])).collect();
    for n in list(&db["nodes"]).iter().filter(|n| profile(n)) {
        if enabled.contains(node_name(n)) {
            continue;
        }
        // Unavailable legacy snapshots must not prevent the active VPN from booting.
        let Ok(def) = profiles::definition(n) else {
            continue;
        };
        let Some(members) = def["model"]["proxies"].as_object() else {
            continue;
        };
        let by_name: BTreeMap<_, _> = members
            .iter()
            .map(|(tag, p)| (s(&p["name"]), tag))
            .collect();
        let dialers: BTreeSet<_> = members
            .values()
            .map(|p| s(&p["dialer-proxy"]))
            .filter(|k| !k.is_empty() && *k != "DIRECT")
            .collect();
        for (tag, origin) in members {
            let (mut proxy, _) = profiles::effective(n, tag, origin)?;
            proxy["name"] = key(n, tag).into();
            let via = s(&proxy["dialer-proxy"]);
            if !via.is_empty() && via != "DIRECT" {
                let Some(next) = by_name.get(via) else {
                    continue;
                };
                proxy["dialer-proxy"] = key(n, next).into();
            }
            // Mihomo resolves dialer-proxy by global name, even inside a
            // provider. Keep only the referenced hops in that namespace.
            if dialers.contains(s(&origin["name"])) {
                if cfg["proxies"].is_null() {
                    cfg["proxies"] = json!([]);
                }
                cfg["proxies"].as_array_mut().ok_or(DB_ERROR)?.push(proxy);
            } else {
                payload.push(proxy);
            }
        }
    }
    if !payload.is_empty() {
        cfg["proxy-providers"][TESTS] =
            json!({"type":"inline","payload":payload,"health-check":{"enable":false}});
    }
    Ok(())
}

fn member_path(n: &Value, model: &Value, tag: &str, live: bool) -> Checked<String> {
    let p = model["proxies"].get(tag).ok_or(NOT_FOUND)?;
    let name = p["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(NOT_FOUND)?;
    if live {
        let outbound = format!("LAB-{}-{name}", profiles::digest(node_name(n)));
        return Ok(format!("/proxies/{}/delay", crate::pool::encode(&outbound)));
    }
    let test = key(n, tag);
    if model["proxies"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .any(|p| p["dialer-proxy"] == name)
    {
        Ok(format!("/proxies/{test}/delay"))
    } else {
        Ok(format!("/providers/proxies/{TESTS}/{test}/healthcheck"))
    }
}

pub(super) fn target(
    db: &Value,
    args: &Value,
    view: &Value,
) -> Checked<(String, Option<String>)> {
    let name = s(&args["name"]);
    let n = list(&db["nodes"])
        .iter()
        .find(|r| node_name(r) == name)
        .ok_or(if view["pending"] == true {
            NEW
        } else {
            NOT_FOUND
        })?;
    let member = args["member"].as_str();
    if !profile(n) {
        if member.is_some() {
            return Err(PROFILE_ERR);
        }
        return Ok((crate::native::probe_path(view, name)?, None));
    }
    let live = list(&view["health_nodes"])
        .iter()
        .any(|v| v["name"] == name);
    if member.is_none() && live {
        return Ok((crate::native::probe_path(view, name)?, None));
    }
    let def = profiles::definition(n)?;
    let model = &def["model"];
    let tag = member_tag(model, member)?;
    let path = member_path(n, model, tag, live)?;
    Ok((path, Some(tag.to_owned())))
}

fn member_tag<'a>(model: &'a Value, member: Option<&'a str>) -> Checked<&'a str> {
    // An inactive pool has no selected output. Test its first configured
    // candidate. The editor also exposes every individual member.
    Ok(match member {
        Some(m) => m,
        None => list(&model["policy"]["candidate_tags"])
            .iter()
            .filter_map(Value::as_str)
            .find(|t| model["proxies"].get(t).is_some())
            .or_else(|| {
                model["proxies"]
                    .as_object()?
                    .keys()
                    .next()
                    .map(String::as_str)
            })
            .ok_or(NOT_FOUND)?,
    })
}

const UNSAFE: &str = "Для этого профиля нужна проверка после применения";

fn check_outbound(proxy: &Value) -> Checked<()> {
    let local = |p: &Value| {
        let host = s(&p["server"]).trim_matches(['[',']']).trim_end_matches('.');
        host.eq_ignore_ascii_case("localhost") || host.starts_with("127.") ||
            host.parse::<std::net::IpAddr>().is_ok_and(|ip| {
                let ip = ip.to_canonical();
                ip.is_loopback() || ip.is_unspecified()
            })
    };
    if local(proxy) || list(&proxy["peers"]).iter().any(local)
        || proxy["system"] == true || proxy["system-interface"] == true
        || matches!(s(&proxy["type"]), "" | "direct" | "reject" | "pass" | "tailscale") {
        return Err(UNSAFE);
    }
    Ok(())
}

// Copy just the selected profile member and its dialer chain. Rename
// every hop: identical provider names must never link different profiles.
fn draft_profile(n: &Value, member: Option<&str>, index: usize) -> Checked<Vec<Value>> {
    let def = profiles::definition(n)?;
    let model = &def["model"];
    let proxies = model["proxies"].as_object().ok_or(NOT_FOUND)?;
    let mut tag = member_tag(model, member)?;
    let mut seen = BTreeSet::new();
    let mut chain = Vec::new();
    loop {
        if !seen.insert(tag) || chain.len() >= 32 { return Err(UNSAFE); }
        let origin = proxies.get(tag).ok_or(NOT_FOUND)?;
        let (mut p, _) = profiles::effective(n, tag, origin)?;
        check_outbound(&p)?;
        p["name"] = format!("TEST-{index}-{}",chain.len()).into();
        let via = s(&p["dialer-proxy"]);
        if via.is_empty() || via == "DIRECT" {
            chain.push(p);
            return Ok(chain);
        }
        tag = proxies.iter().find(|(_, hop)| hop["name"] == via)
            .map(|(k,_)| k.as_str()).ok_or(UNSAFE)?;
        p["dialer-proxy"] = format!("TEST-{index}-{}",chain.len()+1).into();
        chain.push(p);
    }
}

pub(crate) struct DraftBatch {
    pub proxies: Vec<Value>,
    pub paths: Vec<Checked<String>>,
    _runtimes: Vec<sidecar::ProbeRuntimes>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    name: String,
    member: Option<String>,
}

pub(crate) fn draft_batch(data: &Value, view: &Value, targets: &[Value], dir: &std::path::Path) -> Checked<DraftBatch> {
    let db = catalogue(data, view)?;
    let mut batch = DraftBatch {proxies:vec![],paths:vec![],_runtimes:vec![]};
    let mut external = BTreeMap::<&str, Vec<(usize,&Value)>>::new();
    for (index, target) in targets.iter().enumerate() {
        let target: Target = serde_json::from_value(target.clone()).map_err(|_| NOT_FOUND)?;
        let path = (|| {
            let n = list(&db["nodes"]).iter().find(|n| node_name(n) == target.name).ok_or(NOT_FOUND)?;
            if profile(n) {
                batch.proxies.extend(draft_profile(n, target.member.as_deref(), index)?);
            } else {
                if target.member.is_some() { return Err(NOT_FOUND); }
                check_outbound(&n["proxy"])?;
                let engine = sidecar::engine(n);
                if engine != "mihomo" {
                    if !matches!(engine,"xray"|"sing-box") { return Err(UNSAFE); }
                    external.entry(engine).or_default().push((index,n));
                } else {
                    let mut proxy = sidecar::payload(&db, n)?;
                    if !proxy["dialer-proxy"].is_null() { return Err(UNSAFE); }
                    proxy["name"] = format!("TEST-{index}-0").into();
                    batch.proxies.push(proxy);
                }
            }
            Ok(format!("/proxies/TEST-{index}-0/delay"))
        })();
        batch.paths.push(path);
    }
    for rows in external.values() {
        let nodes = rows.iter().map(|(_,n)| (*n).clone()).collect();
        match sidecar::temporary(nodes,dir) {
            Ok((temp, runtimes)) => {
                batch._runtimes.push(runtimes);
                for &(index,n) in rows {
                    let mut proxy = sidecar::payload(&temp, n)?;
                    proxy["name"] = format!("TEST-{index}-0").into();
                    batch.proxies.push(proxy);
                }
            }
            Err(error) => for &(index,_) in rows { batch.paths[index] = Err(error); }
        }
    }
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_checks_only_selected_nodes_and_their_own_dialers() {
        let name="profile-demo";
        let db=json!({"nodes":[
            {"proxy":{"name":"new","type":"socks5","server":"one.example","port":443},"enabled":false},
            {"proxy":{"name":"local","type":"http","server":"127.0.0.1","port":9090}},
            {"proxy":{"name":name},"dynamic":{"id":profiles::digest(name),"model":{
                "policy":{"candidate_tags":["edge"]},"proxies":{
                    "hop":{"name":"first","server":"hop.example","type":"socks5","port":443},
                    "edge":{"name":"via","server":"edge.example","type":"http","port":443,"dialer-proxy":"first"},
                    "unused":{"name":"other","server":"unused.example","type":"socks5","port":443}
                }}}}
        ]});
        let targets=[json!({"name":"new"}), json!({"name":name}), json!({"name":name,"member":"hop"}),
            json!({"name":"missing"}),json!({"name":"local"}),json!({"name":name,"member":"bad"})];
        let draft=draft_batch(&db,&Value::Null,&targets,std::path::Path::new(".")).unwrap();
        assert_eq!(draft.proxies.len(),4);
        assert_eq!(draft.proxies[0]["server"],"one.example");
        assert_eq!(draft.proxies[1]["dialer-proxy"],draft.proxies[2]["name"]);
        assert_eq!(draft.proxies[2]["server"],"hop.example");
        assert_ne!(draft.proxies[3]["name"],draft.proxies[2]["name"]);
        for i in 0..3 {
            assert_eq!(draft.paths[i],Ok(format!("/proxies/TEST-{i}-0/delay")));
        }
        assert_eq!(draft.paths[3..],[Err(NOT_FOUND),Err(UNSAFE),Err(NOT_FOUND)]);
        assert_eq!(db["nodes"][0]["proxy"]["name"],"new");
        assert!(draft_batch(&db,&Value::Null,&[json!({"name":"new","url":"other"})],std::path::Path::new(".")).is_err());
    }
    #[test]
    fn disabled_profile_is_testable_without_entering_a_route() {
        let name = "profile-abc";
        let n = json!({"proxy":{"name":name},"dynamic":{"id":profiles::digest(name),"model":{"proxies":{
            "first":{"name":"first","server":"one.test","type":"socks5","port":443},
            "second":{"name":"second","server":"two.test","type":"socks5","port":443,"dialer-proxy":"first"}
        }}}});
        let view = json!({"nodes":[{"name":name,"profile":true,"enabled":false}]});
        let mut cfg =
            json!({"proxies":[],"proxy-providers":{},"proxy-groups":[],"rules":["MATCH,DIRECT"]});
        let db = json!({"nodes":[n]});
        configure(&db, &mut cfg, &view).unwrap();
        assert_eq!(cfg["proxy-groups"], json!([]));
        assert_eq!(cfg["rules"], json!(["MATCH,DIRECT"]));
        let provider = &cfg["proxy-providers"][TESTS];
        assert_eq!(provider["health-check"]["enable"], false);
        assert_eq!(
            provider["payload"][0]["dialer-proxy"],
            cfg["proxies"][0]["name"]
        );
        let model = &n["dynamic"]["model"];
        assert_eq!(
            member_path(&n, model, "second", false).unwrap(),
            format!(
                "/providers/proxies/{TESTS}/{}/healthcheck",
                provider["payload"][0]["name"].as_str().unwrap()
            )
        );
        assert!(member_path(&n, model, "first", false)
            .unwrap()
            .starts_with("/proxies/CHECK-"));
        assert!(member_path(&n, model, "first", true)
            .unwrap()
            .starts_with("/proxies/LAB-"));
        assert!(member_path(&n, model, "invalid", false).is_err());
        let enabled = json!({"nodes":[{"name":name,"profile":true,"enabled":true}]});
        let mut active = json!({"proxy-providers":{},"proxies":[]});
        configure(&db, &mut active, &enabled).unwrap();
        assert_eq!(active, json!({"proxy-providers":{},"proxies":[]}));
        assert_eq!(
            target(&db, &json!({"name":"draft-only"}), &json!({"pending":true})),
            Err(NEW)
        );
    }
}
