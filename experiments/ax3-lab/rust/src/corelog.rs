//! Volatile Mihomo event stream. Only the recording level and buffer size
//! persist. Raw payloads can contain credentials and request URLs, so public
//! entries are built from validated fields and known diagnostic patterns.
use crate::native;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SETTINGS: &str = "/etc/mihomo/native/core-log.json";
const API: &str = "http://127.0.0.1:9090";
const LEVELS: [&str; 5] = ["silent", "error", "warning", "info", "debug"];
const MAX_LINE: usize = 65536;
const PAGE: usize = 256;
type Checked<T> = Result<T, &'static str>;
type Proxies = BTreeMap<String, String>;
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn level(s: &str) -> Option<usize> {
    LEVELS.iter().position(|v| *v == s)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Settings {
    level: String,
    capacity: usize,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            level: "silent".into(),
            capacity: 512,
        }
    }
}
impl Settings {
    fn parse(v: &Value) -> Checked<Self> {
        let s: Self =
            serde_json::from_value(v.clone()).map_err(|_| "Проверьте параметры журнала")?;
        if level(&s.level).is_none() || !matches!(s.capacity, 128 | 256 | 512 | 1024 | 2048) {
            return Err("Проверьте уровень и размер журнала");
        }
        Ok(s)
    }
}
#[derive(Serialize, Debug)]
struct Row {
    id: u64,
    time: u64,
    level: &'static str,
    message: String,
    vpns: Vec<String>,
    protocols: Vec<String>,
}
struct Journal {
    prefs: Settings,
    rows: VecDeque<Row>,
    sequence: u64,
    epoch: String,
    status: &'static str,
    vpns: Vec<String>,
    protocols: Vec<String>,
}
impl Journal {
    fn new(prefs: Settings) -> Self {
        Self {
            prefs,
            rows: VecDeque::new(),
            sequence: 0,
            status: "Подключение к ядру",
            epoch: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
                .to_string(),
            vpns: vec![],
            protocols: vec![],
        }
    }
    fn shrink(&mut self) {
        while self.rows.len() > self.prefs.capacity {
            self.rows.pop_front();
        }
    }
    fn append(&mut self, item: &Value, proxies: &Proxies) {
        let Some(raw) = item["type"].as_str().or_else(|| item["level"].as_str()) else {
            return;
        };
        let Some(n) = level(&raw.to_ascii_lowercase()) else {
            return;
        };
        if n == 0 || n > level(&self.prefs.level).unwrap_or(0) {
            return;
        }
        let Some(message) = item["payload"]
            .as_str()
            .or_else(|| item["message"].as_str())
        else {
            return;
        };
        if message.is_empty() || message.len() > MAX_LINE {
            return;
        }
        let (names, protocols) = classify(message, proxies);
        self.sequence = self.sequence.saturating_add(1);
        self.rows.push_back(Row {
            id: self.sequence,
            time: now(),
            level: LEVELS[n],
            message: describe(message, n),
            vpns: names,
            protocols,
        });
        self.shrink();
    }
    fn snapshot(&self, after: u64, epoch: &str) -> Value {
        let reset = epoch != self.epoch || after > self.sequence;
        let after = if reset { 0 } else { after };
        let rows: Vec<_> = self
            .rows
            .iter()
            .filter(|r| r.id > after)
            .take(PAGE)
            .collect();
        let cursor = rows.last().map(|r| r.id).unwrap_or(self.sequence);
        let first = self
            .rows
            .front()
            .map(|r| r.id)
            .unwrap_or(self.sequence.saturating_add(1));
        json!({"ok":true,"level":self.prefs.level,"capacity":self.prefs.capacity,"rows":rows,
          "first":first,"cursor":cursor,"epoch":self.epoch,"more":cursor<self.sequence,"reset":reset,
          "count":self.rows.len(),"vpns":self.vpns,"protocols":self.protocols,
          "status":if self.prefs.level=="silent"{"Запись выключена"}else{self.status}})
    }
}
fn state() -> &'static (Mutex<Journal>, Condvar) {
    static STATE: OnceLock<(Mutex<Journal>, Condvar)> = OnceLock::new();
    STATE.get_or_init(|| {
        let prefs = native::read(SETTINGS)
            .ok()
            .and_then(|v| Settings::parse(&v).ok())
            .unwrap_or_default();
        (Mutex::new(Journal::new(prefs)), Condvar::new())
    })
}
fn journal() -> MutexGuard<'static, Journal> {
    state().0.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn configure(cfg: &mut Value) -> Checked<()> {
    if !cfg.is_object() {
        return Err("Нет конфигурации ядра");
    }
    cfg["log-level"] = journal().prefs.level.clone().into();
    Ok(())
}

fn patch(to: &str) -> Checked<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let response = agent
        .patch(format!("{API}/configs"))
        .header("Content-Type", "application/json")
        .send(json!({"log-level":to}).to_string().as_bytes())
        .map_err(|_| "Ядро не приняло уровень записи")?;
    if !response.status().is_success() {
        return Err("Не удалось изменить уровень записи");
    }
    Ok(())
}
fn update(
    next: &Settings,
    previous: &str,
    mut change: impl FnMut(&str) -> Checked<()>,
    persist: impl FnOnce() -> Checked<()>,
) -> Checked<()> {
    if next.level != previous {
        change(&next.level)?;
    }
    if let Err(e) = persist() {
        if next.level != previous && change(previous).is_err() {
            return Err("Не удалось сохранить и восстановить уровень ядра");
        }
        return Err(e);
    }
    Ok(())
}
fn save(args: &Value) -> Checked<Value> {
    let next = Settings::parse(args)?;
    let _guard = native::CHANGE
        .try_lock()
        .map_err(|_| "Дождитесь применения конфигурации")?;
    let old = native::query("/configs")?;
    let previous = old["log-level"]
        .as_str()
        .filter(|s| level(s).is_some())
        .ok_or("Неизвестный уровень ядра")?;
    update(&next, previous, patch, || {
        native::save(SETTINGS, &json!(next))
    })?;
    let mut j = journal();
    j.prefs = next;
    j.shrink();
    if j.prefs.level != "silent" && previous == "silent" {
        j.status = "Подключение к ядру";
    }
    state().1.notify_one();
    Ok(json!({"ok":true,"level":j.prefs.level,"capacity":j.prefs.capacity}))
}
pub fn run(action: &str, args: &Value) -> Checked<Value> {
    match action {
        "settings" => save(args),
        "logs" | "status" => Ok(journal().snapshot(
            args["after"].as_u64().unwrap_or(0),
            args["epoch"].as_str().unwrap_or(""),
        )),
        "clear" => {
            let mut j = journal();
            j.rows.clear();
            Ok(j.snapshot(j.sequence, &j.epoch))
        }
        _ => Err("Неизвестная операция журнала"),
    }
}

// Use only registered outbound names following an explicit "using ..." or
// "dial ... (match ...)" marker. A host containing a proxy name proves nothing.
fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars().all(|c| {
            c.is_alphanumeric()
                || " ._()-·+".contains(c)
                || matches!(c as u32, 0x1f1e6..=0x1f1ff | 0x2728)
        })
        && !s
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part.len() >= 32)
        && ![
            "token",
            "secret",
            "password",
            "bearer",
            "private-key",
            "apikey",
        ]
        .iter()
        .any(|key| s.to_ascii_lowercase().contains(key))
        && !s
            .split([' ', '(', ')'])
            .any(|part| part.len() == 36 && part.bytes().filter(|c| *c == b'-').count() == 4)
}
fn classify(msg: &str, proxies: &Proxies) -> (Vec<String>, Vec<String>) {
    let route = msg
        .rsplit_once(" using ")
        .map(|(_, tail)| tail)
        .or_else(|| msg.strip_prefix("using "))
        .or_else(|| {
            msg.split_once(" dial ")
                .or_else(|| msg.strip_prefix("dial ").map(|a| ("", a)))
                .and_then(|(_, part)| part.split_once(" (match ").map(|(head, _)| head))
        });
    let mut names = Vec::new();
    let mut protocols = BTreeSet::new();
    if let Some(chain) = route {
        for tag in chain.split(['[', ']']).map(str::trim).take(16) {
            if let Some(kind) = proxies.get(tag) {
                if names.len() == 8 {
                    break;
                }
                if !names.iter().any(|s| s == tag) {
                    names.push(tag.to_owned());
                }
                protocols.insert(kind.clone());
            }
        }
    }
    (names, protocols.into_iter().collect())
}
fn endpoint(s: &str) -> Option<String> {
    if let Ok(socket) = s.parse::<SocketAddr>() {
        return Some(socket.to_string());
    }
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    let host = if let Some((host, port)) = s.rsplit_once(':') {
        port.parse::<u16>().ok()?;
        host
    } else {
        s
    };
    if host.len() > 253
        || !host.contains('.')
        || !host.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 31
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
                && !part.starts_with('-')
                && !part.ends_with('-')
        })
    {
        return None;
    }
    if !host
        .rsplit('.')
        .next()?
        .bytes()
        .all(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    Some(s.to_owned())
}
fn describe(msg: &str, severity: usize) -> String {
    let lower = msg.to_ascii_lowercase();
    let mut parts: Vec<String> = Vec::new();
    let transport = if lower.starts_with("[tcp]") {
        "TCP"
    } else if lower.starts_with("[udp]") {
        "UDP"
    } else if lower.starts_with("[dns]") {
        "DNS"
    } else if lower.starts_with("[tun]") {
        "TUN"
    } else if lower.starts_with("[provider]") {
        "Провайдер"
    } else if lower.starts_with("[sniffer]") {
        "Распознавание протокола"
    } else if lower.starts_with("[healthcheck]") {
        "Проверка соединения"
    } else {
        ""
    };
    if !transport.is_empty() {
        parts.push(transport.to_owned());
    }
    if matches!(transport, "TCP" | "UDP") {
        if let Some((from, to)) = msg.split_once(" --> ") {
            let source = from
                .split_whitespace()
                .next_back()
                .and_then(|s| s.parse::<SocketAddr>().ok());
            let dest = to.split_whitespace().next().and_then(endpoint);
            if let Some(to) = dest {
                parts.push(source.map(|a| format!("{} → {to}", a.ip())).unwrap_or(to));
            }
        }
        if let Some(rule) = lower
            .split_once("match ")
            .and_then(|(_, r)| r.split(|c: char| !c.is_ascii_alphanumeric()).next())
        {
            let label = match rule {
                "domain" => "Домен",
                "domainsuffix" => "Суффикс домена",
                "domainkeyword" => "Ключевое слово домена",
                "ipcidr" => "Подсеть",
                "ruleset" => "Набор правил",
                "geoip" => "GeoIP",
                "geosite" => "GeoSite",
                "match" => "По умолчанию",
                "srcipcidr" => "Сеть клиента",
                "dstport" => "Порт назначения",
                "and" | "or" | "not" => "Составное правило",
                _ => "",
            };
            if !label.is_empty() {
                parts.push(label.to_owned());
            }
        }
    }
    let reasons = [
        ("connection refused", "Подключение отклонено"),
        ("connection reset", "Соединение сброшено"),
        ("certificate", "Ошибка сертификата TLS"),
        ("tls handshake", "Ошибка согласования TLS"),
        ("handshake failed", "Ошибка согласования соединения"),
        ("no such host", "Адрес узла не найден"),
        ("dns resolve failed", "Не удалось разрешить имя"),
        ("network is unreachable", "Сеть недоступна"),
        ("no route to host", "Маршрут до узла не найден"),
        ("i/o timeout", "Истекло время передачи данных"),
        ("timeout", "Истекло время ожидания"),
        ("deadline exceeded", "Превышено время ожидания"),
        ("context canceled", "Операция отменена"),
        ("broken pipe", "Соединение закрыто"),
        ("unexpected eof", "Поток оборвался"),
        ("address already in use", "Адрес или порт уже занят"),
        ("permission denied", "Нет доступа"),
        ("invalid config", "Ошибка конфигурации"),
        ("configuration complete", "Ядро загрузило конфигурацию"),
        ("initial configuration", "Инициализация конфигурации"),
        ("start initial", "Запуск ядра"),
        ("initializing provider", "Инициализация провайдера"),
        ("proxy provider", "Провайдер соединений"),
        ("rule provider", "Провайдер правил"),
        ("health check", "Проверка доступности"),
        ("listening at", "Открыт вход ядра"),
        ("cache hit", "Ответ из кеша"),
        ("resolve", "Разрешение адреса"),
        ("lookup", "Поиск адреса"),
        ("not found", "Запрошенный объект не найден"),
        ("rejected", "Запрос отклонён"),
        ("fail", "Операция не выполнена"),
    ];
    let label = if lower.contains(" using ")
        && !lower.contains(" error:")
        && severity >= 3
        && matches!(transport, "TCP" | "UDP")
    {
        "Выбран маршрут"
    } else {
        reasons
            .iter()
            .find(|(k, _)| lower.contains(k))
            .map(|(_, v)| *v)
            .unwrap_or(match severity {
                1 => "Ошибка ядра",
                2 => "Предупреждение ядра",
                4 => "Диагностика ядра",
                _ => "Событие ядра",
            })
    };
    parts.push(label.to_owned());
    parts.join(" · ")
}

fn proxy_index(raw: &Value) -> Proxies {
    let mut names = BTreeMap::new();
    for (name, row) in raw["proxies"].as_object().into_iter().flatten().take(2048) {
        if !safe_name(name) {
            continue;
        }
        let kind = row["type"]
            .as_str()
            .filter(|s| s.len() <= 40 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
            .unwrap_or("Unknown");
        names.insert(name.clone(), kind.to_owned());
    }
    names
}
fn proxies() -> Proxies {
    let names = native::query("/proxies")
        .map(|v| proxy_index(&v))
        .unwrap_or_default();
    let mut j = journal();
    j.vpns = names.keys().cloned().collect();
    j.protocols = names
        .values()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    names
}
fn event(input: &mut impl BufRead, buf: &mut Vec<u8>) -> Checked<Option<Value>> {
    buf.clear();
    let n = input
        .take(MAX_LINE as u64)
        .read_until(b'\n', buf)
        .map_err(|_| "Нет ответа от ядра")?;
    if n == 0 || n >= MAX_LINE {
        return Err("Обрыв потока событий");
    }
    Ok(serde_json::from_slice(buf).ok())
}
fn follow() -> Checked<()> {
    let mut names = proxies();
    let mut last = Instant::now();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_recv_response(None)
        .timeout_recv_body(None)
        .timeout_global(None)
        .build()
        .into();
    let mut response = agent
        .get(format!("{API}/logs?level=debug"))
        .call()
        .map_err(|_| "Нет подключения к ядру")?;
    if response.status().as_u16() != 200 {
        return Err("Поток журнала недоступен");
    }
    let mut input = BufReader::new(response.body_mut().as_reader());
    let mut buf = Vec::with_capacity(1024);
    journal().status = "Подключено";
    loop {
        let item = event(&mut input, &mut buf)?;
        if journal().prefs.level == "silent" {
            return Ok(());
        }
        if last.elapsed() >= Duration::from_secs(30) {
            names = proxies();
            last = Instant::now();
        }
        if let Some(item) = item {
            journal().append(&item, &names);
        }
    }
}
fn worker() {
    // The running core can outlive a panel restart. Restore only when the
    // durable file exists. All later configuration builds use configure().
    if std::path::Path::new(SETTINGS).is_file() {
        if let Ok(_guard) = native::CHANGE.lock() {
            let level = journal().prefs.level.clone();
            if native::query("/configs").is_ok_and(|v| v["log-level"] != level) {
                let _ = patch(&level);
            }
        }
    }
    loop {
        let guard = state()
            .1
            .wait_while(journal(), |j| j.prefs.level == "silent")
            .unwrap_or_else(|e| e.into_inner());
        drop(guard);
        if follow().is_err() {
            journal().status = "Переподключение к ядру";
            thread::sleep(Duration::from_secs(2));
        }
    }
}
pub fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        if thread::Builder::new()
            .name("core-log".into())
            .spawn(worker)
            .is_err()
        {
            journal().status = "Не удалось запустить сбор событий";
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn journal_with(level: &str) -> Journal {
        Journal::new(Settings {
            level: level.into(),
            capacity: 128,
        })
    }
    fn record(j: &mut Journal, msg: &str, level: &str) {
        j.append(&json!({"payload":msg,"type":level}), &Proxies::new())
    }
    #[test]
    fn cursor_paginates_and_survives_clear_and_restart() {
        let mut j = journal_with("warning");
        j.prefs.capacity = 512;
        for _ in 0..540 {
            record(&mut j, "connection reset", "error");
        }
        let a = j.snapshot(0, "old");
        assert_eq!(a["reset"], true);
        assert_eq!(a["count"], 512);
        assert_eq!(a["first"], 29);
        assert_eq!(a["cursor"], 284);
        assert_eq!(a["more"], true);
        let b = j.snapshot(284, &j.epoch);
        assert_eq!(b["reset"], false);
        assert_eq!(b["rows"][0]["id"], 285);
        assert_eq!(b["more"], false);
        j.prefs.capacity = 128;
        j.shrink();
        assert_eq!(j.rows.len(), 128);
        j.rows.clear();
        let cleared = j.snapshot(540, &j.epoch);
        assert_eq!(cleared["first"], 541);
        record(&mut j, "unknown", "error");
        assert_eq!(j.snapshot(540, &j.epoch)["rows"][0]["id"], 541);
    }
    #[test]
    fn levels_are_authoritative() {
        let mut j = journal_with("silent");
        record(&mut j, "a", "error");
        assert!(j.rows.is_empty());
        j.prefs.level = "warning".into();
        for l in ["error", "warning", "info", "debug", "invalid", "silent"] {
            record(&mut j, "a", l);
        }
        assert_eq!(j.rows.len(), 2);
        assert!(Settings::parse(&json!({"level":"info","capacity":512})).is_ok());
        assert!(Settings::parse(&json!({"level":"info","capacity":2049})).is_err());
        assert!(Settings::parse(&json!({"level":"unknown","capacity":512})).is_err());
        assert!(Settings::parse(&json!({"level":"info","capacity":512,"url":"bad"})).is_err());
    }
    #[test]
    fn identify_explicit_chains_and_drop_private_data() {
        let mut j = journal_with("debug");
        let p = proxy_index(
            &json!({"proxies":{"SELECTOR":{"type":"Selector"},"node one":{"type":"VLESS"},
            "https://sub.invalid/secret":{"type":"Bad"},"abc@secret":{"type":"Bad"}}}),
        );
        assert_eq!(p.len(), 2);
        let msg="[TCP] 10.1.1.1:55335 --> example.com:443 match DomainSuffix(example.com) using SELECTOR[node one]";
        j.append(&json!({"type":"info","payload":msg}), &p);
        assert_eq!(j.rows[0].vpns, ["SELECTOR", "node one"]);
        assert_eq!(j.rows[0].protocols, ["Selector", "VLESS"]);
        assert!(j.rows[0].message.contains("10.1.1.1 → example.com:443"));
        let dial="[TCP] dial node one (match Match/) 10.1.1.1:1 --> example.com:443 error: connection refused";
        j.append(&json!({"type":"warning","payload":dial}), &p);
        assert_eq!(j.rows[1].vpns, ["node one"]);
        assert!(j.rows[1].message.contains("отклонено"));
        for msg in [
            "debug SELECTOR node one password: secret",
            "[DNS] resolve https://api.example/secret?token=raw",
            "[TCP] 127.0.0.1:20 --> user:secret@domain.test:443",
            "upstream vless://private@server.test:443?token=secret",
            "TLS handshake failed, auth=secret",
            "Authorization: Bearer secret",
        ] {
            j.append(&json!({"type":"debug","payload":msg}), &p);
            assert!(j.rows.back().unwrap().vpns.is_empty());
        }
        let output = j.snapshot(0, "").to_string();
        for part in [
            "secret", "password", "auth=", "token=", "vless:", "https:", "Bearer",
        ] {
            assert!(!output.contains(part));
        }
    }
    #[test]
    fn failed_persistence_rolls_back_live_level() {
        let mut changes = Vec::new();
        let prefs = Settings {
            level: "warning".into(),
            capacity: 512,
        };
        let result = update(
            &prefs,
            "silent",
            |s| {
                changes.push(s.to_owned());
                Ok(())
            },
            || Err("storage"),
        );
        assert_eq!(result, Err("storage"));
        assert_eq!(changes, ["warning", "silent"]);
    }
    #[test]
    fn ndjson_does_not_skip_next_row_after_bad_record_or_accept_unbounded_lines() {
        let mut input = std::io::Cursor::new(b"bad\n{\"type\":\"info\",\"payload\":\"hello\"}\n");
        let mut data = Vec::new();
        assert!(event(&mut input, &mut data).unwrap().is_none());
        assert_eq!(
            event(&mut input, &mut data).unwrap().unwrap()["type"],
            "info"
        );
        assert!(event(&mut input, &mut data).is_err());
        let mut input = std::io::Cursor::new(vec![b'a'; MAX_LINE * 2]);
        assert!(event(&mut input, &mut data).is_err());
        assert_eq!(data.len(), MAX_LINE);
    }
}
