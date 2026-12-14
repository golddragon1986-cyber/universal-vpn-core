//! Automatic subscription handover changes only the main route. Never trust a
//! task's saved owner or the state observed before acquiring the apply lock.
use super::*;

pub(super) fn usage(view: &Value, id: &str, now: u64) -> Value {
    let unknown =
        json!({"known":false,"usable":false,"expired":false,"ended":false,"limit_reached":false});
    let Some(row) = iter(&view["subs"]).find(|s| sub_id(s) == id) else {
        return unknown;
    };
    let Some(at) = row["usage_updated"]
        .as_u64()
        .or_else(|| row["updated"].as_u64())
    else {
        return unknown;
    };
    let minutes = match row["usage_interval"].as_u64() {
        Some(0) | None if row["usage_interval"].is_null() || row["usage_interval"] == 0 => 5,
        Some(n @ 1..=10080) => n,
        _ => return unknown,
    };
    if now < at || now - at >= minutes * 120 {
        return unknown;
    }
    let counter = |key: &str| row[key].as_u64().filter(|n| *n <= i64::MAX as u64);
    let used = if row.get("upload").is_none() && row.get("download").is_none() {
        counter("used_bytes")
    } else {
        counter("upload")
            .zip(counter("download"))
            .map(|(up, down)| up + down)
    };
    let limit = counter("total_bytes");
    let expiry = counter("expire");
    let remaining = limit
        .filter(|n| *n > 0)
        .zip(used)
        .map(|(b, a)| b.saturating_sub(a));
    let hit = remaining == Some(0);
    let expired = expiry.is_some_and(|t| t > 0 && t <= now);
    let known = (limit == Some(0) || remaining.is_some()) && expiry.is_some();
    let mut result = json!({"known":known,"limit_reached":hit,"expired":expired,"ended":hit||expired,"usable":known&&!hit&&!expired});
    for (key, n) in [
        ("used_bytes", used),
        ("limit_bytes", limit),
        ("expires_at", expiry),
        ("remaining_bytes", remaining),
        ("remaining_mib", remaining.map(|n| n >> 20)),
        (
            "remaining_seconds",
            expiry.filter(|t| *t > 0).map(|t| t.saturating_sub(now)),
        ),
    ] {
        if let Some(value) = n {
            result[key] = value.into()
        }
    }
    result
}

fn owner<'a>(all: &'a Value, view: &'a Value, id: &'a str) -> Option<&'a str> {
    if !id.starts_with("BAL-") {
        return None;
    }
    let (keys, terminal) = groups::chain(all, id).ok()?;
    if !matches!(terminal, "DIRECT" | "REJECT") {
        return None;
    }
    let mut owner = None;
    for key in keys {
        for member in iter(&all[key]["members"]).map(text) {
            let sid = if let Some(sub) = member.strip_prefix("sub:") {
                sub
            } else {
                let name = member.strip_prefix("node:")?;
                let node =
                    iter(&view["nodes"]).find(|n| n["name"] == name && n["stale"] != true)?;
                subscription(node)
            };
            if sid.is_empty() || owner.is_some_and(|s| s != sid) {
                return None;
            }
            owner = Some(sid);
        }
    }
    owner.filter(|sid| iter(&view["subs"]).any(|s| sub_id(s) == *sid))
}
pub(super) fn mark_owners(groups: &mut Value, view: &Value) {
    let owners: Vec<_> = pairs(groups)
        .filter_map(|(id, _)| owner(groups, view, id).map(|s| (id.clone(), s.to_owned())))
        .collect();
    for (id, sid) in owners {
        groups[id]["subscription_id"] = sid.into();
    }
}

// Mihomo exposes wrapper, pool and subscription groups. CHANNEL-* is the
// boundary: its internal client names are not subscription identifiers.
fn live(view: &Value, proxies: &Value, route: &str, sid: &str, reserve: bool) -> bool {
    let group = &view["automation"]["balancers"][route];
    let mut work = vec![route];
    let mut seen = BTreeSet::new();
    let mut enabled = false;
    while let Some(key) = work.pop() {
        if matches!(key, "DIRECT" | "REJECT") {
            continue;
        }
        if key.starts_with("CHANNEL-") {
            let Some(node) = iter(&view["nodes"]).find(|n| node_route(n) == key) else {
                return false;
            };
            if subscription(node) != sid || node["stale"] == true {
                return false;
            }
            if !reserve
                || (node["enabled"] == true
                    && iter(&group["effective"]).any(|name| name == &node["name"]))
            {
                enabled = true
            }
            continue;
        }
        if !key.starts_with("BAL-") || !seen.insert(key) {
            return false;
        }
        let Some(children) = proxies[key]["all"].as_array() else {
            return false;
        };
        work.extend(children.iter().map(text));
    }
    enabled
}

#[derive(Debug, PartialEq)]
pub(crate) enum Decision {
    Stay,
    Already,
    Switch,
}
pub(crate) fn decision(
    view: &Value,
    proxies: &Value,
    saved: &str,
    src: &str,
    dst: &str,
    route: &str,
) -> Checked<Decision> {
    if src == dst || src.is_empty() || dst.is_empty() {
        return Err("Выберите разные основную и резервную подписки");
    }
    let selector = &proxies["SELECTOR"];
    let current = text(&selector["now"]);
    let available = |name: &str| iter(&selector["all"]).any(|v| v == name);
    if current.is_empty() || !available(current) {
        return Err("Mihomo не вернул текущий основной маршрут");
    }
    let groups = &view["automation"]["balancers"];
    if owner(groups, view, route) != Some(dst)
        || !available(route)
        || !live(view, proxies, route, dst, true)
    {
        return Err("Резервный балансировщик недоступен или относится к другой подписке");
    }
    if current != saved {
        return Ok(Decision::Stay);
    }
    if current == route {
        return Ok(Decision::Already);
    }
    if (!current.starts_with("CHANNEL-") && owner(groups, view, current) != Some(src))
        || !live(view, proxies, current, src, false)
    {
        return Ok(Decision::Stay);
    }
    let now = clock();
    if usage(view, src, now)["ended"] != true || usage(view, dst, now)["usable"] != true {
        return Ok(Decision::Stay);
    }
    Ok(Decision::Switch)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quota_requires_recent_complete_counters_and_explicit_expiry() {
        let mut v = json!({"subs":[{"id":"s","usage_updated":100,"usage_interval":1,"upload":2,"download":3,"total_bytes":1048581,"expire":0}]});
        assert_eq!(usage(&v, "s", 219)["remaining_mib"], 1);
        assert_eq!(usage(&v, "s", 219)["usable"], true);
        for at in [99, 220] {
            assert_eq!(usage(&v, "s", at)["known"], false);
        }
        v["subs"][0]["upload"] = Value::Null;
        v["subs"][0]["used_bytes"] = 9999999u64.into();
        assert_eq!(usage(&v, "s", 101)["known"], false);
        assert_eq!(usage(&v, "s", 101)["ended"], false);
        v["subs"][0]["total_bytes"] = 0.into();
        assert_eq!(usage(&v, "s", 101)["usable"], true);
        v["subs"][0]["expire"] = Value::Null;
        assert_eq!(usage(&v, "s", 101)["usable"], false);
        v["subs"][0]["expire"] = 100.into();
        assert_eq!(usage(&v, "s", 101)["ended"], true);
    }
    #[test]
    fn handover_checks_live_selector_owners_fallback_and_quota() {
        use Decision::*;
        let v = json!({"subs":[{"id":"a","usage_updated":clock(),"expire":10},{"id":"b","usage_updated":clock(),"expire":0,"total_bytes":0}],
            "nodes":[{"name":"old","subscription":"a","enabled":true},{"name":"new","subscription":"b","enabled":true}],
            "automation":{"balancers":{"BAL-B":{"members":["sub:b"],"effective":["new"],"failure":"REJECT"},"BAL-A":{"members":["node:old"],"failure":"DIRECT"}}}});
        let p = json!({"SELECTOR":{"now":"CHANNEL-old","all":["CHANNEL-old","BAL-B","BAL-A"]},"BAL-B":{"all":["REJECT","BAL-B-POOL"]},"BAL-B-POOL":{"all":["BAL-SUB-b"]},"BAL-SUB-b":{"all":["CHANNEL-new"]},"BAL-A":{"all":["CHANNEL-old","DIRECT"]}});
        let check = |v: &Value, p: &Value| decision(v, p, "CHANNEL-old", "a", "b", "BAL-B");
        assert_eq!(check(&v, &p), Ok(Switch));
        let mut changed = p.clone();
        changed["SELECTOR"]["now"] = "BAL-A".into();
        assert_eq!(check(&v, &changed), Ok(Stay));
        assert_eq!(
            decision(&v, &changed, "BAL-A", "a", "b", "BAL-B"),
            Ok(Switch)
        );
        changed["SELECTOR"]["now"] = "BAL-B".into();
        assert_eq!(
            decision(&v, &changed, "BAL-B", "a", "b", "BAL-B"),
            Ok(Already)
        );
        for all in [
            json!([]),
            json!(["CHANNEL-old", "CHANNEL-new"]),
            json!(["BAL-B"]),
            json!(["CHANNEL-missing"]),
        ] {
            let mut bad = p.clone();
            bad["BAL-SUB-b"]["all"] = all;
            assert!(check(&v, &bad).is_err());
        }
        for fallback in ["LOADBALANCE", "BAL-A", "BAL-B"] {
            let mut bad = v.clone();
            bad["automation"]["balancers"]["BAL-B"]["failure"] = fallback.into();
            assert!(check(&bad, &p).is_err());
        }
        let mut bad = v.clone();
        bad["nodes"][1]["enabled"] = false.into();
        assert!(check(&bad, &p).is_err());
        for i in [0, 1] {
            let mut stale = v.clone();
            stale["subs"][i]["usage_updated"] = 1.into();
            assert_eq!(check(&stale, &p), Ok(Stay));
        }
    }
}
