//! Native telemetry for the Rust-only panel. One periodic sampler for all clients.
//! The ring and the API contain only aggregate counters; no host, address, proxy,
//! rule, connection ID, user identity or connection payload crosses this boundary.
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader};
use std::sync::{Mutex, Once};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(crate) mod resources;
pub(crate) mod traffic;

const PERIOD: u64 = 15;
const WINDOW: u64 = 3600;
const CAPACITY: usize = (WINDOW / PERIOD + 1) as usize;
const MAX_GAP: Duration = Duration::from_secs(90);
const CONTROL: &str = "http://127.0.0.1:9090";

#[derive(Deserialize)]
struct Version {
    version: String,
}

#[derive(Deserialize)]
enum Network {
    #[serde(rename = "tcp")]
    Tcp,
    #[serde(rename = "udp")]
    Udp,
    #[serde(other)]
    Other,
}

// Mihomo emits an empty sourceIP for internal connections. Keep their counters
// without attributing them to a client or rejecting the entire /connections poll.
fn source_ip<'de, D: Deserializer<'de>>(d: D) -> Result<Option<std::net::IpAddr>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.and_then(|ip| ip.parse().ok()))
}

#[derive(Deserialize)]
struct Metadata {
    #[serde(default, rename = "sourceIP", deserialize_with = "source_ip")]
    ip: Option<std::net::IpAddr>,
    network: Option<Network>,
}

#[derive(Deserialize)]
struct Connection {
    id: Option<String>,
    chains: Option<Vec<String>>,
    rule: Option<String>,
    metadata: Option<Metadata>,
    download: Option<u64>,
    upload: Option<u64>,
}

#[derive(Default, Debug, Clone, Copy)]
struct Counters {
    count: u64,
    download: u64,
    upload: u64,
}

impl Counters {
    fn add(&mut self, entry: &Connection) {
        self.count += 1;
        self.download = self
            .download
            .saturating_add(entry.download.unwrap_or_default());
        self.upload = self.upload.saturating_add(entry.upload.unwrap_or_default());
    }
}

#[derive(Default, Debug, Clone, Copy)]
struct Active {
    all: Counters,
    tcp: Counters,
    udp: Counters,
}

impl<'de> Deserialize<'de> for Active {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Count;
        impl<'de> Visitor<'de> for Count {
            type Value = Active;
            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a list of Mihomo connections")
            }
            fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
                let mut active = Active::default();
                // Do not materialize a Vec<Connection>, even for a busy router.
                while let Some(mut entry) = seq.next_element::<Connection>()? {
                    active.all.add(&entry);
                    crate::meter::observe(
                        entry.id.take(),
                        entry.chains.take().unwrap_or_default(),
                        entry.rule.take(),
                        entry.metadata.as_ref().and_then(|m| m.ip),
                        entry.download.unwrap_or_default(),
                        entry.upload.unwrap_or_default(),
                    );
                    match entry.metadata.as_ref().and_then(|m| m.network.as_ref()) {
                        Some(Network::Tcp) => active.tcp.add(&entry),
                        Some(Network::Udp) => active.udp.add(&entry),
                        _ => (),
                    }
                }
                Ok(active)
            }
        }
        d.deserialize_seq(Count)
    }
}

// The core counts at the same point as its lifetime totals, including flows
// which start and finish between two polls. Never substitute active bytes.
#[derive(serde::Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub(crate) struct ProtocolTotals {
    tcp_download: u64,
    tcp_upload: u64,
    udp_download: u64,
    udp_upload: u64,
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase")]
struct Totals {
    download_total: u64,
    upload_total: u64,
    protocols: Option<ProtocolTotals>,
    connections: Option<Active>,
}

impl Totals {
    fn counters(&self) -> Value {
        let active = self.connections.unwrap_or_default();
        json!({
            "download":self.download_total, "upload":self.upload_total,
            "active_download":active.all.download, "active_upload":active.all.upload,
            "tcp_download":self.protocols.map(|p|p.tcp_download), "tcp_upload":self.protocols.map(|p|p.tcp_upload),
            "udp_download":self.protocols.map(|p|p.udp_download), "udp_upload":self.protocols.map(|p|p.udp_upload),
        })
    }

    fn connections(&self) -> [u64; 3] {
        let active = self.connections.unwrap_or_default();
        [active.all.count, active.tcp.count, active.udp.count]
    }

    fn rates(&self, before: Self, elapsed: Duration) -> Option<[f64; 2]> {
        // Do not invent traffic or a negative speed if the core restarted.
        if elapsed.is_zero() || elapsed > MAX_GAP {
            return None;
        }
        let mbps = |bytes: u64| {
            (bytes as f64 * 8.0 / elapsed.as_secs_f64() / 10_000.0).round_ties_even() / 100.0
        };
        Some([
            mbps(self.download_total.checked_sub(before.download_total)?),
            mbps(self.upload_total.checked_sub(before.upload_total)?),
        ])
    }
}

fn get<T: serde::de::DeserializeOwned>(agent: &ureq::Agent, path: &str, limit: u64) -> Option<T> {
    let mut response = agent.get(format!("{CONTROL}{path}")).call().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let reader = response.body_mut().with_config().limit(limit).reader();
    serde_json::from_reader(BufReader::new(reader)).ok()
}

// Do not pass through arbitrary strings from the local service or image metadata.
fn version(raw: &str) -> Option<String> {
    let v = raw.trim();
    if v.is_empty()
        || v.len() > 64
        || !v.bytes().any(|b| b.is_ascii_digit())
        || !v
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b))
    {
        return None;
    }
    Some(v.to_owned())
}

pub(crate) fn timestamp() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

#[derive(Clone, Copy, Default)]
struct Cpu {
    total: u64,
    idle: u64,
}

impl Cpu {
    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        if words.next()? != "cpu" {
            return None;
        }
        // guest and guest_nice are already included in user and nice.
        let mut ticks = [0u64; 8];
        for (i, tick) in ticks.iter_mut().enumerate() {
            if let Some(word) = words.next() {
                *tick = word.parse().ok()?;
            } else if i < 5 {
                return None;
            }
        }
        Some(Self {
            total: ticks.iter().copied().try_fold(0u64, u64::checked_add)?,
            idle: ticks[3].checked_add(ticks[4])?,
        })
    }
    fn read() -> Option<Self> {
        let mut line = String::new();
        BufReader::new(fs::File::open("/proc/stat").ok()?)
            .read_line(&mut line)
            .ok()?;
        Self::parse(&line)
    }
    fn percent(&self, previous: Self) -> Option<f64> {
        let total = self.total.checked_sub(previous.total)?;
        let busy = total.checked_sub(self.idle.checked_sub(previous.idle)?)?;
        (total > 0).then(|| (busy as f64 * 1000.0 / total as f64).round() / 10.0)
    }
}

pub(crate) fn bytes(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut parts = line.strip_prefix(key)?.split_whitespace();
        let kib = parts.next()?.parse::<u64>().ok()?;
        if parts.next() != Some("kB") {
            return None;
        }
        kib.checked_mul(1024)
    })
}

// Fallback for kernels without memory.peak. Record at the resource sampling
// interval even when nobody has the core status tab open.
pub(crate) fn sampled_peak(bytes: u64) -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PEAK: AtomicU64 = AtomicU64::new(0);
    PEAK.fetch_max(bytes, Ordering::Relaxed).max(bytes)
}

#[derive(Clone, Copy, Default)]
struct Space {
    available: u64,
    total: u64,
}

#[cfg(target_os = "linux")]
fn space(path: &std::ffi::CStr) -> Option<Space> {
    let mut result = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is a NUL-terminated constant. statvfs initializes result
    // on success, and no field is read when it fails.
    if unsafe { libc::statvfs(path.as_ptr(), result.as_mut_ptr()) } != 0 {
        return None;
    }
    let stat = unsafe { result.assume_init() };
    let block = stat.f_frsize as u64;
    Some(Space {
        available: block.checked_mul(stat.f_bavail as u64)?,
        total: block.checked_mul(stat.f_blocks as u64)?,
    })
}

#[cfg(not(target_os = "linux"))]
fn space(_: &std::ffi::CStr) -> Option<Space> {
    None
}

#[cfg(target_os = "linux")]
pub(crate) fn available_on(path: &std::ffi::CStr) -> Option<u64> {
    space(path).map(|s| s.available)
}

#[derive(Clone, Copy, Default)]
struct Resources {
    cpu: Option<f64>,
    used: Option<u64>,
    total: Option<u64>,
    container: Option<u64>,
    limit: Option<u64>,
    pss: Option<u64>,
}

#[derive(Clone, Default)]
struct Device {
    model: Option<String>,
    firmware: Option<String>,
    architecture: Option<String>,
    cores: Option<u64>,
}

#[derive(Default)]
struct ResourceSampler {
    device: Device,
    retry_at: Option<Instant>,
    failures: u32,
}

impl ResourceSampler {
    fn decode(raw: &Value) -> Option<(Device, u64, u64, u64)> {
        let row = match raw.as_array() {
            Some(rows) if rows.len() == 1 => &rows[0],
            Some(_) => return None,
            None => raw,
        };
        // RouterOS REST normally serializes numbers as decimal strings.
        // Never substitute zero for a missing sensor or a failed conversion.
        let number = |name: &str| {
            row[name].as_u64().or_else(|| {
                let s = row[name].as_str()?.trim();
                s.bytes()
                    .all(|c| c.is_ascii_digit())
                    .then(|| s.parse::<u64>().ok())
                    .flatten()
            })
        };
        let text = |name: &str| {
            row[name]
                .as_str()
                .map(str::trim)
                .filter(|v| {
                    !v.is_empty()
                        && v.len() <= 120
                        && !v.chars().any(char::is_control)
                        && !v.contains(['@', ':', '\\', '/'])
                })
                .map(str::to_owned)
        };
        let cpu = number("cpu-load").filter(|n| *n <= 100)?;
        let total = number("total-memory").filter(|n| *n > 0)?;
        let used = total.checked_sub(number("free-memory")?)?;
        let device = Device {
            model: text("board-name"),
            firmware: text("version"),
            architecture: text("architecture-name"),
            cores: number("cpu-count").filter(|n| *n > 0),
        };
        Some((device, cpu, used, total))
    }

    fn sample(
        &mut self,
        now: Instant,
        configured: bool,
        point: &mut Resources,
        fetch: impl FnOnce() -> Option<Value>,
    ) -> Device {
        if !configured {
            *self = Self::default();
            return Device {
                architecture: Some(std::env::consts::ARCH.to_owned()),
                cores: thread::available_parallelism().ok().map(|n| n.get() as u64),
                ..Device::default()
            };
        }
        // A missing REST measurement is a gap on the RouterOS graph. Keep
        // cgroup counters independent, and never label Linux values RouterOS.
        point.cpu = None;
        point.used = None;
        point.total = None;
        if self.retry_at.is_none_or(|t| now >= t) {
            if let Some((device, cpu, used, total)) = fetch().as_ref().and_then(Self::decode) {
                self.device = device;
                self.failures = 0;
                self.retry_at = None;
                point.cpu = Some(cpu as f64);
                point.used = Some(used);
                point.total = Some(total);
            } else {
                // Retry after 30, 60, 120, 240 and then 300 seconds.
                self.failures = (self.failures + 1).min(5);
                let wait = (PERIOD << self.failures).min(300);
                self.retry_at = Some(now + Duration::from_secs(wait));
            }
        }
        self.device.clone()
    }
}

impl Resources {
    // Keep the original cgroup counters at indices 4 and 5 for old clients.
    // Both the stored history and the live stream use this exact layout.
    fn row(&self, at: f64) -> Value {
        json!([at, self.cpu, self.used, self.total, self.container, self.limit, self.pss])
    }

    fn read(last_cpu: &mut Option<Cpu>, router: bool) -> Self {
        let lab = crate::panel::process_snapshot();
        let container = lab["memory"]["total"].as_u64();
        let limit = lab["memory"]["limit"].as_u64().filter(|&n| n > 0);
        let pss = lab["pss_bytes"].as_u64();
        if router {
            *last_cpu = None;
            return Self {
                container,
                limit,
                pss,
                ..Self::default()
            };
        }
        let current = Cpu::read();
        let cpu = current.and_then(|sample| sample.percent((*last_cpu)?));
        *last_cpu = current;
        let mem = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let total = bytes(&mem, "MemTotal:");
        let used = total.and_then(|n| n.checked_sub(bytes(&mem, "MemAvailable:")?));
        Self {
            cpu,
            used,
            total,
            container,
            limit,
            pss,
        }
    }
}

// Use the very same directories and KiB rounding as 0.7.3 vpn_components.used_bytes.
// Run outside the telemetry sampler, never inside an HTTP request or a history lock.
static DISK_USAGE: Mutex<Option<u64>> = Mutex::new(None);

#[cfg(target_os = "linux")]
fn monitor_usage() {
    loop {
        let usage = std::process::Command::new("/usr/bin/du")
            .args([
                "-sk", "/bin", "/sbin", "/lib", "/usr", "/mihomo", "/etc", "/var", "/root",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| usage_bytes(&o.stdout));
        if let Ok(mut cached) = DISK_USAGE.lock() {
            *cached = usage;
        }
        thread::sleep(Duration::from_secs(300));
    }
}

#[cfg(any(test, target_os = "linux"))]
fn usage_bytes(output: &[u8]) -> Option<u64> {
    let mut total = 0u64;
    let text = std::str::from_utf8(output).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    for line in text.lines() {
        let kib = line.split_whitespace().next()?.parse::<u64>().ok()?;
        total = total.checked_add(kib)?;
    }
    total.checked_mul(1024)
}

#[test]
fn usage_matches_du_and_rejects_bad_totals() {
    assert_eq!(usage_bytes(b"904\t/bin\n144\t/sbin\n"), Some(1048 * 1024));
    assert_eq!(usage_bytes(b""), None);
    assert_eq!(usage_bytes(b"42\t/root\ninvalid"), None);
    assert_eq!(usage_bytes(b"18446744073709551615\t/lib"), None);
}

#[derive(Default)]
struct System {
    device: Device,
    router: bool,
    core: Option<String>,
    image: Option<String>,
    data: Option<Space>,
    root: Option<Space>,
    container_size: Option<u64>,
    rust_rss: Option<u64>,
    mihomo_rss: Option<u64>,
    mihomo_count: Option<usize>,
}

fn image_version() -> Option<String> {
    fs::read_to_string("/usr/local/lib/mihomo-panel/VERSION").ok().and_then(|s| version(&s))
}

// Inspect the running image and both filesystems at the same time as the
// RouterOS check. The data volume may be on a different device from root.
pub(crate) fn installation() -> Value {
    let data = space(c"/etc/mihomo");
    let root = space(c"/");
    json!({
        "image": image_version(),
        "memory": crate::panel::container_memory(),
        "storage_free": data.as_ref().map(|s| s.available),
        "storage_total": data.as_ref().map(|s| s.total),
        "root_free": root.as_ref().map(|s| s.available),
        "root_total": root.as_ref().map(|s| s.total),
    })
}

impl System {
    fn read(device: Device, router: bool) -> Self {
        let lab = crate::panel::process_snapshot();
        let mihomo_count = lab["mihomo"].as_array().map(Vec::len);
        let mihomo_rss = lab["mihomo"].as_array().and_then(|items| {
            items.iter().try_fold(0_u64, |sum, p| sum.checked_add(p["rss_kib"].as_u64()?))?.checked_mul(1024)
        });
        Self {
            core: None,
            device,
            router,
            image: image_version(),
            data: space(c"/etc/mihomo"),
            root: space(c"/"),
            container_size: DISK_USAGE.lock().ok().and_then(|v| *v),
            rust_rss: lab["rust"]["rss_kib"].as_u64().and_then(|v| v.checked_mul(1024)),
            mihomo_rss,
            mihomo_count,
        }
    }
}

#[derive(Default)]
struct History {
    system: System,
    previous: Option<(Instant, Totals)>,
    resources: VecDeque<(f64, Resources)>,
    traffic: VecDeque<(f64, [f64; 2])>,
    sampled_at: Option<f64>,
    resource_at: Option<Instant>,
}

fn push<T>(series: &mut VecDeque<(f64, T)>, at: f64, point: T) {
    // Drop future points if the device clock is corrected after boot.
    if series.back().is_some_and(|p| p.0 > at) {
        series.clear();
    }
    while series.len() >= CAPACITY || series.front().is_some_and(|p| p.0 < at - WINDOW as f64) {
        series.pop_front();
    }
    series.push_back((at, point));
}

impl History {
    fn record(
        &mut self,
        now: Instant,
        at: f64,
        network: Option<Totals>,
        resources: Resources,
        system: System,
    ) {
        if self.system.router != system.router {
            self.resources.clear();
        }
        self.resource_at = (resources.cpu.is_some() || resources.used.is_some()).then_some(now);
        self.system = system;
        self.sampled_at = Some(at);
        push(&mut self.resources, at, resources);
        if let (Some((before, old)), Some(new)) = (self.previous, network) {
            if let Some(rate) = new.rates(old, now.saturating_duration_since(before)) {
                push(&mut self.traffic, at, rate);
            }
        }
        // A failed poll invalidates the baseline even when counters later recover.
        self.previous = network.map(|sample| (now, sample));
    }

    fn view(&self, now: Instant, at: f64) -> Value {
        self.window(now, at, at - WINDOW as f64)
    }

    fn window(&self, now: Instant, at: f64, since: f64) -> Value {
        let live = self
            .previous
            .filter(|(when, _)| now.saturating_duration_since(*when) <= MAX_GAP)
            .map(|(_, sample)| sample);
        let info = &self.system;
        let mut result = json!({
            "ok":true, "core_online":live.is_some(), "now":at, "sampled_at":self.sampled_at,
            "interval_seconds":PERIOD, "series":[""],
            "connections":live.as_ref().map(Totals::connections),
            "network":live.as_ref().map(Totals::counters),
            "rust_rss":info.rust_rss,"mihomo_rss":info.mihomo_rss,"mihomo_count":info.mihomo_count,
            "system":{
                "core":info.core,
                "image":info.image,
                "panel":crate::native::PANEL_VERSION,
                "resource_source": if info.router {"RouterOS"} else {"Linux"},
                "resource_online": self.resource_at.is_some_and(|t| now.saturating_duration_since(t)<=Duration::from_secs(PERIOD*3)),
                "model":info.device.model,
                "firmware":info.device.firmware,
                "architecture":info.device.architecture,
                "cores":info.device.cores,
                "container_size":info.container_size,
                "storage_free":info.data.map(|x|x.available),
                "storage_total":info.data.map(|x|x.total),
                "root_free":info.root.map(|x|x.available),
                "root_total":info.root.map(|x|x.total),
            },
        });
        // Construct the two output arrays directly; avoid cloning one hour of points.
        result["traffic"] = Value::Array(
            self.traffic
                .iter()
                .filter(|(t, _)| *t >= since && *t <= at)
                .map(|(t, rates)| json!([t, [rates]]))
                .collect(),
        );
        result["resources"] = Value::Array(
            self.resources
                .iter()
                .filter(|(t, _)| *t >= since && *t <= at)
                .map(|(t, r)| r.row(*t))
                .collect(),
        );
        result
    }
}

fn history() -> &'static Mutex<History> {
    static DATA: std::sync::OnceLock<Mutex<History>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| Mutex::new(History::default()))
}

#[derive(Default)]
struct CoreVersion(Option<(Instant, String)>);

impl CoreVersion {
    // The controller can answer /version even when /connections is unavailable.
    fn sample(&mut self, now: Instant, read: impl FnOnce() -> Option<Version>) -> Option<String> {
        const REFRESH: Duration = Duration::from_secs(300);
        let age = self.0.as_ref().map(|(at, _)| now.saturating_duration_since(*at));
        if age.is_none_or(|elapsed| elapsed >= REFRESH) {
            if let Some(value) = read().and_then(|v| version(&v.version)) {
                self.0 = Some((now, value));
            } else if age.is_some_and(|elapsed| elapsed >= REFRESH + MAX_GAP) {
                self.0 = None;
            }
        }
        self.0.as_ref().map(|(_, v)| v.clone())
    }
}

fn collect() {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .into();
    let mut core = CoreVersion::default();
    let mut warmup = true;
    loop {
        let started = Instant::now();
        crate::meter::begin();
        let network = get::<Totals>(&agent, "/connections", 16 * 1024 * 1024);
        let now = Instant::now();
        let at = timestamp();
        crate::meter::complete(&agent, network.is_some(), at as u64);
        let (_, resources, device, router) = resources::latest()
            .filter(|(t, ..)| (timestamp() - t).abs() <= 2. * PERIOD as f64)
            .unwrap_or_else(|| (at, Resources::default(), Device::default(), crate::router::configured()));
        let mut system = System::read(device, router);
        if system.mihomo_count == Some(0) {
            core = CoreVersion::default();
        } else {
            system.core = core.sample(now, || get(&agent, "/version", 8192));
        }
        // No network access or procfs reads while the UI holds the history lock.
        if let Ok(mut state) = history().lock() {
            state.record(now, at, network, resources, system);
        }
        // A short second sample provides a CPU and speed baseline during startup.
        let interval = if warmup { 1 } else { PERIOD };
        warmup = false;
        thread::sleep(Duration::from_secs(interval).saturating_sub(started.elapsed()));
    }
}

/// Start at most one sampler even if multiple listeners are created.
pub fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        resources::start();
        traffic::start();
        #[cfg(target_os = "linux")]
        if let Err(e) = thread::Builder::new()
            .name("disk-usage".into())
            .stack_size(128 * 1024)
            .spawn(monitor_usage)
        {
            eprintln!("Disk usage sampler unavailable: {e}");
        }
        if let Err(e) = thread::Builder::new()
            .name("dashboard".into())
            .stack_size(512 * 1024)
            .spawn(collect)
        {
            eprintln!("Dashboard sampler unavailable: {e}");
        }
    });
}

// Include any missed history on resume, then just the newest slow point.
pub(crate) fn change(sent: &mut Option<f64>, since: Option<f64>) -> Option<Value> {
    let data = history().lock().ok()?;
    if data.sampled_at == *sent {
        return None;
    }
    let at = data.sampled_at?;
    *sent = Some(at);
    let from = since.map_or(at, |t| (t + 0.000001).clamp(at - WINDOW as f64, at));
    Some(data.window(Instant::now(), timestamp(), from))
}

pub(crate) fn resource_point() -> Option<Value> {
    let (at, r, _, router) = resources::latest()?;
    if (timestamp() - at).abs() > 2. * PERIOD as f64 {
        return None;
    }
    Some(json!({"source":if router {"RouterOS"} else {"Linux"},
                "sample":r.row(at)}))
}

/// Unix times in seconds, memory and network counters in bytes, rates in Mbit/s.
pub fn snapshot() -> Value {
    match history().lock() {
        Ok(state) => state.view(Instant::now(), timestamp()),
        Err(_) => {
            json!({"ok":false,"core_online":false,"connections":null,"traffic":[],"resources":[]})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn streams_only_numeric_counters() {
        let input=br#"{"connections":[
          {"id":"secret","metadata":{"host":"sensitive","network":"tcp"},"upload":12,"download":30,"chains":["private"]},
          {"metadata":{"network":"udp","sourceIP":"192.0.2.1"},"download":2,"upload":4},
          {"metadata":{"network":"tcp"},"download":1},
          {"metadata":{"network":"unknown"},"download":3},
          {"metadata":null}],"uploadTotal":1234,"downloadTotal":2345,
          "protocols":{"tcp_download":2000,"tcp_upload":1200,"udp_download":345,"udp_upload":34}}"#;
        let totals: Totals =
            serde_json::from_reader(BufReader::with_capacity(3, input.as_slice())).unwrap();
        assert_eq!(totals.connections(), [5, 2, 1]);
        assert_eq!(
            totals.counters(),
            json!({
                "download":2345,"upload":1234,"active_download":36,"active_upload":16,
                "tcp_download":2000,"tcp_upload":1200,"udp_download":345,"udp_upload":34
            })
        );
        let mut history = History::default();
        let now = Instant::now();
        history.record(
            now,
            100.0,
            Some(totals),
            Resources::default(),
            System::default(),
        );
        let serialized = history.view(now, 100.0).to_string();
        for word in [
            "secret",
            "private",
            "sensitive",
            "192.0.2.1",
            "metadata",
            "chains",
        ] {
            assert!(!serialized.contains(word));
        }
    }

    #[test]
    fn internal_connections_keep_totals_without_inventing_a_client() {
        let input = br#"{"connections":[
          {"metadata":{"network":"tcp","sourceIP":"192.0.2.1"},"upload":7},
          {"metadata":{"type":"Inner","network":"udp","sourceIP":""},"download":12},
          {"metadata":{"network":"tcp","sourceIP":"2001:db8::1"},"download":4},
          {"metadata":{"network":"udp","sourceIP":null},"upload":3},
          {"metadata":{"network":"tcp","sourceIP":"invalid"},"upload":1}
        ],"uploadTotal":11,"downloadTotal":16}"#;
        let totals: Totals =
            serde_json::from_reader(BufReader::with_capacity(3, input.as_slice())).unwrap();
        assert_eq!(totals.connections(), [5, 3, 2]);
        assert_eq!(totals.counters()["active_upload"], 11);
        assert_eq!(totals.connections.unwrap().udp.download, 12);
        assert!(totals.counters()["udp_download"].is_null());
        for raw in ["", "invalid", "192.0.2.1", "2001:db8::1"] {
            let metadata: Metadata = serde_json::from_value(json!({"sourceIP":raw})).unwrap();
            assert_eq!(metadata.ip, raw.parse().ok());
        }
    }

    #[test]
    fn version_survives_missing_counters_and_retries_failed_refresh() {
        let now = Instant::now();
        let mut cache = CoreVersion::default();
        let mut history = History::default();
        let system = System {
            core: cache.sample(now, || Some(Version { version: "v1.19.35".into() })),
            ..System::default()
        };
        history.record(now, 100.0, None, Resources::default(), system);
        let view = history.view(now, 100.0);
        assert_eq!(view["system"]["panel"], crate::native::PANEL_VERSION);
        assert_eq!(view["system"]["core"], "v1.19.35");
        assert!(view["connections"].is_null());
        let after = |secs| now + Duration::from_secs(secs);
        assert_eq!(cache.sample(after(299), || panic!()), Some("v1.19.35".into()));
        assert_eq!(cache.sample(after(300), || None), Some("v1.19.35".into()));
        let updated = cache.sample(after(315), || Some(Version { version: "v2.0.0".into() }));
        assert_eq!(updated.as_deref(), Some("v2.0.0"));
        assert_eq!(cache.sample(after(705), || None), None);
    }

    fn router_row() -> Value {
        json!({"cpu-load":"0","cpu-count":"4","board-name":"hAP ax³","architecture-name":"arm64",
               "version":"7.20 (stable)","total-memory":"1048576","free-memory":65536,
               "serial-number":"not-public","private-extra":"private"})
    }

    #[test]
    fn router_resource_view_accepts_rest_shapes_and_rejects_bad_readings() {
        for raw in [router_row(), json!([router_row()])] {
            let (id, cpu, used, total) = ResourceSampler::decode(&raw).unwrap();
            assert_eq!(cpu, 0);
            assert_eq!((used, total), (983040, 1048576));
            assert_eq!(id.model.as_deref(), Some("hAP ax³"));
            assert_eq!(id.firmware.as_deref(), Some("7.20 (stable)"));
            assert_eq!(id.architecture.as_deref(), Some("arm64"));
            assert_eq!(id.cores, Some(4));
        }
        for (field, invalid) in [
            ("cpu-load", json!("101")),
            ("cpu-load", json!(false)),
            ("free-memory", json!(1048577)),
            ("free-memory", json!(-1)),
            ("total-memory", json!("0")),
            ("total-memory", Value::Null),
        ] {
            let mut raw = router_row();
            raw[field] = invalid;
            assert!(ResourceSampler::decode(&raw).is_none());
        }
        assert!(ResourceSampler::decode(&json!([])).is_none());
        assert!(ResourceSampler::decode(&json!([router_row(), router_row()])).is_none());
    }

    #[test]
    fn router_failure_keeps_container_samples_and_backs_off_until_recovery() {
        let now = Instant::now();
        let mut sampler = ResourceSampler::default();
        let point = Resources {
            cpu: Some(10.0),
            used: Some(11),
            total: Some(22),
            container: Some(1234),
            limit: None,
            pss: Some(5678),
        };
        let mut r = point;
        let mut history = History::default();
        let mut record = |t: u64, configured: bool, r: Resources, device: Device| {
            let when = now + Duration::from_secs(t);
            history.record(
                when,
                t as f64,
                None,
                r,
                System {
                    device,
                    router: configured,
                    ..System::default()
                },
            );
            history.view(when, t as f64)
        };
        let device = sampler.sample(now, true, &mut r, || Some(router_row()));
        let ok = record(0, true, r, device);
        assert_eq!(ok["system"]["resource_source"], "RouterOS");
        assert_eq!(ok["system"]["resource_online"], true);
        assert_eq!(
            ok["resources"][0],
            json!([0.0, 0.0, 983040, 1048576, 1234, null, 5678])
        );
        assert!(!ok.to_string().contains("not-public"));
        assert!(!ok.to_string().contains("private"));
        let device = sampler.sample(now + Duration::from_secs(15), true, &mut r, || None);
        let error = record(15, true, r, device);
        assert_eq!(
            error["resources"][1],
            json!([15.0, null, null, null, 1234, null, 5678])
        );
        assert_eq!(error["system"]["resource_source"], "RouterOS");
        assert_eq!(error["system"]["resource_online"], false);
        assert_eq!(error["system"]["model"], "hAP ax³");
        sampler.sample(now + Duration::from_secs(30), true, &mut r, || {
            panic!("backoff")
        });
        sampler.sample(now + Duration::from_secs(45), true, &mut r, || None);
        sampler.sample(now + Duration::from_secs(90), true, &mut r, || {
            panic!("backoff")
        });
        let device = sampler.sample(now + Duration::from_secs(105), true, &mut r, || {
            Some(router_row())
        });
        assert_eq!(
            record(105, true, r, device)["system"]["resource_online"],
            true
        );
        r = point;
        let device = sampler.sample(now + Duration::from_secs(120), false, &mut r, || {
            panic!("standalone")
        });
        let local = record(120, false, r, device);
        assert_eq!(local["system"]["resource_source"], "Linux");
        assert_eq!(local["system"]["model"], Value::Null);
        assert_eq!(
            local["resources"],
            json!([[120.0, 10.0, 11, 22, 1234, null, 5678]])
        );
    }

    fn sample(download_total: u64, upload_total: u64) -> Totals {
        Totals {
            download_total,
            upload_total,
            protocols: None,
            connections: None,
        }
    }

    #[test]
    fn no_active_connections_distinct_from_failed_poll() {
        let none: Totals =
            serde_json::from_str(r#"{"connections":null,"downloadTotal":1,"uploadTotal":0}"#)
                .unwrap();
        assert_eq!(none.connections(), [0, 0, 0]);
        assert!(serde_json::from_str::<Totals>(r#"{"connections":[]}"#).is_err());
        let mut history = History::default();
        let now = Instant::now();
        history.record(
            now,
            100.0,
            Some(none),
            Resources::default(),
            System::default(),
        );
        assert_eq!(history.view(now, 100.0)["connections"], json!([0, 0, 0]));
        let later = now + Duration::from_secs(91);
        assert!(history.view(later, 191.0)["connections"].is_null());
        history.record(later, 191.0, None, Resources::default(), System::default());
        assert!(history.view(later, 191.0)["network"].is_null());
        history.record(
            later + Duration::from_secs(2),
            193.0,
            Some(sample(200, 20)),
            Resources::default(),
            System::default(),
        );
        assert!(history.traffic.is_empty());
    }

    #[test]
    fn dashboard_payload_units_and_order() {
        let mut history = History::default();
        let now = Instant::now();
        history.record(
            now,
            300.0,
            Some(sample(100, 200)),
            Resources::default(),
            System::default(),
        );
        let next = now + Duration::from_secs(10);
        let point = Resources {
            cpu: Some(12.5),
            used: Some(3072),
            total: Some(8192),
            container: Some(1024),
            limit: None,
            pss: None,
        };
        history.record(
            next,
            310.0,
            Some(sample(12_500_100, 5_000_200)),
            point,
            System::default(),
        );
        let result = history.view(next, 310.0);
        assert_eq!(result["traffic"], json!([[310.0, [[10.0, 4.0]]]]));
        assert_eq!(
            result["resources"][1],
            json!([310.0, 12.5, 3072, 8192, 1024, null, null])
        );
        assert_eq!(result["series"], json!([""]));
        assert_eq!(result["network"]["upload"], 5_000_200);
    }

    #[test]
    fn no_spikes_on_resets_or_large_time_gaps() {
        let prev = sample(100, 20);
        for (next, seconds) in [
            (sample(99, 30), 1),
            (sample(200, 15), 1),
            (prev, 0),
            (prev, 91),
        ] {
            assert_eq!(next.rates(prev, Duration::from_secs(seconds)), None);
        }
    }

    #[test]
    fn limits_history_and_handles_clock_changes() {
        let mut points = VecDeque::new();
        for i in 0..500 {
            push(&mut points, i as f64, ());
        }
        assert_eq!(points.len(), CAPACITY);
        push(&mut points, 5000.0, ());
        assert_eq!(points.len(), 1);
        push(&mut points, 100.0, ());
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].0, 100.0);
    }

    #[test]
    fn proc_units_and_guest_accounting() {
        let before = Cpu::parse("cpu 10 5 5 70 10 0 0 0 1000 2000").unwrap();
        let after = Cpu::parse("cpu 20 15 10 140 15 0 0 0 1100 2000").unwrap();
        assert_eq!(after.percent(before), Some(25.0));
        assert_eq!(before.percent(after), None);
        assert_eq!(after.percent(after), None);
        assert_eq!(
            bytes("VmSize: 64 kB\nVmRSS:\t  12 kB\n", "VmRSS:"),
            Some(12 * 1024)
        );
        assert_eq!(bytes("VmRSS: 512\n", "VmRSS:"), None);
        assert_eq!(version(" v1.2.3 \n").as_deref(), Some("v1.2.3"));
        for suffix in ["", "-upx"] {
            let tag = format!("{}{suffix}", crate::native::PANEL_VERSION);
            assert_eq!(version(&tag).as_ref(), Some(&tag));
        }
        assert!(version("https://user:pass@server/1").is_none());
    }
}
