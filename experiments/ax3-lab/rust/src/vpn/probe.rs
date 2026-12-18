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
    // An inactive pool has no selected output. Test its first configured
    // candidate. The editor also exposes every individual member.
    let tag = match member {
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
    };
    let path = member_path(n, model, tag, live)?;
    Ok((path, Some(tag.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;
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
