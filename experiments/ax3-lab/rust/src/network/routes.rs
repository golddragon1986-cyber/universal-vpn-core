//! Page of IPv4 destination routes in compiled order. Do not fetch a provider
//! or run the converter while preparing a draft, status response or chart.
use super::{json, Checked, Value};
use std::collections::{HashSet, VecDeque};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const BASE: &str = "/etc/mihomo";
const LIMIT: usize = 262_144;
const PAGE: usize = 50;
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Restore one route from the applied generation, never from browser data.
/// The caller has already checked the revision and edits a private candidate.
pub(super) fn restore(rows: &mut Vec<Value>, key: &Value, view: &Value) -> Checked<()> {
    let applied = list(&view["applied_routes"]);
    let index = applied
        .iter()
        .position(|r| r["id"] == *key)
        .filter(|_| key.is_string() && view["pending"] == true)
        .ok_or("Исходный маршрут недоступен. Обновите список маршрутов")?;
    let original = &applied[index];
    let prefix = Prefix::parse(text(&original["network"])).ok_or("Неверная сеть маршрута")?;
    // A replacement may have been added after deletion, including an IP
    // written without /32. Avoid silently creating a shadowed route. Preserve
    // existing configurations that already had several rows for this prefix.
    let previous: HashSet<_> = applied
        .iter()
        .filter(|r| Prefix::parse(text(&r["network"])) == Some(prefix))
        .map(|r| text(&r["id"]))
        .collect();
    if rows.iter().any(|r| {
        let participants = |v:&Value| v["members"].as_array()
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect::<HashSet<_>>())
            .unwrap_or_else(||HashSet::from(["*".to_string()]));
        !previous.contains(text(&r["id"])) && Prefix::parse(text(&r["network"])) == Some(prefix)
            && !participants(r).is_disjoint(&participants(original))
    }) {
        return Err("Для этой сети уже добавлен другой маршрут. Сначала измените или удалите его");
    }
    if let Some(i) = rows.iter().position(|r| r["id"] == *key) {
        rows.remove(i);
    }
    // Anchor to the next surviving route, or after the last predecessor.
    // Other pending edits and the order of all other rows remain intact.
    let positions: std::collections::HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (text(&r["id"]), i))
        .collect();
    let position = |r: &Value| positions.get(text(&r["id"])).copied();
    let at = applied[index + 1..]
        .iter()
        .find_map(position)
        .or_else(|| {
            applied[..index]
                .iter()
                .rev()
                .find_map(position)
                .map(|p| p + 1)
        })
        .unwrap_or(0);
    rows.insert(at, original.clone());
    Ok(())
}

fn relative(path: &str) -> Option<&str> {
    let path = path.strip_prefix("/etc/mihomo/").unwrap_or(path);
    let path = path.strip_prefix("./").unwrap_or(path);
    (path.ends_with(".mrs")
        && path.len() <= 512
        && path.split('/').all(|segment| {
            !matches!(segment, "" | "." | "..")
                && segment
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        }))
    .then_some(path)
}
pub(super) fn providers(cfg: &Value) -> Value {
    let mut result = json!({});
    for (key, row) in cfg["rule-providers"].as_object().into_iter().flatten() {
        if row["behavior"] != "ipcidr" {
            continue;
        }
        // Store only the relative name of a local ruleset, never the source URL.
        result[key] = if row["type"] == "file" {
            json!(relative(text(&row["path"])))
        } else {
            Value::Null
        };
    }
    result
}

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
struct Prefix(u32, u8);
impl Prefix {
    fn parse(raw: &str) -> Option<Self> {
        let (address, len) = raw.trim().split_once('/').unwrap_or((raw.trim(), "32"));
        let ip = u32::from(address.parse::<Ipv4Addr>().ok()?);
        let bits = len.parse::<u8>().ok().filter(|n| *n <= 32)?;
        Some(Self(ip & Self::mask(bits), bits))
    }
    fn mask(bits: u8) -> u32 {
        u32::MAX.checked_shl((32 - bits) as u32).unwrap_or(0)
    }
    fn overlaps(self, other: Self) -> bool {
        (self.0 ^ other.0) & Self::mask(self.1.min(other.1)) == 0
    }
    fn cidr(self) -> String {
        format!("{}/{}", Ipv4Addr::from(self.0), self.1)
    }
}

struct Cached {
    path: String,
    modified: SystemTime,
    size: u64,
    rows: Arc<Vec<Prefix>>,
}
static CACHE: Mutex<VecDeque<Cached>> = Mutex::new(VecDeque::new());
fn decode(path: &str) -> Checked<Arc<Vec<Prefix>>> {
    let missing = "Нет локального набора MRS";
    let path = relative(path).ok_or(missing)?;
    let file = Path::new(BASE)
        .join(path)
        .canonicalize()
        .map_err(|_| missing)?;
    if !file.starts_with(BASE) || file.extension().and_then(|e| e.to_str()) != Some("mrs") {
        return Err(missing);
    }
    let meta = file.metadata().map_err(|_| missing)?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err(missing);
    }
    let modified = meta.modified().map_err(|_| missing)?;
    let mut cache = CACHE.lock().map_err(|_| missing)?;
    if let Some(item) = cache
        .iter()
        .find(|c| c.path == path && c.modified == modified && c.size == meta.len())
    {
        return Ok(item.rows.clone());
    }
    let mut rows = Vec::new();
    let mut overflow = false;
    let bytes = std::fs::read(file).map_err(|_| missing)?;
    crate::geo::visit_mrs(&bytes, "ipcidr", |line| {
        if let Some(n) = Prefix::parse(line) {
            if rows.len() < LIMIT {
                rows.push(n)
            } else {
                overflow = true
            }
        }
    })?;
    if overflow {
        return Err("Слишком большой список GeoIP для просмотра");
    }
    let rows = Arc::new(rows);
    while cache.len() >= 16
        || cache.iter().map(|c| c.rows.len()).sum::<usize>() + rows.len() > LIMIT
    {
        cache.pop_front();
    }
    cache.push_back(Cached {
        path: path.to_owned(),
        modified,
        size: meta.len(),
        rows: rows.clone(),
    });
    Ok(rows)
}

/// Read a bounded set of actual destinations. Do not fetch anything during
/// preview. IPv6 entries cannot be routed by the IPv4 RouterOS adapter.
pub(crate) fn provider_ipv4(item: &Value) -> Checked<Vec<String>> {
    const BAD: &str =
        "Для RouterOS выберите локальный набор IPv4 в формате MRS или встроенный список";
    if item["behavior"] != "ipcidr" {
        return Err(BAD);
    }
    let mut list = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |prefix: String| -> Checked<()> {
        if seen.insert(prefix.clone()) {
            if list.len() >= crate::router::EXPORT_LIMIT {
                return Err(crate::router::EXPORT_LIMIT_MESSAGE);
            }
            list.push(prefix);
        }
        Ok(())
    };
    if item["type"] == "inline" {
        for value in item["payload"].as_array().ok_or(BAD)? {
            let prefix = value.as_str().ok_or(BAD)?;
            if !prefix.contains(':') {
                push(crate::router::canonical_destination(prefix)?)?;
            }
        }
    } else if item["type"] == "file" && item["format"] == "mrs" {
        for prefix in decode(text(&item["path"]))?.iter() {
            push(prefix.cidr())?;
        }
    } else {
        return Err(BAD);
    }
    Ok(list)
}

/// Resolve only local, compiled IPv4 providers. The data used to undo a
/// generation is the snapshot in the generation, never a later file version.
pub(super) fn scenario_exports(cfg: &Value, settings: &Value) -> Checked<Value> {
    let rules = crate::legacy_scenario::routeros_rules(settings)?;
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for rule in rules {
        let mut push = |net: String| -> Checked<()> {
            if seen.insert(net.clone()) {
                result.push(net);
            }
            if result.len() > crate::router::EXPORT_LIMIT {
                return Err(crate::router::EXPORT_LIMIT_MESSAGE);
            }
            Ok(())
        };
        let mut has_ip = false;
        for value in rule.addresses {
            push(crate::router::canonical_destination(&value)?)?;
            has_ip = true;
        }
        for key in rule.providers {
            let item = &cfg["rule-providers"][&key];
            if item["behavior"] == "domain" {
                continue;
            }
            for prefix in provider_ipv4(item)? {
                push(prefix)?;
                has_ip = true;
            }
        }
        if !has_ip {
            return Err("В отмеченном правиле нет доступных IPv4-сетей для RouterOS");
        }
    }
    Ok(json!(result))
}

enum Source<'a> {
    Single(Prefix),
    Set(&'a str),
    Missing(&'a str),
    Default,
}
/// Only positive destination predicates are independent routes. In particular
/// AND, NOT, SRC-IP-CIDR and port-conditional branches are not IP routes.
fn extract<'a>(kind: &str, value: &'a str, sets: &'a Value, depth: u8, out: &mut Vec<Source<'a>>) {
    if depth > 16 {
        return;
    }
    match kind {
        "IP-CIDR" => {
            if let Some(net) = Prefix::parse(value) {
                out.push(Source::Single(net))
            }
        }
        "MATCH" => out.push(Source::Default),
        "RULE-SET" if sets.get(value).is_some() => out.push(Source::Set(value)),
        "GEOIP" if value != "private" && !value.starts_with('!') => {
            let name = format!("geoip-{value}");
            if let Some(key) = sets
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys())
                .find(|k| k.eq_ignore_ascii_case(&name))
            {
                out.push(Source::Set(key))
            } else {
                out.push(Source::Missing(value))
            }
        }
        "OR" => {
            let Some(children) = value.strip_prefix('(').and_then(|s| s.strip_suffix(')')) else {
                return;
            };
            let mut level = 0usize;
            let mut start = 0;
            for (i, c) in children.bytes().enumerate() {
                if c == b'(' {
                    if level == 0 {
                        start = i + 1
                    }
                    level += 1
                } else if c == b')' {
                    if level == 0 {
                        return;
                    }
                    level -= 1;
                    if level == 0 {
                        let node = &children[start..i];
                        let node = node.strip_suffix(",no-resolve").unwrap_or(node);
                        if let Some((t, p)) = node.split_once(',') {
                            extract(t, p, sets, depth + 1, out)
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

// Keep the internal group ID for inspection; display and filter by its owning profile.
fn target_name<'a>(view: &'a Value, target: &str) -> Option<&'a str> {
    // A provider can also send traffic to the same pool through its channel.
    // The scenario list may contain multiple templates using this profile.
    if target.starts_with("CHANNEL-profile-") {
        let node = list(&view["nodes"]).iter().find(|node| {
            node["channel"] == target && node["profile"] == true && node["is_balanced"] == true
        })?;
        return node["label"].as_str().filter(|name| !name.is_empty());
    }
    let owner = target
        .strip_prefix("PROFILE-PRIORITY-")?
        .strip_suffix("-PROFILE-POOL")?;
    list(&view["scenarios"])
        .iter()
        .find(|row| row["id"] == owner)
        .and_then(|row| row["name"].as_str())
        .filter(|name| !name.is_empty())
}

pub(super) fn page(view: &Value, args: &Value) -> Checked<Value> {
    let query = text(&args["query"]).trim().to_lowercase();
    if query.len() > 256 {
        return Err("Сократите запрос");
    }
    let ip = Prefix::parse(&query);
    let selected = text(&args["source"]);
    let page = args["page"].as_u64().unwrap_or(1).clamp(1, 100000) as usize;
    let first = (page - 1) * PAGE;
    let net = &view["network"];
    let sets = &net["route_sets"];
    // The configured exact-prefix exports are distinct from the live RouterOS
    // table. Avoid cloning rule providers or reading the router for each page.
    let mut exports = if net["personal_table"].is_string() {
        std::collections::BTreeMap::new()
    } else { crate::router::exports(net)? };
    for prefix in list(&net["scenario_exports"]).iter().filter_map(Value::as_str) {
        exports.insert(prefix.to_owned(), 100);
    }
    let scenario = list(&view["scenarios"])
        .iter()
        .find(|s| s["id"] == view["active"])
        .map(|s| text(&s["name"]))
        .unwrap_or("");
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mut sources = Vec::new();
    let mut warnings = std::collections::BTreeSet::new();
    let mut count = 0usize;
    let start = net["route_start"].as_u64().unwrap_or_default() as usize;
    for (i, rule) in list(&view["rules"]).iter().enumerate() {
        let mut parts = Vec::new();
        extract(
            text(&rule["type"]),
            text(&rule["payload"]),
            sets,
            0,
            &mut parts,
        );
        if parts.is_empty() {
            continue;
        }
        let owner = i
            .checked_sub(start)
            .and_then(|k| net["route_owners"].get(k))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let target = text(&rule["target"]);
        let labels: Vec<_> = parts
            .iter()
            .filter_map(|s| match s {
                Source::Set(k) | Source::Missing(k) => Some(*k),
                _ => None,
            })
            .collect();
        let geo = if labels.is_empty() {
            String::new()
        } else {
            format!("GeoIP · {}", labels.join(", "))
        };
        let (key, title, metric) = if owner < 0 {
            let row = &net["routes"][(-owner - 1) as usize];
            (
                format!("routes:{}", text(&row["id"])),
                format!(
                    "Вручную · {}",
                    row["name"]
                        .as_str()
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| text(&row["network"]))
                ),
                row["metric"].clone(),
            )
        } else if owner > 0 {
            let row = &net["rules"][(owner - 1) as usize];
            (
                format!("rules:{}", text(&row["id"])),
                format!("Правило · {}", text(&row["name"])),
                json!(100),
            )
        } else {
            let name = if i < start {
                "Служебное исключение".to_owned()
            } else if rule["type"] == "MATCH" {
                "По умолчанию".to_owned()
            } else if !geo.is_empty() {
                geo.clone()
            } else {
                format!("Правило сценария №{}", i + 1)
            };
            (format!("scenario:{i}"), name, Value::Null)
        };
        sources.push(json!([key, title]));
        if !selected.is_empty() && selected != key {
            continue;
        }
        let label = list(&net["targets"])
            .iter()
            .find(|v| v["value"] == target)
            .map_or("", |t| text(&t["label"]));
        let pool = target_name(view, target).map(|name| format!("Балансировщик · {name}"));
        let by_name = query.is_empty()
            || pool
                .as_ref()
                .is_some_and(|p| p.to_lowercase().contains(&query))
            || [scenario, &title, &geo, target, label]
                .iter()
                .any(|s| s.to_lowercase().contains(&query));
        let mut add = |p: Prefix| -> Checked<()> {
            if ip.is_some_and(|x| !x.overlaps(p))
                || ip.is_none() && !by_name && !p.cidr().contains(&query)
            {
                return Ok(());
            }
            if !seen.insert(p) {
                return Ok(());
            }
            if seen.len() > LIMIT * 2 {
                return Err("Уточните источник или сеть, слишком много маршрутов");
            }
            if count >= first && result.len() < PAGE {
                let network = p.cidr();
                result.push(json!({"network":network,"target":target,"pool":pool,"key":key,
                    "source":title,"metric":metric,"router_metric":exports.get(&network),"order":i+1,
                    "rule_uid":rule["rule_uid"]}))
            }
            count += 1;
            Ok(())
        };
        for part in parts {
            match part {
                Source::Single(p) => add(p)?,
                // A catch-all is not an explicit match for every address a
                // user searches for. Match the Python container view.
                Source::Default if query.is_empty() || query == "0.0.0.0/0" => add(Prefix(0, 0))?,
                Source::Default => {}
                Source::Set(name) => match decode(text(&sets[name])) {
                    Ok(rows) => {
                        for &p in rows.iter() {
                            add(p)?
                        }
                    }
                    Err(error) => {
                        warnings.insert(format!("{name} · {error}"));
                    }
                },
                Source::Missing(name) => {
                    warnings.insert(format!("GeoIP · {name} · нет локального набора MRS"));
                }
            }
        }
    }
    Ok(
        json!({"ok":true,"scenario":scenario,"scenario_id":view["active"],"sources":sources,"rows":result,"count":count,"page":page,"size":PAGE,"warnings":warnings}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn route(id: &str, network: &str) -> Value {
        json!({"id":id,"name":id,"network":network,"metric":35,"target":"SELECTOR",
               "export":false,"enabled":true})
    }

    #[test]
    fn scenario_exports_resolve_local_sets_in_order_and_reject_nonlocal_sources() {
        let cfg = json!({"rule-providers":{
            "addresses":{"type":"inline","behavior":"ipcidr","payload":["9.9.9.9","9.9.9.9/32","2001:db8::1/128"]},
            "names":{"type":"inline","behavior":"domain","payload":["example.net"]}
        }});
        let mut settings = json!({"legacy":{"document":{
            "id":"a","name":"Demo","revision":"r","dns_groups":[],"fake_ip":false,"ipv6":false,
            "references":{"targets":[],"geodata":[]},"fallback":"DIRECT",
            "rules":[{"enabled":true,"target":"REJECT","routeros_export":true,
                "match":"OR,((RULE-SET,addresses),(RULE-SET,names),(IP-CIDR,9.9.8.0/24))"}]
        }}});
        assert_eq!(
            scenario_exports(&cfg, &settings).unwrap(),
            json!(["9.9.8.0/24", "9.9.9.9/32"])
        );
        let mut remote = cfg.clone();
        remote["rule-providers"]["addresses"]["type"] = "http".into();
        assert!(scenario_exports(&remote, &settings).is_err());
        settings["legacy"]["document"]["rules"][0]["match"] = "RULE-SET,names".into();
        assert!(scenario_exports(&cfg, &settings).is_err());
        settings["legacy"]["document"]["rules"][0]["match"] = "IP-CIDR,9.9.8.7/24".into();
        assert!(scenario_exports(&cfg, &settings).is_err());
        settings["legacy"]["document"]["rules"][0]["enabled"] = false.into();
        assert_eq!(scenario_exports(&cfg, &settings).unwrap(), json!([]));
    }

    #[test]
    fn restore_one_deleted_route_preserves_other_changes_and_order() {
        let a = route("a", "8.8.8.8");
        let mut b = route("b", "9.9.9.0/24");
        b["export"] = true.into();
        b["enabled"] = false.into();
        let c = route("c", "8.8.4.4/32");
        let d = route("d", "1.1.1.1");
        let extra = route("extra", "1.0.0.1");
        let view = json!({"pending":true,"applied_routes":[a,b,c,d]});
        let mut changed = a.clone();
        changed["metric"] = 145.into();
        let mut data = json!({"routes":[changed,d,extra],"hosts":[
            {"id":"h","name":"example.org","enabled":true,"addresses":["10.0.0.11"]}]});
        let reset = |data: &mut Value, key: &str| {
            super::super::edit(
                data,
                "reset",
                &json!({"kind":"routes","key":key,"row":extra}),
                &view,
            )
        };
        reset(&mut data, "c").unwrap();
        assert_eq!(data["routes"], json!([changed, c, d, extra]));
        reset(&mut data, "b").unwrap();
        assert_eq!(data["routes"], json!([changed, b, c, d, extra]));
        reset(&mut data, "a").unwrap();
        assert_eq!(data["routes"], json!([a, b, c, d, extra]));
        assert_eq!(data["hosts"][0]["name"], "example.org");
        let before = data.clone();
        assert!(reset(&mut data, "extra").is_err());
        assert_eq!(data, before);
    }

    #[test]
    fn route_restore_rejects_replacement_and_requires_applied_snapshot() {
        let a = route("a", "9.9.9.9");
        let view = json!({"pending":true,"applied_routes":[a]});
        let mut rows = vec![route("replacement", "9.9.9.9/32")];
        assert!(restore(&mut rows, &json!("a"), &view).is_err());
        assert_eq!(rows.len(), 1);
        rows.clear();
        assert!(restore(&mut rows, &json!("a"), &json!({"pending":true})).is_err());
        restore(&mut rows, &json!("a"), &view).unwrap();
        assert_eq!(rows, vec![a]);
    }

    #[test]
    fn exact_exports_are_distinct_from_scenario_order_and_manual_metrics() {
        let v = json!({"active":"demo","network":{
            "scenario_exports":["91.108.4.0/22"],
            "routes":[{"id":"a","enabled":true,"network":"9.9.9.9","export":true,"metric":45}],
            "route_start":0,"route_owners":[-1]},
            "rules":[{"type":"IP-CIDR","payload":"9.9.9.9/32","target":"SELECTOR"},
                     {"type":"IP-CIDR","payload":"91.108.4.0/22","target":"SELECTOR"},
                     {"type":"IP-CIDR","payload":"91.108.8.0/22","target":"SELECTOR"},
                     {"type":"MATCH","target":"TRANSIT"}]});
        let p = page(&v, &json!({})).unwrap();
        let rows = &p["rows"];
        assert_eq!(rows[0]["metric"], 45);
        assert_eq!(rows[0]["router_metric"], 45);
        assert!(rows[1]["metric"].is_null());
        assert_eq!(rows[1]["router_metric"], 100);
        assert!(rows[2]["router_metric"].is_null());
        assert!(rows[3]["router_metric"].is_null());
    }

    #[test]
    fn search_for_a_profile_balancer_preserves_the_original_route() {
        let v = json!({"active":"demo","scenarios":[{"id":"demo","name":"Регион"}],
            "rules":[{"type":"IP-CIDR","payload":"192.0.2.0/24","target":"PROFILE-PRIORITY-demo-PROFILE-POOL"}]});
        let p = page(&v, &json!({"query":"балансировщик"})).unwrap();
        assert_eq!(p["rows"][0]["pool"], "Балансировщик · Регион");
        assert_eq!(p["rows"][0]["target"], "PROFILE-PRIORITY-demo-PROFILE-POOL");
        assert_eq!(target_name(&v, "PROFILE-PRIORITY-other-PROFILE-POOL"), None);
    }
    #[test]
    fn only_a_balanced_profile_channel_is_a_pool() {
        let mut v = json!({"nodes":[
            {"channel":"CHANNEL-profile-example","label":"Группа","profile":true,"is_balanced":true}
        ],"rules":[{"type":"IP-CIDR","payload":"192.0.2.0/24","target":"CHANNEL-profile-example"}]});
        let p = page(&v, &json!({"query":"балансировщик"})).unwrap();
        assert_eq!(p["rows"][0]["pool"], "Балансировщик · Группа");
        assert_eq!(p["rows"][0]["target"], "CHANNEL-profile-example");
        v["nodes"][0]["is_balanced"] = false.into();
        assert_eq!(target_name(&v, "CHANNEL-profile-example"), None);
    }
    #[test]
    fn draft_sources_follow_compilation_order() {
        let data = json!({"routes":[
 {"id":"same","name":"","network":"9.9.9.9","metric":100,"target":"REJECT","enabled":true},
 {"id":"broad","name":"Exit","network":"9.9.0.0/16","metric":10,"target":"SELECTOR","enabled":true}],
 "rules":[{"id":"svc","name":"DNS","target":"DIRECT","enabled":true,"condition":{"kind":"IP-CIDR","value":"9.9.9.9/32"}}]});
        let mut cfg = json!({"rules":["OR,((IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve)),TRANSIT","IP-CIDR,8.8.8.0/24,DIRECT","MATCH,SELECTOR"],"dns":{"nameserver":["1.1.1.1"]}});
        let mut v = json!({"active":"xyz","scenarios":[{"id":"xyz","name":"Тест"}]});
        super::super::apply(&data, &mut cfg, &mut v).unwrap();
        v["rules"] = list(&cfg["rules"])
            .iter()
            .map(|r| {
                let s = text(r).trim_end_matches(",no-resolve");
                let (left, target) = s.rsplit_once(',').unwrap();
                let (kind, payload) = left.split_once(',').unwrap_or((left, ""));
                json!({"type":kind,"payload":payload,"target":target})
            })
            .collect();
        let all = page(&v, &json!({})).unwrap();
        assert_eq!(all["count"], 6);
        assert_eq!(all["scenario"], "Тест");
        assert_eq!(all["rows"][2]["key"], "routes:broad");
        assert_eq!(all["rows"][2]["metric"], 10);
        assert_eq!(all["rows"][3]["key"], "rules:svc");
        assert_eq!(all["rows"][3]["metric"], 100);
        assert_eq!(all["rows"][4]["source"], "Правило сценария №4");
        assert_eq!(all["rows"][5]["network"], "0.0.0.0/0");
        assert_eq!(
            page(&v, &json!({"query":"8.8.8.5/24"})).unwrap()["count"],
            1
        );
        assert_eq!(page(&v, &json!({"query":"8.8.9.1"})).unwrap()["count"], 0);
        assert_eq!(page(&v, &json!({"query":"0.0.0.0/0"})).unwrap()["count"], 6);
        assert_eq!(page(&v, &json!({"query":"9.9.9.9"})).unwrap()["count"], 2);
        assert_eq!(page(&v, &json!({"query":"exit"})).unwrap()["count"], 1);
        assert_eq!(
            page(&v, &json!({"query":"9.0.0.0/8","source":"rules:svc"})).unwrap()["count"],
            1
        );
    }
    #[test]
    fn excludes_conditional_source_negation_and_domain_only_rules() {
        let v = json!({"network":{"route_sets":{"country":null}},"rules":[
 {"type":"SRC-IP-CIDR","payload":"1.0.0.0/8"},
 {"type":"NOT","payload":"((IP-CIDR,2.0.0.0/8))"},
 {"type":"AND","payload":"((IP-CIDR,3.0.0.0/8),(DST-PORT,443))"},
 {"type":"RULE-SET","payload":"domains"},
 {"type":"OR","payload":"((IP-CIDR,5.0.0.0/8),(OR,((IP-CIDR,6.0.0.0/8),(IP-CIDR,5.0.0.0/8))))"},
 {"type":"RULE-SET","payload":"country"}]});
        let result = page(&v, &json!({})).unwrap();
        assert_eq!(result["count"], 2);
        assert_eq!(result["rows"][1]["network"], "6.0.0.0/8");
        assert_eq!(list(&result["warnings"]).len(), 1);
    }
    #[test]
    fn pagination_totals_and_paths() {
        let rows: Vec<_> = (0..108)
            .map(|i| json!({"type":"IP-CIDR","payload":format!("1.1.1.{i}")}))
            .collect();
        let v = json!({"rules":rows});
        let result = page(&v, &json!({"page":3})).unwrap();
        assert_eq!(result["count"], 108);
        assert_eq!(list(&result["rows"]).len(), 8);
        assert_eq!(result["rows"][0]["network"], "1.1.1.100/32");
        let cfg = json!({"rule-providers":{"ru":{"type":"file","behavior":"ipcidr","path":"/etc/mihomo/native/geo/ru.mrs","url":"secret"},"x":{"type":"file","behavior":"ipcidr","path":"../other.mrs"},"d":{"behavior":"domain"}}});
        assert_eq!(providers(&cfg), json!({"ru":"native/geo/ru.mrs","x":null}));
    }
}
