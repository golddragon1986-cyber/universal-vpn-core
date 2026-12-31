//! One bounded step of the applied-configuration check. No command, URL,
//! proxy name, client or DNS destination is supplied by the browser.
use super::*;
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;
mod pools;
mod dns_policy;

// The browser requests individual steps, but only server-generated results
// from a single, complete revision can replace the last report.
const STAGES: [&str; 8] = [
    "router", "guard", "dns", "vpn", "pools", "clients", "route", "config",
];
const REPORT: &str = "/etc/mihomo/native/diagnostics-last.json";
const MAX_REPORT: usize = 1024 * 1024;
const DAMAGED: &str = "Не удалось прочитать отчёт проверки";
const INCOMPLETE: &str = "Проверка прервана. Запустите её снова.";
static CHECK: Mutex<Option<Pending>> = Mutex::new(None);

// Keep only the derived checks for this revision. A hot reload may leave
// run.json older than the applied configuration. Never inspect a draft here.
struct Analysis {
    pools: BTreeSet<String>,
    dns: dns_policy::Samples,
}

impl Analysis {
    fn new(state: &Value) -> Checked<Self> {
        let config = native::review_config(state, false)?;
        Ok(Self {
            pools: pools::used(&config, &state["view"], text(&state["channel"])),
            dns: dns_policy::samples(&config),
        })
    }
}

struct Pending {
    analysis: Option<Checked<Analysis>>,
    token: String,
    generation: Value,
    revision: Value,
    index: usize,
    offset: usize,
    steps: Value,
    bytes: usize,
}

impl Pending {
    fn new(state: &Value) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            analysis: None,
            token: format!("{}-{seq}", crate::dashboard::timestamp()),
            generation: state["generation"].clone(),
            revision: state["view"]["revision"].clone(),
            index: 0,
            offset: 0,
            steps: json!({}),
            bytes: 0,
        }
    }

    fn accepts(&self, state: &Value, token: &str, stage: &str, offset: usize) -> bool {
        self.token == token
            && self.generation == state["generation"]
            && self.revision == state["view"]["revision"]
            && self.offset == offset
            && STAGES.get(self.index).copied().unwrap_or("finish") == stage
    }

    fn append(&mut self, items: &[Value], next: Option<usize>) -> Checked<()> {
        let stage = *STAGES.get(self.index).ok_or(INCOMPLETE)?;
        if items.is_empty() || next.is_some_and(|n| n != self.offset + items.len()) {
            return Err(INCOMPLETE);
        }
        self.bytes += serde_json::to_vec(items).map_err(|_| INVALID)?.len();
        if self.bytes > MAX_REPORT {
            return Err("Отчёт проверки слишком большой");
        }
        if self.offset == 0 {
            self.steps[stage] = json!([])
        }
        self.steps[stage]
            .as_array_mut()
            .ok_or(INCOMPLETE)?
            .extend_from_slice(items);
        if next.is_none() {
            self.index += 1
        }
        self.offset = next.unwrap_or(0);
        Ok(())
    }

    fn finish(self, path: &str, state: &Value) -> Checked<Value> {
        if self.index != STAGES.len() {
            return Err(INCOMPLETE);
        }
        let at = (crate::dashboard::timestamp() * 1000.) as u64;
        let mut report = json!({"format":2,"at":at,"revision":self.revision,"id":state["id"],
            "pending":state["staged"].is_object()||!state["view"]["draft"].is_null()});
        report["steps"] = self.steps;
        if serde_json::to_vec(&report).map_err(|_| INVALID)?.len() > MAX_REPORT {
            return Err("Отчёт проверки слишком большой");
        }
        native::save(path, &report)?;
        Ok(json!({"ok":true,"at":at}))
    }
}

fn last(path: &str) -> Checked<Value> {
    use std::io::ErrorKind;
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(json!({"ok":true,"report":null})),
        Ok(meta) if meta.is_file() && meta.len() <= MAX_REPORT as u64 => {
            let mut r = native::read(path).map_err(|_| DAMAGED)?;
            // Older reports predate the guard check. Show their original results
            // and timestamp without treating a missing step in a new run as valid.
            let legacy = r.get("format").is_none() && r["steps"].get("guard").is_none();
            if !r["at"].is_u64()
                || !r["revision"].is_u64()
                || !r["id"].is_string()
                || !r["pending"].is_boolean()
                || STAGES.iter().any(|key| {
                    if legacy && *key == "guard" {
                        return false;
                    }
                    let rows = list(&r["steps"][*key]);
                    rows.is_empty()
                        || rows.iter().any(|v| {
                            !matches!(text(&v["level"]), "pass" | "error" | "warn" | "skip")
                                || !v["code"].is_string()
                        })
                })
            {
                return Err(DAMAGED);
            }
            let mut reply = json!({"ok":true});
            reply["report"] = r.take();
            Ok(reply)
        }
        _ => Err(DAMAGED),
    }
}

const BATCH: usize = 6;
const BUSY: &str = "Проверка конфигурации уже выполняется";

fn finding(level: &str, code: &str, name: &str, detail: impl Into<Value>) -> Value {
    json!({"level":level, "code":code, "name":safe(name), "detail":detail.into()})
}
fn failure(code: &str, reason: &str) -> Value {
    finding("error", code, "", safe(reason))
}

fn router_report(report: &Value) -> Vec<Value> {
    if report["recovery"] == true {
        return vec![finding(
            "error",
            "recovery",
            "",
            report["remaining"].clone(),
        )];
    }
    let profile = &report["profile"];
    let mut names = vec![];
    if profile.is_object() {
        let rows = list(&profile["rows"]);
        if rows.is_empty() {
            names.push(failure("namesUnavailable", text(&profile["error"])));
        }
        for row in rows {
            let matches = row["match"] == true;
            let mut item = finding(if matches {"pass"} else {"error"},
                if matches {"nameMatch"} else {"nameMismatch"}, text(&row["key"]), row["expected"].clone());
            item["actual"] = row["actual"].clone();
            item["binding"] = row["binding"].clone();
            names.push(item);
        }
        if profile["matches"] != true { return names; }
    }
    let changes = list(&report["changes"]);
    let mut out = vec![finding(
        "pass",
        "checked",
        "RouterOS",
        report["checked"].clone(),
    )];
    out[0]["records"] = report["records"].clone();
    out.extend(names);
    for change in changes {
        let subject = format!("{} · {}", text(&change["path"]), text(&change["key"]));
        let fields = list(&change["fields"])
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let code = match text(&change["problem"]) {
            "missing" => "missing",
            "disabled" => "disabled",
            "changed" => "changed",
            "inactive" => "inactive",
            "order" => "order",
            _ => "conflict",
        };
        out.push(finding("error", code, &subject, safe(&fields)));
    }
    out
}

// Read the active policy only. Never copy the edit token, client addresses
// or storage metadata to the saved report, or simulate a real outage.
fn guard_report(status: &Value, check_dns: impl FnOnce(&str) -> Checked<()>) -> Vec<Value> {
    let netwatch = match text(&status["state"]) {
        "off" => return vec![finding("warn", "guardOff", "", "")],
        // The live lease can outlast a missed probe. Only a stable, healthy
        // status includes the edit token.
        "normal" if status["dns_up"] == true && status["token"].is_string() => {
            finding("pass", "guardNormal", "Netwatch", "")
        }
        "normal" if status["prerequisite"].is_string() => {
            failure("guardPrerequisite", text(&status["prerequisite"]))
        }
        "normal" => finding("warn", "guardUnstable", "Netwatch", ""),
        "emergency" => finding("error", "guardEmergency", "Netwatch", ""),
        _ => return vec![failure("guardDamaged", "")],
    };
    let mode = match text(&status["mode"]) {
        "open" => finding("pass", "guardOpen", "Fail-open", ""),
        "closed" => finding("pass", "guardClosed", "Fail-closed", ""),
        "individual" => finding("pass", "guardIndividual", "", list(&status["locks"]).len()),
        _ => return vec![failure("guardDamaged", "")],
    };
    let dns = text(&status["dns"]);
    let server = if dns == "router" { "RouterOS" } else { dns };
    let fallback = match check_dns(dns) {
        Ok(()) => finding("pass", "guardDns", server, ""),
        Err(e) => finding("error", "guardDnsError", server, safe(e)),
    };
    vec![netwatch, mode, fallback]
}

fn dns(expected: &dns_policy::Samples, mut ask: impl FnMut(&str, &str) -> Checked<Value>) -> Vec<Value> {
    let name = dns_policy::NAMES[0];
    let valid = |v: &Value| v["status"] == 0 && !list(&v["answers"]).is_empty();
    let mut out = vec![];
    match ask("core", name) {
        Ok(v) if valid(&v) => out.push(finding("pass", "resolver", name, v["ms"].clone())),
        Err(e) => out.push(failure("resolverError", e)),
        _ => out.push(failure("resolverError", name)),
    }
    let mut saw_fake = false;
    let mut tested_fake = false;
    for (i, (&host, &want)) in dns_policy::NAMES.iter().zip(expected).enumerate() {
        // The first name checks DNS availability. Additional probes only
        // seek a synthetic answer where the applied policy permits one.
        if i != 0 && (want == Some(false) || saw_fake || tested_fake) {
            continue;
        }
        let answer = match ask("listener", host) {
            Ok(v) if valid(&v) => v,
            result => {
                if i == 0 || want == Some(true) {
                    out.push(failure("dnsError", result.err().unwrap_or(host)));
                    break;
                }
                continue;
            }
        };
        let fake = answer["fake_ip"] == true;
        saw_fake |= fake;
        tested_fake |= want == Some(true);
        if want.is_some_and(|v| v != fake) {
            out.push(finding("error", if fake { "unexpectedFake" } else { "expectedFake" }, host, ""));
        } else if i == 0 || fake {
            out.push(finding("pass", "listener", host, if fake { "FakeIP" } else { "RealIP" }));
        }
    }
    if !saw_fake && !tested_fake && expected.contains(&None) && !out.iter().any(|r| r["level"] == "error") {
        out.push(finding("skip", "fakeNotVerified", "", ""));
    }
    out
}

fn channel(node: &Value) -> String {
    node["channel"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("CHANNEL-{}", text(&node["name"])))
}

fn probe_item(
    id: &str,
    name: &str,
    group: bool,
    members: usize,
    get: impl FnOnce(&str) -> Checked<Value>,
    delay: impl FnOnce(&str) -> Checked<u64>,
) -> Value {
    if group && members == 0 {
        return finding("warn", "emptyPool", name, "");
    }
    if group {
        let proxy = match get(id) {
            Ok(p) if !list(&p["all"]).is_empty() => p,
            _ => return finding("error", "poolAbsent", name, ""),
        };
        match text(&proxy["now"]) {
            "DIRECT" | "TRANSIT" | "REJECT" | "REJECT-DROP" => {
                return finding("warn", "fallback", name, safe(text(&proxy["now"])));
            }
            _ => {}
        }
    }
    match delay(id) {
        Ok(ms) => finding("pass", if group { "poolOk" } else { "vpnOk" }, name, ms),
        Err(e) => finding(
            "error",
            if group { "poolError" } else { "vpnError" },
            name,
            safe(e),
        ),
    }
}

fn probes(view: &Value, pools: Option<&BTreeSet<String>>, offset: usize) -> Checked<(Vec<Value>, Option<usize>, usize)> {
    let labels = Labels::from_view(view);
    let group = pools.is_some();
    let tasks: Vec<_> = if let Some(used) = pools {
        view["automation"]["balancers"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(id, _)| used.contains(id.as_str()))
            .map(|(id, p)| {
                (
                    id.clone(),
                    crate::automation::route_title(id, p["name"].as_str().unwrap_or(id)).to_owned(),
                    list(&p["effective"]).len(),
                )
            })
            .collect()
    } else {
        list(&view["nodes"])
            .iter()
            .filter(|node| node["enabled"] == true)
            .map(|node| {
                let id = channel(node);
                let name = labels.route(&id);
                (id, name, 1)
            })
            .collect()
    };
    let total = tasks.len();
    if offset > total {
        return Err(INVALID);
    }
    if total == 0 {
        return Ok((
            vec![finding(
                "skip",
                if group { "noPools" } else { "noVpn" },
                "",
                "",
            )],
            None,
            0,
        ));
    }
    // A small batch returns progress even for large subscriptions and leaves
    // the existing probe budget available to other users of the panel.
    let end = (offset + BATCH).min(total);
    let items = std::thread::scope(|scope| {
        let handles = tasks[offset..end]
            .iter()
            .map(|(id, name, count)| {
                std::thread::Builder::new().spawn_scoped(scope, move || {
                    probe_item(
                        id,
                        name,
                        group,
                        *count,
                        |key| native::query(&format!("/proxies/{}", crate::pool::encode(key))),
                        native::health_delay,
                    )
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|h| {
                h.ok()
                    .and_then(|j| j.join().ok())
                    .unwrap_or_else(|| failure("unavailable", ""))
            })
            .collect()
    });
    Ok((items, (end < total).then_some(end), total))
}

fn clients(state: &Value) -> Checked<Vec<Value>> {
    let view = &state["view"];
    let net = &state["modules"]["network"];
    let assigned = crate::network::scenario_sources(net)?;
    let mut out = vec![];
    let mut count = 0;
    for client in list(&net["clients"])
        .iter()
        .filter(|r| r["enabled"] != false)
    {
        count += 1;
        let name = client["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or(text(&client["address"]));
        let route = text(&client["route"]);
        if personal::is_route(route) {
            let Ok((id, channel)) = personal::parse(route) else {
                out.push(finding("error", "assignment", name, ""));
                continue;
            };
            let scenario = &view["personal"][id];
            if !list(&view["scenarios"]).iter().any(|r| r["id"] == id)
                || !scenario.is_object()
                || channel.is_some_and(|c| !list(&scenario["channels"]).iter().any(|v| v == c))
            {
                out.push(finding("error", "assignment", name, ""));
            }
        } else if !matches!(
            route,
            "" | "RULES" | "BYPASS" | "DIRECT" | "TRANSIT" | "SELECTOR" | "REJECT"
        ) && !list(&view["channels"]).iter().any(|c| c == route)
            && !list(&view["network"]["targets"])
                .iter()
                .any(|t| t["value"] == route)
        {
            out.push(finding("error", "clientChannel", name, ""));
        }
    }
    // The branch key also includes client-specific rule IDs.
    for key in assigned.keys() {
        let (id, _) = personal::parse(key.split('#').next().unwrap_or_default())?;
        let branch = personal::branch(key);
        if !list(&view["personal"][id]["branches"])
            .iter()
            .any(|b| b == &branch)
        {
            out.push(finding(
                "error",
                "assignment",
                text(&view["personal"][id]["name"]),
                "",
            ));
        }
    }
    if out.is_empty() {
        out.push(if count > 0 {
            finding("pass", "clients", "", count)
        } else {
            finding("skip", "noClients", "", "")
        });
    }
    Ok(out)
}

fn proxy_selection(state: &Value, selected: &Value) -> Value {
    let labels = Labels::from_view(&state["view"]);
    let expected = text(&state["channel"]);
    let actual = text(&selected["now"]);
    if actual.is_empty() || expected.is_empty() {
        return failure("selectorError", "");
    }
    if expected != actual {
        return finding(
            "error",
            "selectorMismatch",
            &labels.route(expected),
            labels.route(actual),
        );
    }
    finding("pass", "selector", &labels.route(actual), "")
}

fn flow_query(row: &Value) -> Option<Query> {
    let src = text(&row["source"]).parse::<Ipv4Addr>().ok()?;
    if src.is_loopback()
        || src.is_unspecified()
        || src.to_string() == crate::veth::current().ip
        || row["path_truncated"] == true
        || list(&row["path"]).is_empty()
        || !matches!(text(&row["network"]), "tcp" | "udp")
    {
        return None;
    }
    let host = text(&row["host"]);
    let ip = text(&row["ip"]);
    if ip.is_empty() && host.is_empty() {
        return None;
    }
    Query::parse(
        &json!({"client":src.to_string(),"destination":if host.is_empty(){ip}else{host},
        "ip":if host.parse::<IpAddr>().is_ok(){""}else{ip},"port":row["port"],
        "source_port":row["source_port"],"network":row["network"],
        "protocol":if row["protocol"]=="bittorrent"{"bittorrent"}else{""}}),
    )
    .ok()
}

// Compare the decision recorded at connection time with the same packet
// under today's rules. Never predict the member of a dynamic pool.
fn compare_flow(row: &Value, result: &Value, labels: &Labels, primary: &str) -> Option<Value> {
    let steps = list(&result["steps"]);
    if result["truncated"] == true || steps.iter().any(|s| s["state"] == "possible") {
        return None;
    }
    let expected = steps
        .iter()
        .find(|r| r["state"] == "match" && r["kind"] != "SubRules")?;
    let actual = list(&row["path"]).last()?;
    let (a, b) = (text(&expected["target"]), text(&actual["target"]));
    if a.is_empty() || b.is_empty() || a == "…" || b == "…" || actual["kind"] == "SubRules" {
        return None;
    }
    let endpoint = if text(&row["host"]).is_empty() {
        text(&row["ip"])
    } else {
        text(&row["host"])
    };
    let subject = format!("{} → {endpoint}", text(&row["source"]));
    if a != b {
        return Some(finding(
            "warn",
            "routeMismatch",
            &subject,
            format!("{} → {}", labels.route(a), labels.route(b)),
        ));
    }
    if a == "SELECTOR" {
        let chain = list(&row["chain"]);
        let choice = chain
            .iter()
            .position(|v| v == "SELECTOR")
            .and_then(|i| chain.get(i + 1))?
            .as_str()?;
        let label = labels.route(primary);
        if label.is_empty() || choice.is_empty() {
            return None;
        }
        if choice != primary && choice != label {
            return Some(finding(
                "warn",
                "routeMismatch",
                &subject,
                format!("{label} → {}", labels.route(choice)),
            ));
        }
        return Some(finding("pass", "matched", &subject, label));
    }
    Some(finding("pass", "matched", &subject, labels.route(a)))
}

fn routes(state: &Value) -> Vec<Value> {
    let mut out = vec![match native::query("/proxies/SELECTOR") {
        Ok(v) => proxy_selection(state, &v),
        Err(e) => failure("selectorError", e),
    }];
    let _guard = match TRACING.try_lock() {
        Ok(g) => g,
        Err(_) => {
            out.push(finding("warn", "traceBusy", "", ""));
            return out;
        }
    };
    let snapshot = match connections() {
        Ok(snapshot) => snapshot,
        Err(e) => {
            out.push(failure("traceError", e));
            return out;
        }
    };
    let labels = Labels::from_view(&state["view"]);
    let mut candidates = list(&snapshot["rows"])
        .iter()
        .filter_map(|row| flow_query(row).map(|q| (row, q)))
        .collect::<Vec<_>>();
    candidates.sort_by(|(a, _), (b, _)| text(&b["start"]).cmp(text(&a["start"])));
    let mut clients = BTreeSet::new();
    for (row, q) in candidates
        .into_iter()
        .filter(|(_, q)| clients.insert(q.client.clone()))
        .take(3)
    {
        let result = match core_trace(&q) {
            Ok(v) => v,
            Err(e) => {
                out.push(failure("traceError", e));
                break;
            }
        };
        if let Some(item) = compare_flow(row, &result, &labels, text(&state["channel"])) {
            out.push(item)
        }
    }
    if out.len() == 1 {
        out.push(finding("warn", "noFlow", "", ""))
    }
    out
}

fn conflicts(view: &Value, draft: bool) -> Vec<Value> {
    let mut out = vec![];
    let scope = if draft { "draft" } else { "active" };
    for n in list(&view["nodes"]) {
        let name = text(&n["label"]);
        if n["conflict"] == true {
            out.push(finding("warn", "nodeConflict", name, scope))
        }
        if n["enabled"] == true && n["stale"] == true {
            out.push(finding("warn", "staleNode", name, scope))
        }
    }
    // Only identical conditions and participants can be compared without
    // guessing about overlaps, first-match order or nested exclusions.
    let mut seen = BTreeMap::new();
    for rule in list(&view["network"]["rules"])
        .iter()
        .filter(|r| r["enabled"] == true && r["condition"].is_object())
    {
        let mut members = list(&rule["members"])
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        members.sort_unstable();
        let k = (rule["condition"].to_string(), members);
        let first = seen.entry(k).or_insert(rule);
        if first["target"] != rule["target"] {
            out.push(finding(
                "warn",
                "shadowed",
                &format!("{} / {}", text(&first["name"]), text(&rule["name"])),
                scope,
            ))
        }
    }
    out
}

fn config(state: &Value, active: Checked<()>) -> Vec<Value> {
    let mut out = vec![];
    for draft in [false, true] {
        if draft && state["staged"].is_null() && state["view"]["draft"].is_null() {
            continue;
        }
        let view = if draft {
            &state["preview"]
        } else {
            &state["view"]
        };
        if !draft
            || view["nodes"] != state["view"]["nodes"]
            || view["network"]["rules"] != state["view"]["network"]["rules"]
        {
            out.extend(conflicts(view, draft));
        }
        let validation = if draft { native::review_config(state, true).map(drop) } else { active };
        out.push(match validation {
            Ok(()) => finding("pass", if draft { "draftOk" } else { "activeOk" }, "", ""),
            Err(e) => failure(if draft { "draftError" } else { "activeError" }, e),
        })
    }
    out
}

fn snapshot(req: &Value) -> Checked<Value> {
    let _lock = native::CHANGE.try_lock().map_err(|_| CHANGED)?;
    let state = native::read(native::ACTIVE)?;
    native::current_revision(&state, req).map_err(|_| CHANGED)?;
    Ok(state)
}

pub(super) fn run(req: &Value) -> Checked<Value> {
    let args = &req["args"];
    let stage = text(&args["stage"]);
    if stage == "last" {
        return last(REPORT);
    }
    let mut pending = CHECK.try_lock().map_err(|_| BUSY)?;
    let offset = args["offset"]
        .as_u64()
        .unwrap_or_default()
        .try_into()
        .map_err(|_| INVALID)?;
    let state = snapshot(req)?;
    let start = stage == "router" && offset == 0 && args["collect"] == true;
    let token = text(&args["run"]);
    if !token.is_empty() || stage == "finish" {
        if !pending
            .as_ref()
            .is_some_and(|p| p.accepts(&state, token, stage, offset))
        {
            return Err(INCOMPLETE);
        }
        if stage == "finish" {
            return pending.take().ok_or(INCOMPLETE)?.finish(REPORT, &state);
        }
    }
    if start {
        *pending = Some(Pending::new(&state))
    }
    let mut next = None;
    let mut total = 0;
    // Reuse the same compilation for DNS, every page of the pool check
    // and final validation. Standalone requests do not borrow another run.
    let mut transient = None;
    let cache = if token.is_empty() {
        &mut transient
    } else {
        &mut pending.as_mut().ok_or(INCOMPLETE)?.analysis
    };
    if matches!(stage, "dns" | "pools" | "config") {
        let _ = cache.get_or_insert_with(|| Analysis::new(&state));
    }
    let analysis = || cache.as_ref().ok_or(INCOMPLETE)?.as_ref().map_err(|e| *e);
    let items = match stage {
        "router" => {
            if !crate::router::configured() {
                vec![finding("warn", "noRouter", "", "")]
            } else {
                let _lock = native::CHANGE.try_lock().map_err(|_| CHANGED)?;
                match crate::router::diagnostic_audit(&state) {
                    Ok(report) => router_report(&report),
                    Err(e) => vec![failure("routerError", e)],
                }
            }
        }
        "guard" => {
            if !crate::router::configured() {
                vec![finding("skip", "noRouter", "", "")]
            } else {
                let _lock = native::CHANGE.try_lock().map_err(|_| CHANGED)?;
                match crate::router::guard::status() {
                    Ok(status) => guard_report(&status, crate::router::guard::check_dns),
                    Err(e) => vec![failure("guardError", e)],
                }
            }
        }
        "dns" => dns(&analysis().map(|a| a.dns).unwrap_or([None; 3]), |server, name| {
            crate::network::run(
                &state["modules"]["network"],
                "dns",
                &json!({"domain":name,"type":"A","server":server}),
                &state["view"],
            )
        }),
        "pools" if analysis().is_err() => vec![finding("skip", "poolsUnavailable", "", "")],
        "vpn" | "pools" => {
            let used = if stage == "pools" { Some(&analysis()?.pools) } else { None };
            let (items, cursor, count) = probes(&state["view"], used, offset)?;
            next = cursor;
            total = count;
            items
        }
        "clients" => clients(&state).unwrap_or_else(|e| vec![failure("clientsError", e)]),
        "route" => routes(&state),
        "config" => config(&state, analysis().map(|_| ())),
        _ => return Err(INVALID),
    };
    let generation = state["generation"].clone();
    drop(state);
    if snapshot(req)?["generation"] != generation {
        return Err(CHANGED);
    }
    let run = if start || !token.is_empty() {
        let p = pending.as_mut().ok_or(INCOMPLETE)?;
        p.append(&items, next)?;
        Some(p.token.as_str())
    } else {
        None
    };
    Ok(json!({"ok":true,"items":items,"next":next,"total":total,"run":run}))
}
