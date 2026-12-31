//! Read-only diagnostics. Only the local controller evaluates rules. Nothing
//! from the request is used to construct an outbound URL or resolve a host.
mod health;
use crate::{native, personal};
use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::BufReader;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

type Checked<T> = Result<T, &'static str>;
const CORE: &str = "http://127.0.0.1:9090";
const UNAVAILABLE: &str = "Нет ответа от Mihomo. Проверьте состояние ядра.";
const UNSUPPORTED: &str = "Для трассировки требуется Mihomo с поддержкой диагностики.";
const INVALID: &str = "Проверьте параметры трассировки.";
const CHANGED: &str = "Конфигурация меняется. Повторите проверку.";
static TRACING: Mutex<()> = Mutex::new(());
static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .into()
});

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn safe(s: &str) -> String {
    if s.contains("://") || s.contains('@') || s.chars().any(char::is_control) {
        return "…".into();
    }
    s.chars().take(384).collect()
}

#[derive(Default)]
pub(crate) struct Labels {
    scenarios: HashMap<String, String>,
    routes: HashMap<String, String>,
    members: HashMap<String, HashMap<String, String>>,
}
impl Labels {
    pub(crate) fn from_view(view: &Value) -> Self {
        let mut labels = Self::default();
        for row in list(&view["scenarios"]) {
            let (id, name) = (text(&row["id"]), text(&row["name"]));
            if !id.is_empty() && !name.is_empty() {
                labels.scenarios.insert(id.into(), safe(name));
            }
        }
        for row in list(&view["network"]["targets"])
            .iter()
            .chain(list(&view["targets"]))
            .chain(list(&view["nodes"]))
        {
            let key = row["channel"]
                .as_str()
                .unwrap_or_else(|| text(&row["value"]));
            let label = text(&row["label"]);
            if !key.is_empty()
                && !label.is_empty()
                && !matches!(key, "TRANSIT" | "SELECTOR" | "DIRECT" | "REJECT")
            {
                labels.routes.insert(key.into(), safe(label));
            }
        }
        // Server tags can recur in other subscriptions. Resolve only inside
        // the profile recorded in the chain, never via today's selector.
        use sha2::{Digest, Sha256};
        for node in list(&view["nodes"]) {
            let key = text(&node["channel"]);
            let label = text(&node["label"]);
            let subscription = text(&node["subscription"]);
            if !subscription.is_empty() && !label.is_empty() && !key.is_empty() {
                labels
                    .routes
                    .insert(key.into(), safe(&format!("{subscription} · {label}")));
            }
            let profile = text(&node["name"]);
            if node["profile"] != true || !profile.starts_with("profile-") {
                continue;
            }
            let meta = &view["profiles_meta"][text(&node["scenario_id"])];
            let group = text(&meta["group"]);
            if !group.is_empty() {
                labels.routes.insert(profile.into(), safe(group));
            }
            for (tag, display) in meta["names"].as_object().into_iter().flatten() {
                if text(display).is_empty() {
                    continue;
                }
                let suffix = format!("{:x}", Sha256::digest(tag.as_bytes()));
                // PROFILE-OUT-N is the probe alias, not the name shown on
                // the VPN and balancing pages. Those display the member tag.
                let emitted = text(display);
                let name = if emitted.starts_with("PROFILE-OUT-") {
                    tag.as_str()
                } else {
                    emitted
                };
                labels
                    .members
                    .entry(profile.into())
                    .or_default()
                    .insert(format!("PROFILE-PICK-{}", &suffix[..16]), safe(name));
            }
        }
        labels
    }
    fn scenario(&self, id: &str) -> String {
        self.scenarios.get(id).cloned().unwrap_or_else(|| safe(id))
    }
    fn route(&self, key: &str) -> String {
        safe(crate::automation::route_title(key, self.routes.get(key).map(String::as_str).unwrap_or(key)))
    }
    fn target(&self, step: &Value) -> String {
        if step["kind"] == "SubRules" && !text(&step["scenario"]).is_empty() {
            return text(&step["scenario"]).into();
        }
        self.route(text(&step["target"]))
    }
}

#[derive(Default, Serialize)]
struct Query {
    client: String,
    host: String,
    ip: String,
    port: u16,
    source_port: u16,
    network: String,
    protocol: String,
}
impl Query {
    fn parse(args: &Value) -> Checked<Self> {
        let field = |key: &str| match &args[key] {
            Value::Null => Ok(""),
            Value::String(s) if s.len() <= 512 => Ok(s.trim()),
            _ => Err(INVALID),
        };
        let port = |key: &str| -> Checked<u16> {
            let v = &args[key];
            if v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty()) {
                return Ok(0);
            }
            let n = if let Some(n) = v.as_u64() {
                u16::try_from(n).ok()
            } else {
                field(key)?.parse().ok()
            };
            n.filter(|&n| n > 0).ok_or("Укажите порт от 1 до 65535.")
        };
        let addr = |key: &str| -> Checked<String> {
            let s = field(key)?;
            if s.is_empty() {
                Ok(String::new())
            } else {
                s.parse::<IpAddr>()
                    .map(|ip| ip.to_string())
                    .map_err(|_| "Укажите IP-адрес.")
            }
        };
        let mut q = Self {
            client: addr("client")?,
            ip: addr("ip")?,
            port: port("port")?,
            source_port: port("source_port")?,
            network: field("network")?.to_ascii_lowercase(),
            protocol: field("protocol")?.to_ascii_lowercase(),
            ..Default::default()
        };
        if !matches!(q.network.as_str(), "" | "tcp" | "udp")
            || !matches!(q.protocol.as_str(), "" | "bittorrent" | "other")
        {
            return Err(INVALID);
        }
        let dst = field("destination")?;
        if let Ok(ip) = dst.parse::<IpAddr>() {
            if !q.ip.is_empty() && q.ip != ip.to_string() {
                return Err(INVALID);
            }
            q.ip = ip.to_string();
        } else if !dst.is_empty() {
            let name = dst.strip_suffix('.').unwrap_or(dst);
            if name
                .chars()
                .any(|c| !c.is_alphanumeric() && !matches!(c, '.' | '-' | '_'))
            {
                return Err(INVALID);
            }
            let Ok(url::Host::Domain(host)) = url::Host::parse(name) else {
                return Err(INVALID);
            };
            if host.len() > 253
                || host
                    .split('.')
                    .any(|s| s.is_empty() || s.len() > 63 || s.starts_with('-') || s.ends_with('-'))
            {
                return Err(INVALID);
            }
            q.host = host;
        }
        Ok(q)
    }
}

fn read_body<T: serde::de::DeserializeOwned>(
    mut res: ureq::http::Response<ureq::Body>,
    limit: u64,
) -> Checked<T> {
    if res.status().as_u16() != 200 {
        return Err(UNAVAILABLE);
    }
    let r = res.body_mut().with_config().limit(limit).reader();
    serde_json::from_reader(BufReader::new(r))
        .map_err(|_| "Ответ ядра повреждён или слишком велик.")
}

// Only expose fields needed by the monitor. In particular do not forward
// inbound users, process names, credentials, or the full controller response.
fn flow(v: &Value, labels: &Labels) -> Value {
    let m = &v["metadata"];
    let mut scenario_id = "";
    let mut truncated = v["uvpncPathTruncated"] == true;
    let path:Vec<_>=list(&v["uvpncPath"]).iter().take(12).map(|p|{
        let id=text(&p["scenarioId"]);
        if !id.is_empty(){scenario_id=id;}
        let mut step=json!({"table":safe(text(&p["table"])),"index":p["index"].as_u64().unwrap_or_default(),
          "kind":safe(text(&p["kind"])),"payload":safe(text(&p["payload"])),"target":safe(text(&p["target"])),
          "scenario":labels.scenario(id),"scenario_id":id});
        if let Some(uid)=p["ruleId"].as_str().filter(|k| crate::rule_ids::valid(k)) {
            step["rule_uid"]=uid.into();
        }
        step["target_label"]=labels.target(&step).into();
        step
    }).collect();
    truncated |= list(&v["uvpncPath"]).len() > 12 || list(&v["chains"]).len() > 32;
    let mut profile = None;
    let chain: Vec<_> = list(&v["chains"])
        .iter()
        .rev()
        .take(32)
        .filter_map(Value::as_str)
        .map(|s| {
            if s.starts_with("profile-") {
                profile = labels.members.get(s)
            }
            profile
                .and_then(|m| m.get(s))
                .cloned()
                .unwrap_or_else(|| labels.route(s))
        })
        .collect();
    let port = |v: &Value| {
        v.as_str()
            .and_then(|s| s.parse::<u16>().ok())
            .or_else(|| v.as_u64().and_then(|n| n.try_into().ok()))
            .unwrap_or(0)
    };
    let host = if text(&m["host"]).is_empty() {
        text(&m["sniffHost"])
    } else {
        text(&m["host"])
    };
    let route = path
        .last()
        .map(|p| labels.route(text(&p["target"])))
        .unwrap_or_default();
    json!({"id":safe(text(&v["id"])),"source":safe(text(&m["sourceIP"])),"source_port":port(&m["sourcePort"]),
        "host":safe(host),"ip":safe(text(&m["destinationIP"])),"port":port(&m["destinationPort"]),
        "network":safe(text(&m["network"])),"protocol":safe(text(&m["appProtocol"])),
        "inbound": ([text(&m["type"]),text(&m["inboundName"])].into_iter().filter(|s|!s.is_empty()).map(safe).collect::<Vec<_>>().join(" · ")),
        "dns_mode":safe(text(&m["dnsMode"])),"start":safe(text(&v["start"])),
        "download":v["download"].as_u64().unwrap_or_default(),"upload":v["upload"].as_u64().unwrap_or_default(),
        "rule":safe(text(&v["rule"])),"payload":if path.is_empty(){safe(text(&v["rulePayload"]))}else{String::new()},
        "chain":chain,"path":path,"route":route,"scenario":labels.scenario(scenario_id),
        "scenario_id":scenario_id,"path_truncated":truncated})
}

#[derive(Default)]
struct Snapshot {
    rows: Vec<Value>,
    total: usize,
}
impl Snapshot {
    fn result(self) -> Value {
        json!({"ok":true,"total":self.total,"truncated":self.total>self.rows.len(),"rows":self.rows})
    }
}
impl<'de> Deserialize<'de> for Snapshot {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Rows;
        impl<'de> Visitor<'de> for Rows {
            type Value = Snapshot;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("Mihomo connections")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Snapshot, A::Error> {
                let mut out = Snapshot::default();
                let labels = native::diagnostic_labels();
                let mut remaining = 4 * 1024 * 1024usize;
                while let Some(item) = seq.next_element::<Value>()? {
                    out.total += 1;
                    if out.rows.len() < 4096 && remaining > 0 {
                        let row = flow(&item, &labels);
                        let len = row.to_string().len();
                        if len <= remaining {
                            out.rows.push(row)
                        }
                        remaining = remaining.saturating_sub(len);
                    }
                }
                Ok(out)
            }
        }
        d.deserialize_seq(Rows)
    }
}

#[derive(Deserialize)]
struct Report {
    connections: Option<Snapshot>,
}
pub(crate) fn connections() -> Checked<Value> {
    let res = HTTP
        .get(format!("{CORE}/connections"))
        .call()
        .map_err(|_| UNAVAILABLE)?;
    let report: Report = read_body(res, 16 * 1024 * 1024)?;
    Ok(report.connections.unwrap_or_default().result())
}

// Selectors have a known current choice. Health checks, hashing and balancing
// are stateful, so a dry run must stop at these groups without selecting a node.
fn chain(target: &str, proxies: &Value, labels: &Labels) -> (Vec<String>, bool) {
    let mut name = target;
    let mut seen = BTreeSet::new();
    let mut hops = Vec::new();
    while !name.is_empty() && hops.len() < 16 && seen.insert(name) {
        hops.push(labels.route(name));
        if matches!(name, "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS") {
            return (hops, false);
        }
        let proxy = &proxies["proxies"][name];
        if proxy["type"] != "Selector" {
            return (
                hops,
                proxy.is_null()
                    || proxy["all"].is_array()
                    || matches!(
                        text(&proxy["type"]),
                        "LoadBalance" | "URLTest" | "Fallback" | "Smart"
                    ),
            );
        }
        name = text(&proxy["now"]);
    }
    (hops, true)
}
// A row number is meaningful only in the applied table that produced it.
// Carry stable IDs for shared rules and manual routes across draft reorders.
fn rule_owner<'a>(step: &Value, view: &'a Value) -> Option<(&'static str, &'a Value)> {
    if text(&step["table"]).is_empty() {
        let n = &view["network"];
        let start = n["route_start"].as_u64().unwrap_or_default();
        if let Some(offset) = step["index"]
            .as_u64()
            .and_then(|i| i.checked_sub(start + 1))
        {
            if let Some(owner) = n["route_owners"][offset as usize].as_i64() {
                return match owner {
                    1.. => Some(("rule_id", &n["rules"][owner as usize - 1])),
                    0 => None,
                    _ => Some(("route_id", &n["routes"][owner.unsigned_abs() as usize - 1])),
                };
            }
        }
    }
    None
}
fn decorate(result: &mut Value, state: &Value, proxies: &Value, labels: &Labels) -> Checked<()> {
    let view = &state["view"];
    let mut tables = HashMap::from([(String::new(), text(&state["id"]))]);
    for row in list(&state["modules"]["network"]["clients"]) {
        let route = text(&row["route"]);
        if let Ok((id, _)) = personal::parse(route) {
            tables.insert(personal::branch(route), id);
        }
    }
    for (id, group) in view["personal"].as_object().into_iter().flatten() {
        for name in list(&group["branches"]).iter().filter_map(Value::as_str) {
            tables.insert(name.to_owned(), id.as_str());
        }
    }
    for step in result["steps"].as_array_mut().ok_or(UNSUPPORTED)? {
        let table = if step["kind"] == "SubRules" && text(&step["table"]).is_empty() {
            text(&step["target"])
        } else {
            text(&step["table"])
        };
        let id = tables.get(table).copied().unwrap_or_default();
        step["scenario_id"] = id.into();
        if let Some(uid) = step["ruleId"].as_str().filter(|k| crate::rule_ids::valid(k)) {
            step["rule_uid"] = uid.into();
        }
        step.as_object_mut().ok_or(UNSUPPORTED)?.remove("ruleId");
        step["scenario"] = labels.scenario(id).into();
        let mut name = "";
        if let Some(uid) = step["rule_uid"].as_str() {
            let entry = &view["rule_book"][uid];
            name = text(&entry["name"]);
            match text(&entry["origin"]) {
                "rule" => step["rule_id"] = entry["editor"].clone(),
                "route" => step["route_id"] = entry["editor"].clone(),
                _ => {}
            }
        } else if let Some((field, row)) = rule_owner(step, view) {
            step[field] = row["id"].clone();
            name = text(&row["name"]);
        }
        if name.is_empty() && step["kind"] == "RuleSet" {
            name = text(&view["rule_labels"][text(&step["payload"])]);
        }
        step["target_label"] = labels.target(step).into();
        step["rule_name"] = safe(name).into();
        if matches!(text(&step["state"]), "match" | "possible") && step["kind"] != "SubRules" {
            let (hops, dynamic) = chain(text(&step["target"]), proxies, labels);
            step["chain"] = hops.into();
            step["dynamic"] = dynamic.into();
        }
        for field in ["target", "payload", "table"] {
            step[field] = safe(text(&step[field])).into()
        }
    }
    Ok(())
}
fn policy(q: &Query, state: &Value, labels: &Labels) -> Checked<Value> {
    let net = &state["modules"]["network"];
    let view = &state["view"];
    let mut entry =
        json!({"mode":"conditional","client":q.client,"certain":false,"router_path":[]});
    if q.client.is_empty() {
        let mut sources = BTreeSet::new();
        for row in list(&net["clients"])
            .iter()
            .filter(|r| r["enabled"] != false)
        {
            let route = text(&row["route"]);
            let id = match route {
                "" | "RULES" => text(&state["id"]),
                _ => personal::parse(route).map(|(id, _)| id).unwrap_or_default(),
            };
            let name = if id.is_empty() {
                labels.route(route)
            } else {
                labels.scenario(id)
            };
            sources.insert((text(&row["address"]).to_owned(), name, id));
        }
        if crate::router::configured() {
            if let Ok(active) = crate::router::clients() {
                if active["live"] == true {
                    for row in list(&active["clients"])
                        .iter()
                        .filter(|r| r["active"] == true && r["list"] == crate::install_profile::lan())
                    {
                        let id = text(&state["id"]);
                        sources.insert((text(&row["address"]).to_owned(), labels.scenario(id), id));
                    }
                }
            }
        }
        entry["sources"] = sources
            .iter()
            .map(|(address, name, _)| format!("{address} → {name}"))
            .collect::<Vec<_>>()
            .into();
        entry["source_refs"] = sources
            .iter()
            .map(|(address, name, id)| json!({"address":address,"name":name,"scenario_id":id}))
            .collect::<Vec<_>>()
            .into();
        entry["reason"] = "Без IP клиента показаны возможные пути для разных политик.".into();
        return Ok(entry);
    }
    if q.client.parse::<Ipv4Addr>().is_err() {
        entry["mode"] = "unknown".into();
        entry["reason"] = "Проверка входа RouterOS доступна только для IPv4.".into();
        return Ok(entry);
    }
    let choice = crate::network::run(net, "lookup", &json!({"address":q.client}), view)?;
    let row = &choice["client"];
    entry["source"] = row["address"].clone();
    let route = text(&row["route"]);
    if let Ok((id, channel)) = personal::parse(route) {
        let group = &view["personal"][id];
        entry["mode"] = "personal".into();
        entry["scenario_id"] = id.into();
        entry["scenario"] = labels.scenario(id).into();
        entry["channel"] = labels
            .route(channel.unwrap_or_else(|| text(&group["channels"][0])))
            .into();
        entry["dns"] = group["dns_modes"][text(&row["table"])]
            .as_str()
            .or_else(|| group["mode"].as_str())
            .or_else(|| state["overrides"][id]["mode"].as_str())
            .map(str::to_owned)
            .or_else(|| native::boot_dns_mode(id, route))
            .into();
    } else {
        let general = matches!(route, "" | "RULES");
        entry["mode"] = if general { "general" } else { "forced" }.into();
        if general {
            entry["scenario_id"] = state["id"].clone();
            entry["scenario"] = labels.scenario(text(&state["id"])).into();
        }
        entry["channel"] = labels
            .route(if general {
                text(&state["channel"])
            } else {
                route
            })
            .into();
        entry["dns"] = view["settings"]["mode"].clone();
    }
    Ok(entry)
}
fn ingress(q: &Query, state: &Value, labels: &Labels) -> Checked<Value> {
    let mut entry = policy(q, state, labels)?;
    if q.client.parse::<Ipv4Addr>().is_ok() {
        match crate::router::diagnose(&q.client, &q.ip, q.port, &q.network) {
            Ok(path) => {
                if !text(&path["mode"]).is_empty() {
                    entry["mode"] = path["mode"].clone()
                }
                for k in ["reason", "certain", "router_path"] {
                    entry[k] = path[k].clone()
                }
                if entry["source"].is_null() {
                    entry["source"] = path["source"].clone()
                }
            }
            Err(_) => {
                entry["reason"] = "Нет данных RouterOS. Показана проверка правил ядра.".into()
            }
        }
    }
    Ok(entry)
}

fn core_trace(q: &Query) -> Checked<Value> {
    let body = serde_json::to_vec(q).map_err(|_| INVALID)?;
    let res = HTTP
        .post(format!("{CORE}/connections/uvpnc-trace"))
        .header("Content-Type", "application/json")
        .send(body.as_slice())
        .map_err(|e| match e {
            ureq::Error::StatusCode(400) => INVALID,
            ureq::Error::StatusCode(404 | 405) => UNSUPPORTED,
            _ => UNAVAILABLE,
        })?;
    read_body(res, 2 * 1024 * 1024)
}

fn trace(args: &Value) -> Checked<Value> {
    let q = Query::parse(args)?;
    let _tracing = TRACING
        .try_lock()
        .map_err(|_| "Трассировка уже выполняется.")?;
    let state = {
        let _guard = native::CHANGE.try_lock().map_err(|_| CHANGED)?;
        native::read(native::ACTIVE)?
    };
    let labels = Labels::from_view(&state["view"]);
    let entry = ingress(&q, &state, &labels)?;
    let mut result = if matches!(text(&entry["mode"]), "bypass" | "dns") && entry["certain"] == true
    {
        json!({"steps":[],"truncated":false})
    } else {
        let mut result = core_trace(&q)?;
        let proxies = HTTP
            .get(format!("{CORE}/proxies"))
            .call()
            .ok()
            .and_then(|r| read_body::<Value>(r, 4 * 1024 * 1024).ok())
            .unwrap_or_default();
        decorate(&mut result, &state, &proxies, &labels)?;
        result
    };
    // Never splice a selector or rule name from a concurrently applied revision.
    let _guard = native::CHANGE.try_lock().map_err(|_| CHANGED)?;
    let current = native::read(native::ACTIVE)?;
    if ["generation", "id", "channel"]
        .iter()
        .any(|k| state[*k] != current[*k])
    {
        return Err(CHANGED);
    }
    result["ok"] = true.into();
    result["pending"] = (state["staged"].is_object() || !state["view"]["draft"].is_null()).into();
    result["ingress"] = entry;
    Ok(result)
}
pub(crate) fn run(args: &Value) -> Checked<Value> {
    match text(&args["action"]) {
        "health" => health::run(args),
        "trace" => trace(&args["args"]),
        "connections" => connections(),
        _ => Err(INVALID),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_are_scoped_by_profile() {
        let labels = Labels::from_view(&json!({"nodes":[
          {"name":"profile-a","profile":true,"scenario_id":"A","label":"A","channel":"CHANNEL-A","subscription":"Sub"},
          {"name":"profile-b","profile":true,"scenario_id":"B"}],
          "profiles_meta":{"A":{"group":"pool","names":{"a":"first"}},"B":{"names":{"a":"second"}}}}));
        let row = flow(
            &json!({"chains":["PROFILE-PICK-ca978112ca1bbdca","profile-a","CHANNEL-A"]}),
            &labels,
        );
        assert_eq!(row["chain"], json!(["Sub · A", "pool", "first"]));
        let labels = Labels::from_view(
            &json!({"nodes":[{"name":"profile-a","profile":true,"scenario_id":"A"}],
          "profiles_meta":{"A":{"names":{"a":"PROFILE-OUT-2"}}}}),
        );
        let row = flow(
            &json!({"chains":["PROFILE-PICK-ca978112ca1bbdca","profile-a"]}),
            &labels,
        );
        assert_eq!(row["chain"][1], "a");
    }
    #[test]
    fn partial_input_and_destinations() {
        let q = Query::parse(&json!({"port":"443"})).unwrap();
        assert_eq!(q.port, 443);
        assert!(
            q.host.is_empty() && q.ip.is_empty() && q.client.is_empty() && q.network.is_empty()
        );
        let q=Query::parse(&json!({"client":"192.0.2.1","destination":"Пример.рф.","ip":"2001:db8::1","network":"UDP","source_port":54321})).unwrap();
        assert_eq!(q.host, "xn--e1afmkfd.xn--p1ai");
        assert_eq!(q.source_port, 54321);
        assert_eq!(q.network, "udp");
        assert_eq!(
            Query::parse(&json!({"destination":"2001:db8::1"}))
                .unwrap()
                .ip,
            "2001:db8::1"
        );
        for bad in [
            json!({"client":"192.168.10.0/24"}),
            json!({"network":"ICMP"}),
            json!({"port":65536}),
            json!({"port":0}),
            json!({"destination":"https://example.org"}),
            json!({"destination":"10.0.0.1","ip":"10.0.0.2"}),
            json!({"ip":"domain"}),
            json!({"protocol":"bad"}),
        ] {
            assert!(Query::parse(&bad).is_err());
        }
    }
    #[test]
    fn project_only_observed_data_and_keep_historical_ids() {
        let v = json!({"id":"session","metadata":{"sourcePort":"10556","destinationPort":"443","sourceIP":"192.0.2.3","destinationIP":"203.0.113.1","network":"tcp","host":"test.example","inboundUser":"secret","processPath":"secret"},
            "chains":["node","POOL","SELECTOR"],"uvpncPath":[{"kind":"SubRules","target":"branch","index":12,"scenarioId":"old"},{"kind":"Match","table":"branch","index":1,"target":"POOL","scenarioId":"old"}]});
        let labels = Labels::from_view(&json!({"scenarios":[{"id":"now","name":"Other"}]}));
        let out = flow(&v, &labels);
        assert_eq!(out["scenario"], "old");
        assert_eq!(out["scenario_id"], "old");
        assert_eq!(out["path"][1]["scenario_id"], "old");
        assert_eq!(out["path"][1]["target"], "POOL");
        assert_eq!(out["chain"], json!(["SELECTOR", "POOL", "node"]));
        assert_eq!(out["port"], 443);
        assert!(!out.to_string().contains("secret"));
        let legacy = flow(&json!({"rule":"Match"}), &labels);
        assert!(list(&legacy["path"]).is_empty());
        assert_eq!(legacy["scenario"], "");
    }
    #[test]
    fn snapshot_exceeds_legacy_log_limit() {
        let many = json!({"connections":vec![json!({"id":"one","chains":null});415]});
        let v = serde_json::from_value::<Report>(many)
            .unwrap()
            .connections
            .unwrap()
            .result();
        assert_eq!(v["total"], 415);
        assert_eq!(v["truncated"], false);
        assert_eq!(v["rows"][414]["id"], "one");
    }
    #[test]
    fn identity_beats_the_current_position_and_unknown_ids_do_not_bind() {
        let uid = "a".repeat(32);
        let removed = "b".repeat(32);
        let state = json!({"id":"main","view":{
          "network":{"route_start":0,"route_owners":[1],"rules":[{"id":"wrong"}]},
          "rule_book":{(uid.clone()):{"origin":"rule","editor":"right","name":"Edited"}}
        }});
        let mut data = json!({"steps":[
          {"ruleId":uid,"index":1,"kind":"AND","state":"miss"},
          {"ruleId":removed,"index":1,"kind":"AND","state":"miss"}
        ]});
        decorate(&mut data,&state,&json!({}),&Labels::default()).unwrap();
        let rows=&data["steps"];
        assert_eq!(rows[0]["rule_uid"],uid);
        assert_eq!(rows[0]["rule_id"],"right");
        assert_eq!(rows[0]["rule_name"],"Edited");
        assert_eq!(rows[1]["rule_uid"],removed);
        assert!(rows[1]["rule_id"].is_null());
        let record=flow(&json!({"uvpncPath":[{"ruleId":uid,"payload":"…","kind":"OR","index":1}]}),&Labels::default());
        assert_eq!(record["path"][0]["rule_uid"],uid);
    }

    #[test]
    fn applied_branch_and_dynamic_selector() {
        let route = "SCENARIO:1111111111111111:CHANNEL-red";
        let key = personal::branch(route);
        let state = json!({"id":"main","view":{"scenarios":[{"id":"main","name":"General"},{"id":"1111111111111111","name":"Private"}],
          "network":{"route_start":2,"route_owners":[0,1,-1],"rules":[{"id":"rule1","name":"web"}],"routes":[{"id":"route1","name":"LAN"}]}},
          "modules":{"network":{"clients":[{"route":route}]}}});
        let mut result = json!({"steps":[{"index":3,"kind":"SubRules","table":"","state":"branch","target":key},
            {"index":1,"kind":"Match","table":key,"target":"SELECTOR","state":"match"},
            {"index":4,"kind":"Domain","state":"miss"},{"index":5,"kind":"IPCIDR","state":"miss"}]});
        let proxies = json!({"proxies":{"SELECTOR":{"type":"Selector","now":"POOL"},"POOL":{"type":"LoadBalance","now":"do-not-guess"}}});
        decorate(
            &mut result,
            &state,
            &proxies,
            &Labels::from_view(&state["view"]),
        )
        .unwrap();
        let s = &result["steps"];
        assert_eq!(s[0]["scenario"], "Private");
        assert_eq!(s[0]["scenario_id"], "1111111111111111");
        assert_eq!(s[1]["scenario_id"], "1111111111111111");
        assert_eq!(s[2]["rule_id"], "rule1");
        assert_eq!(s[3]["route_id"], "route1");
        assert_eq!(s[1]["scenario"], "Private");
        assert_eq!(s[1]["dynamic"], true);
        assert_eq!(s[1]["chain"], json!(["SELECTOR", "POOL"]));
        assert_eq!(s[2]["rule_name"], "web");
        assert_eq!(s[3]["rule_name"], "LAN");
    }
}
