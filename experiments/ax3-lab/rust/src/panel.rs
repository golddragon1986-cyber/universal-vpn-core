//! Public panel HTTP listener. The compatibility service only accepts local Unix clients.
//! Each connection carries one request; upload and response bodies are streamed.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

mod usage;
mod telemetry;
pub(crate) use telemetry::processes as process_snapshot;

const SOCKET: &str = "/tmp/uvpnc-panel.sock";
const RULES: &str = "/etc/mihomo/rules";
const MAX_HEAD: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 32;
const MAX_META: u64 = 4 * 1024 * 1024;
const SERVER_TAG: &str = "X-Uvpnc-Panel: rust\r\nConnection: close\r\n";
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
static NATIVE: AtomicUsize = AtomicUsize::new(0);
static COMPAT: AtomicUsize = AtomicUsize::new(0);

#[cfg(unix)]
type Backend = std::os::unix::net::UnixStream;
#[cfg(unix)]
fn connect() -> io::Result<Backend> {
    Backend::connect(SOCKET)
}

// Keep native unit tests portable. Never open a TCP fallback on non-Unix hosts.
#[cfg(not(unix))]
type Backend = TcpStream;
#[cfg(not(unix))]
fn connect() -> io::Result<Backend> {
    Err(io::ErrorKind::Unsupported.into())
}

fn send(
    w: &mut impl Write,
    status: &str,
    media: &str,
    headers: &str,
    body: &[u8],
) -> io::Result<()> {
    write!(w, "HTTP/1.1 {status}\r\n{SERVER_TAG}Content-Type: {media}\r\nContent-Length: {}\r\nX-Content-Type-Options: nosniff\r\n{headers}\r\n", body.len())?;
    w.write_all(body)
}

fn send_json(w: &mut impl Write, status: &str, value: Value) -> io::Result<()> {
    send(
        w,
        status,
        "application/json; charset=utf-8",
        "Cache-Control: no-store\r\n",
        value.to_string().as_bytes(),
    )
}

fn failure(w: &mut impl Write, status: &str) -> io::Result<()> {
    send_json(w, status, json!({"ok":false, "message":status}))
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn head(input: &mut impl BufRead, timeout: Duration) -> io::Result<Vec<u8>> {
    let mut result = Vec::with_capacity(1024);
    let start = Instant::now();
    loop {
        if start.elapsed() >= timeout {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let block = input.fill_buf()?;
        if block.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let end = block
            .iter()
            .position(|&b| b == b'\n')
            .map_or(block.len(), |i| i + 1);
        if result.len() + end > MAX_HEAD {
            return Err(invalid());
        }
        result.extend_from_slice(&block[..end]);
        input.consume(end);
        if result.ends_with(b"\r\n\r\n") {
            return Ok(result);
        }
    }
}

struct Request<'a> {
    target: &'a str,
    cookie: &'a [u8],
    post: bool,
    length: u64,
    expect: bool,
    forward: Vec<u8>,
}

fn limit(path: &str) -> u64 {
    match path {
        "/api/native/edit" | "/api/native/run" => 12 * 1024 * 1024,
        "/api/geodata" => 160 * 1024 * 1024 + 16384,
        "/api/backup/restore" => 32 * 1024 * 1024,
        _ => 512 * 1024,
    }
}

fn parse<'a>(raw: &'a [u8], peer: IpAddr) -> Result<Request<'a>, &'static str> {
    const BAD: &str = "400 Bad Request";
    let mut headers = [httparse::EMPTY_HEADER; 96];
    let mut request = httparse::Request::new(&mut headers);
    if request.parse(raw).map_err(|_| BAD)? != httparse::Status::Complete(raw.len()) {
        return Err(BAD);
    }
    let method = request.method.ok_or(BAD)?;
    let post = method == "POST";
    if !post && method != "GET" {
        return Err("405 Method Not Allowed");
    }
    let target = request.path.ok_or(BAD)?;
    if !target.starts_with('/') || target.starts_with("//") {
        return Err(BAD);
    }
    let path = target.split('?').next().ok_or(BAD)?;
    let protected = post || path == "/api/native/stream";
    let mut host = None;
    let mut origin = None;
    let mut length = None;
    let mut expect = false;
    let mut forward =
        format!("{method} {target} HTTP/1.0\r\nX-Uvpnc-Peer: {peer}\r\nConnection: close\r\n")
            .into_bytes();
    for h in request.headers.iter() {
        let key = h.name.to_ascii_lowercase();
        match key.as_str() {
            "host" => {
                let value = std::str::from_utf8(h.value).map_err(|_| BAD)?;
                if value.is_empty()
                    || host.replace(value).is_some()
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b".-_:[]".contains(&b))
                {
                    return Err(BAD);
                }
            }
            "origin" => {
                if origin
                    .replace(std::str::from_utf8(h.value).map_err(|_| BAD)?)
                    .is_some()
                {
                    return Err(BAD);
                }
            }
            "sec-fetch-site" if protected && h.value.eq_ignore_ascii_case(b"cross-site") => {
                return Err("403 Forbidden");
            }
            "transfer-encoding" => return Err(BAD),
            "content-length" => {
                if length.is_some() || !h.value.iter().all(u8::is_ascii_digit) {
                    return Err(BAD);
                }
                length = Some(
                    std::str::from_utf8(h.value)
                        .map_err(|_| BAD)?
                        .parse::<u64>()
                        .map_err(|_| BAD)?,
                );
                continue;
            }
            "expect" => {
                if !h.value.eq_ignore_ascii_case(b"100-continue") {
                    return Err("417 Expectation Failed");
                }
                expect = true;
                continue;
            }
            // Never forward client-supplied identity or hop-by-hop fields.
            "accept" | "cookie" | "user-agent" | "content-type" | "authorization" | "referer"
            | "accept-language" | "last-event-id" | "sec-fetch-site" | "x-requested-with" => (),
            _ => continue,
        }
        forward.extend_from_slice(h.name.as_bytes());
        forward.extend_from_slice(b": ");
        forward.extend_from_slice(h.value);
        forward.extend_from_slice(b"\r\n");
    }
    if host.is_none() && request.version == Some(1) {
        return Err(BAD);
    }
    if protected {
        if let Some(value) = origin {
            let authority = value
                .strip_prefix("http://")
                .or_else(|| value.strip_prefix("https://"));
            if !matches!((authority,host), (Some(a), Some(h)) if a.eq_ignore_ascii_case(h)) {
                return Err("403 Forbidden");
            }
        }
    }
    let length = length.unwrap_or_default();
    if !post && length != 0 {
        return Err(BAD);
    }
    if length > limit(path) {
        return Err("413 Payload Too Large");
    }
    forward.extend_from_slice(format!("Content-Length: {length}\r\n\r\n").as_bytes());
    Ok(Request {
        target,
        cookie: request
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("cookie"))
            .map_or(&[], |h| h.value),
        post,
        length,
        expect,
        forward,
    })
}

// File order is part of the panel's status contract. serde_json::Value alone
// sorts object keys, so keep the order of the draft's "files" section explicitly.
#[derive(Deserialize)]
struct Manifest {
    #[serde(deserialize_with = "file_names")]
    files: Vec<String>,
    revision: u64,
    #[serde(default)]
    routes: Value,
    #[serde(default)]
    clients: Value,
    #[serde(default)]
    scenario_changes: Value,
    #[serde(default)]
    scenario_commit: Value,
    #[serde(default)]
    applying_job: Value,
}

fn file_names<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    struct Names;
    impl<'de> Visitor<'de> for Names {
        type Value = Vec<String>;
        fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("a mapping of draft files")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut names = vec![];
            while let Some(name) = map.next_key::<String>()? {
                map.next_value::<IgnoredAny>()?;
                names.push(name);
            }
            Ok(names)
        }
    }
    d.deserialize_map(Names)
}

fn nonempty(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(v) => v.as_f64() != Some(0.0),
        Value::String(v) => !v.is_empty(),
        Value::Array(v) => !v.is_empty(),
        Value::Object(v) => !v.is_empty(),
    }
}

fn draft_status(bytes: &[u8]) -> Option<Value> {
    let draft = serde_json::from_slice::<Manifest>(bytes).ok()?;
    // In these two transient states load() may complete or roll back a transaction.
    // The existing writer owns both its SQLite connection and its critical section.
    if nonempty(&draft.scenario_commit) || nonempty(&draft.applying_job) {
        return None;
    }
    let mut sections = draft.files;
    let changes = draft.scenario_changes;
    for (name, enabled) in [
        ("routes", nonempty(&draft.routes)),
        ("clients", nonempty(&draft.clients)),
        ("provider-scenarios", nonempty(&changes["provider"])),
        (
            "balancers",
            nonempty(&changes["balancers"]) || nonempty(&changes["profile_pools"]),
        ),
    ] {
        if enabled {
            sections.push(name.into());
        }
    }
    Some(
        json!({"ok":true,"pending":!sections.is_empty(),"revision":draft.revision,"sections":sections}),
    )
}

fn file(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = vec![];
    fs::File::open(path)?
        .take(MAX_META + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_META {
        return Err(invalid());
    }
    Ok(bytes)
}

fn optional(path: &Path, fallback: &[u8]) -> Option<Vec<u8>> {
    match file(path) {
        Ok(data) => Some(data),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(fallback.to_vec()),
        _ => None,
    }
}

fn local_versions(rules: &Path, version_file: &Path) -> Option<Value> {
    let ver = optional(version_file, b"")?;
    let image = std::str::from_utf8(&ver).ok()?.trim();
    let panel: Value =
        serde_json::from_slice(&optional(&rules.join("panel-version.json"), b"{}")?).ok()?;
    let history: Vec<Value> = serde_json::from_slice(&optional(
        &rules.join("container-version-history.json"),
        b"[]",
    )?)
    .ok()?;
    if !history.iter().all(Value::is_object) {
        return None;
    }
    let panel_version = panel["version"]
        .as_str()
        .filter(|v| {
            v.split('.').count() == 3
                && v.split('.')
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        })
        .unwrap_or("сборка из образа");
    Some(
        json!({"ok":true,"current":{"image":if image.is_empty(){None}else{Some(image)},"panel":panel_version,"tag":panel["tag"],"sha256":panel["sha256"]},"history":history}),
    )
}

fn flag_code(path: &str) -> Option<&str> {
    let code = path
        .strip_prefix("/assets/vpn-flags/")?
        .strip_suffix(".png")?;
    let b = code.as_bytes();
    if (b.len() == 2 || b.len() == 6 && b[2] == b'-' && b[3..].iter().all(u8::is_ascii_lowercase))
        && b[..2].iter().all(u8::is_ascii_lowercase)
    {
        Some(code)
    } else {
        None
    }
}

pub(crate) fn native_flag_data(code: &str) -> Option<&'static str> {
    // Use the very same offline 24x18 PNGs as 0.7.3, independently of the data volume.
    static FLAGS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    let flags = FLAGS.get_or_init(|| {
        serde_json::from_slice(include_bytes!("../../../../vendor/panel/panel/vpn-flags.json"))
            .unwrap_or(Value::Null)
    });
    flags.get(code)?.as_str()
}

fn native_flag(code: &str) -> Option<Vec<u8>> {
    STANDARD.decode(native_flag_data(code)?).ok()
}

fn flag(rules: &Path, code: &str) -> Option<Vec<u8>> {
    static FLAGS: Mutex<Option<Value>> = Mutex::new(None);
    let mut flags = FLAGS.lock().ok()?;
    if flags.is_none() {
        *flags = serde_json::from_slice(&file(&rules.join("vpn-flags.json")).ok()?).ok();
    }
    STANDARD.decode(flags.as_ref()?.get(code)?.as_str()?).ok()
}

fn kib(path: &Path, key: &str) -> Option<u64> {
    fs::read_to_string(path).ok()?.lines().find_map(|line| {
        line.strip_prefix(key)?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })
}

fn process(path: &Path, pid: u32) -> Option<Value> {
    let stat = fs::read_to_string(path.join("stat")).ok()?;
    // The executable name may contain spaces and closing parentheses.
    let mut fields = stat.rsplit_once(')')?.1.split_whitespace();
    if fields.next()? == "Z" {
        return None;
    }
    let user: u64 = fields.nth(10)?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    // Reading smaps_rollup walks the page tables. Take RSS and PSS from the same walk.
    let rollup = fs::read_to_string(path.join("smaps_rollup")).unwrap_or_default();
    let mut rss = None;
    let mut pss = None;
    for line in rollup.lines() {
        let mut fields = line.split_whitespace();
        let dst = match fields.next() {
            Some("Rss:") => &mut rss,
            Some("Pss:") => &mut pss,
            _ => continue,
        };
        *dst = fields.next().and_then(|v| v.parse::<u64>().ok());
        if rss.is_some() && pss.is_some() {
            break;
        }
    }
    Some(json!({
        "pid":pid,"cpu_ticks":user.saturating_add(system),"start_ticks":fields.nth(6).and_then(|v|v.parse::<u64>().ok()),
        "rss_kib":rss.or_else(|| kib(&path.join("status"),"VmRSS:")),
        "pss_kib":pss
    }))
}

fn cpu() -> Value {
    static LAST: Mutex<Option<(u64, u64)>> = Mutex::new(None);
    let Ok(data) = fs::read_to_string("/proc/stat") else {
        return Value::Null;
    };
    let cores = data
        .lines()
        .filter(|l| {
            l.strip_prefix("cpu")
                .and_then(|s| s.as_bytes().first())
                .is_some_and(u8::is_ascii_digit)
        })
        .count();
    let counters: Vec<_> = data
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .skip(1)
        .take(8)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if counters.len() < 5 {
        return Value::Null;
    }
    let total: u64 = counters.iter().sum();
    let idle = counters[3] + counters[4];
    let percent = LAST.lock().ok().and_then(|mut last| {
        let (old_total, old_idle) = last.replace((total, idle))?;
        let elapsed = total.checked_sub(old_total)?;
        let busy = elapsed.checked_sub(idle.checked_sub(old_idle)?)?;
        (elapsed > 0).then(|| 100.0 * busy as f64 / elapsed as f64)
    });
    json!({"cores":cores,"total_ticks":total,"idle_ticks":idle,"usage_percent_since_last_sample":percent})
}

pub(crate) fn container_memory() -> Value {
    let root = Path::new("/sys/fs/cgroup");
    let Some(total) = fs::read_to_string(root.join("memory.current")).ok()
        .and_then(|s| s.trim().parse::<u64>().ok()) else { return Value::Null };
    let mut result = json!({"total":total});
    let peak = fs::read_to_string(root.join("memory.peak")).ok()
        .and_then(|s| s.trim().parse::<u64>().ok());
    result["peak"] = peak.unwrap_or_else(|| crate::dashboard::sampled_peak(total)).into();
    result["sampled_peak"] = peak.is_none().into();
    for (name, field) in [("memory.max", "limit"), ("memory.high", "high")] {
        if let Ok(value) = fs::read_to_string(root.join(name)) {
            if let Some(value) = memory_bound(&value) {
                result[field] = value;
            }
        }
    }
    for name in ["memory.stat", "memory.events"] {
        if let Ok(stat) = fs::read_to_string(root.join(name)) {
            memory_counters(&mut result, name, &stat);
        }
    }
    result
}

fn memory_counters(result: &mut Value, name: &str, stat: &str) {
    for line in stat.lines() {
        let mut fields = line.split_whitespace();
        let Some(key) = fields.next() else { continue };
        let Some(value) = fields.next().and_then(|v| v.parse::<u64>().ok()) else { continue };
        match (name, key) {
            // Preserve the raw cgroup file counter, which already includes shmem.
            ("memory.stat", "anon" | "file" | "shmem") => result[key] = value.into(),
            ("memory.events", "high" | "max" | "oom" | "oom_kill") => {
                result["events"][key] = value.into()
            }
            _ => {}
        }
    }
}

fn memory_bound(value: &str) -> Option<Value> {
    match value.trim() {
        "max" => Some("max".into()),
        n => n.parse::<u64>().ok().map(Value::from),
    }
}

// Match the rows shown in Core. A missing rollup invalidates the total;
// RSS and cgroup charges have different meanings and cannot fill the gap.
fn process_pss_bytes(lab: &Value) -> Option<u64> {
    let optional = [&lab["supervisor"], &lab["backend"]]
        .into_iter()
        .filter(|item| !item.is_null());
    let groups = ["mihomo", "validators", "clients"].into_iter()
        .flat_map(|key| lab[key].as_array().into_iter().flatten());
    std::iter::once(&lab["rust"])
        .chain(optional)
        .chain(groups)
        .try_fold(0_u64, |sum, item| sum.checked_add(item["pss_kib"].as_u64()?))?
        .checked_mul(1024)
}

#[test]
fn pss_is_one_total_of_all_visible_processes_in_bytes() {
    let mut sample = json!({
        "rust":{"pss_kib":7316}, "supervisor":{"pss_kib":1024},
        "mihomo":[{"pss_kib":50192,"rss_kib":50196}],
        "memory":{"total":20869120}
    });
    assert_eq!(process_pss_bytes(&sample), Some(58532 * 1024));
    sample["clients"] = json!([{"pss_kib":30},{"pss_kib":10}]);
    sample["validators"] = json!([{"pss_kib":8}]);
    sample["backend"] = json!({"pss_kib":20});
    assert_eq!(process_pss_bytes(&sample), Some(58600 * 1024));
    sample["clients"][1] = json!({"rss_kib":11,"pss_kib":null});
    assert_eq!(process_pss_bytes(&sample), None);
    assert_eq!(process_pss_bytes(&json!({"rust":{"pss_kib":0}})), Some(0));
    assert_eq!(process_pss_bytes(&json!({"rust":{"pss_kib":u64::MAX}})), None);
    assert_eq!(process_pss_bytes(&json!({"memory":{"total":9999}})), None);
}

fn lab_status() -> Value {
    let pid = std::process::id();
    let mut mihomo = vec![];
    let mut validators = vec![];
    let mut python = 0;
    let mut clients = vec![];
    let mut backend = None;
    let mut supervisor = None;
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Ok(id) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if id == pid {
                continue;
            }
            let path = entry.path();
            let comm = fs::read_to_string(path.join("comm")).unwrap_or_default();
            if matches!(
                comm.trim(),
                "sing-box" | "xray" | "openvpn" | "wireguard-go"
            ) {
                if let Some(mut item) = process(&path, id) {
                    item["name"] = comm.trim().into();
                    clients.push(item);
                }
                continue;
            }
            if id == 1 && comm.trim() == "uvpnc-lab" {
                supervisor = process(&path, id);
                continue;
            }
            if comm.trim() != "mihomo" && !comm.starts_with("python") {
                continue;
            }
            if comm.starts_with("python") {
                python += 1;
            }
            let args = fs::read(path.join("cmdline")).unwrap_or_default();
            let has = |arg: &[u8]| args.split(|&v| v == 0).any(|s| s == arg);
            if let Some(item) = process(&path, id) {
                if comm.trim() == "mihomo" {
                    if has(b"-t") || has(b"convert-ruleset") {
                        validators.push(item);
                    } else {
                        mihomo.push(item);
                    }
                } else if has(b"/etc/mihomo/rules/manage_ru_blocked.py") {
                    backend = Some(item);
                }
            }
        }
    }
    let compatibility_socket = Path::new(SOCKET).exists();
    let mut result = json!({
        "ok":true,"panel":"rust","pid":pid,
        "python_count":python, "standalone": crate::native::enabled(),
        "status":if (compatibility_socket || crate::native::enabled()) && !mihomo.is_empty() {"ready"} else {"degraded"},
        "compatibility_socket": compatibility_socket,
        "rust":process(Path::new("/proc/self"),pid),"supervisor":supervisor,"memory":container_memory(),
        "mihomo_count":mihomo.len(),"mihomo":mihomo,"clients":clients,
        "validator_count":validators.len(),"validators":validators,"backend":backend,
        "cpu":cpu(),
        "mem_available_kib":kib(Path::new("/proc/meminfo"),"MemAvailable:"),
        "requests":{"active":ACTIVE.load(Ordering::Relaxed),"native":NATIVE.load(Ordering::Relaxed),
                    "compat":COMPAT.load(Ordering::Relaxed)}
    });
    result["pss_bytes"] = process_pss_bytes(&result).into();
    result
}

fn native(w: &mut impl Write, target: &str, cookie: &[u8]) -> Option<io::Result<()>> {
    let rules = Path::new(RULES);
    let path = target.split('?').next()?;
    let value = match path {
        "/api/subscription-usage" => usage::response(rules, cookie)?,
        "/api/lab/status" => process_snapshot(),
        "/api/configuration/status" => draft_status(&optional(
            &rules.join(".configuration-draft/manifest.json"),
            br#"{"files":{},"revision":0}"#,
        )?)?,
        "/api/panel-update/local" => {
            local_versions(rules, Path::new("/usr/local/lib/mihomo-panel/VERSION"))?
        }
        "/" if target == "/" && rules.join(".quick-setup-pending").is_file() => {
            return Some(send(
                w,
                "302 Found",
                "text/plain",
                "Location: /?tab=quick-setup\r\nCache-Control: no-store\r\n",
                b"",
            ))
        }
        _ if path.starts_with("/assets/vpn-flags/") => {
            return Some(match flag_code(path).and_then(|code| flag(rules, code)) {
                Some(bytes) => send(
                    w,
                    "200 OK",
                    "image/png",
                    "Cache-Control: public, max-age=86400\r\n",
                    &bytes,
                ),
                None => failure(w, "404 Not Found"),
            })
        }
        _ => return None,
    };
    Some(send_json(w, "200 OK", value))
}

// The local HTTP/1.0 service sends Content-Length, or streams until EOF (SSE).
struct Response {
    forward: Vec<u8>,
    length: Option<u64>,
    events: bool,
}

fn response(raw: &[u8]) -> Option<Response> {
    let mut headers = [httparse::EMPTY_HEADER; 96];
    let mut parsed = httparse::Response::new(&mut headers);
    if parsed.parse(raw).ok()? != httparse::Status::Complete(raw.len()) {
        return None;
    }
    let mut forward = format!(
        "HTTP/1.1 {} {}\r\n{SERVER_TAG}",
        parsed.code?,
        parsed.reason.unwrap_or("")
    )
    .into_bytes();
    let mut length = None;
    let mut events = false;
    for h in parsed.headers {
        match h.name.to_ascii_lowercase().as_str() {
            "connection" | "x-uvpnc-panel" | "keep-alive" | "upgrade" | "trailer" | "te" => {
                continue
            }
            "transfer-encoding" => return None,
            "content-length" => {
                if length.is_some() {
                    return None;
                }
                length = Some(std::str::from_utf8(h.value).ok()?.parse().ok()?);
            }
            "content-type" => events = h.value.starts_with(b"text/event-stream"),
            _ => (),
        }
        forward.extend_from_slice(h.name.as_bytes());
        forward.extend_from_slice(b": ");
        forward.extend_from_slice(h.value);
        forward.extend_from_slice(b"\r\n");
    }
    forward.extend_from_slice(b"\r\n");
    Some(Response {
        forward,
        length,
        events,
    })
}

// Release the Python event reader as soon as the browser closes its tab.
// Do not half-close the Unix socket: the event source treats that as a disconnect.
fn copy_events(upstream: &mut BufReader<Backend>, mut client: &TcpStream) -> io::Result<()> {
    upstream
        .get_ref()
        .set_read_timeout(Some(Duration::from_secs(2)))?;
    client.set_read_timeout(Some(Duration::from_millis(1)))?;
    let mut buf = [0; 8192];
    let mut last = Instant::now();
    loop {
        match upstream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                client.write_all(&buf[..n])?;
                last = Instant::now();
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                if last.elapsed() > Duration::from_secs(90) {
                    return Ok(());
                }
                match client.peek(&mut buf[..1]) {
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                        ) =>
                    {
                        ()
                    }
                    _ => return Ok(()),
                }
            }
            Err(e) => return Err(e),
        }
    }
}

fn relay(
    client: &TcpStream,
    mut reader: impl BufRead,
    req: Request<'_>,
    mut upstream: Backend,
) -> io::Result<()> {
    let mut w = client;
    let timeout = Duration::from_secs(300);
    upstream.set_read_timeout(Some(timeout))?;
    upstream.set_write_timeout(Some(Duration::from_secs(60)))?;
    upstream.write_all(&req.forward)?;
    if req.expect && req.length > 0 {
        w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    if req.length > 0 {
        client.set_read_timeout(Some(Duration::from_secs(45)))?;
        match io::copy(&mut reader.by_ref().take(req.length), &mut upstream) {
            Ok(n) if n != req.length => return failure(&mut w, "400 Bad Request"),
            Ok(_) => (),
            // Python may reject a request before reading the entire upload.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                ) =>
            {
                ()
            }
            Err(e) => return Err(e),
        }
    }
    let mut backend = BufReader::new(upstream);
    let Some(reply) = head(&mut backend, timeout).ok().and_then(|h| response(&h)) else {
        return failure(&mut w, "502 Bad Gateway");
    };
    w.write_all(&reply.forward)?;
    if reply.events {
        return copy_events(&mut backend, client);
    }
    // Never collect large backup downloads or HTML pages in RAM.
    io::copy(&mut backend.take(reply.length.unwrap_or(u64::MAX)), &mut w)?;
    Ok(())
}

fn handle(client: TcpStream) -> io::Result<()> {
    let mut w = &client;
    let timeout = Duration::from_secs(12);
    client.set_read_timeout(Some(timeout))?;
    client.set_write_timeout(Some(Duration::from_secs(40)))?;
    let mut reader = BufReader::new(&client);
    let raw = match head(&mut reader, timeout) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            return failure(&mut w, "431 Request Header Fields Too Large")
        }
        Err(e) => return Err(e),
    };
    let request = match parse(&raw, client.peer_addr()?.ip()) {
        Ok(r) => r,
        Err(status) => return failure(&mut w, status),
    };
    if crate::native::enabled() {
        NATIVE.fetch_add(1, Ordering::Relaxed);
        let path = request.target.split('?').next().unwrap_or("");
        if !request.post && path == "/api/native/upgrade-check" {
            return send_json(&mut w, "200 OK", crate::migrate083::health());
        }
        if request.post && crate::migrate083::pending() {
            return send_json(&mut w, "503 Service Unavailable",
                serde_json::json!({"ok":false,"message":"Проверяется перенос настроек. Повторите после завершения обновления."}));
        }
        if !request.post {
            match path {
                _ if path.starts_with("/assets/vpn-flags/") => {
                    return match flag_code(path).and_then(native_flag) {
                        Some(bytes) => send(&mut w, "200 OK", "image/png", "Cache-Control: public, max-age=86400\r\n", &bytes),
                        None => failure(&mut w, "404 Not Found"),
                    }
                }
                "/assets/vpn.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("vpn.js")),
                "/assets/automation.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("automation.js")),
                "/assets/condition_editor.css"=>return send(&mut w,"200 OK","text/css; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("condition_editor.css")),
                "/assets/rule_form.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("rule_form.js")),
                "/assets/network.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("network.js")),
                "/assets/clients.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("clients.js")),
                "/assets/diagnostics.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("diagnostics.js")),
                "/assets/client_leases.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("client_leases.js")),
                "/assets/speed.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("speed.js")),
                "/assets/home_routes.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("home_routes.js")),
                "/assets/toolbar.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("toolbar.js")),
                "/assets/i18n.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("i18n.js")),
                "/assets/capacity.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("capacity.js")),
                "/assets/wizard.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("wizard.js")),
                "/assets/memory.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("memory.js")),
                "/assets/upgrade.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("upgrade.js")),
                "/assets/components.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("components.js")),
                "/assets/corelog.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("corelog.js")),
                "/assets/queue.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("queue.js")),
                "/assets/portable.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("portable.js")),
                "/assets/system.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("system.js")),
                "/assets/scenario_geo.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("scenario_geo.js")),
                "/assets/scenario_rules.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("scenario_rules.js")),
                "/assets/legacy_scenario.js"=>return send(&mut w,"200 OK","application/javascript; charset=utf-8","Cache-Control: no-store\r\n",include_bytes!("legacy_scenario.js")),
                "/" => return send(&mut w, "200 OK", "text/html; charset=utf-8",
                  "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; connect-src 'self' https://speed.cloudflare.com/__down; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'\r\n",
                  include_bytes!("native.html")),
                "/api/native/stream" => return telemetry::serve(&client,request.target),
                "/api/lab/status" => return send_json(&mut w,"200 OK",telemetry::processes()),
                "/api/native/veth-health" if crate::veth::managed() && client.peer_addr()?.ip().to_string()==crate::veth::current().gateway => {
                    return send_json(&mut w,"200 OK",crate::veth::health());
                }
                _ => {}
            }
        }
        if request.length
            > if matches!(path, "/api/native/edit" | "/api/native/run") {
                12 * 1024 * 1024
            } else if path == "/api/native/draft" {
                64 * 1024
            } else {
                8192
            }
        {
            return failure(&mut w, "413 Payload Too Large");
        }
        if request.post
            && !std::str::from_utf8(&raw)
                .unwrap_or_default()
                .lines()
                .any(|line| {
                    line.split_once(':').is_some_and(|(k, v)| {
                        k.eq_ignore_ascii_case("content-type")
                            && v.split(';')
                                .next()
                                .unwrap_or_default()
                                .trim()
                                .eq_ignore_ascii_case("application/json")
                    })
                })
        {
            return failure(&mut w, "415 Unsupported Media Type");
        }
        if request.expect {
            w.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let mut body = vec![0; request.length as usize];
        reader.read_exact(&mut body)?;
        let (status, mut value) = crate::native::dispatch(path, request.post, &body);
        if path == "/api/native/status" && !request.post && value.is_object() {
            value["peer"] = client.peer_addr()?.ip().to_string().into();
        }
        return send_json(&mut w, status, value);
    }
    if !request.post {
        if let Some(result) = native(&mut w, request.target, request.cookie) {
            NATIVE.fetch_add(1, Ordering::Relaxed);
            return result;
        }
    }
    COMPAT.fetch_add(1, Ordering::Relaxed);
    match connect() {
        Ok(upstream) => relay(&client, reader, request, upstream),
        Err(_) => failure(&mut w, "503 Service Unavailable"),
    }
}

struct Connection;
impl Drop for Connection {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn serve() -> io::Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", 9091))?;
    crate::upgrade::ready();
    cpu();
    for stream in listener.incoming() {
        let Ok(mut client) = stream else {
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        let count = ACTIVE.fetch_add(1, Ordering::Relaxed);
        let guard = Connection;
        if count >= MAX_CONNECTIONS {
            let _ = client.set_write_timeout(Some(Duration::from_millis(100)));
            let _ = failure(&mut client, "503 Service Unavailable");
            continue;
        }
        if let Err(e) = thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let _guard = guard;
                let _ = handle(client);
            })
        {
            eprintln!("Panel worker unavailable: {e}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 11));

    #[test]
    fn memory_stats_keep_raw_file_and_optional_shared_memory() {
        let mut data = json!({"total":100,"high":"max"});
        memory_counters(&mut data, "memory.stat", "file 36\nanon 60\nshmem_thp 8\nshmem -1\n");
        assert_eq!(data, json!({"total":100,"high":"max","file":36,"anon":60}));
        memory_counters(&mut data, "memory.stat", "shmem 24\nfile_mapped 30\n");
        memory_counters(&mut data, "memory.events", "high 1\noom_kill 0\nshmem 0\n");
        assert_eq!(data, json!({"total":100,"high":"max","file":36,"anon":60,"shmem":24,
                                "events":{"high":1,"oom_kill":0}}));
    }

    #[test]
    fn memory_bounds_distinguish_unlimited_from_unavailable() {
        assert_eq!(memory_bound("max\n"), Some(json!("max")));
        assert_eq!(memory_bound("209715200\n"), Some(json!(209715200)));
        assert_eq!(memory_bound(""), None);
    }

    #[test]
    fn configuration_status_matches_python_json() {
        let cases = [
            (
                r#"{"files":{},"revision":0}"#,
                json!({"ok":true,"pending":false,"revision":0,"sections":[]}),
            ),
            (
                r#"{"files":{"z.txt":{},"a.json":{"file":"data-0"}},"revision":34,
                "routes":[1],"clients":{"x":1},
                "scenario_changes":{"provider":{"id":"a"},"balancers":["b"],"profile_pools":["p"]}}"#,
                json!({"ok":true,"pending":true,"revision":34,
                       "sections":["z.txt","a.json","routes","clients","provider-scenarios","balancers"]}),
            ),
            (
                r#"{"files":{},"revision":8,"routes":{},"clients":[],
                "scenario_changes":{"provider":false,"profile_pools":["p"]}}"#,
                json!({"ok":true,"pending":true,"revision":8,"sections":["balancers"]}),
            ),
            (
                r#"{"files":{},"revision":40,"routes":null,"clients":false,
                "scenario_changes":{"provider":{},"profile_pools":{},"balancers":[]}}"#,
                json!({"ok":true,"pending":false,"revision":40,"sections":[]}),
            ),
        ];
        for (raw, expected) in cases {
            assert_eq!(draft_status(raw.as_bytes()), Some(expected));
        }
    }

    #[test]
    fn draft_commit_and_rollback_stay_with_existing_writer() {
        for raw in [
            br#"{"files":{},"revision":5,"applying_job":3}"#.as_slice(),
            br#"{"files":{},"revision":4,"scenario_commit":{"a":"b"}}"#,
            br#"{"files":{},"revision":"#,
        ] {
            assert!(draft_status(raw).is_none());
        }
    }

    #[test]
    fn browser_identity_and_headers_are_preserved_without_spoofing() {
        let r = parse(b"POST /api/backup/restore?x=1 HTTP/1.1\r\nHost: panel:9091\r\nOrigin: http://panel:9091\r\nCookie: ui_language=en\r\nContent-Type: application/json\r\nContent-Length: 33554432\r\nx-UvpnC-Peer: 127.0.0.1\r\nForwarded: for=127.0.0.1\r\nExpect: 100-continue\r\n\r\n",PEER).unwrap();
        assert_eq!(r.length, 32 * 1024 * 1024);
        assert!(r.post && r.expect);
        assert_eq!(String::from_utf8(r.forward).unwrap(),
            "POST /api/backup/restore?x=1 HTTP/1.0\r\nX-Uvpnc-Peer: 192.0.2.11\r\nConnection: close\r\nHost: panel:9091\r\nOrigin: http://panel:9091\r\nCookie: ui_language=en\r\nContent-Type: application/json\r\nContent-Length: 33554432\r\n\r\n");
    }

    #[test]
    fn rejects_ambiguous_or_cross_site_requests() {
        for (header, status) in [
            ("Sec-Fetch-Site: cross-site", "403"),
            ("Origin: http://other", "403"),
            ("Origin: null", "403"),
            ("Transfer-Encoding: chunked", "400"),
            ("Content-Length: 3\r\nContent-Length: 3", "400"),
            ("Content-Length: 524289", "413"),
            ("Host: second", "400"),
        ] {
            let raw = format!("POST /action HTTP/1.1\r\nHost: panel\r\n{header}\r\n\r\n");
            assert!(parse(raw.as_bytes(), PEER)
                .err()
                .unwrap()
                .starts_with(status));
        }
    }

    #[test]
    fn response_headers_keep_redirect_and_disposition() {
        let r=response(b"HTTP/1.0 303 See Other\r\nLocation: /?tab=vpn\r\nContent-Disposition: attachment; filename=backup.json\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n").unwrap();
        assert_eq!(r.length, Some(0));
        assert_eq!(String::from_utf8(r.forward).unwrap(),
            "HTTP/1.1 303 See Other\r\nX-Uvpnc-Panel: rust\r\nConnection: close\r\nLocation: /?tab=vpn\r\nContent-Disposition: attachment; filename=backup.json\r\nContent-Length: 0\r\n\r\n");
    }

    #[test]
    fn header_parser_preserves_stream_and_enforces_bound() {
        let mut reader=BufReader::with_capacity(2,b"HTTP/1.0 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\n\r\ndata: {}\n\n".as_slice());
        let reply = response(&head(&mut reader, Duration::from_secs(2)).unwrap()).unwrap();
        assert!(reply.events && reply.length.is_none());
        let mut data = String::new();
        reader.read_to_string(&mut data).unwrap();
        assert_eq!(data, "data: {}\n\n");
        assert!(head(
            &mut vec![b'a'; MAX_HEAD + 1].as_slice(),
            Duration::from_secs(2)
        )
        .is_err());
    }

    #[test]
    fn flags_only_use_known_format() {
        for code in ["eu","se","fi","de"] {
            assert!(native_flag(code).unwrap().starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        assert!(native_flag("../eu").is_none());
        for case in ["gb", "gb-eng", "eu"] {
            assert_eq!(
                flag_code(&format!("/assets/vpn-flags/{case}.png")),
                Some(case)
            );
        }
        for case in ["", "a", "../secret", "fi/ru", "EN", "ru%2F", "gb-a01"] {
            assert_eq!(flag_code(&format!("/assets/vpn-flags/{case}.png")), None);
        }
    }

    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let a = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        a.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        (a, listener.accept().unwrap().0)
    }

    #[cfg(unix)]
    fn backend_pair() -> (Backend, Backend) {
        Backend::pair().unwrap()
    }

    #[cfg(not(unix))]
    fn backend_pair() -> (Backend, Backend) {
        pair()
    }

    #[test]
    fn events_arrive_before_eof() {
        let (mut client, server) = pair();
        let (mut service, backend) = backend_pair();
        let job = thread::spawn(move || {
            let req = parse(
                b"GET /api/panel-events HTTP/1.1\r\nHost: panel\r\n\r\n",
                PEER,
            )
            .unwrap();
            relay(&server, io::empty(), req, backend).unwrap()
        });
        let mut service = BufReader::new(&mut service);
        head(&mut service, Duration::from_secs(2)).unwrap();
        service
            .get_mut()
            .write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: first\n\n")
            .unwrap();
        let mut client = BufReader::new(&mut client);
        head(&mut client, Duration::from_secs(2)).unwrap();
        let mut first = [0; 13];
        client.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"data: first\n\n");
        service
            .get_mut()
            .shutdown(std::net::Shutdown::Write)
            .unwrap();
        job.join().unwrap();
    }
}
