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
    revision: Option<u64>,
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
    requested_revision: Option<u64>,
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

    fn enqueue(&mut self, id: &str, task: &Value, revision: Option<u64>) -> Checked<()> {
        if self.running.as_deref() == Some(id) || self.queue.iter().any(|job| job.id == id) {
            return Err("Задача уже выполняется или ожидает запуска");
        }
        if self.queue.len() >= 128 {
            return Err("Очередь заполнена");
        }
        self.queue.push_back(Manual {
            id: id.to_owned(),
            definition: Sha256::digest(task.to_string()).into(),
            revision,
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
        let manual = self.queue.pop_front();
        self.requested_revision = manual.as_ref().and_then(|job| job.revision);
        let id = manual.map(|job| job.id).or_else(|| {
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
        self.requested_revision = None;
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
const STALE: &str = "Назначение или настройки задачи изменились. Запустите её заново";
const INACTIVE: &str = "Сценарий задачи не активен";

// A task bound to a personal group never becomes a main-scenario task when
// the last assignment is disabled or moved, even if the global ID matches.
fn context<'a>(task: &'a Value, view: &Value) -> Checked<Option<&'a str>> {
    let owner = text(&task["owner_scenario"]);
    if !owner.is_empty() && view["personal"][owner].is_object() {
        return Ok(Some(owner));
    }
    if task["owner_scope"] == "personal" || !owner.is_empty() && view["active"] != owner {
        return Err(INACTIVE);
    }
    Ok(None)
}

pub(super) fn enqueue(id: &str, task: &Value, view: &Value) -> Checked<()> {
    context(task, view)?;
    let revision = if text(&task["owner_scenario"]).is_empty() {
        None
    } else {
        Some(view["revision"].as_u64().ok_or(STALE)?)
    };
    state().enqueue(id, task, revision)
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
fn active_profile<'a>(v: &'a Value, owner: Option<&str>) -> &'a str {
    if let Some(owner) = owner {
        let group = &v["personal"][owner];
        if let Some([route]) = group["channels"].as_array().map(Vec::as_slice) {
            if let Some(profile) = text(route).strip_prefix("CHANNEL-").filter(|p| p.starts_with("profile-")) {
                return profile;
            }
        }
        return text(&group["profile"]);
    }
    iter(&v["scenarios"])
        .find(|s| s["id"] == v["active"])
        .and_then(|s| s["profile"].as_str())
        .unwrap_or_default()
}
fn probe_meta<'a>(view: &'a Value, owner: Option<&str>) -> &'a Value {
    let Some(owner) = owner else {
        return &view["pool_meta"];
    };
    let profile = active_profile(view, Some(owner));
    if profile.is_empty() {
        return &Value::Null;
    }
    // Built-in and cloned scenarios may borrow a subscription transport.
    // Its metadata belongs to the provider profile, not to the main pool.
    iter(&view["scenarios"])
        .find(|r| r["profile"] == profile && r["builtin"] != true && r["custom"] != true)
        .map(|r| &view["profiles_meta"][text(&r["id"])])
        .unwrap_or(&Value::Null)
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
fn node_path(view: &Value, name: &str, owner: Option<&str>) -> Checked<String> {
    if name == "DIRECT" {
        return Ok("/proxies/DIRECT".into());
    }
    let node = iter(&view["nodes"])
        .find(|n| n["name"] == name)
        .ok_or("Соединение больше не доступно")?;
    if node["enabled"] == true || name == active_profile(view, owner) {
        Ok(format!("/proxies/{}", pool::encode(&node_route(node))))
    } else {
        Ok(format!(
            "/providers/proxies/USER-MANAGED/{}",
            pool::encode(name)
        ))
    }
}
fn check(inputs: &Value, view: &Value, owner: Option<&str>) -> Checked<Value> {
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
        paths.insert(name.to_string(), node_path(view, name, owner)?);
    }
    let groups = &view["automation"]["balancers"];
    for route in iter(&inputs["routes"]).map(text) {
        for member in iter(&groups[route]["effective"]).map(text) {
            paths.insert(member.to_string(), node_path(view, member, owner)?);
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
    fn probe(&mut self, step: &str, input: &Value, view: &Value, owner: Option<&str>) -> Checked<Value> {
        let meta = probe_meta(view, owner);
        let mut paths = BTreeMap::new();
        let prefix = format!("LAB-{}-", hash(active_profile(view, owner)));
        for source in iter(&input["sources"]).map(text) {
            if source == "group:active" || source.starts_with("server:") {
                if owner.is_some() && !meta.is_object() {
                    return Err("Для проверки нужен один профиль персональной группы");
                }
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
                    paths.insert(format!("node:{node}"), node_path(view, node, owner)?);
                }
            } else if let Some(node) = source.strip_prefix("node:") {
                paths.insert(source.to_owned(), node_path(view, node, owner)?);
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

// Reuse the normal quota, ownership and live membership checks. The group
// has a saved primary channel of its own. Never switch Mihomo's SELECTOR.
fn personal_handover(
    view: &Value,
    owner: &str,
    input: &Value,
    mut proxies: Value,
) -> Checked<handover::Decision> {
    let Some([route]) = view["personal"][owner]["channels"].as_array().map(Vec::as_slice) else {
        return Err("Для смены подписки у группы должен быть один текущий канал");
    };
    let current = name(route)?;
    let selector = proxies.get_mut("SELECTOR").filter(|s| s.is_object())
        .ok_or("Недоступен список маршрутов Mihomo")?;
    selector["now"] = route.clone();
    handover::decision(
        view,
        &proxies,
        current,
        name(&input["source_subscription"])?,
        name(&input["target_subscription"])?,
        name(&input["target_route"])?,
    )
}

fn group_change<'a>(kind: &str, input: &'a Value, owner: &'a str) -> Checked<(&'a str, &'a str)> {
    match kind {
        "channel" => Ok((owner, name(&input["route"])?)),
        "scenario" => Ok((name(&input["scenario"])?, "")),
        "failover_transition" => {
            if input["source_scenario"] != owner {
                return Err("Изменился исходный сценарий группы");
            }
            Ok((name(&input["scenario"])?, name(&input["route"])?))
        }
        "subscription_state" => Err("Задача группы не может включать или отключать подписку для всех клиентов"),
        "subscription_switch" => Ok((owner, name(&input["target_route"])?)),
        _ => Err("Неизвестный шаг группы"),
    }
}

fn mutating(kind: &str) -> bool {
    matches!(kind, "channel" | "scenario" | "failover_transition" | "subscription_state" | "subscription_switch")
}

fn action(kind: &str, input: &Value, view: &Value, owner: Option<&str>) -> Checked<Value> {
    if let Some(owner) = owner.filter(|_| mutating(kind)) {
        let (target, route) = group_change(kind, input, owner)?;
        if kind == "subscription_switch" {
            let proxies = native::query("/proxies")?["proxies"].take();
            match personal_handover(view, owner, input, proxies)? {
                handover::Decision::Stay => return Ok(json!({"success":false})),
                handover::Decision::Already => return Ok(json!({"success":true})),
                handover::Decision::Switch => (),
            }
        }
        native::personal_transition(view, owner, target, route)?;
        return Ok(json!({"success":true}));
    }
    match kind {
        "check" => return check(input, view, owner),
        "active_scenario" => return Ok(json!({"scenario":owner.unwrap_or_else(|| text(&view["active"]))})),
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

fn same_run(id: &str, task: &Value, view: &Value, next: &Value, committed: bool) -> Checked<()> {
    let matches = |key: &str| {
        view[key].as_u64().and_then(|v| v.checked_add(u64::from(committed)))
            .is_some_and(|expected| next[key] == expected)
    };
    if !matches("revision") || !matches("generation")
        || view["active"] != next["active"]
        || next["automation"]["tasks"][id] != *task
        || context(task, next)? != context(task, view)?
    {
        return Err(STALE);
    }
    Ok(())
}

fn stop_group(owner: Option<&str>, kind: &str, input: &Value, failed: bool) -> bool {
    owner.is_some_and(|id| mutating(kind) && (failed
        || matches!(kind, "scenario" | "failover_transition") && input["scenario"] != id))
}

fn execute(id: &str, task: &Value, latest: &Value, history: &mut History, mut view: Value) -> Checked<Value> {
    tasks::validate(task, false)?;
    let owner = context(task, &view)?;
    let scope = owner.map_or(&view["active"], |k| &view["personal"][k]);
    let revision = hash(&format!("{task}/{scope}"));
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
            "profile_probe" => history.probe(key, inputs, &view, owner).inspect(|_| {
                completed.insert(key, inputs);
            }),
            "profile_rank" => match completed.get(text(&inputs["probe_step"])) {
                Some(probe) => {
                    history.select(key, inputs, probe, task["interval"].as_u64().unwrap_or(120))
                }
                None => Err("Шаг проверки не выполнялся в этой серии"),
            },
            _ => {
                if owner.is_none() && mutating(kind) && !text(&task["owner_scenario"]).is_empty() {
                    let fresh = applied_view()?;
                    same_run(id, task, &view, &fresh, false)?;
                    view = fresh;
                }
                action(kind, inputs, &view, owner)
            }
        };
        let stop = stop_group(owner, kind, inputs, result.is_err());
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
        // A transition to another scenario transfers the sources, not the
        // task's authority. Do not execute subsequent steps as the new owner.
        let next = if stop { "" } else { tasks::transition(step, &output, latest) };
        trace.push(json!({"step":key,"template":kind,"output":output,"error":error,"next":next}));
        if !next.is_empty() && (owner.is_some() || mutating(kind) && error.is_empty()) {
            let fresh = applied_view()?;
            if let Some(group) = owner {
                // A subscription decision can also be Stay or Already. Do
                // not mistake another writer's commit for this task's own.
                let committed = if kind == "subscription_switch" {
                    output["success"] == true
                        && view["personal"][group]["channels"][0] != inputs["target_route"]
                } else {
                    mutating(kind)
                };
                same_run(id, task, &view, &fresh, committed)?;
            }
            view = fresh;
        }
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
    state["view"]["generation"] = state["generation"].clone();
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
        let claim = {
            let mut s = state();
            s.claim(Instant::now(), &data["tasks"]).map(|id| (id, s.requested_revision))
        };
        let Some((id, requested_revision)) = claim else {
            continue;
        };
        let task = &data["tasks"][&id];
        let report = match applied_view() {
            Ok(view) if view["automation"]["tasks"][&id] != *task => None,
            Ok(view) if requested_revision.is_some_and(|revision| view["revision"] != revision) => {
                Some(json!({"error":STALE,"checked_at":clock()}))
            }
            Ok(view) if context(task, &view).is_err() => None,
            result => Some(
                result
                    .and_then(|view| {
                        let latest = Value::Object(state().latest.clone());
                        execute(&id, task, &latest, history.entry(id.clone()).or_default(), view)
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
    const OWNER: &str = "6973dddd3ef9cb6a";
    fn scoped_task() -> Value {
        json!({"name":"Group","owner_scenario":OWNER,"owner_scope":"personal",
            "enabled":true,"interval":60,"steps":[{"id":"read","template":"active_scenario",
                "inputs":{},"conditions":[],"next":""}]})
    }

    fn group_view() -> Value {
        json!({"active":"main","revision":8,"generation":2,
            "scenarios":[{"id":"main","profile":"profile-main"},
                {"id":OWNER,"builtin":true,"profile":""},{"id":"extra","profile":"profile-other"}],
            "pool_meta":{"tags":["global"]},"profiles_meta":{"extra":{"tags":["phone"]}},
            "personal":{(OWNER):{"profile":"","channels":["CHANNEL-profile-other"]}},
            "automation":{"tasks":{"group":scoped_task()}}})
    }

    #[test]
    fn personal_owner_uses_its_own_scenario_and_pool() {
        let task = scoped_task();
        let mut v = group_view();
        let owner = context(&task, &v).unwrap();
        assert_eq!(owner, Some(OWNER));
        let trace = execute("group", &task, &Value::Null, &mut History::default(), v.clone()).unwrap();
        assert_eq!(trace["trace"][0]["output"]["scenario"], OWNER);
        assert_eq!(active_profile(&v, owner), "profile-other");
        assert_eq!(probe_meta(&v, owner)["tags"], json!(["phone"]));
        assert_eq!(probe_meta(&v, None)["tags"], json!(["global"]));
        v["personal"][OWNER]["channels"] = json!(["CHANNEL-profile-other", "DIRECT"]);
        assert!(probe_meta(&v, owner).is_null());
        v["active"] = OWNER.into();
        assert_eq!(context(&task, &v), Ok(Some(OWNER)));
        v["personal"] = json!({});
        assert_eq!(context(&task, &v), Err(INACTIVE));
        assert_eq!(context(&json!({"owner_scenario":OWNER}), &v), Ok(None));
    }

    #[test]
    fn group_changes_never_continue_as_another_owner() {
        let step = json!({"scenario":"next","source_scenario":OWNER,"route":"CHANNEL-X"});
        assert_eq!(group_change("scenario", &step, OWNER), Ok(("next","")));
        assert_eq!(group_change("channel", &step, OWNER), Ok((OWNER,"CHANNEL-X")));
        assert_eq!(group_change("failover_transition", &step, OWNER), Ok(("next","CHANNEL-X")));
        assert!(group_change("failover_transition", &step, "main").is_err());
        assert!(group_change("subscription_state", &step, OWNER).is_err());
        assert!(group_change("subscription_switch", &step, OWNER).is_err());
        for kind in ["failover_transition","scenario"] {
            assert!(stop_group(Some(OWNER), kind, &step, false));
            assert!(!stop_group(None, kind, &step, false));
        }
        assert!(!stop_group(Some(OWNER), "channel", &step, false));
        assert!(stop_group(Some(OWNER), "channel", &step, true));
    }

    #[test]
    fn stale_manual_requests_and_mid_run_assignments_are_distinguished() {
        let v = group_view();
        let task = scoped_task();
        let tasks = &v["automation"]["tasks"];
        let now = time();
        let mut s = State::default();
        s.reconcile(&Value::Null, tasks, now);
        s.enqueue("group", &task, Some(8)).unwrap();
        assert_eq!(s.claim(now.at, tasks).as_deref(), Some("group"));
        assert_eq!(s.requested_revision, Some(8));
        s.finish(&task, Some(json!({})), now);
        assert_eq!(s.claim(now.after(60).at, tasks).as_deref(), Some("group"));
        assert!(s.requested_revision.is_none());
        same_run("group", &task, &v, &v, false).unwrap();
        let mut next = v.clone();
        next["revision"] = 9.into();
        assert!(same_run("group", &task, &v, &next, false).is_err());
        assert!(same_run("group", &task, &v, &next, true).is_err());
        next["generation"] = 3.into();
        same_run("group", &task, &v, &next, true).unwrap();
        next["automation"]["tasks"]["group"]["enabled"] = false.into();
        assert!(same_run("group", &task, &v, &next, true).is_err());
        next["automation"]["tasks"]["group"] = task.clone();
        next["personal"] = json!({});
        assert!(same_run("group", &task, &v, &next, true).is_err());
    }

    #[test]
    fn subscription_handover_checks_group_route_without_switching_global_selector() {
        use handover::Decision::*;
        let mut v = group_view();
        v["personal"][OWNER]["channels"] = json!(["CHANNEL-old"]);
        v["subs"] = json!([{"id":"a","usage_updated":clock(),"expire":10},
            {"id":"b","usage_updated":clock(),"expire":0,"total_bytes":0}]);
        v["nodes"] = json!([{"name":"old","subscription":"a","enabled":true},
            {"name":"new","subscription":"b","enabled":true}]);
        v["automation"]["balancers"] = json!({
            "BAL-B":{"members":["sub:b"],"effective":["new"],"failure":"REJECT"}
        });
        let proxies = json!({"SELECTOR":{"now":"DIRECT","all":["CHANNEL-old","BAL-B","DIRECT"]},
            "BAL-B":{"all":["CHANNEL-new","REJECT"]}});
        let input = json!({"source_subscription":"a","target_subscription":"b","target_route":"BAL-B"});
        let check = |v:&Value| personal_handover(v, OWNER, &input, proxies.clone());
        assert_eq!(check(&v), Ok(Switch));
        assert_eq!(proxies["SELECTOR"]["now"], "DIRECT");
        v["subs"][0]["usage_updated"] = 1.into();
        assert_eq!(check(&v), Ok(Stay));
        v["personal"][OWNER]["channels"] = json!(["CHANNEL-old","BAL-B"]);
        assert!(check(&v).is_err());
        v["personal"][OWNER]["channels"] = json!(["BAL-B"]);
        assert_eq!(check(&v), Ok(Already));
        v["nodes"][1]["subscription"] = "a".into();
        assert!(check(&v).is_err());
    }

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
        s.enqueue("a", &tasks["a"], None).unwrap();
        assert_eq!(s.claim(now.after(10).at, &tasks).as_deref(), Some("a"));
        assert!(!s.due.contains_key("a"));
        assert!(s.enqueue("a", &tasks["a"], None).is_err());
        s.enqueue("c", &tasks["c"], None).unwrap();
        assert!(s.enqueue("c", &tasks["c"], None).is_err());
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
        s.enqueue("a", &tasks["a"], None).unwrap();
        s.reconcile(&Value::Null, &tasks, now);
        assert_eq!(s.claim(now.at, &tasks).as_deref(), Some("a"));
        s.finish(&tasks["a"], None, now);
        assert_eq!(s.due["a"].unix, 1_005);
        s.enqueue("a", &tasks["a"], None).unwrap();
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
        s.enqueue("t", &old["t"], None).unwrap();
        s.reconcile(&old, &new, now);
        assert!(s.queue.is_empty());
        s.enqueue("t", &old["t"], None).unwrap();
        assert_eq!(s.claim(now.at, &new), None);
        s.enqueue("t", &new["t"], None).unwrap();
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
        let trace = execute("t", &t, &Value::Null, &mut h, view.clone()).unwrap();
        let out = &trace["trace"][1]["output"];
        assert_eq!(out["remaining_bytes"], 0);
        assert_eq!(out["expired"], true);
        assert_eq!(out["limit_reached"], true);
        assert_eq!(out["usable"], false);
        assert_eq!(usage(&view, "missing", 0)["known"], false);
        let trace = execute("t", &t, &Value::Null, &mut h, json!({"active":"other"})).unwrap();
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
