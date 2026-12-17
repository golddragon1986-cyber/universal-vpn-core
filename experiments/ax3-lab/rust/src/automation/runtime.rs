//! Single dispatcher. No queue or report lock is held during probes or
//! configuration commits. Refresh membership for every task invocation.
use super::*;
use std::collections::VecDeque;
use std::thread;
const API: &str = "http://127.0.0.1:9090";
const ACTIVE: &str = "/etc/mihomo/native/active.json";

// Use a monotonic clock for dispatch. The wall time is only for the UI.
#[derive(Clone, Copy)]
struct Deadline {
    at: Instant,
    unix: u64,
}
impl Deadline {
    fn now() -> Self {
        Self {
            at: Instant::now(),
            unix: clock(),
        }
    }

    fn after(self, seconds: u64) -> Self {
        Self {
            at: self.at + Duration::from_secs(seconds),
            unix: self.unix + seconds,
        }
    }
}

fn interval(task: &Value) -> u64 {
    task["interval"]
        .as_u64()
        .unwrap_or(120)
        .clamp(1, 31_536_000)
}

struct Manual {
    id: String,
    definition: [u8; 32],
}
impl Manual {
    fn matches(&self, tasks: &Value) -> bool {
        tasks.get(&self.id).is_some_and(|t| {
            self.definition == <[u8; 32]>::from(Sha256::digest(t.to_string()))
        })
    }
}

#[derive(Default)]
struct State {
    queue: VecDeque<Manual>,
    running: Option<String>,
    latest: Object,
    due: BTreeMap<String, Deadline>,
}
impl State {
    fn reconcile(&mut self, old: &Value, tasks: &Value, now: Deadline) {
        let unchanged = |id: &String| tasks.get(id).is_some() && old[id] == tasks[id];
        self.queue.retain(|job| job.matches(tasks));
        self.latest.retain(|id, _| unchanged(id));
        self.due.retain(|id, _| unchanged(id));
        for (id, task) in pairs(tasks).filter(|(_, t)| t["enabled"] == true) {
            self.due
                .entry(id.clone())
                .or_insert_with(|| now.after(interval(task)));
        }
    }

    fn enqueue(&mut self, id: &str, task: &Value) -> Checked<()> {
        if self.running.as_deref() == Some(id) || self.queue.iter().any(|job| job.id == id) {
            return Err("Задача уже выполняется или ожидает запуска");
        }
        if self.queue.len() >= 128 {
            return Err("Очередь заполнена");
        }
        self.queue.push_back(Manual {
            id: id.to_owned(),
            definition: Sha256::digest(task.to_string()).into(),
        });
        Ok(())
    }

    fn claim(&mut self, now: Instant, tasks: &Value) -> Option<String> {
        if self.running.is_some() {
            return None;
        }
        // A request validated against a previous snapshot may arrive after reconcile.
        while self.queue.front().is_some_and(|job| !job.matches(tasks)) {
            self.queue.pop_front();
        }
        let id = self.queue.pop_front().map(|job| job.id).or_else(|| {
            self.due
                .iter()
                .filter(|(_, d)| d.at <= now)
                .min_by_key(|(_, d)| d.at)
                .map(|(id, _)| id.clone())
        })?;
        // A manual run also consumes the timer, even if it expires mid-run.
        self.due.remove(&id);
        self.running = Some(id.clone());
        Some(id)
    }

    fn finish(&mut self, task: &Value, report: Option<Value>, now: Deadline) {
        let Some(id) = self.running.take() else {
            return;
        };
        let delay = if let Some(report) = report {
            self.latest.insert(id.clone(), report);
            interval(task)
        } else {
            // The owning scenario is inactive. Recheck it without running the task.
            5
        };
        if task["enabled"] == true {
            self.due.insert(id, now.after(delay));
        }
    }
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(|| Mutex::new(State::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}
pub fn reports() -> Value {
    let s = state();
    let due: BTreeMap<_, _> = s.due.iter().map(|(k, d)| (k, d.unix)).collect();
    let queued: Vec<_> = s.queue.iter().map(|job| &job.id).collect();
    json!({"ok":true,"latest":s.latest,"queued":queued,"running":s.running,"due":due})
}
pub(super) fn enqueue(id: &str, task: &Value) -> Checked<()> {
    state().enqueue(id, task)
}
pub(super) fn sample(ms: Option<u64>) -> Value {
    json!({"success":ms.is_some(),"time_ms":ms.map_or(-1,|v| v as i64)})
}
pub(super) fn aggregate(results: Object, empty: usize) -> Value {
    let good: Vec<_> = results
        .values()
        .filter(|v| v["success"] == true)
        .filter_map(|v| v["time_ms"].as_i64())
        .collect();
    json!({"success":!good.is_empty(),"time_ms":good.iter().min().copied().unwrap_or(-1),
        "successful_count":good.len(),"failed_count":results.len()-good.len(),"empty_subscriptions_count":empty,
        "results":results})
}
fn active_profile(v: &Value) -> &str {
    iter(&v["scenarios"])
        .find(|s| s["id"] == v["active"])
        .and_then(|s| s["profile"].as_str())
        .unwrap_or_default()
}

fn measure(agent: &ureq::Agent, path: &str, url: &str, ms: u64, verify: bool) -> Option<u64> {
    let probe = if path.starts_with("/providers/") {
        "healthcheck"
    } else {
        "delay"
    };
    let suffix = if verify { "&expected=200%2F204" } else { "" };
    let address = if verify {
        format!("{url}#uvpnc-connection-check")
    } else {
        url.to_owned()
    };
    let path_query = format!(
        "{API}{path}/{probe}?url={}&timeout={ms}{suffix}",
        pool::encode(&address)
    );
    let mut r = agent
        .get(path_query)
        .config()
        .timeout_global(Some(Duration::from_millis(ms + 1500)))
        .build()
        .call()
        .ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    let v: Value = serde_json::from_reader(r.body_mut().with_config().limit(8192).reader()).ok()?;
    let delay = v["delay"].as_u64().filter(|v| *v > 0)?;
    if verify {
        let info = native::query(path).ok()?;
        let details = &info["extra"][&address];
        if details["alive"] != true || details["history"].as_array()?.last()?["delay"] != delay {
            return None;
        }
    }
    Some(delay)
}

fn measurements(
    targets: &BTreeMap<String, String>,
    url: &str,
    ms: u64,
    parallel: usize,
    retries: u64,
    verify: bool,
) -> Checked<Object> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .build()
        .into();
    let mut results = Object::new();
    let entries: Vec<_> = targets.iter().collect();
    for batch in entries.chunks(parallel.clamp(1, 30)) {
        thread::scope(|scope| -> Checked<()> {
            let mut workers = Vec::new();
            for &(tag, path) in batch {
                let agent = &agent;
                let worker = thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        (0..=retries).find_map(|_| measure(agent, path, url, ms, verify))
                    })
                    .map_err(|_| "Не хватает ресурсов для проверки")?;
                workers.push((tag, worker));
            }
            for (tag, worker) in workers {
                let delay = worker
                    .join()
                    .map_err(|_| "Не удалось проверить соединение")?;
                results.insert(tag.clone(), sample(delay));
            }
            Ok(())
        })?;
    }
    Ok(results)
}
fn node_path(view: &Value, name: &str) -> Checked<String> {
    if name == "DIRECT" {
        return Ok("/proxies/DIRECT".into());
    }
    let node = iter(&view["nodes"])
        .find(|n| n["name"] == name)
        .ok_or("Соединение больше не доступно")?;
    if node["enabled"] == true || name == active_profile(view) {
        Ok(format!("/proxies/{}", pool::encode(&node_route(node))))
    } else {
        Ok(format!(
            "/providers/proxies/USER-MANAGED/{}",
            pool::encode(name)
        ))
    }
}
fn check(inputs: &Value, view: &Value) -> Checked<Value> {
    let all = inputs["all_connections"] == true;
    let filter = text(&inputs["connection_status"]);
    let subscriptions: BTreeSet<_> = iter(&inputs["subscriptions"]).map(text).collect();
    let mut found = BTreeSet::new();
    let mut names = BTreeSet::new();
    if filter != "inactive" && (all || iter(&inputs["channels"]).any(|c| c == "DIRECT")) {
        names.insert("DIRECT");
    }
    for node in iter(&view["nodes"]) {
        let id = text(&node["name"]);
        let chosen = subscriptions.contains(subscription(node)) && node["stale"] != true;
        if chosen {
            found.insert(subscription(node));
        }
        if (all || chosen || iter(&inputs["channels"]).any(|c| c == id))
            && (filter == "all" || (filter == "active") == (node["enabled"] == true))
        {
            names.insert(id);
        }
    }
    let mut paths = BTreeMap::new();
    for name in &names {
        paths.insert(name.to_string(), node_path(view, name)?);
    }
    let groups = &view["automation"]["balancers"];
    for route in iter(&inputs["routes"]).map(text) {
        for member in iter(&groups[route]["effective"]).map(text) {
            paths.insert(member.to_string(), node_path(view, member)?);
        }
    }
    let measured = measurements(
        &paths,
        text(&inputs["address"]),
        1000 * inputs["timeout_seconds"].as_u64().unwrap_or(5),
        inputs["max_parallel"].as_u64().unwrap_or(3) as usize,
        inputs["retries"].as_u64().unwrap_or(0),
        true,
    )?;
    let mut results: Object = names
        .into_iter()
        .filter_map(|k| measured.get(k).map(|v| (k.to_owned(), v.clone())))
        .collect();
    for route in iter(&inputs["routes"]).map(text) {
        let best = iter(&groups[route]["effective"])
            .filter_map(|k| measured.get(text(k))?["time_ms"].as_u64())
            .min();
        results.insert(route.to_owned(), sample(best));
    }
    Ok(aggregate(
        results,
        subscriptions.len().saturating_sub(found.len()),
    ))
}

use super::handover::usage;

#[derive(Default)]
struct History {
    samples: HashMap<String, HashMap<String, Vec<(f64, Option<f64>)>>>,
    selected: HashMap<String, Vec<String>>,
    revision: String,
}
impl History {
    fn probe(&mut self, step: &str, input: &Value, view: &Value) -> Checked<Value> {
        let meta = &view["pool_meta"];
        let mut paths = BTreeMap::new();
        let prefix = format!("LAB-{}-", hash(active_profile(view)));
        for source in iter(&input["sources"]).map(text) {
            if source == "group:active" || source.starts_with("server:") {
                for tag in iter(&meta["tags"]).map(text) {
                    if source == "group:active" || source.strip_prefix("server:") == Some(tag) {
                        let name = name(&meta["names"][tag])?;
                        paths.insert(
                            tag.to_string(),
                            format!("/proxies/{}", pool::encode(&format!("{prefix}{name}"))),
                        );
                    }
                }
            } else if let Some(id) = source.strip_prefix("group:") {
                for node in iter(&view["automation"]["balancers"][id]["effective"]).map(text) {
                    paths.insert(format!("node:{node}"), node_path(view, node)?);
                }
            } else if let Some(node) = source.strip_prefix("node:") {
                paths.insert(source.to_owned(), node_path(view, node)?);
            }
        }
        if paths.is_empty() {
            return Err("Нет серверов для проверки");
        }
        let address = match text(&input["address"]) {
            "" => TEST,
            url => url,
        };
        let result = measurements(
            &paths,
            address,
            input["timeout_ms"].as_u64().unwrap_or(5000),
            input["parallel"].as_u64().unwrap_or(4) as usize,
            0,
            false,
        )?;
        let capacity = input["sampling"].as_u64().unwrap_or(1).clamp(1, 128) as usize;
        let history = self.samples.entry(step.to_owned()).or_default();
        history.retain(|tag, _| result.contains_key(tag));
        for (tag, sample) in &result {
            let values = history.entry(tag.clone()).or_default();
            if values.len() >= capacity {
                values.drain(0..=values.len() - capacity);
            }
            values.push((clock() as f64, sample["time_ms"].as_u64().map(|n| n as f64)));
        }
        Ok(aggregate(result, 0))
    }
    fn select(
        &mut self,
        step: &str,
        input: &Value,
        probe: &Value,
        interval: u64,
    ) -> Checked<Value> {
        let history = self
            .samples
            .get(text(&input["probe_step"]))
            .ok_or("Отсутствуют замеры")?;
        let tags: Vec<_> = history.keys().collect();
        let policy=serde_json::from_value(json!({
            "candidate_tags":tags,"observe_tags":tags,"expected":input["expected"],"fallback_tag":input["fallback"],
            "tolerance":input["tolerance"].as_f64().unwrap_or(0.)/100.,"max_rtt_ms":input["max_rtt_ms"],
            "baselines_ms":input["baselines"],"cost_by_tag":input["costs"],
            "probe":{"mode":probe["mode"],"sampling":probe["sampling"],"interval_seconds":interval}
        })).map_err(|_|"Некорректные параметры отбора")?;
        let request = rank::Request {
            policy,
            observations: history.clone(),
            now: clock() as f64,
        };
        let selected: Vec<_> = rank::rank(&request)
            .into_iter()
            .filter(|t| history.contains_key(*t))
            .map(str::to_owned)
            .collect();
        let changed = self.selected.get(step).is_none_or(|v| v != &selected);
        self.selected.insert(step.to_owned(), selected.clone());
        Ok(
            json!({"success":true,"selected":selected,"selected_count":selected.len(),"changed":changed}),
        )
    }
}

fn action(kind: &str, input: &Value, view: &Value) -> Checked<Value> {
    match kind {
        "check" => return check(input, view),
        "active_scenario" => return Ok(json!({"scenario":view["active"]})),
        "subscription_status" => {
            let id = name(&input["subscription"])?;
            if iter(&view["subs"]).any(|s| sub_id(s) == id && s["configured"] == true) {
                crate::vpn::refresh_quota(
                    id,
                    view["revision"]
                        .as_u64()
                        .ok_or("Нет ревизии конфигурации")?,
                )?;
                let mut observed = view.clone();
                crate::vpn::usage(&mut observed);
                return Ok(usage(&observed, id, clock()));
            }
            return Ok(usage(view, id, clock()));
        }
        "channel" => {
            native::channel(name(&input["route"])?)?;
        }
        "scenario" => {
            native::switch(name(&input["scenario"])?)?;
        }
        "failover_transition" => {
            if view["active"] != input["source_scenario"] {
                return Err("Исходный сценарий уже изменился");
            }
            native::transition(
                name(&input["source_scenario"])?,
                name(&input["scenario"])?,
                name(&input["route"])?,
            )?;
        }
        "subscription_state" => {
            native::subscriptions(
                &[(
                    name(&input["subscription"])?.to_owned(),
                    input["enabled"] == true,
                )],
                "",
            )?;
        }
        "subscription_switch" => {
            return native::switch_subscription(
                name(&input["source_subscription"])?,
                name(&input["target_subscription"])?,
                name(&input["target_route"])?,
            )
        }
        _ => return Err("Неизвестный шаг"),
    }
    Ok(json!({"success":true}))
}

fn execute(task: &Value, latest: &Value, history: &mut History, mut view: Value) -> Checked<Value> {
    tasks::validate(task, false)?;
    let revision = hash(&format!("{task}/{}", view["active"]));
    if revision != history.revision {
        *history = History {
            revision,
            ..Default::default()
        };
    }
    let mut key = text(&task["steps"][0]["id"]);
    let mut completed = BTreeMap::new();
    let mut trace = Vec::new();
    while !key.is_empty() {
        let step = iter(&task["steps"])
            .find(|s| s["id"] == key)
            .ok_or("Нет шага")?;
        let inputs = &step["inputs"];
        let kind = text(&step["template"]);
        let result = match kind {
            "profile_probe" => history.probe(key, inputs, &view).inspect(|_| {
                completed.insert(key, inputs);
            }),
            "profile_rank" => match completed.get(text(&inputs["probe_step"])) {
                Some(probe) => {
                    history.select(key, inputs, probe, task["interval"].as_u64().unwrap_or(120))
                }
                None => Err("Шаг проверки не выполнялся в этой серии"),
            },
            _ => action(kind, inputs, &view),
        };
        if result.is_ok()
            && matches!(
                kind,
                "channel"
                    | "scenario"
                    | "failover_transition"
                    | "subscription_state"
                    | "subscription_switch"
            )
        {
            view = applied_view()?;
        }
        let (output, error) = match result {
            Ok(v) => (v, ""),
            Err(e) => (
                match kind {
                    "check" => json!({"success":false,"time_ms":-1}),
                    "subscription_status" => json!({"known":false}),
                    _ => json!({"success":false}),
                },
                e,
            ),
        };
        let next = tasks::transition(step, &output, latest);
        trace.push(json!({"step":key,"template":kind,"output":output,"error":error,"next":next}));
        key = next;
    }
    Ok(json!({"checked_at":clock(),"trace":trace}))
}

fn applied_view() -> Checked<Value> {
    let raw =
        crate::snapshot(std::path::Path::new(ACTIVE)).ok_or("Недоступна текущая конфигурация")?;
    let mut state: Value = serde_json::from_slice(&raw).map_err(|_| "Повреждена конфигурация")?;
    if !state["view"].is_object() {
        return Err("Нет данных применённой конфигурации");
    }
    crate::vpn::usage(&mut state["view"]);
    Ok(state["view"].take())
}
fn worker() {
    let mut history = HashMap::<String, History>::new();
    let mut last = None;
    let mut data = json!({});
    loop {
        thread::sleep(Duration::from_millis(750));
        // Take the execution slot before reading the configuration. A preceding
        // task can replace it while we wait. Never hold the report lock here.
        let _slot = execution_slot();
        let stamp = std::fs::metadata(ACTIVE)
            .ok()
            .and_then(|m| m.modified().ok());
        if stamp != last || last.is_none() {
            let Ok(mut next) = native::applied_module("automation") else {
                continue;
            };
            if ensure_shape(&mut next).is_err() {
                continue;
            }
            history.retain(|id, _| {
                next["tasks"].get(id).is_some() && data["tasks"][id] == next["tasks"][id]
            });
            state().reconcile(&data["tasks"], &next["tasks"], Deadline::now());
            data = next;
            last = stamp;
        }
        let Some(id) = state().claim(Instant::now(), &data["tasks"]) else {
            continue;
        };
        let task = &data["tasks"][&id];
        let scenario = text(&task["owner_scenario"]);
        let report = match applied_view() {
            Ok(view) if view["automation"]["tasks"][&id] != *task => None,
            Ok(view) if !scenario.is_empty() && view["active"] != scenario => None,
            result => Some(
                result
                    .and_then(|view| {
                        let latest = Value::Object(state().latest.clone());
                        execute(task, &latest, history.entry(id).or_default(), view)
                    })
                    .unwrap_or_else(|e| json!({"error":e,"checked_at":clock()})),
            ),
        };
        state().finish(task, report, Deadline::now());
    }
}

pub fn start() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        if thread::Builder::new()
            .name("scheduler".into())
            .spawn(worker)
            .is_err()
        {
            state().latest.insert(
                "scheduler".into(),
                json!({"error":"Не удалось запустить планировщик"}),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn time() -> Deadline {
        Deadline {
            at: Instant::now(),
            unix: 1_000,
        }
    }

    #[test]
    fn first_interval_survives_reload_but_restarts_after_edits_and_reenable() {
        let mut s = State::default();
        let now = time();
        let mut tasks = json!({"a":{"enabled":true,"interval":60}});
        s.reconcile(&Value::Null, &tasks, now);
        assert_eq!(s.due["a"].unix, 1_060);
        assert_eq!(s.claim(now.after(59).at, &tasks), None);
        s.reconcile(&tasks, &tasks, now.after(59));
        assert_eq!(s.claim(now.after(60).at, &tasks).as_deref(), Some("a"));
        s.finish(&tasks["a"], Some(json!({})), now.after(85));
        assert_eq!(s.due["a"].unix, 1_145);
        let old = tasks.clone();
        tasks["a"]["interval"] = 120.into();
        s.reconcile(&old, &tasks, now.after(100));
        assert_eq!(s.due["a"].unix, 1_220);
        assert!(s.latest.is_empty());
        let off = json!({"a":{"enabled":false,"interval":120}});
        s.reconcile(&tasks, &off, now.after(115));
        assert!(s.due.is_empty());
        s.reconcile(&off, &tasks, now.after(200));
        assert_eq!(s.claim(now.after(319).at, &tasks), None);
        assert_eq!(s.claim(now.after(320).at, &tasks).as_deref(), Some("a"));
    }

    #[test]
    fn manual_and_timed_tasks_wait_for_completion_without_catching_up() {
        let mut s = State::default();
        let now = time();
        let tasks = json!({"a":{"enabled":true,"interval":60},
            "b":{"enabled":true,"interval":60},"c":{"enabled":false,"interval":60}});
        s.reconcile(&Value::Null, &tasks, now);
        s.enqueue("a", &tasks["a"]).unwrap();
        assert_eq!(s.claim(now.after(10).at, &tasks).as_deref(), Some("a"));
        assert!(!s.due.contains_key("a"));
        assert!(s.enqueue("a", &tasks["a"]).is_err());
        s.enqueue("c", &tasks["c"]).unwrap();
        assert!(s.enqueue("c", &tasks["c"]).is_err());
        assert_eq!(s.claim(now.after(180).at, &tasks), None);
        s.finish(
            &tasks["a"],
            Some(json!({"error":"timeout"})),
            now.after(185),
        );
        assert_eq!(s.due["a"].unix, 1_245);
        assert_eq!(s.claim(now.after(186).at, &tasks).as_deref(), Some("c"));
        assert_eq!(s.claim(now.after(187).at, &tasks), None);
        s.finish(&tasks["c"], Some(json!({})), now.after(188));
        assert!(!s.due.contains_key("c"));
        assert_eq!(s.claim(now.after(189).at, &tasks).as_deref(), Some("b"));
        s.finish(&tasks["b"], Some(json!({})), now.after(190));
        assert_eq!(s.claim(now.after(244).at, &tasks), None);
        assert_eq!(s.claim(now.after(245).at, &tasks).as_deref(), Some("a"));
    }

    #[test]
    fn removed_tasks_are_not_run_from_stale_timers_or_manual_queue() {
        let mut s = State::default();
        let now = time();
        let tasks = json!({"a":{"enabled":true,"interval":60}});
        s.enqueue("a", &tasks["a"]).unwrap();
        s.reconcile(&Value::Null, &tasks, now);
        assert_eq!(s.claim(now.at, &tasks).as_deref(), Some("a"));
        s.finish(&tasks["a"], None, now);
        assert_eq!(s.due["a"].unix, 1_005);
        s.enqueue("a", &tasks["a"]).unwrap();
        s.reconcile(&tasks, &json!({}), now.after(1));
        assert_eq!(s.claim(now.after(60).at, &tasks), None);
    }

    #[test]
    fn manual_run_is_bound_to_the_requested_definition() {
        let mut s = State::default();
        let now = time();
        let old = json!({"t":{"name":"manual task","enabled":false,"steps":[
            {"id":"a","template":"active_scenario","inputs":{},"conditions":[],"next":""}
        ],"interval":60}});
        let mut new = old.clone();
        new["t"]["steps"][0]["template"] = "channel".into();
        new["t"]["steps"][0]["inputs"] = json!({"route":"DIRECT"});
        tasks::validate(&old["t"], false).unwrap();
        tasks::validate(&new["t"], false).unwrap();
        s.reconcile(&Value::Null, &old, now);
        s.enqueue("t", &old["t"]).unwrap();
        s.reconcile(&old, &new, now);
        assert!(s.queue.is_empty());
        s.enqueue("t", &old["t"]).unwrap();
        assert_eq!(s.claim(now.at, &new), None);
        s.enqueue("t", &new["t"]).unwrap();
        s.reconcile(&old, &new, now);
        assert_eq!(s.claim(now.at, &new).as_deref(), Some("t"));
    }

    #[test]
    fn step_execution_reports_actual_subscription_expiry_and_quota() {
        let view = json!({"active":"p","subs":[{"id":"s","usage_updated":clock(),"used_bytes":80,"total_bytes":70,"expire":120}]});
        let t = json!({"name":"S","enabled":true,"interval":60,"steps":[
             {"id":"source","template":"active_scenario","inputs":{},"next":"",
              "conditions":[{"output":"scenario","op":"eq","value":"p","next":"quota"}]},
             {"id":"quota","template":"subscription_status","inputs":{"subscription":"s"},"conditions":[],"next":""}
        ]});
        let mut h = History::default();
        let trace = execute(&t, &Value::Null, &mut h, view.clone()).unwrap();
        let out = &trace["trace"][1]["output"];
        assert_eq!(out["remaining_bytes"], 0);
        assert_eq!(out["expired"], true);
        assert_eq!(out["limit_reached"], true);
        assert_eq!(out["usable"], false);
        assert_eq!(usage(&view, "missing", 0)["known"], false);
        let trace = execute(&t, &Value::Null, &mut h, json!({"active":"other"})).unwrap();
        assert_eq!(iter(&trace["trace"]).count(), 1);
    }
    #[test]
    fn fastest_is_selected_after_all_results() {
        let mut h = History::default();
        let now = clock() as f64;
        let samples = h.samples.entry("a".into()).or_default();
        samples.insert("slow".into(), vec![(now, Some(90.))]);
        samples.insert("fast".into(), vec![(now, Some(4.))]);
        let input = json!({"probe_step":"a","expected":1,"fallback":"slow","max_rtt_ms":500,"baselines":[],"costs":{},"tolerance":0});
        let probe = json!({"mode":"simple","sampling":1});
        let a = h.select("b", &input, &probe, 120).unwrap();
        assert_eq!(a["selected"], json!(["fast"]));
        assert_eq!(
            h.select("b", &input, &probe, 120).unwrap()["changed"],
            false
        );
    }
}
