//! Count all traffic using the core ledger. Old binaries retain sampled mode.
//! Never persist connection IDs, hostnames or destination addresses.
use crate::native;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Mutex;
pub(crate) mod live;

pub(crate) fn since(after: Option<f64>) -> Value {
    let series = SERIES.lock().unwrap_or_else(|e| e.into_inner());
    let start = after.map_or_else(|| series.len().saturating_sub(1), |time| {
        series.partition_point(|(ts, _)| *ts < time.floor() as u64)
    });
    Value::Array(series.range(start..).map(|row| json!(row)).collect())
}

const PATH: &str = "/etc/mihomo/native/traffic.json";
struct Flow {
    id: String,
    chain: Vec<String>,
    kind: Option<String>,
    client: Option<IpAddr>,
    bytes: [u64; 2],
}
thread_local! {static SAMPLE:RefCell<Option<Vec<Flow>>>=const{RefCell::new(None)};}
type Bandwidth = std::collections::VecDeque<(u64, BTreeMap<String, [u64; 2]>)>;
static SERIES: Mutex<Bandwidth> = Mutex::new(std::collections::VecDeque::new());
pub fn history() -> Value {
    let series = SERIES.lock().unwrap_or_else(|e| e.into_inner());
    json!(*series)
}
static TOTAL: Mutex<Value> = Mutex::new(Value::Null);
static LAST: Mutex<BTreeMap<String, [u64; 2]>> = Mutex::new(BTreeMap::new());
// The snapshot and these cursors are checkpointed in the same atomic file.
// Each entry is cumulative for one process, surviving /configs reloads.
#[derive(serde::Serialize, serde::Deserialize, Debug, Default)]
struct Ledger {
    session: String,
    capped: bool,
    totals: BTreeMap<String, BTreeMap<String, [u64; 2]>>,
}
const AXES: [&str; 4] = ["clients", "nodes", "routes", "rules"];
static CURSOR: Mutex<Option<Ledger>> = Mutex::new(None);

fn ledger(agent: &ureq::Agent) -> Result<Option<Ledger>, ()> {
    let mut res = match agent
        .get("http://127.0.0.1:9090/connections/uvpnc-meter")
        .call()
    {
        Ok(r) if r.status().is_success() => r,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        _ => return Err(()),
    };
    #[derive(serde::Deserialize)]
    struct Wire {
        #[serde(flatten)]
        ledger: Ledger,
        #[serde(default)]
        rule_ids: BTreeMap<String, [u64; 2]>,
    }
    let Wire { ledger: mut snapshot, rule_ids }: Wire =
        serde_json::from_reader(res.body_mut().with_config().limit(3 * 1024 * 1024).reader())
            .map_err(|_| ())?;
    if rule_ids.len() > 1025
        || rule_ids.keys().any(|id| id != "__other__" && !crate::rule_ids::valid(id))
        || snapshot.session.len() != 36
        || snapshot.totals.len() != 4
        || AXES
            .iter()
            .any(|axis| !snapshot.totals.get(*axis).is_some_and(|t| t.len() <= 1025))
    {
        return Err(());
    }
    // Older cores only provide the four type-level axes. Never distribute
    // historical totals across unrelated rules of the same type.
    if !rule_ids.is_empty() {
        snapshot.totals.insert("rule_ids".into(), rule_ids);
    }
    Ok(Some(snapshot))
}
fn merge_ledger(out: &mut Value, last: &mut Option<Ledger>, current: Ledger) -> bool {
    let prev = last.as_ref().filter(|v| v.session == current.session);
    let mut changed = prev.is_none() || out["capped"] != current.capped;
    out["capped"] = current.capped.into();
    out["source"] = "core".into();
    for axis in AXES.into_iter().chain(["rule_ids"]) {
        let Some(entries) = current.totals.get(axis) else {
            continue;
        };
        let old = prev.and_then(|v| v.totals.get(axis));
        for (key, n) in entries {
            let prior = old
                .and_then(|values| values.get(key))
                .copied()
                .unwrap_or_default();
            let delta = [n[0].saturating_sub(prior[0]), n[1].saturating_sub(prior[1])];
            if delta == [0, 0] {
                continue;
            }
            let normalized;
            let name = if axis == "rules" {
                normalized = rule_key(key);
                normalized.as_str()
            } else {
                key.as_str()
            };
            let bucket = if name.len() > 256
                || (out[axis].get(name).is_none()
                    && out[axis].as_object().is_some_and(|m| m.len() >= 1024))
            {
                out["capped"] = true.into();
                "__other__"
            } else {
                name
            };
            add(&mut out[axis], bucket, delta);
            changed = true;
        }
    }
    *last = Some(current);
    changed
}
fn save_totals(mut data: Value, last: &Option<Ledger>) -> Result<(), &'static str> {
    data["live"] = Value::Null;
    data["save_error"] = false.into();
    data["_cursor"] = serde_json::to_value(last).map_err(|_| "Не записаны счётчики")?;
    native::save(PATH, &data)
}

// The entrypoint has stopped the panel, so only this process can write here.
pub fn flush() -> Result<(), &'static str> {
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(std::time::Duration::from_secs(2)))
        .build()
        .into();
    let Some(snapshot) = ledger(&agent).map_err(|_| "Ядро не ответило при сохранении счётчиков")?
    else {
        return Ok(());
    };
    let mut data = native::read(PATH)?;
    let mut last = take_cursor(&mut data);
    if merge_ledger(&mut data, &mut last, snapshot) {
        save_totals(data, &last)?;
    }
    Ok(())
}
fn take_cursor(data: &mut Value) -> Option<Ledger> {
    serde_json::from_value(data.as_object_mut()?.remove("_cursor")?).ok()
}

pub fn start() {
    let mut value = native::read(PATH).unwrap_or_else(|_| json!({}));
    if !value.is_object() {
        value = json!({})
    }
    if value["nodes"].is_null() {
        if let Ok(old) = native::read("/etc/mihomo/rules/vpn-traffic-totals.json") {
            if let Some(items) = old["servers"].as_object() {
                for (name, row) in items.iter().take(512) {
                    value["nodes"][name] = json!({"upload":row["upload"].as_u64().unwrap_or(0),"download":row["download"].as_u64().unwrap_or(0)});
                }
            }
        }
    }
    if let Some(rows) = value.get_mut("rules").and_then(Value::as_object_mut) {
        let mut totals = json!({});
        for (name, row) in std::mem::take(rows) {
            add(
                &mut totals,
                &rule_key(&name),
                ["download", "upload"].map(|k| row[k].as_u64().unwrap_or(0)),
            );
        }
        value["rules"] = totals;
    }
    *CURSOR.lock().unwrap_or_else(|e| e.into_inner()) = take_cursor(&mut value);
    *TOTAL.lock().unwrap_or_else(|e| e.into_inner()) = value;
}
pub fn snapshot() -> Value {
    TOTAL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
pub(crate) fn client_usage(ip:&str,all:bool)->Value{
    let t=TOTAL.lock().unwrap_or_else(|e|e.into_inner());
    let totals=|ip:&str|json!({
        "download":t["clients"][ip]["download"].as_u64().unwrap_or(0),
        "upload":t["clients"][ip]["upload"].as_u64().unwrap_or(0)
    });
    // Guest traffic is a pair of totals. Never inspect the connection map.
    if !all { return totals(ip) }
    let counters=|ip:&str|{
        let mut row=totals(ip);
        row["connections"]=if t["online"]==true && t["live"].is_object(){
            t["live"][ip].as_u64().unwrap_or(0).into()
        }else{Value::Null};
        row
    };
    let mut result=counters(ip);
    let mut clients=serde_json::Map::new();
    for axis in ["clients","live"]{
        for key in t[axis].as_object().into_iter().flat_map(|m|m.keys()){
            if key.parse::<std::net::Ipv4Addr>().is_ok(){
                clients.entry(key.clone()).or_insert_with(||counters(key));
            }
        }
    }
    result["clients"]=Value::Object(clients);
    result
}
pub(crate) fn client_sample(ip:&str)->Value{
    let totals=TOTAL.lock().unwrap_or_else(|e|e.into_inner());
    json!({
        "download":totals["clients"][ip]["download"].as_u64().unwrap_or(0),
        "upload":totals["clients"][ip]["upload"].as_u64().unwrap_or(0),
        "sampled":totals["sampled"].as_u64(),
        "online":totals["online"]==true
    })
}
pub fn begin() {
    SAMPLE.with(|s| *s.borrow_mut() = Some(Vec::new()));
}
pub fn observe(
    id: Option<String>,
    chain: Vec<String>,
    kind: Option<String>,
    client: Option<IpAddr>,
    rx: u64,
    tx: u64,
) {
    let Some(id) = id.filter(|s| !s.is_empty() && s.len() < 128) else {
        return;
    };
    SAMPLE.with(|cell| {
        if let Some(batch) = cell.borrow_mut().as_mut() {
            if batch.len() < 4096 {
                batch.push(Flow {
                    id,
                    chain,
                    kind,
                    client,
                    bytes: [rx, tx],
                });
            }
        }
    })
}
fn add(out: &mut Value, key: &str, v: [u64; 2]) {
    if key.is_empty()
        || key.len() > 256
        || (key != "__other__"
            && out.get(key).is_none()
            && out.as_object().is_some_and(|o| o.len() >= 1024))
    {
        return;
    }
    let row = &mut out[key];
    for (i, k) in ["download", "upload"].iter().enumerate() {
        row[*k] = row[*k].as_u64().unwrap_or(0).saturating_add(v[i]).into();
    }
}
// The controller reports enum names (e.g. DomainSuffix), the editor
// uses the corresponding YAML rule IDs. Keep unknown kinds observable.
fn rule_key(kind: &str) -> String {
    let upper = kind.to_ascii_uppercase();
    match upper.replace(['-', '_'], "").as_str() {
        "DOMAINSUFFIX" => "DOMAIN-SUFFIX",
        "DOMAINKEYWORD" => "DOMAIN-KEYWORD",
        "DOMAINREGEX" => "DOMAIN-REGEX",
        "SRCGEOIP" => "SRC-GEOIP",
        "RULESET" => "RULE-SET",
        "IPCIDR" => "IP-CIDR",
        "IPCIDR6" => "IP-CIDR6",
        "SRCIPCIDR" => "SRC-IP-CIDR",
        "SRCPORT" => "SRC-PORT",
        "DSTPORT" => "DST-PORT",
        "INPORT" => "IN-PORT",
        "PROCESSNAME" => "PROCESS-NAME",
        "PROCESSPATH" => "PROCESS-PATH",
        _ => return upper,
    }
    .into()
}
fn update(
    out: &mut Value,
    last: &mut BTreeMap<String, [u64; 2]>,
    flows: Vec<Flow>,
    profile: &str,
) -> bool {
    let mut next = BTreeMap::new();
    let mut changed = false;
    let mut live = json!({});
    let count = flows.len();
    for f in flows {
        let prev = last.get(&f.id).copied().unwrap_or_default();
        let v = [
            f.bytes[0].saturating_sub(prev[0]),
            f.bytes[1].saturating_sub(prev[1]),
        ];
        if next.insert(f.id, f.bytes).is_some() {
            continue;
        }
        if let Some(ip) = f.client {
            let ip = ip.to_string();
            live[&ip] = live[&ip]
                .as_u64()
                .unwrap_or_default()
                .saturating_add(1)
                .into();
            add(&mut out["clients"], &ip, v);
        }
        if v == [0, 0] {
            continue;
        }
        changed = true;
        if let Some(kind) = f.kind {
            add(&mut out["rules"], &rule_key(&kind), v)
        }
        if let Some(leaf) = f.chain.first() {
            if !matches!(
                leaf.as_str(),
                "DIRECT" | "TRANSIT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE"
            ) {
                let name = if !profile.is_empty()
                    && (f
                        .chain
                        .iter()
                        .any(|hop| hop == profile || hop == &format!("CHANNEL-{profile}"))
                        || leaf.starts_with("LAB-"))
                {
                    profile
                } else {
                    leaf.as_str()
                };
                add(&mut out["nodes"], name, v);
            }
            if let Some(route) = f.chain.last() {
                add(&mut out["routes"], route, v);
            }
        }
    }
    *last = next;
    out["live"] = live;
    out["capped"] = (count == 4096).into();
    changed
}
pub fn complete(agent: &ureq::Agent, ok: bool, now: u64) {
    let flows = SAMPLE.with(|c| c.take()).unwrap_or_default();
    let read = ledger(agent);
    let mut out = TOTAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut last = CURSOR.lock().unwrap_or_else(|e| e.into_inner());
    let before = out["nodes"].clone();
    out["online"] = ok.into();
    let changed = match read {
        Ok(Some(core)) => {
            let mut live = json!({});
            for flow in &flows {
                if let Some(ip) = flow.client {
                    let k = ip.to_string();
                    live[&k] = (live[&k].as_u64().unwrap_or_default() + 1).into();
                }
            }
            out["live_capped"] = (flows.len() >= 4096).into();
            // The ledger may still be reachable after a failed connection poll.
            out["live"] = if ok { live } else { Value::Null };
            out["online"] = true.into();
            merge_ledger(&mut out, &mut last, core)
        }
        Ok(None) if ok => {
            *last = None;
            out["source"] = "sampled".into();
            let mut observed = LAST.lock().unwrap_or_else(|e| e.into_inner());
            update(&mut out, &mut observed, flows, &native::active_profile())
        }
        _ => {
            // A missed sample must never mix the two sources. The next
            // successful read contains bytes from the full interval.
            out["online"] = false.into();
            return;
        }
    };
    let mut points = SERIES.lock().unwrap_or_else(|e| e.into_inner());
    let dt = now.saturating_sub(out["sampled"].as_u64().unwrap_or(now));
    if dt > 0 && dt <= 90 {
        let mut row = BTreeMap::new();
        for (k, v) in out["nodes"].as_object().into_iter().flatten() {
            let rates = ["download", "upload"].map(|field| {
                v[field]
                    .as_u64()
                    .unwrap_or(0)
                    .saturating_sub(before[k][field].as_u64().unwrap_or(0))
                    .saturating_mul(8)
                    / dt
            });
            if rates != [0, 0] {
                row.insert(k.clone(), rates);
            }
            if row.len() == 128 {
                break;
            }
        }
        points.push_back((now, row));
        if points.len() > 241 {
            points.pop_front();
        }
    }
    drop(points);
    out["sampled"] = now.into();
    if out["since"].is_null() {
        out["since"] = now.into();
    }
    if changed || out["save_error"] == true {
        let data = out.clone();
        drop(out);
        let failed = save_totals(data, &last).is_err();
        TOTAL.lock().unwrap_or_else(|e| e.into_inner())["save_error"] = failed.into();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn meter(session: &str, n: u64) -> Ledger {
        Ledger {
            session: session.to_string(),
            capped: false,
            totals: BTreeMap::from([
                (
                    "rules".into(),
                    BTreeMap::from([("SrcIPCIDR".into(), [n, 5])]),
                ),
                (
                    "clients".into(),
                    BTreeMap::from([("10.0.0.35".into(), [n, 5])]),
                ),
                (
                    "routes".into(),
                    BTreeMap::from([("CHANNEL-vpn".into(), [n, 5])]),
                ),
                ("nodes".into(), BTreeMap::from([("vpn".into(), [n, 5])])),
            ]),
        }
    }

    #[test]
    fn identity_ledger_is_independent_of_type_totals_and_cursor_restarts() {
        let id = "abcd".repeat(8);
        let mut totals = json!({"rules":{"SRC-IP-CIDR":{"download":500}}});
        let mut cursor = None;
        let mut snap = meter("session", 30);
        assert!(merge_ledger(&mut totals, &mut cursor, snap));
        assert!(totals["rule_ids"].is_null());
        snap = meter("session", 50);
        snap.totals.insert("rule_ids".into(), BTreeMap::from([(id.clone(), [20, 2])]));
        assert!(merge_ledger(&mut totals, &mut cursor, snap));
        assert_eq!(totals["rules"]["SRC-IP-CIDR"]["download"], 550);
        assert_eq!(totals["rule_ids"][&id]["download"], 20);
        totals["_cursor"] = json!(cursor);
        let mut cursor = take_cursor(&mut totals);
        let mut next = meter("session", 55);
        next.totals.insert("rule_ids".into(), BTreeMap::from([(id.clone(), [25, 2])]));
        merge_ledger(&mut totals, &mut cursor, next);
        let mut restarted = meter("next", 5);
        restarted.totals.insert("rule_ids".into(), BTreeMap::from([(id.clone(), [5, 1])]));
        merge_ledger(&mut totals, &mut cursor, restarted);
        assert_eq!(totals["rule_ids"][&id], json!({"download":30,"upload":3}));
    }
    #[test]
    fn short_lived_bytes_survive_polls_and_restarts() {
        let mut totals = json!({"clients":{"10.0.0.35":{"download":721,"upload":0}}});
        let mut last = None;
        assert!(merge_ledger(&mut totals, &mut last, meter("A", 1200)));
        assert!(!merge_ledger(&mut totals, &mut last, meter("A", 1200)));
        assert!(merge_ledger(&mut totals, &mut last, meter("A", 5400)));
        totals["_cursor"] = serde_json::to_value(&last).unwrap();
        let mut restored: Value =
            serde_json::from_slice(&serde_json::to_vec(&totals).unwrap()).unwrap();
        let mut cursor = take_cursor(&mut restored);
        assert!(restored.get("_cursor").is_none());
        assert!(!merge_ledger(&mut restored, &mut cursor, meter("A", 5400)));
        assert!(merge_ledger(&mut restored, &mut cursor, meter("B", 800)));
        assert_eq!(restored["clients"]["10.0.0.35"]["download"], 6921);
        assert_eq!(restored["rules"]["SRC-IP-CIDR"]["upload"], 10);
        assert_eq!(restored["nodes"]["vpn"]["download"], 6200);
        assert_eq!(restored["routes"]["CHANNEL-vpn"]["download"], 6200);
    }

    #[test]
    fn matches_rule_editor() {
        for (core, ui) in [
            ("DomainSuffix", "DOMAIN-SUFFIX"),
            ("Domain", "DOMAIN"),
            ("IPCIDR", "IP-CIDR"),
            ("SrcIPCIDR", "SRC-IP-CIDR"),
            ("RuleSet", "RULE-SET"),
            ("GeoIP", "GEOIP"),
            ("DstPort", "DST-PORT"),
        ] {
            assert_eq!(rule_key(core), ui);
            assert_eq!(rule_key(ui), ui);
        }
    }
    #[test]
    fn counts_delta_and_scopes_hops() {
        let mut v = json!({});
        let mut last = BTreeMap::new();
        let sample = |n| Flow {
            id: "private".into(),
            chain: vec!["leaf".into(), "profile-demo".into(), "SELECTOR".into()],
            kind: Some("Domain".into()),
            client: Some("192.0.2.1".parse().unwrap()),
            bytes: [n, 57],
        };
        update(&mut v, &mut last, vec![sample(140)], "profile-demo");
        update(
            &mut v,
            &mut last,
            vec![sample(170), sample(170)],
            "profile-demo",
        );
        assert_eq!(v["nodes"]["profile-demo"]["download"], 170);
        assert_eq!(v["clients"]["192.0.2.1"]["upload"], 57);
        assert!(!v.to_string().contains("private"));
        update(&mut v, &mut last, vec![], "profile-demo");
        assert!(last.is_empty());
    }
}
