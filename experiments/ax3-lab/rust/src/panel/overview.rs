//! Public and reader views of the committed policy. No draft, arbitrary
//! operation, raw native status, profile, resolver URL or credential is sent.
use super::{failure, send_json};
use crate::{native, network, personal};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, Write},
    net::IpAddr,
    sync::RwLock,
};

static CURRENT: RwLock<Option<Snapshot>> = RwLock::new(None);
struct Snapshot {
    assignments: Vec<(u32, u32, String)>,
    shared: Vec<Rule>,
    guards: usize,
    tables: HashMap<String, Vec<Rule>>,
    reader: Value,
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn clean(s: &str) -> &str {
    if s.contains(['@', '?', '#', '\\']) || s.contains("://") || s.chars().any(char::is_control) {
        "…"
    } else {
        s
    }
}
fn text(v: &Value) -> &str {
    clean(v.as_str().unwrap_or_default())
}
struct Rule {
    expr: String,
    target: String,
}

// Evaluate source predicates before showing a rule. A disjoint OR branch
// must not disclose the other client's subnet or destinations.
enum Test {
    Yes,
    No,
    Expr(String),
}
fn scoped(term: &Value, ip: u32) -> Option<Test> {
    use Test::*;
    let kind = term["kind"].as_str()?;
    let value = term["value"].as_str().unwrap_or_default();
    match kind {
        "SRC-IP-CIDR" => Some(if network::source_contains(value, ip) {
            Yes
        } else {
            No
        }),
        "NOT" => Some(match scoped(&term["children"][0], ip)? {
            Yes => No,
            No => Yes,
            Expr(s) => Expr(format!("NOT,(({s}))")),
        }),
        "AND" | "OR" => {
            let mut parts = vec![];
            for child in list(&term["children"]) {
                match scoped(child, ip)? {
                    Yes if kind == "OR" => return Some(Yes),
                    No if kind == "AND" => return Some(No),
                    Expr(s) => parts.push(s),
                    _ => {}
                }
            }
            Some(match parts.len() {
                0 if kind == "AND" => Yes,
                0 => No,
                1 => Expr(parts.pop()?),
                _ => Expr(format!("{kind},(({}))", parts.join("),("))),
            })
        }
        _ if kind.starts_with("SRC-IP") => None,
        _ => Some(Expr(format!("{kind},{value}"))),
    }
}
impl Rule {
    fn new(expr: &str, target: &str) -> Option<Self> {
        if expr.starts_with("SUB-RULE,") || expr.contains("SRC-MAC") || expr.contains("IN-USER") {
            return None;
        }
        Some(Self {
            expr: expr.to_owned(),
            target: clean(target).to_owned(),
        })
    }
    fn show(&self, ip: u32) -> Option<Value> {
        let expr = if self.expr.contains("SRC-IP") {
            match scoped(&crate::scenario::parse(&self.expr).ok()?, ip)? {
                Test::Yes => "MATCH".to_owned(),
                Test::No => return None,
                Test::Expr(s) => s,
            }
        } else {
            self.expr.clone()
        };
        Some(json!({"condition":clean(&expr),"target":self.target}))
    }
}
fn records<'a>(values: impl Iterator<Item = &'a Value>, fields: &[&str]) -> Value {
    Value::Array(
        values
            .map(|v| {
                let mut item = json!({});
                for &field in fields {
                    let value = &v[field];
                    if value.is_string() {
                        item[field] = text(value).into()
                    } else if value.is_boolean() || value.is_number() {
                        item[field] = value.clone()
                    }
                }
                item
            })
            .collect(),
    )
}
fn reader_view(state: &Value) -> Value {
    let v = &state["view"];
    let net = &v["network"];
    let automation = &v["automation"];
    let mut clients = records(
        list(&net["clients"]).iter(),
        &["address", "name", "route", "enabled"],
    );
    for c in clients.as_array_mut().into_iter().flatten() {
        if let Ok((id, _)) = personal::parse(text(&c["route"])) {
            c["route"] = scenario_name(v, id).into();
        }
    }
    json!({
        "version":native::PANEL_VERSION,"active":text(&state["id"]),"channel":text(&state["channel"]),
        "scenarios":records(list(&v["scenarios"]).iter(),&["id","name","builtin","custom"]),
        "nodes":records(list(&v["nodes"]).iter(),&["label","name","channel","enabled"]),
        "clients":clients,
        "routes":records(list(&net["routes"]).iter(),&["name","network","metric","target","enabled"]),
        "rules":records(list(&net["rules"]).iter(),&["name","target","enabled"]),
        "dns":{"mode":text(&v["dns"]["mode"]),"upstreams":list(&v["dns"]["upstreams"]).iter().map(text).collect::<Vec<_>>()},
        "tasks":records(automation["tasks"].as_object().into_iter().flat_map(|m|m.values()),&["name","kind","enabled"]),
        "balancers":records(automation["balancers"].as_object().into_iter().flat_map(|m|m.values()),&["name","strategy","enabled"]),
        "providers":list(&net["providers"]).iter().map(text).collect::<Vec<_>>(),
    })
}
fn scenario_name<'a>(view: &'a Value, id: &str) -> &'a str {
    list(&view["scenarios"])
        .iter()
        .find(|r| r["id"] == id)
        .map_or("", |r| text(&r["name"]))
}
impl Snapshot {
    fn new(state: &Value, cfg: &Value) -> Option<Self> {
        let assignments = network::applied_policies(&state["modules"]["network"]).ok()?;
        let view = &state["view"];
        let mut shared = vec![];
        let mut guards = 0;
        for (i, r) in list(&view["rules"]).iter().enumerate() {
            let kind = r["type"].as_str()?;
            let payload = r["payload"].as_str()?;
            let expr = if payload.is_empty() {
                kind.to_owned()
            } else {
                format!("{kind},{payload}")
            };
            // Generated per-client dispatch and its reject guard are replaced
            // by the applicable branch below. Keep manually scoped conditions.
            let start = view["network"]["route_start"].as_u64().unwrap_or(0) as usize;
            if i >= start && view["network"]["route_owners"][i - start] == 0 {
                continue;
            }
            if let Some(item) = Rule::new(&expr, r["target"].as_str()?) {
                shared.push(item);
                if (i as u64) < view["network"]["route_start"].as_u64().unwrap_or(0) {
                    guards += 1
                }
            }
        }
        let mut tables = HashMap::new();
        for (name, lines) in cfg["sub-rules"].as_object().into_iter().flatten() {
            if !name.starts_with("uvpn-") {
                continue;
            }
            let mut rows = vec![];
            for line in list(lines) {
                let (expr, target, _) = crate::scenario::pieces(line.as_str()?).ok()?;
                if let Some(item) = Rule::new(expr, target) {
                    rows.push(item)
                }
            }
            tables.insert(name.clone(), rows);
        }
        Some(Self {
            assignments,
            shared,
            guards,
            tables,
            reader: reader_view(state),
        })
    }
    fn view(&self, ip: IpAddr, reader: bool) -> Option<Value> {
        let IpAddr::V4(addr) = ip else { return None };
        let n = u32::from(addr);
        let assignment = self
            .assignments
            .iter()
            .find(|(lo, hi, _)| *lo <= n && n <= *hi)
            .map_or("RULES", |(_, _, s)| s.as_str());
        let route = assignment.split('#').next()?;
        let visible = |r: &Rule| r.show(n);
        let mut rows: Vec<_> = self.shared[..self.guards]
            .iter()
            .filter_map(visible)
            .collect();
        let (mode, name) = if personal::is_route(route) {
            let (id, _) = personal::parse(route).ok()?;
            rows.extend(
                self.tables
                    .get(&personal::branch(assignment))?
                    .iter()
                    .filter_map(visible),
            );
            ("personal", scenario_name(&self.reader, id))
        } else if route == "RULES" {
            rows.extend(self.shared[self.guards..].iter().filter_map(visible));
            (
                "shared",
                scenario_name(&self.reader, text(&self.reader["active"])),
            )
        } else {
            let target = if route == "BYPASS" { "DIRECT" } else { route };
            rows.push(Rule::new("MATCH", target)?.show(n)?);
            ("fixed", clean(target))
        };
        let mut result = json!({"ok":true,"ip":ip,"mode":mode,"scenario":name});
        result["rules"] = Value::Array(rows);
        if reader {
            result["network"] = self.reader.clone()
        }
        Some(result)
    }
}
pub(crate) fn publish(state: &Value, cfg: &Value) {
    let snapshot = Snapshot::new(state, cfg);
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = snapshot;
}
pub(super) fn respond(w: &mut impl Write, ip: IpAddr, reader: bool, stats: bool) -> io::Result<()> {
    let mut data = if stats {
        json!({"ok":true,"ip":ip})
    } else {
        let Some(v) = CURRENT
            .read()
            .ok()
            .and_then(|s| s.as_ref()?.view(ip, reader))
        else {
            return failure(w, "503 Service Unavailable");
        };
        v
    };
    data["traffic"] = crate::meter::client_usage(&ip.to_string(), reader);
    send_json(w, "200 OK", data)
}

#[test]
fn nested_source_conditions_are_reduced_before_serialization() {
    let ip = u32::from(std::net::Ipv4Addr::new(10, 0, 0, 35));
    let rule=Rule::new("OR,((AND,((SRC-IP-CIDR,10.0.0.33/32),(DOMAIN,other.org))),(AND,((SRC-IP-CIDR,10.0.0.0/24),(DOMAIN,shared.org))))","DIRECT").unwrap();
    assert_eq!(rule.show(ip).unwrap()["condition"], "DOMAIN,shared.org");
    assert!(Rule::new("NOT,((SRC-IP-CIDR,10.0.0.35/32))", "DIRECT")
        .unwrap()
        .show(ip)
        .is_none());
}

#[test]
fn peer_sees_only_the_applied_specific_branch_or_shared_policy() {
    let route = "SCENARIO:1111111111111111:DIRECT";
    let name = personal::branch(&format!("{route}#r1"));
    let net = json!({"clients":[
        {"id":"range","address":"10.31.2.10-10.31.2.90","enabled":true,"route":route,"name":"Other devices"},
        {"id":"pc","address":"10.31.2.35","enabled":true,"route":route,"name":"Laptop"},
        {"id":"direct","address":"10.31.2.40","enabled":true,"route":"BYPASS","name":"Fixed"}],
        "rules":[{"id":"r1","members":["pc"],"condition":{"kind":"DOMAIN","value":"laptop.org"},
            "target":"DIRECT","enabled":true,"name":"Laptop only"}]});
    let state = json!({"id":"0000000000000000","modules":{"network":net},
        "preview":{"rules":["private-preview"]},
        "view":{"network":net,"scenarios":[{"id":"1111111111111111","name":"Personal"},
            {"id":"0000000000000000","name":"Common"}],
            "rules":[{"type":"SRC-IP-CIDR","payload":"10.31.2.40/32","target":"DIRECT"},
                {"type":"SUB-RULE","payload":"(SRC-IP-CIDR,10.31.2.35/32)","target":name},
                {"type":"DOMAIN","payload":"shared.org","target":"DIRECT"}],
            "nodes":[{"label":"VPN","url":"secret","password":"secret"}],"subs":[{"url":"secret"}]}});
    let cfg = json!({"sub-rules":{(name):["DOMAIN,laptop.org,DIRECT","MATCH,DIRECT"],
        (personal::branch(route)):["DOMAIN,other.org,REJECT","MATCH,DIRECT"]}});
    let snapshot = Snapshot::new(&state, &cfg).unwrap();
    for (ip, mode, expected, hidden) in [
        (
            "10.31.2.35",
            "personal",
            "laptop.org",
            vec!["other.org", "shared.org"],
        ),
        (
            "10.31.2.36",
            "personal",
            "other.org",
            vec!["laptop.org", "shared.org"],
        ),
        (
            "10.31.2.40",
            "fixed",
            "DIRECT",
            vec!["other.org", "laptop.org", "shared.org"],
        ),
        (
            "10.31.2.99",
            "shared",
            "shared.org",
            vec!["other.org", "laptop.org", "10.31.2.35", "10.31.2.40"],
        ),
    ] {
        let view = snapshot.view(ip.parse().unwrap(), false).unwrap();
        assert_eq!(view["mode"], mode);
        assert!(view.to_string().contains(expected));
        for s in hidden.into_iter().chain([
            "secret",
            "private-preview",
            "clients",
            "Other devices",
            "Laptop",
        ]) {
            assert!(!view.to_string().contains(s))
        }
    }
    let reader = snapshot
        .view("10.31.2.35".parse().unwrap(), true)
        .unwrap()
        .to_string();
    assert!(
        reader.contains("Other devices")
            && !reader.contains("secret")
            && !reader.contains("private-preview")
    );
}
