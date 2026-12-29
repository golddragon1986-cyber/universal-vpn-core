//! Public and reader views of the committed policy. No draft, arbitrary
//! operation, raw native status, profile, resolver URL or credential is sent.
use super::{failure, send_json};
use crate::{native, network, personal};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{self, Write},
    net::IpAddr,
    sync::{Arc, Mutex, RwLock},
};

static CURRENT: RwLock<Option<Snapshot>> = RwLock::new(None);
static SCAN: Mutex<()> = Mutex::new(());
struct Snapshot {
    assignments: Vec<(u32, u32, String)>,
    shared: Vec<Rule>,
    guards: usize,
    tables: HashMap<String, Vec<Rule>>,
    providers: HashMap<String, Arc<Value>>,
    dns: HashMap<String, Value>,
    quotas: Value,
    enabled: usize,
    reader: Value,
}
struct Scope<'a> {
    id: &'a str,
    branch: String,
    rules: &'a [Rule],
    fixed: Option<&'a str>,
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
    no_resolve: bool,
    origin: &'static str,
    name: Option<String>,
    dns: Option<String>,
    export: bool,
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
            no_resolve: false,
            origin: "rows",
            name: None,
            dns: None,
            export: false,
        })
    }
    fn annotate(&mut self, view: &Value, id: &Value) {
        let Some(id) = id.as_str() else { return };
        let meta = &view["rule_book"][id];
        self.origin = match meta["origin"].as_str() {
            Some("system") => "system",
            Some("rule") => "rule",
            Some("route") => "route",
            Some("extra") => "extra",
            Some("default") => "default",
            _ => "rows",
        };
        if self.expr.contains("SRC-IP") {
            return;
        }
        let index = meta["index"].as_u64().unwrap_or(u32::MAX as u64) as usize;
        let original = match self.origin {
            "rule" => &view["network"]["rules"][index],
            "route" => &view["network"]["routes"][index],
            "rows" if meta["scenario"] == view["active"] => {
                &view["settings"]["legacy"]["document"]["rules"][index]
            }
            _ => &Value::Null,
        };
        let name = text(&original["name"]);
        if !name.is_empty() && name != "…" {
            self.name = Some(name.to_owned())
        }
        self.dns = original["dns_answer"]
            .as_str()
            .filter(|s| matches!(*s, "auto" | "fake-ip" | "real-ip"))
            .map(str::to_owned);
        self.export = original["routeros_export"] == true || original["export"] == true;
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
        let expr = clean(&expr);
        let mut row = json!({"condition":expr,"target":self.target,"no_resolve":self.no_resolve});
        row["origin"] = self.origin.into();
        if let Some(name) = &self.name {
            row["name"] = name.as_str().into()
        }
        if let Some(mode) = &self.dns {
            row["dns_answer"] = mode.as_str().into()
        }
        if self.export {
            row["routeros_export"] = true.into()
        }
        // Use the same parsed, source-filtered expression for both the UI
        // and the server-side set permission check.
        if expr.contains("RULE-SET,") {
            if let Ok(tree) = crate::scenario::parse(expr) {
                let mut sets = Vec::new();
                collect_sets(&tree, &mut sets);
                row["sets"] = json!(sets);
            }
        }
        Some(row)
    }
}
fn collect_sets<'a>(tree: &'a Value, sets: &mut Vec<&'a str>) {
    if tree["kind"] == "RULE-SET" {
        let key = text(&tree["value"]);
        if key != "" && key != "…" && !sets.contains(&key) {
            sets.push(key)
        }
    }
    for child in list(&tree["children"]) {
        collect_sets(child, sets)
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
        "scenarios":records(list(&v["scenarios"]).iter(),&["id","name","builtin","custom","kind"]),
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
fn dns_summary(dns: &Value, scenario: &Value) -> Value {
    let mode = text(&dns["enhanced-mode"]);
    let local = scenario.as_str().unwrap_or(mode);
    let fake = mode == "fake-ip"
        && (dns["fake-ip-filter-mode"] != "rule"
            || list(&dns["fake-ip-filter"])
                .iter()
                .any(|r| r == "MATCH,fake-ip"));
    json!({"scenario":clean(local),"effective":mode,"fake_default":fake})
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
            if let Some(mut item) = Rule::new(&expr, r["target"].as_str()?) {
                item.no_resolve = r["no_resolve"] == true;
                item.annotate(view, &r["rule_uid"]);
                if i < start {
                    item.origin = "system"
                }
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
            for (index, line) in list(lines).iter().enumerate() {
                let (expr, target, no_resolve) = crate::scenario::pieces(line.as_str()?).ok()?;
                if let Some(mut item) = Rule::new(expr, target) {
                    item.no_resolve = no_resolve;
                    item.annotate(view, &cfg["uvpnc-rule-ids"][name][index]);
                    rows.push(item)
                }
            }
            tables.insert(name.clone(), rows);
        }
        let sizes: HashMap<_, _> = list(&view["geodata"])
            .iter()
            .filter_map(|row| Some((row["key"].as_str()?, row["bytes"].as_u64()?)))
            .collect();
        let providers = cfg["rule-providers"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(_, p)| matches!(p["type"].as_str(), Some("inline" | "file")))
            .map(|(key, p)| {
                (
                    key.clone(),
                    Arc::new(json!({"behavior":p["behavior"],"type":p["type"],"bytes":sizes.get(key.as_str()),
                "format":p["format"],"path":p["path"],"payload":p["payload"]})),
                )
            })
            .collect();
        let mut dns = HashMap::new();
        dns.insert(
            String::new(),
            dns_summary(&cfg["dns"], &view["settings"]["mode"]),
        );
        for item in list(&cfg[personal::DNS]) {
            if let Some(key) = item["name"].as_str() {
                dns.insert(key.to_owned(), dns_summary(&item["dns"], &Value::Null));
            }
        }
        // Quota refresh needs the internal subscription ID. Only the summary
        // fields are projected to the browser, never the ID or source URLs.
        let quotas = json!({"revision":view["revision"],
            "subs":records(list(&view["subs"]).iter(),&["id","name","count","enabled","used_bytes","total_bytes","expire","updated","usage_updated"])});
        let enabled = list(&view["nodes"])
            .iter()
            .filter(|n| n["enabled"] == true && n["name"] != "DIRECT")
            .count();
        Some(Self {
            assignments,
            shared,
            guards,
            tables,
            providers,
            quotas,
            dns,
            enabled,
            reader: reader_view(state),
        })
    }
    fn assignment(&self, ip: IpAddr) -> Option<&str> {
        let IpAddr::V4(addr) = ip else { return None };
        let n = u32::from(addr);
        Some(
            self.assignments
                .iter()
                .find(|(lo, hi, _)| *lo <= n && n <= *hi)
                .map_or("RULES", |(_, _, s)| s.as_str()),
        )
    }
    // One resolution for the card, rules, DNS and permitted rule sets.
    // A channel override by itself is not a personal scenario.
    fn scope(&self, ip: IpAddr) -> Option<Scope<'_>> {
        let assignment = self.assignment(ip)?;
        let route = assignment.split('#').next()?;
        if personal::is_route(route) {
            let (id, _) = personal::parse(route).ok()?;
            let branch = personal::branch(assignment);
            Some(Scope {
                id,
                rules: self.tables.get(&branch)?,
                branch,
                fixed: None,
            })
        } else {
            Some(Scope {
                id: text(&self.reader["active"]),
                branch: String::new(),
                rules: &self.shared[self.guards..],
                fixed: (route != "RULES").then(|| clean(route)),
            })
        }
    }
    fn card(&self, ip: IpAddr, scope: &Scope) -> Value {
        let mut data = json!({"ok":true,"ip":ip,
            "mode":if scope.branch.is_empty(){"shared"}else{"personal"},
            "scenario":scenario_name(&self.reader,scope.id)});
        if let Some(target) = scope.fixed {
            data["fixed_route"] = target.into()
        }
        data
    }
    fn home(&self, ip: IpAddr) -> Option<Value> {
        Some(self.card(ip, &self.scope(ip)?))
    }
    fn summary(&self, ip: IpAddr) -> Option<Value> {
        let scope = self.scope(ip)?;
        let mut data = self.card(ip, &scope);
        data["dns"] = self.dns.get(&scope.branch).cloned().unwrap_or_default();
        data["vpn_count"] = self.enabled.into();
        let mut quotas = self.quotas.clone();
        crate::vpn::usage(&mut quotas);
        data["subs"] = records(
            list(&quotas["subs"]).iter(),
            &[
                "name",
                "count",
                "enabled",
                "used_bytes",
                "total_bytes",
                "expire",
            ],
        );
        Some(data)
    }
    fn provider(&self, ip: IpAddr, key: &str) -> Option<Arc<Value>> {
        let IpAddr::V4(addr) = ip else { return None };
        let rules = self.scope(ip)?.rules;
        self.shared[..self.guards]
            .iter()
            .chain(rules)
            .filter(|r| r.expr.contains("RULE-SET,"))
            .filter_map(|r| r.show(u32::from(addr)))
            .any(|v| list(&v["sets"]).iter().any(|id| id == key))
            .then(|| self.providers.get(key).cloned())
            .flatten()
    }
    fn view(&self, ip: IpAddr, reader: bool) -> Option<Value> {
        let IpAddr::V4(addr) = ip else { return None };
        let scope = self.scope(ip)?;
        let rows: Vec<_> = self.shared[..self.guards]
            .iter()
            .chain(scope.rules)
            .filter_map(|r| r.show(u32::from(addr)))
            .collect();
        let mut result = self.card(ip, &scope);
        if let Some(item) = list(&self.reader["scenarios"])
            .iter()
            .find(|r| r["id"] == scope.id)
        {
            result["kind"] = text(&item["kind"]).into()
        }
        let mut providers = json!({});
        for key in rows
            .iter()
            .flat_map(|r| list(&r["sets"]))
            .filter_map(Value::as_str)
        {
            if let Some(p) = self.providers.get(key) {
                let inline = p["type"] == "inline";
                providers[key] = json!({"kind":text(&p["behavior"]),"bytes":p["bytes"].as_u64(),
                    "format":if inline{"inline"}else{text(&p["format"])},
                    "count":if inline{Some(list(&p["payload"]).len())}else{None}});
            }
        }
        result["providers"] = providers;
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
pub(super) fn summary(ip: IpAddr) -> Option<Value> {
    let mut data = CURRENT.read().ok()?.as_ref()?.summary(ip)?;
    data["traffic"] = crate::meter::client_sample(&ip.to_string());
    data["queue_count"] = crate::system::public_queue_count().into();
    data["uptime"] = native::uptime_seconds().into();
    Some(data)
}

// The dashboard sampler only contains aggregate rates and system readings.
// In particular, never attach the native per-channel history to this response.
pub(super) fn public_stats(mut stats: Value) -> Value {
    let mut safe = json!({"core_online":stats["core_online"],"sampled_at":stats["sampled_at"],
        "network":{"download":stats["network"]["download"].as_u64(),"upload":stats["network"]["upload"].as_u64()},
        "connections":list(&stats["connections"]).iter().take(3).map(Value::as_u64).collect::<Vec<_>>(),
        "system":{}});
    for k in [
        "core",
        "image",
        "panel",
        "resource_source",
        "resource_online",
        "model",
        "firmware",
        "architecture",
        "container_size",
        "storage_free",
        "storage_total",
    ] {
        let v = &stats["system"][k];
        safe["system"][k] = if v.is_string() {
            text(v).into()
        } else if v.is_boolean() || v.is_number() {
            v.clone()
        } else {
            Value::Null
        };
    }
    for key in ["traffic", "resources"] {
        if let Some(series) = stats.get_mut(key) {
            safe[key] = series.take()
        }
    }
    safe
}
pub(super) fn dashboard(w: &mut impl Write, ip: IpAddr) -> io::Result<()> {
    let Some(mut data) = summary(ip) else {
        return failure(w, "503 Service Unavailable");
    };
    data["stats"] = public_stats(crate::dashboard::snapshot());
    data["now"] = crate::dashboard::timestamp().into();
    send_json(w, "200 OK", data)
}
pub(super) fn respond(w: &mut impl Write, ip: IpAddr, reader: bool, op: &str) -> io::Result<()> {
    let mut data = if op == "stats" {
        json!({"ok":true,"ip":ip})
    } else {
        let Some(v) = CURRENT.read().ok().and_then(|s| {
            if op == "home" {
                s.as_ref()?.home(ip)
            } else {
                s.as_ref()?.view(ip, reader)
            }
        }) else {
            return failure(w, "503 Service Unavailable");
        };
        v
    };
    data["traffic"] = crate::meter::client_usage(&ip.to_string(), reader && op != "home");
    send_json(w, "200 OK", data)
}

const PAGE_SIZE: usize = 40;
// Scan only a local provider referenced by this peer's applied rule. Hold
// neither CURRENT nor the meter lock while decoding a potentially large MRS.
fn destination(line: &str, kind: &str) -> bool {
    if line.is_empty() || line.len() > 512 {
        return false;
    }
    let (kind, payload) = if kind == "classical" {
        let Some((kind, value)) = line.split_once(',') else {
            return false;
        };
        (kind, value.trim_end_matches(",no-resolve"))
    } else {
        (kind, line)
    };
    match kind {
        "domain" | "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" => {
            !payload.is_empty()
                && payload
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".+*_-".contains(&c))
        }
        "ipcidr" | "IP-CIDR" | "IP-CIDR6" => {
            let (addr, bits) = payload
                .split_once('/')
                .map_or((payload, None), |(a, b)| (a, Some(b)));
            let Ok(addr) = addr.parse::<IpAddr>() else {
                return false;
            };
            bits.is_none_or(|b| {
                b.parse::<u8>()
                    .is_ok_and(|n| n <= if addr.is_ipv4() { 32 } else { 128 })
            })
        }
        _ => false,
    }
}
fn entries_page(provider: &Value, page: usize, query: &str) -> Option<Value> {
    let kind = provider["behavior"].as_str()?;
    let start = page.checked_sub(1)?.checked_mul(PAGE_SIZE)?;
    let mut total = 0usize;
    let mut rows = Vec::new();
    let query = query.to_ascii_lowercase();
    crate::rule_lookup::visit_entries(provider, |raw| {
        let line = raw.trim();
        if !destination(line, kind)
            || (!query.is_empty() && !line.to_ascii_lowercase().contains(&query))
        {
            return;
        }
        if total >= start && rows.len() < PAGE_SIZE {
            rows.push(line.to_owned())
        }
        total += 1;
    })?;
    Some(json!({"ok":true,"rows":rows,"page":page,"size":PAGE_SIZE,"total":total,"kind":kind}))
}
// Run normal domain/CIDR matching over the same local destinations as the
// guest entry browser. Do not accept a scenario or list of sources from HTTP.
pub(super) fn lookup(w: &mut impl Write, ip: IpAddr, query: &str) -> io::Result<()> {
    let mut args = url::form_urlencoded::parse(query.as_bytes());
    let Some((name, q)) = args.next() else {
        return failure(w, "400 Bad Request");
    };
    if name != "q" || q.len() > 1024 || args.next().is_some() {
        return failure(w, "400 Bad Request");
    }
    let Some(providers) = CURRENT.read().ok().and_then(|current| {
        let snap = current.as_ref()?;
        let view = snap.view(ip, false)?;
        Some(
            view["providers"]
                .as_object()?
                .keys()
                .filter_map(|k| snap.providers.get(k).map(|p| (k.clone(), p.clone())))
                .collect::<Vec<_>>(),
        )
    }) else {
        return failure(w, "503 Service Unavailable");
    };
    let Ok(guard) = SCAN.try_lock() else {
        return failure(w, "429 Too Many Requests");
    };
    let result = crate::rule_lookup::guest_lookup(&providers, &q, destination);
    drop(guard);
    match result {
        Ok(v) => send_json(w, "200 OK", v),
        Err(msg) => send_json(w, "400 Bad Request", json!({"ok":false,"message":msg})),
    }
}
pub(super) fn entries(w: &mut impl Write, ip: IpAddr, query: &str) -> io::Result<()> {
    const BAD: &str = "400 Bad Request";
    let mut key = None;
    let mut page = None;
    let mut term = None;
    if query.len() > 1536 {
        return failure(w, BAD);
    }
    for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match name.as_ref() {
            "set" if key.is_none() && !value.is_empty() && value.len() <= 256 => key = Some(value),
            "page" if page.is_none() => {
                let Ok(n @ 1..=1_000_000) = value.parse::<usize>() else {
                    return failure(w, BAD);
                };
                page = Some(n)
            }
            "q" if term.is_none() && value.len() <= 128 => term = Some(value),
            _ => return failure(w, BAD),
        }
    }
    let Some(key) = key else {
        return failure(w, BAD);
    };
    let Some(provider) = CURRENT
        .read()
        .ok()
        .and_then(|v| v.as_ref()?.provider(ip, &key))
    else {
        return failure(w, "404 Not Found");
    };
    let Ok(guard) = SCAN.try_lock() else {
        return failure(w, "429 Too Many Requests");
    };
    let data = entries_page(&provider, page.unwrap_or(1), term.as_deref().unwrap_or(""));
    drop(guard);
    match data {
        Some(data) => send_json(w, "200 OK", data),
        None => failure(w, "404 Not Found"),
    }
}

#[test]
fn scoped_lookup_matches_domains_and_networks_without_disclosing_hidden_rows() {
    let sources = vec![
        (
            "domains".into(),
            Arc::new(
                json!({"type":"inline","behavior":"domain","payload":["+.example.org","https://secret.test/token"]}),
            ),
        ),
        (
            "ranges".into(),
            Arc::new(json!({"type":"inline","behavior":"ipcidr","payload":["192.0.2.0/24"]})),
        ),
        (
            "mixed".into(),
            Arc::new(
                json!({"type":"inline","behavior":"classical","payload":["SRC-IP-CIDR,10.0.0.2/32","DOMAIN,allowed.test"]}),
            ),
        ),
    ];
    let lookup = |q| crate::rule_lookup::guest_lookup(&sources, q, destination).unwrap();
    assert_eq!(
        lookup("")["counts"],
        json!({"domains":1,"ranges":1,"mixed":1})
    );
    assert_eq!(lookup("www.example.org")["matches"], json!(["domains"]));
    assert_eq!(lookup("192.0.2.77")["matches"], json!(["ranges"]));
    assert_eq!(lookup("10.0.0.2")["matches"], json!([]));
    assert!(
        crate::rule_lookup::guest_lookup(&sources, "https://secret.test", destination).is_err()
    );
}

#[test]
fn entries_are_local_paged_and_scoped_after_source_filtering() {
    let state = json!({"view":{"rules":[{"type":"AND","payload":"((SRC-IP-CIDR,10.0.0.2/32),(RULE-SET,allowed))","target":"DIRECT"},
        {"type":"DOMAIN-REGEX","payload":"RULE-SET,not-a-set","target":"DIRECT"}]}});
    let mut rows: Vec<_> = (0..51).map(|i| format!("site{i}.example")).collect();
    rows.push("https://secret.test/token".into());
    let cfg = json!({"rule-providers":{
        "allowed":{"type":"inline","behavior":"domain","payload":rows},
        "not-a-set":{"type":"inline","behavior":"domain","payload":["other.example"]},
        "unrelated":{"type":"inline","behavior":"domain","payload":["unrelated.example"]}}});
    let snap = Snapshot::new(&state, &cfg).unwrap();
    let ip = "10.0.0.2".parse().unwrap();
    assert!(snap.home(ip).unwrap().get("rules").is_none());
    assert!(snap.provider(ip, "unrelated").is_none());
    assert!(snap.provider(ip, "not-a-set").is_none());
    let own = snap.view(ip, false).unwrap();
    assert_eq!(own["providers"]["allowed"]["kind"], "domain");
    assert!(!own.to_string().contains("secret.test"));
    let other = snap.view("10.0.0.3".parse().unwrap(), false).unwrap();
    assert_eq!(other["providers"], json!({}));
    assert!(!other.to_string().contains("allowed"));
    assert!(snap
        .provider("10.0.0.3".parse().unwrap(), "allowed")
        .is_none());
    let allowed = snap.provider(ip, "allowed").unwrap();
    let page = entries_page(&allowed, 2, "").unwrap();
    assert_eq!(page["total"], 51);
    assert_eq!(list(&page["rows"]).len(), 11);
    assert_eq!(
        entries_page(&allowed, 1, "SITE50").unwrap()["rows"],
        json!(["site50.example"])
    );
    assert!(destination("192.0.2.0/24", "ipcidr"));
    assert!(!destination("SRC-IP-CIDR,10.0.0.2/32", "classical"));
    assert!(!destination(
        "DOMAIN,one.test,no-resolve,no-resolve",
        "domain"
    ));
}

#[test]
fn dashboard_excludes_private_data_and_preserves_aggregate_graphs() {
    let net = json!({"clients":[{"name":"Laptop","address":"10.0.0.2","enabled":true,"id":"pc","route":"SCENARIO:1111111111111111:DIRECT"}]});
    let cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule","nameserver":["private-server"]},
        "sub-rules":{(personal::branch("SCENARIO:1111111111111111:DIRECT")):["MATCH,DIRECT"]},
        (personal::DNS):[{"name":personal::branch("SCENARIO:1111111111111111:DIRECT"),"dns":{"enhanced-mode":"redir-host"}}]});
    let snapshot=Snapshot::new(&json!({"modules":{"network":net},"view":{"network":net,
        "nodes":[{"name":"private-node","enabled":true}],
        "subs":[{"id":"private-id","name":"Plan","url":"https://private-url","used_bytes":42,"token":"private-token"}]}}),&cfg).unwrap();
    let shared = snapshot.summary("10.0.0.3".parse().unwrap()).unwrap();
    let peer = snapshot.summary("10.0.0.2".parse().unwrap()).unwrap();
    assert_eq!(shared["dns"]["effective"], "fake-ip");
    assert_eq!(shared["dns"]["fake_default"], false);
    assert_eq!(peer["dns"]["effective"], "redir-host");
    assert_eq!(shared["subs"][0]["used_bytes"], 42);
    assert_eq!(shared["vpn_count"], 1);
    assert!(!shared.to_string().contains("private"));
    assert!(!shared.to_string().contains("10.0.0.2"));
    let stats = public_stats(
        json!({"connections":[3,2,1],"network":{"download":500,"nodes":["private"]},
        "system":{"model":"demo","serial":"private"},"channels":["private"],
        "resources":[[100,22,43,123]],"traffic":[[100,[[0.1,0.2]]]]}),
    );
    assert_eq!(stats["connections"], json!([3, 2, 1]));
    assert_eq!(stats["resources"][0][1], 22);
    assert_eq!(stats["traffic"][0][1][0][0], 0.1);
    assert!(!stats.to_string().contains("private"));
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
        {"id":"direct","address":"10.31.2.40","enabled":true,"route":"BYPASS","name":"Fixed"},
        {"id":"disabled","address":"10.31.2.99","enabled":false,"route":route,"name":"Disabled"}],
        "rules":[{"id":"r1","members":["pc"],"condition":{"kind":"DOMAIN","value":"laptop.org"},
            "target":"DIRECT","enabled":true,"name":"Laptop only"}]});
    let state = json!({"id":"0000000000000000","modules":{"network":net},
        "preview":{"rules":["private-preview"]},
        "view":{"network":net,"scenarios":[{"id":"1111111111111111","name":"Personal"},
            {"id":"0000000000000000","name":"Common"}],
            "rules":[{"type":"SRC-IP-CIDR","payload":"10.31.2.40/32","target":"DIRECT"},
                {"type":"SUB-RULE","payload":"(SRC-IP-CIDR,10.31.2.35/32)","target":name},
                {"type":"DOMAIN","payload":"shared.org","target":"DIRECT"},{"type":"MATCH","payload":"","target":"SELECTOR"}],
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
            "shared",
            "shared.org",
            vec!["other.org", "laptop.org"],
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
        let summary = snapshot.summary(ip.parse().unwrap()).unwrap();
        assert_eq!(summary["mode"], mode);
        assert_eq!(
            summary["scenario"],
            if mode == "personal" {
                "Personal"
            } else {
                "Common"
            }
        );
        assert_eq!(view["scenario"], summary["scenario"]);
        assert_eq!(view["fixed_route"] == "BYPASS", ip == "10.31.2.40");
        assert_eq!(view["fixed_route"], summary["fixed_route"]);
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
