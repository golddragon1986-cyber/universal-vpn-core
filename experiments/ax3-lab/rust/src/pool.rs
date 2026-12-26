//! Native leastLoad task. Probe only the active generation and publish an
//! entire observation window atomically. No profile contents go into status.
use crate::{native::CHANGE, rank};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, Once};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ACTIVE: &str = "/etc/mihomo/native/active.json";
const API: &str = "http://127.0.0.1:9090";
const RETRY: u64 = 10;
type Checked<T> = Result<T, &'static str>;

#[derive(Deserialize)]
struct Active {
    id: String,
    generation: u64,
    profile: String,
    home: PathBuf,
    model: Value,
    #[serde(default)]
    channel_pools: BTreeMap<String, Active>,
}

fn read_file(path: &Path) -> Checked<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|f| f.take(crate::MAX_CONFIG + 1).read_to_end(&mut bytes))
        .map_err(|_| "read_failed")?;
    if bytes.len() as u64 > crate::MAX_CONFIG {
        return Err("file_too_large");
    }
    Ok(bytes)
}
fn active(path: &Path) -> Checked<Active> {
    serde_json::from_slice(&read_file(path)?).map_err(|_| "invalid_profile")
}

fn digest(name: &str) -> String {
    format!("{:x}", Sha256::digest(name.as_bytes()))[..16].to_owned()
}

impl Active {
    fn same(&self, next: &Active) -> bool {
        self.id == next.id
            && self.generation == next.generation
            && self.profile == next.profile
            && self.home == next.home
    }
    fn pool_path(&self, root: &Path) -> Checked<PathBuf> {
        let base = root.join(digest(&self.profile));
        let leaf = self
            .home
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or("invalid_home")?;
        if self.home.parent() != Some(base.as_path())
            || leaf.len() != 16
            || !leaf.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid_home");
        }
        Ok(self.home.join("pool.json"))
    }
    fn pool(&self, tags: &[String]) -> Checked<Value> {
        if tags.is_empty() {
            return Err("no_selection");
        }
        let mut nodes = Vec::new();
        for tag in tags {
            let mut item = self.model["proxies"][tag]
                .as_object()
                .ok_or("missing_server")?
                .clone();
            item.insert(
                "name".into(),
                format!("PROFILE-PICK-{}", digest(tag)).into(),
            );
            nodes.push(Value::Object(item));
        }
        Ok(json!({"proxies":nodes}))
    }
    fn selected(&self, existing: &Value) -> Vec<String> {
        let Some(nodes) = self.model["proxies"].as_object() else {
            return vec![];
        };
        let names: HashMap<_, _> = nodes
            .keys()
            .map(|tag| (format!("PROFILE-PICK-{}", digest(tag)), tag))
            .collect();
        existing["proxies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| names.get(v["name"].as_str()?).copied().cloned())
            .collect()
    }
}

pub(crate) fn encode(s: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

struct Controller<'a> {
    agent: ureq::Agent,
    base: &'a str,
}
impl<'a> Controller<'a> {
    fn new(base: &'a str) -> Self {
        Self {
            base,
            agent: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(8)))
                .build()
                .into(),
        }
    }
    fn measure(&self, name: &str, url: &str, ms: u64) -> Option<u64> {
        let uri = format!(
            "{}/proxies/{}/delay?url={}&timeout={}",
            self.base,
            encode(name),
            encode(url),
            ms
        );
        let mut r = self
            .agent
            .get(uri)
            .config()
            .timeout_global(Some(Duration::from_millis(ms + 1000)))
            .build()
            .call()
            .ok()?;
        if r.status().as_u16() != 200 {
            return None;
        }
        let data: Value =
            serde_json::from_reader(r.body_mut().with_config().limit(8192).reader()).ok()?;
        data["delay"].as_u64().filter(|ms| *ms > 0 && *ms <= 60_000)
    }
    fn proxies(&self) -> Option<Value> {
        let mut response = self
            .agent
            .get(format!("{}/proxies", self.base))
            .call()
            .ok()?;
        if response.status().as_u16() != 200 {
            return None;
        }
        let mut body: Value = serde_json::from_reader(
            response
                .body_mut()
                .with_config()
                .limit(2 * 1024 * 1024)
                .reader(),
        )
        .ok()?;
        Some(body.get_mut("proxies")?.take())
    }
    fn refresh(&self, prefix: &str) -> bool {
        self.agent
            .put(format!(
                "{}/providers/proxies/{prefix}profile-pool",
                self.base
            ))
            .send_empty()
            .is_ok_and(|r| r.status().as_u16() == 204)
    }
}

// Save the prior inode before replacing it. On a timeout the controller may
// already have reloaded the candidate, so reload the restored pool as well.
fn publish(path: &Path, pool: &Value, refresh: impl Fn() -> bool) -> Checked<()> {
    let name = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = path.with_extension(format!("{name}.new"));
    let old = path.with_extension(format!("{name}.previous"));
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let bytes = serde_json::to_vec(pool).map_err(|_| "invalid_pool")?;
    let mut output = options
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|_| "stage_failed")?;
    let staged = output.write_all(&bytes).and_then(|_| crate::native::sync_config(&output, path));
    drop(output);
    if staged.is_err() || fs::hard_link(path, &old).is_err() {
        let _ = fs::remove_file(tmp);
        return Err("stage_failed");
    }
    if fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(tmp);
        let _ = fs::remove_file(old);
        return Err("replace_failed");
    }
    if refresh() {
        let _ = fs::remove_file(old);
        return Ok(());
    }
    fs::rename(&old, path).map_err(|_| "restore_failed")?;
    if !refresh() {
        return Err("restore_pending");
    }
    Err("reload_failed")
}

struct Settings<'a> {
    url: &'a str,
    connectivity: &'a str,
    timeout_ms: u64,
    parallel: usize,
    entries: Vec<(String, String)>,
}
impl<'a> Settings<'a> {
    fn new(active: &'a Active, p: &rank::Policy, prefix: &str) -> Checked<Self> {
        let probe = &active.model["policy"]["probe"];
        let url = probe["url"]
            .as_str()
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
            .ok_or("invalid_probe")?;
        let timeout_ms = (probe["timeout_seconds"].as_f64().unwrap_or(5.) * 1000.)
            .round()
            .clamp(1., 60_000.) as u64;
        let connectivity = probe["connectivity"].as_str().unwrap_or("");
        let parallel = probe["parallel"].as_u64().unwrap_or(4).clamp(1, 16) as usize;
        let mut entries = Vec::new();
        for tag in p
            .candidate_tags
            .iter()
            .filter(|t| p.observe_tags.contains(*t))
        {
            let name = active.model["proxies"][tag]["name"]
                .as_str()
                .ok_or("missing_server")?;
            entries.push((tag.clone(), format!("{prefix}{name}")));
        }
        if entries.is_empty() {
            return Err("missing_candidates");
        }
        Ok(Self {
            url,
            connectivity,
            timeout_ms,
            parallel,
            entries,
        })
    }
    fn collect(&self, api: &Controller) -> Checked<Vec<(String, Option<u64>)>> {
        let mut samples = Vec::new();
        for chunk in self.entries.chunks(self.parallel) {
            thread::scope(|s| -> Checked<()> {
                let mut handles = Vec::new();
                for (tag, name) in chunk {
                    let worker = thread::Builder::new()
                        .spawn_scoped(s, move || api.measure(name, self.url, self.timeout_ms))
                        .map_err(|_| "probe_worker_failed")?;
                    handles.push((tag, worker));
                }
                for (tag, worker) in handles {
                    samples.push((
                        tag.clone(),
                        worker.join().map_err(|_| "probe_worker_failed")?,
                    ));
                }
                Ok(())
            })?;
        }
        Ok(samples)
    }
}

fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn label(raw: &str) -> String {
    if raw.len() <= 96
        && raw
            .chars()
            .all(|c| c.is_alphanumeric() || "._- ".contains(c))
    {
        raw.to_owned()
    } else {
        format!("node-{}", digest(raw))
    }
}

#[derive(Default)]
struct Task {
    channel: Option<String>,
    generation: Option<(String, u64)>,
    observations: HashMap<String, Vec<(f64, Option<f64>)>>,
    sync: bool,
    interval: u64,
    selected: Vec<String>,
    servers: Vec<Value>,
}
impl Task {
    fn current(&self, path: &Path) -> Checked<Active> {
        let mut state = active(path)?;
        if let Some(key) = &self.channel {
            let mut selected = state.channel_pools.remove(key).ok_or("superseded")?;
            selected.generation = state.generation;
            return Ok(selected);
        }
        state.channel_pools.clear();
        Ok(state)
    }

    fn report(&self, state: &str, error: Option<&str>, changed: bool) -> Value {
        let now = clock();
        json!({
            "state":state,"id":self.generation.as_ref().map(|g|label(&g.0)),
            "generation":self.generation.as_ref().map(|g|g.1),
            "checked_at":now,"next_at":now+self.interval,"error":error,"changed":changed,
            "selected":self.selected.iter().map(|tag|label(tag)).collect::<Vec<_>>(),
            "servers":self.servers
        })
    }

    // The core owns both probing and selection for a manual group. Read
    // its local observations only. Never publish private URLs or proxy data.
    fn observe_mihomo(&mut self, current: &Active, proxies: &Value) {
        let model = &current.model;
        let policy = &model["policy"];
        let url = policy["probe"]["url"].as_str().unwrap_or_default();
        let single = matches!(
            model["balance_strategy"].as_str(),
            Some("url-test" | "fallback")
        );
        let selected = proxies[&current.profile]["now"].as_str();
        let prefix = format!("LAB-{}-", digest(&current.profile));
        self.servers.clear();
        self.selected.clear();
        for tag in policy["candidate_tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let Some(name) = model["proxies"][tag]["name"].as_str() else {
                continue;
            };
            let scoped = format!("{prefix}{name}");
            let entry = &proxies[&scoped];
            let sample = entry["extra"].get(url).unwrap_or(entry);
            let alive = sample["alive"].as_bool();
            let delay = sample["history"]
                .as_array()
                .and_then(|v| v.last())
                .and_then(|v| v["delay"].as_u64())
                .filter(|v| *v > 0);
            if alive == Some(true) && (!single || selected == Some(scoped.as_str())) {
                self.selected.push(tag.to_owned());
            }
            self.servers
                .push(json!({"tag":label(tag),"ok":alive,"delay_ms":delay}));
        }
    }

    fn cycle(
        &mut self,
        api: &Controller,
        timer: &Instant,
        path_active: &Path,
        root: &Path,
        manual: bool,
    ) -> Checked<bool> {
        let current = {
            let _guard = CHANGE.lock().map_err(|_| "change_lock")?;
            self.current(path_active)?
        };
        let generation = (current.id.clone(), current.generation);
        if self.generation.as_ref() != Some(&generation) {
            *self = Self {
                channel: self.channel.take(),
                generation: Some(generation),
                sync: true,
                interval: RETRY,
                ..Default::default()
            };
        }
        let model = &current.model;
        let policy = &model["policy"];
        if !policy.is_object() {
            return Err("disabled");
        }
        if model["balance_strategy"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        {
            self.interval = 5;
            if let Some(proxies) = api.proxies() {
                self.observe_mihomo(&current, &proxies);
            } else {
                self.servers.clear();
                self.selected.clear();
            }
            return Err("disabled");
        }
        let parsed: rank::Policy =
            serde_json::from_value(policy.clone()).map_err(|_| "invalid_policy")?;
        self.interval = parsed.probe.interval_seconds.round().clamp(1., 86400.) as u64;
        let path = current.pool_path(root)?;
        let source: Value =
            serde_json::from_slice(&read_file(&path)?).map_err(|_| "invalid_pool")?;
        self.selected = current.selected(&source);
        let prefix = format!("LAB-{}-", digest(&current.profile));
        if policy["native_enabled"] == false && !manual {
            return Err("disabled");
        }
        let settings = Settings::new(&current, &parsed, &prefix)?;
        let samples = settings.collect(api)?;
        self.servers = samples
            .iter()
            .map(|(tag, delay)| {
                json!({
                    "tag":label(tag),"delay_ms":delay,"ok":delay.is_some()
                })
            })
            .collect();
        let offline = !settings.connectivity.is_empty()
            && samples.iter().any(|(_, v)| v.is_none())
            && api
                .measure("DIRECT", settings.connectivity, settings.timeout_ms)
                .is_none();
        let now = timer.elapsed().as_secs_f64();
        let capacity = parsed.probe.sampling.clamp(1, 128);
        for (tag, ms) in &samples {
            if offline && ms.is_none() {
                continue;
            }
            let history = self.observations.entry(tag.clone()).or_default();
            if history.len() >= capacity {
                history.drain(0..=history.len() - capacity);
            }
            history.push((now, ms.map(|n| n as f64)));
        }
        // Never replace a known pool on a controller or connectivity failure.
        if samples.iter().all(|(_, v)| v.is_none()) {
            return Err(if offline {
                "network_unavailable"
            } else {
                "all_probes_failed"
            });
        }
        if !crate::automation::rank_after_probe(policy, &samples) {
            return Ok(false);
        }
        let req = rank::Request {
            now,
            policy: parsed,
            observations: std::mem::take(&mut self.observations),
        };
        let selected: Vec<_> = rank::rank(&req).into_iter().map(str::to_owned).collect();
        self.observations = req.observations;
        let candidate = current.pool(&selected)?;
        let _guard = CHANGE.lock().map_err(|_| "change_lock")?;
        if !current.same(&self.current(path_active)?) {
            return Err("superseded");
        }
        let existing: Value =
            serde_json::from_slice(&read_file(&path)?).map_err(|_| "invalid_pool")?;
        if existing != source {
            return Err("pool_changed");
        }
        let changed = existing != candidate;
        if changed {
            self.sync = true;
            publish(&path, &candidate, || api.refresh(&prefix))?;
        } else if self.sync && !api.refresh(&prefix) {
            return Err("reload_failed");
        }
        self.sync = false;
        self.selected = selected;
        Ok(changed)
    }
}

struct Queue {
    requested: BTreeSet<String>,
    manual: bool,
    queued: bool,
    running: bool,
    status: Value,
}
static QUEUE: Mutex<Queue> = Mutex::new(Queue {
    requested: BTreeSet::new(),
    manual: false,
    queued: false,
    running: false,
    status: Value::Null,
});
static SIGNAL: Condvar = Condvar::new();
static START: Once = Once::new();

pub fn status() -> Value {
    let q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let mut value = if q.status.is_null() {
        Task::default().report("idle", None, false)
    } else {
        q.status.clone()
    };
    if q.running {
        value["state"] = "checking".into();
    } else if q.queued {
        value["state"] = "queued".into();
    }
    for id in &q.requested {
        value["channels"][id]["state"] = "queued".into();
    }
    value
}

/// A single pending request is allowed during a series. Switching profiles
/// wakes the same worker, never a parallel pool updater.
pub fn trigger() -> bool {
    enqueue(false)
}

pub(crate) fn manual() -> bool {
    enqueue(true)
}

pub(crate) fn manual_channel(id: &str) -> bool {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if q.status["channels"][id]["state"] == "checking" || !q.requested.insert(id.into()) {
        return false;
    }
    SIGNAL.notify_one();
    true
}

fn enqueue(manual: bool) -> bool {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if !manual {
        q.requested.clear();
    }
    q.manual |= manual;
    if q.queued {
        return false;
    }
    q.queued = true;
    SIGNAL.notify_one();
    true
}

// All providers share one worker. Each has a separate observation window,
// generation guard and deadline, so a short interval never multiplies probes
// for the other channels.
struct Scheduled {
    task: Task,
    due: Instant,
    report: Value,
}
impl Scheduled {
    fn new(channel: Option<String>) -> Self {
        Self {
            task: Task {
                channel,
                ..Default::default()
            },
            due: Instant::now(),
            report: Value::Null,
        }
    }

    fn check(&mut self, api: &Controller, timer: &Instant, manual: bool) {
        let task = &mut self.task;
        self.report = match task.cycle(
            api,
            timer,
            Path::new(ACTIVE),
            Path::new("/etc/mihomo/profile-runtime"),
            manual,
        ) {
            Ok(changed) => task.report("ready", None, changed),
            Err("disabled") => task.report("disabled", None, false),
            Err("superseded") => {
                *task = Task {
                    channel: task.channel.take(),
                    ..Task::default()
                };
                task.report("queued", None, false)
            }
            Err(error) => {
                task.interval = task.interval.clamp(1, RETRY);
                if task.generation.is_none() {
                    task.interval = RETRY;
                }
                task.report("error", Some(error), false)
            }
        };
        self.due = Instant::now() + Duration::from_secs(task.interval.max(1));
    }
}

fn worker() {
    let timer = Instant::now();
    let api = Controller::new(API);
    let mut primary = Scheduled::new(None);
    let mut extra = BTreeMap::<String, Scheduled>::new();
    let mut wait = Duration::ZERO;
    loop {
        let q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let (q, _) = SIGNAL
            .wait_timeout_while(q, wait, |q| !q.queued && q.requested.is_empty())
            .unwrap_or_else(|e| e.into_inner());
        // A scheduler task may publish a new scenario while we wait. Drain
        // notifications once we own the slot, never while holding QUEUE.
        drop(q);
        let _slot = crate::automation::execution_slot();
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let manual = std::mem::take(&mut q.manual);
        let force = std::mem::take(&mut q.queued);
        let check_main = force || primary.due <= Instant::now();
        q.running = check_main;
        drop(q);
        if check_main {
            primary.check(&api, &timer, manual);
            if let Ok(snapshot) = active(Path::new(ACTIVE)) {
                extra.retain(|id, _| snapshot.channel_pools.contains_key(id));
                for id in snapshot.channel_pools.into_keys() {
                    extra
                        .entry(id.clone())
                        .or_insert_with(|| Scheduled::new(Some(id)));
                }
            }
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            q.running = false;
            q.status = primary.report.clone();
            q.status["channels"] = Value::Object(
                extra
                    .iter()
                    .map(|(key, slot)| (key.clone(), slot.report.clone()))
                    .collect(),
            );
            q.requested.retain(|key| extra.contains_key(key));
        }
        let mut due = primary.due;
        for (id, slot) in &mut extra {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if q.queued {
                break;
            }
            let requested = q.requested.remove(id);
            if requested || (force && !manual) || slot.due <= Instant::now() {
                q.status["channels"][id]["state"] = "checking".into();
                drop(q);
                slot.check(&api, &timer, requested);
                let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                q.status["channels"][id] = slot.report.clone();
            }
            due = due.min(slot.due);
        }
        // A queued request may race a channel removal or a generation change.
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        q.requested.retain(|key| extra.contains_key(key));
        wait = due.saturating_duration_since(Instant::now());
    }
}

pub fn start() {
    START.call_once(|| {
        if thread::Builder::new()
            .name("leastLoad".into())
            .spawn(worker)
            .is_err()
        {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            q.status = Task::default().report("error", Some("worker_unavailable"), false);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    struct Fixture {
        root: PathBuf,
        source: PathBuf,
        pool: PathBuf,
        initial: Vec<u8>,
    }
    impl Fixture {
        fn new() -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root =
                std::env::temp_dir().join(format!("uvpnc-pool-{}-{unique}", std::process::id()));
            let source = root.join("active.json");
            let home = root.join(digest("example")).join("abcde0123456789a");
            fs::create_dir_all(&home).unwrap();
            let model = json!({
                "policy":{"probe":{"mode":"simple","url":"https://example.test/x?a=b&c=d",
                    "interval_seconds":120,"timeout_seconds":1,"sampling":1,"parallel":1},
                    "candidate_tags":["A","B","C"],"observe_tags":["A","B","C"],"fallback_tag":"A",
                    "expected":2,"max_rtt_ms":0,"baselines_ms":[],"tolerance":0,"cost_by_tag":{}},
                "proxies":{"A":{"name":"PROFILE-OUT-1","password":"private"},
                    "B":{"name":"PROFILE-OUT-2","password":"private"},
                    "C":{"name":"PROFILE-OUT-3","password":"private"}}
            });
            let config = json!({"id":"example","profile":"example","generation":1,"model":model,"home":home});
            fs::write(&source, config.to_string()).unwrap();
            let state = active(&source).unwrap();
            let pool = state.pool_path(&root).unwrap();
            let initial =
                serde_json::to_vec_pretty(&state.pool(&["A".to_string()]).unwrap()).unwrap();
            fs::write(&pool, &initial).unwrap();
            Self {
                root,
                source,
                pool,
                initial,
            }
        }
        fn run(&self, t: &mut Task, delays: [u64; 3], puts: &[u16], switch: bool) -> Checked<bool> {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let api_url = format!("http://{}", listener.local_addr().unwrap());
            thread::scope(|s| {
                let server=s.spawn(||{
                    let start=Instant::now();
                    let prefix=format!("LAB-{}-",digest("example"));
                    for n in 0..3+puts.len(){
                        let mut stream=loop{
                            if let Ok((c,_))=listener.accept(){break c;}
                            assert!(start.elapsed()<Duration::from_secs(5),"missing request");
                            thread::sleep(Duration::from_millis(1));
                        };
                        stream.set_nonblocking(false).unwrap();
                        let mut reader=BufReader::new(&stream);
                        let mut line=String::new();
                        reader.read_line(&mut line).unwrap();
                        for header in reader.lines(){
                            if header.unwrap().is_empty(){break;}
                        }
                        let (code,body)=if n<3{
                            let expected=format!("GET /proxies/{prefix}PROFILE-OUT-{}/delay?url=https%3A%2F%2Fexample.test%2Fx%3Fa%3Db%26c%3Dd&timeout=1000 ",n+1);
                            assert!(line.starts_with(&expected));
                            if switch && n==2{
                                let mut changed:Value=serde_json::from_slice(&fs::read(&self.source).unwrap()).unwrap();
                                changed["generation"]=3.into(); // A -> B -> A
                                fs::write(&self.source,changed.to_string()).unwrap();
                            }
                            (200,json!({"delay":delays[n]}).to_string())
                        }else{
                            assert!(line.starts_with(&format!("PUT /providers/proxies/{prefix}profile-pool ")));
                            assert_eq!(fs::read(&self.pool).unwrap()==self.initial,n==4);
                            (puts[n-3],String::new())
                        };
                        write!(stream,"HTTP/1.1 {code} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                    }
                });
                let result = t.cycle(
                    &Controller::new(&api_url),
                    &Instant::now(),
                    &self.source,
                    &self.root,
                    false,
                );
                server.join().unwrap();
                result
            })
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.pool);
            let _ = fs::remove_file(&self.source);
            let _ = fs::remove_dir(self.pool.parent().unwrap());
            let _ = fs::remove_dir(self.root.join(digest("example")));
            let _ = fs::remove_dir(&self.root);
        }
    }

    #[test]
    fn independent_pool_checks_and_generation_change_are_isolated() {
        for switch in [false, true] {
            let f = Fixture::new();
            let extra: Value = serde_json::from_slice(&fs::read(&f.source).unwrap()).unwrap();
            let main = json!({"id":"primary","profile":"main","generation":2,"home":"unused","model":{},
                              "channel_pools":{"example":extra}});
            fs::write(&f.source, main.to_string()).unwrap();
            let mut task = Task {
                channel: Some("example".to_string()),
                ..Default::default()
            };
            let puts: &[u16] = if switch { &[] } else { &[204] };
            let result = f.run(&mut task, [60, 35, 20], puts, switch);
            if switch {
                assert_eq!(result, Err("superseded"));
                assert_eq!(fs::read(&f.pool).unwrap(), f.initial);
            } else {
                assert_eq!(result, Ok(true));
                assert_eq!(task.selected, ["C", "B"]);
                assert_eq!(task.report("ready", None, true)["generation"], 2);
            }
            assert_eq!(task.channel.as_deref(), Some("example"));
            assert_eq!(active(&f.source).unwrap().profile, "main");
        }
    }

    #[test]
    fn native_strategy_reads_scoped_health_without_republishing_the_pool() {
        let f = Fixture::new();
        let mut state = active(&f.source).unwrap();
        let mut task = Task::default();
        let url = state.model["policy"]["probe"]["url"]
            .as_str()
            .unwrap()
            .to_owned();
        let name = |n| format!("LAB-{}-PROFILE-OUT-{n}", digest(&state.profile));
        let snapshot = json!({
            "example":{"now":name(2)},
            (name(1)):{"alive":true,"history":[{"delay":33}]},
            (name(2)):{"alive":false,"extra":{(url):{"alive":true,"history":[{"delay":22}]}}},
            (name(3)):{"alive":false}
        });
        state.model["balance_strategy"] = "fallback".into();
        task.observe_mihomo(&state, &snapshot);
        assert_eq!(task.selected, ["B"]);
        assert_eq!(task.servers[1]["delay_ms"], 22);
        state.model["balance_strategy"] = "round-robin".into();
        task.observe_mihomo(&state, &snapshot);
        assert_eq!(task.selected, ["A", "B"]);
        assert_eq!(task.servers.len(), 3);
        assert_eq!(fs::read(&f.pool).unwrap(), f.initial);
        let report = task.report("disabled", None, false).to_string();
        assert!(!report.contains("example.test"));
        assert!(!report.contains("private"));
        assert!(!report.contains("PROFILE-OUT"));
    }

    #[test]
    fn complete_series_selects_lowest_delays_and_avoids_rewrites() {
        let f = Fixture::new();
        let mut task = Task::default();
        assert_eq!(f.run(&mut task, [72, 38, 12], &[204], false), Ok(true));
        assert_eq!(task.selected, ["C", "B"]);
        assert_eq!(task.interval, 120);
        let report = task.report("ready", None, true).to_string();
        for secret in [
            "private",
            "example.test",
            "password",
            "PROFILE-OUT",
            "pool.json",
        ] {
            assert!(!report.contains(secret));
        }
        assert_eq!(f.run(&mut task, [72, 38, 12], &[], false), Ok(false));
        let current = fs::read(&f.pool).unwrap();
        assert_eq!(
            f.run(&mut task, [0, 0, 0], &[], false),
            Err("all_probes_failed")
        );
        assert_eq!(fs::read(&f.pool).unwrap(), current);
        assert_eq!(task.selected, ["C", "B"]);
    }

    #[test]
    fn rollback_restores_exact_bytes_and_reloads_previous_pool() {
        let f = Fixture::new();
        let mut task = Task::default();
        assert_eq!(
            f.run(&mut task, [80, 45, 30], &[503, 204], false),
            Err("reload_failed")
        );
        assert_eq!(fs::read(&f.pool).unwrap(), f.initial);
        assert_eq!(task.selected, ["A"]);
        assert_eq!(fs::read_dir(f.pool.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn same_id_new_generation_discards_old_result() {
        let f = Fixture::new();
        assert_eq!(
            f.run(&mut Task::default(), [80, 45, 30], &[], true),
            Err("superseded")
        );
        assert_eq!(fs::read(&f.pool).unwrap(), f.initial);
    }
}
