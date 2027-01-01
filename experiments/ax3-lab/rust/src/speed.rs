//! Fixed-destination, bounded HTTPS throughput probe. The same Mihomo that
//! services LAN clients handles all paths. No temporary config, nested
//! core, provider credentials, or caller-supplied URL is needed.
#[path="speed_client.rs"]
pub(crate) mod client;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpStream};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, MutexGuard, OnceLock,
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Server {
    Wtnet,
    Cloudflare,
}
const CF_DENIED: &str = "Cloudflare отклонил запрос (HTTP 403). Повторите замер позже.";
const CF_BUSY: &str = "Cloudflare ограничил частоту запросов (HTTP 429).";
const CF_CHANGED: &str = "Во время теста изменился узел Cloudflare";
const CF_INVALID: &str = "Некорректный ответ Cloudflare";

impl Server {
    fn parse(args: &Value) -> Checked<Self> {
        match args.get("server") {
            None => Ok(Self::Wtnet),
            Some(value) => serde_json::from_value(value.clone()).map_err(|_| "Проверьте сервер измерения"),
        }
    }
    fn host(self) -> &'static str {
        match self {
            Self::Wtnet => "speedtest.wtnet.de",
            Self::Cloudflare => client::HOST,
        }
    }
    fn block(self, remaining: usize) -> usize {
        match self {
            Self::Wtnet => remaining,
            Self::Cloudflare => remaining.min(8 * 1024 * 1024),
        }
    }
    fn request(self, bytes: usize) -> String {
        let host = self.host();
        let (path, extra) = match self {
            Self::Wtnet => ("/files/1000mb.rbin".to_string(), format!("Range: bytes=0-{}\r\nConnection: close",bytes-1)),
            Self::Cloudflare => (format!("/__down?bytes={bytes}"), "Connection: keep-alive".to_string()),
        };
        format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n{extra}\r\nAccept-Encoding: identity\r\n\r\n")
    }
}
#[path="speed_history.rs"]
pub(crate) mod history;
#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize, PartialEq)]
pub(super) struct Limits {
    seconds:u64,
    mib:u64,
}
impl Limits {
    fn parse(value:&Value)->Checked<Self>{
        const INVALID:&str="Выберите время или объём теста на канал";
        let limits:Self=serde_json::from_value(value.clone()).map_err(|_|INVALID)?;
        if !matches!(limits.seconds,0|5|10|20) || !matches!(limits.mib,0|5|10|20|40|80|160)
            || limits.seconds==0 && limits.mib==0{return Err(INVALID)}
        Ok(limits)
    }
    fn router(self)->Pass {
        // Four passes, ten equal byte shares (1 + 1 + 4 + 4 streams).
        // The fixed origin has a 1 GB file. Idle deadlines still apply.
        Pass {
            bytes:if self.mib==0{999_999_999}else{(self.mib*1048576/10) as usize},
            period:if self.seconds==0{None}else{Some(Duration::from_millis(self.seconds*250))}
        }
    }
}
#[derive(Clone,Copy)]
struct Pass {bytes:usize,period:Option<Duration>}
#[cfg(test)]
const LIMIT:usize=25*1024*1024;
#[cfg(test)]
const LEGACY:Pass=Pass{bytes:LIMIT,period:Some(Duration::from_secs(6))};
const IDLE: Duration = Duration::from_millis(2500);
const CONNECT: Duration = Duration::from_secs(4);
const ATTEMPTS: u32 = 3;
const CANCELED: &str = "Измерение остановлено";
const CHANGED: &str = "Конфигурация изменилась во время измерения";
const WORKER: &str = "Не удалось запустить поток измерения";
type Checked<T> = Result<T, &'static str>;

#[derive(Clone, Copy)]
struct Input {
    key: &'static str,
    listener: &'static str,
    port: u16,
    proxy: Option<&'static str>,
}
const INPUTS: [Input; 3] = [
    Input {
        key: "scenario",
        listener: "lab-speed-scenario",
        port: 19072,
        proxy: None,
    },
    Input {
        key: "DIRECT",
        listener: "lab-speed-direct",
        port: 19073,
        proxy: Some("DIRECT"),
    },
    Input {
        key: "selected",
        listener: "lab-speed-selected",
        port: 19074,
        proxy: Some("SELECTOR"),
    },
];

const TEST_GROUP: &str = "LAB-SPEED-CHANNEL";
const CHANNEL_INPUT: Input = Input {
    key: "channels",
    listener: "lab-speed-channel",
    port: 19075,
    proxy: Some(TEST_GROUP),
};
const UNAVAILABLE: &str = "Канал измерения недоступен";

// Use only applied VPN nodes. A profile counts once, regardless of how many
// servers the profile manages. Do not expand a subscription into test targets.
fn channels(view: &Value) -> impl Iterator<Item = (&str, &str)> {
    let mut seen = BTreeSet::new();
    view["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(move |n| {
            let channel = n["channel"].as_str()?;
            if n["enabled"] != true || !channel.starts_with("CHANNEL-") || !seen.insert(channel) {
                return None;
            }
            Some((
                channel,
                n["label"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(channel),
            ))
        })
}

pub fn configure(cfg: &mut Value, view: &Value) -> Checked<()> {
    if !cfg["proxy-groups"]
        .as_array()
        .is_some_and(|g| g.iter().any(|r| r["name"] == "SELECTOR"))
    {
        return Err("Для проверки скорости нужен SELECTOR");
    }
    let mut listeners = cfg
        .get("listeners")
        .map(|v| v.as_array().cloned().ok_or("Проверьте входы ядра"))
        .transpose()?
        .unwrap_or_default();
    // One isolated selector regardless of channel count. A core reload resets it to
    // REJECT, so an interrupted run cannot fall through to a different VPN.
    let mut members = vec!["REJECT"];
    members.extend(channels(view).map(|(key, _)| key));
    let extra = (members.len() > 1).then_some(CHANNEL_INPUT);
    for route in INPUTS.into_iter().chain(extra) {
        let mut row = json!({"name":route.listener,"listen":"127.0.0.1","port":route.port,"type":"socks","udp":false});
        if let Some(proxy) = route.proxy {
            row["proxy"] = proxy.into();
        }
        if let Some(old) = listeners.iter().find(|r| {
            r["name"] == route.listener
                || r["port"] == route.port
                || r["port"].as_str().and_then(|s| s.parse::<u16>().ok()) == Some(route.port)
        }) {
            if old != &row {
                return Err("Локальный вход замера скорости занят");
            }
        } else {
            listeners.push(row);
        }
    }
    if extra.is_some() {
        let groups = cfg["proxy-groups"].as_array_mut().ok_or(UNAVAILABLE)?;
        let names: BTreeSet<_> = groups.iter().filter_map(|g| g["name"].as_str()).collect();
        if members.iter().skip(1).any(|key| !names.contains(key)) {
            return Err(UNAVAILABLE);
        }
        let selector = json!({"name":TEST_GROUP,"type":"select","hidden":true,"proxies":members});
        if let Some(old) = groups.iter().find(|g| g["name"] == TEST_GROUP) {
            if old != &selector {
                return Err("Имя группы измерения занято");
            }
        } else {
            groups.push(selector);
        }
    }
    cfg["listeners"] = listeners.into();
    Ok(())
}

#[derive(Deserialize, PartialEq, Debug)]
struct Active {
    id: String,
    channel: String,
    generation: u64,
}
fn active() -> Checked<Active> {
    let bytes = crate::snapshot(Path::new(crate::native::ACTIVE))
        .ok_or("Не удалось получить активный маршрут")?;
    serde_json::from_slice(&bytes).map_err(|_| "Неизвестный активный маршрут")
}
#[derive(Debug)]
struct Route {
    key: String,
    port: u16,
    label: Option<String>,
}

fn plan(active: &Active, view: &Value, requested: &str) -> Checked<Vec<Route>> {
    if requested == "selected" && active.channel == "REJECT" {
        return Err("Выбранный маршрут блокирует трафик");
    }
    let mut routes = Vec::new();
    let basic = matches!(requested, "all" | "basic");
    for r in INPUTS {
        if !basic && r.key != requested {
            continue;
        }
        // A selected individual channel already has a row in the full run.
        if r.key == "selected"
            && basic
            && (matches!(active.channel.as_str(), "DIRECT" | "REJECT")
                || requested == "all" && channels(view).any(|(key, _)| key == active.channel))
        {
            continue;
        }
        routes.push(Route {
            key: r.key.into(),
            port: r.port,
            label: None,
        });
    }
    if matches!(requested, "channels" | "all") || requested.starts_with("CHANNEL-") {
        for (key, label) in channels(view) {
            if matches!(requested, "channels" | "all") || key == requested {
                routes.push(Route {
                    key: key.into(),
                    port: CHANNEL_INPUT.port,
                    label: Some(label.into()),
                });
            }
        }
    }
    if routes.is_empty() {
        return Err("Выберите доступный маршрут измерения");
    }
    Ok(routes)
}

fn select_channel(key: &str) -> Checked<()> {
    // The controller path is constant and does not address the main SELECTOR.
    let response = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(CONNECT))
        .build()
        .new_agent()
        .put(format!("http://127.0.0.1:9090/proxies/{TEST_GROUP}"))
        .header("Content-Type", "application/json")
        .send(json!({"name":key}).to_string())
        .map_err(|_| UNAVAILABLE)?;
    if response.status().as_u16() != 204
        || crate::native::query(&format!("/proxies/{TEST_GROUP}"))?["now"] != key
    {
        return Err(UNAVAILABLE);
    }
    Ok(())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// Register the raw socket *before* negotiating SOCKS or TLS. Cancellation
// actively interrupts blocking reads and handshakes, even before first byte.
#[derive(Default)]
struct Stop {
    stopped: AtomicBool,
    sockets: Mutex<Vec<(u64, TcpStream)>>,
    serial: AtomicU64,
}
impl Stop {
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        for (_, s) in lock(&self.sockets).iter() {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    fn check(&self) -> Checked<()> {
        if self.stopped.load(Ordering::Acquire) {
            Err(CANCELED)
        } else {
            Ok(())
        }
    }
    fn register(self: &Arc<Self>, socket: TcpStream) -> Checked<Connection> {
        let mut sockets = lock(&self.sockets);
        self.check()?;
        socket
            .set_read_timeout(Some(Duration::from_millis(125)))
            .map_err(|_| WORKER)?;
        let id = self.serial.fetch_add(1, Ordering::Relaxed);
        sockets.push((id, socket.try_clone().map_err(|_| WORKER)?));
        Ok(Connection {
            socket,
            stop: self.clone(),
            id,
            deadline: Instant::now() + CONNECT,
            idle: CONNECT,
        })
    }
}
struct Connection {
    socket: TcpStream,
    stop: Arc<Stop>,
    id: u64,
    deadline: Instant,
    idle: Duration,
}
impl Drop for Connection {
    fn drop(&mut self) {
        lock(&self.stop.sockets).retain(|(n, _)| *n != self.id);
    }
}
impl Connection {
    fn remaining(&self) -> io::Result<Duration> {
        if self.stop.stopped.load(Ordering::Acquire) {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        let left = self
            .deadline
            .saturating_duration_since(Instant::now())
            .min(self.idle);
        if left.is_zero() {
            Err(io::ErrorKind::TimedOut.into())
        } else {
            Ok(left)
        }
    }
}
impl Read for Connection {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        // On Windows a shutdown on a duplicate handle does not always wake
        // a pending recv. Cap one wait independently of the idle deadline.
        let until = Instant::now() + self.remaining()?;
        loop {
            if self.stop.stopped.load(Ordering::Acquire) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let short = left < Duration::from_millis(125);
            if short {
                self.socket.set_read_timeout(Some(left))?;
            }
            let result = self.socket.read(buf);
            if short {
                self.socket
                    .set_read_timeout(Some(Duration::from_millis(125)))?;
            }
            match result {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue
                }
                other => return other,
            }
        }
    }
}
impl Write for Connection {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        self.socket.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

pub(crate) const SETUP_CONNECT:&str="Не удалось подключиться по TLS через маршрут черновика";
pub(crate) fn setup_https(port:u16, host:&'static str, inspect:impl FnOnce()->Checked<Value>)->Checked<Value>{
    const FAILED:&str="Ошибка HTTPS при проверке черновика";
    let socket=TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST,port).into(),Duration::from_secs(1))
        .map_err(|_|"Недоступен тестовый вход Mihomo")?;
    let mut tcp=Arc::new(Stop::default()).register(socket)?;
    tcp.deadline=Instant::now()+Duration::from_secs(15);
    tcp.idle=Duration::from_secs(8);
    socks_host(&mut tcp,host).map_err(|_|"Тестовое ядро не смогло установить соединение")?;
    let mut session=ClientConnection::new(tls_config()?,host.try_into().map_err(|_|FAILED)?).map_err(|_|FAILED)?;
    session.complete_io(&mut tcp).map_err(|e|{
        if e.kind()==io::ErrorKind::InvalidData {"Не удалось подтвердить сертификат TLS. Проверьте дату и время роутера"}
        else {SETUP_CONNECT}
    })?;
    // Inspect while this exact authenticated TLS connection is still open.
    let path=inspect()?;
    let mut stream=StreamOwned::new(session,tcp);
    write!(stream,"GET /__down?bytes=1024 HTTP/1.1\r\nHost: {host}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n")
        .and_then(|_|stream.flush()).map_err(|_|FAILED)?;
    let mut response=BufReader::new(stream.take(16*1024));
    let mut line=String::new();
    response.read_line(&mut line).map_err(|_|FAILED)?;
    if !line.starts_with("HTTP/1.1 200 "){return Err("Сервер проверки не вернул HTTP 200");}
    let mut chunked=false;
    let mut expected=None;
    loop{
        line.clear();
        response.read_line(&mut line).map_err(|_|FAILED)?;
        if line=="\r\n"{break;}
        let (header,value)=line.split_once(':').ok_or(FAILED)?;
        if header.eq_ignore_ascii_case("transfer-encoding"){chunked=value.trim().eq_ignore_ascii_case("chunked");}
        if header.eq_ignore_ascii_case("content-length"){expected=Some(value.trim().parse::<usize>().map_err(|_|FAILED)?);}
    }
    let mut body=[0;1024];
    if chunked {
        let mut offset=0;
        loop {
            line.clear();
            response.read_line(&mut line).map_err(|_|FAILED)?;
            let n=usize::from_str_radix(line.trim(),16).map_err(|_|FAILED)?;
            if n==0{break;}
            if n>body.len()-offset{return Err(FAILED)}
            response.read_exact(&mut body[offset..offset+n]).map_err(|_|FAILED)?;
            let mut end=[0;2];
            response.read_exact(&mut end).map_err(|_|FAILED)?;
            if end!=*b"\r\n"{return Err(FAILED)}
            offset+=n;
        }
        if offset!=1024{return Err(FAILED)}
    }else{
        if expected.is_some_and(|n|n!=1024){return Err(FAILED)}
        response.read_exact(&mut body).map_err(|_|FAILED)?;
    }
    Ok(path)
}

fn socks_host(s:&mut (impl Read+Write),host:&str)->io::Result<()> {
    s.write_all(&[5, 1, 0])?;
    let mut greeting = [0; 2];
    s.read_exact(&mut greeting)?;
    if greeting != [5, 0] {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut request = vec![5, 1, 0];
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => { request.push(1); request.extend(ip.octets()); }
        Ok(std::net::IpAddr::V6(ip)) => { request.push(4); request.extend(ip.octets()); }
        Err(_) => {
            request.extend([3, host.len() as u8]);
            request.extend(host.as_bytes());
        }
    }
    request.extend([1, 187]);
    s.write_all(&request)?;
    let mut reply = [0; 4];
    s.read_exact(&mut reply)?;
    if reply[..3] != [5, 0, 0] {
        return Err(io::ErrorKind::ConnectionRefused.into());
    }
    let n = match reply[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut b = [0];
            s.read_exact(&mut b)?;
            usize::from(b[0])
        }
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    s.read_exact(&mut [0u8; 257][..n + 2])
}

fn validate_header(reader: &mut impl BufRead, server: Server, limit: usize) -> Checked<Option<String>> {
    let invalid = match server {
        Server::Wtnet => "Сервер не подтвердил запрошенный диапазон",
        Server::Cloudflare => CF_INVALID,
    };
    const MAX: u64 = 16 * 1024;
    let mut header = Vec::with_capacity(1024);
    let mut limited = reader.take(MAX);
    loop {
        let n = limited
            .read_until(b'\n', &mut header)
            .map_err(|_| "Сервер не ответил на запрос HTTPS")?;
        if n == 0 {
            return Err(invalid);
        }
        if header.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let mut fields = [httparse::EMPTY_HEADER; 64];
    let mut response = httparse::Response::new(&mut fields);
    if !response.parse(&header).is_ok_and(|s| s.is_complete()) {
        return Err(invalid);
    }
    match (server, response.code) {
        (Server::Cloudflare, Some(403)) => return Err(CF_DENIED),
        (Server::Cloudflare, Some(429)) => return Err(CF_BUSY),
        (Server::Cloudflare, Some(200)) | (Server::Wtnet, Some(206)) => {}
        _ => return Err(invalid),
    }
    let mut length = false;
    let mut meta = None;
    let mut ray = None;
    let prefix = format!("bytes 0-{}/", limit - 1);
    let mut valid = false;
    for h in response.headers.iter() {
        let value = std::str::from_utf8(h.value).unwrap_or_default().trim();
        if h.name.eq_ignore_ascii_case("Content-Range") {
            if server != Server::Wtnet || valid
                || !value
                    .strip_prefix(&prefix)
                    .and_then(|n| n.parse::<u64>().ok())
                    .is_some_and(|n| n >= limit as u64)
            {
                return Err(invalid);
            }
            valid = true;
        }
        // Never count chunk-size metadata or encoded content as test bytes.
        if h.name.eq_ignore_ascii_case("Transfer-Encoding")
            || h.name.eq_ignore_ascii_case("Content-Encoding")
                && !value.eq_ignore_ascii_case("identity")
        {
            return Err(invalid);
        }
        if h.name.eq_ignore_ascii_case("Content-Length") {
            if length || value.parse::<usize>().ok() != Some(limit) {
                return Err(invalid);
            }
            length = true;
        } else if h.name.eq_ignore_ascii_case("cf-meta-colo") {
            meta = Some(value);
        } else if h.name.eq_ignore_ascii_case("cf-ray") {
            ray = value.rsplit_once('-').map(|(_, code)| code);
        }
    }
    match server {
        Server::Wtnet if valid => Ok(None),
        Server::Cloudflare if length => meta.or(ray)
            .filter(|code| code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase()))
            .map(|code| Some(code.to_owned()))
            .ok_or("Не удалось определить узел Cloudflare"),
        _ => Err(invalid),
    }
}

fn tls_config() -> Checked<Arc<ClientConfig>> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder_with_provider(
        rustls::crypto::CryptoProvider::get_default()
            .cloned()
            .ok_or("Недоступен поставщик TLS")?,
    )
    .with_safe_default_protocol_versions()
    .map_err(|_| "Не удалось настроить TLS")?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(Arc::new(config))
}
type Download = BufReader<StreamOwned<ClientConnection, Connection>>;
struct Transfer {
    reader: Download,
    server: Server,
    colo: Option<String>,
    remaining: usize,
}
fn request_block(reader: &mut Download, server: Server, bytes: usize) -> Checked<Option<String>> {
    let stream = reader.get_mut();
    stream.write_all(server.request(bytes).as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|_| "Не удалось отправить запрос HTTPS")?;
    validate_header(reader, server, bytes)
}
fn connect(port: u16, tls: &Arc<ClientConfig>, stop: &Arc<Stop>, server: Server, limit: usize) -> Checked<Transfer> {
    stop.check()?;
    let socket = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_millis(700),
    )
    .map_err(|_| "Недоступен локальный вход Mihomo")?;
    let _ = socket.set_nodelay(true);
    let mut tcp = stop.register(socket)?;
    socks_host(&mut tcp, server.host()).map_err(|_| "Ядро не смогло подключиться к серверу теста")?;
    tcp.deadline = Instant::now() + CONNECT;
    let mut session = ClientConnection::new(
        tls.clone(),
        server.host().try_into().map_err(|_| "Некорректное имя сервера")?,
    )
    .map_err(|_| "Не удалось открыть сеанс TLS")?;
    session
        .complete_io(&mut tcp)
        .map_err(|_| "Ошибка подключения TLS к серверу теста")?;
    tcp.deadline = Instant::now() + CONNECT;
    let mut reader = BufReader::new(StreamOwned::new(session, tcp));
    let remaining = server.block(limit);
    let colo = request_block(&mut reader, server, remaining)?;
    Ok(Transfer { reader, server, colo, remaining })
}
fn prepare(port: u16, tls: &Arc<ClientConfig>, stop: &Arc<Stop>, server: Server, limit: usize) -> (Checked<Transfer>, u32) {
    let mut err = WORKER;
    for attempt in 0..ATTEMPTS {
        for _ in 0..10 * attempt {
            if stop.check().is_err() {
                return (Err(CANCELED), attempt);
            }
            thread::sleep(Duration::from_millis(25));
        }
        match connect(port, tls, stop, server, limit) {
            Ok(stream) => return (Ok(stream), attempt),
            Err(e @ (CF_DENIED | CF_BUSY)) => return (Err(e), attempt),
            Err(e) => err = e,
        }
    }
    (Err(err), ATTEMPTS - 1)
}

struct Sample {
    bytes: usize,
    last: Instant,
}
fn sample(transfer: Transfer, deadline: Instant,limit:usize) -> Checked<Sample> {
    let Transfer { reader: mut download, server, colo, mut remaining } = transfer;
    download.get_mut().sock.deadline = deadline;
    download.get_mut().sock.idle = IDLE;
    let mut buffer = vec![0; 64 * 1024];
    let mut total = 0;
    let mut last = None;
    while total < limit && Instant::now() < deadline {
        // Reuse the same authenticated connection for the next Cloudflare
        // block. Count only payload and keep the original pass deadline.
        if remaining == 0 {
            remaining = server.block(limit - total);
            match request_block(&mut download, server, remaining) {
                Ok(next) if next != colo => return Err(CF_CHANGED),
                Ok(_) => {}
                Err(e @ (CF_DENIED | CF_BUSY)) => return Err(e),
                Err(_) if Instant::now() >= deadline => break,
                Err(e) => return Err(e),
            }
        }
        let n = remaining.min(buffer.len());
        match download.read(&mut buffer[..n]) {
            Ok(0) => return Err("Поток остановился раньше времени"),
            Ok(n) => {
                total += n;
                remaining -= n;
                last = Some(Instant::now());
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                if deadline.saturating_duration_since(Instant::now()) > Duration::from_millis(50) {
                    return Err("Поток перестал получать данные");
                }
                break;
            }
            Err(_) => return Err("Ошибка передачи данных"),
        }
    }
    let last = last.ok_or("Нет данных")?;
    if total < limit && deadline.saturating_duration_since(last) >= Duration::from_millis(1500) {
        return Err("Поток остановился к концу замера");
    }
    Ok(Sample { bytes: total, last })
}
fn throughput(start: Instant, samples: &[Sample],spec:Pass) -> Option<f64> {
    let total: usize = samples.iter().map(|s| s.bytes).sum();
    let elapsed = if samples.iter().all(|s| s.bytes == spec.bytes) {
        samples
            .iter()
            .map(|s| s.last)
            .max()?
            .saturating_duration_since(start)
    } else {
        spec.period?
    };
    if elapsed.is_zero() {
        return None;
    }
    Some((total as f64 * 8. / 100_000. / elapsed.as_secs_f64()).round() / 10.)
}
fn parallel<T: Send, U: Send>(items: Vec<T>, f: impl Fn(T) -> U + Sync) -> Checked<Vec<U>> {
    thread::scope(|scope| {
        let mut handles = Vec::new();
        let f = &f;
        for item in items {
            handles.push(
                thread::Builder::new()
                    .name("quick-stream".into())
                    .spawn_scoped(scope, move || f(item))
                    .map_err(|_| WORKER)?,
            );
        }
        handles
            .into_iter()
            .map(|h| h.join().map_err(|_| WORKER))
            .collect()
    })
}
fn measure_pass(
    server: Server,
    spec:Pass,
    port: u16,
    streams: usize,
    tls: &Arc<ClientConfig>,
    stop: &Arc<Stop>,
) -> Checked<Value> {
    stop.check()?;
    let prepared = parallel(vec![port; streams], |p| prepare(p, tls, stop, server, spec.bytes))?;
    stop.check()?;
    let mut retries = 0;
    let mut errors = Vec::new();
    let mut opened = Vec::new();
    for (out, attempts) in prepared {
        retries += attempts;
        match out {
            Ok(s) => opened.push(s),
            Err(e) => {
                if !errors.contains(&e) {
                    errors.push(e);
                }
            }
        }
    }
    if let Some(e) = errors.iter().copied().find(|&e| matches!(e, CF_DENIED | CF_BUSY)) {
        return Err(e);
    }
    if opened.len() != streams {
        return Ok(
            json!({"mbps":null,"opened":opened.len(),"completed":0,"errors":errors,"retries":retries}),
        );
    }
    // A load-balanced route can legitimately use several exits. Each TLS
    // connection must keep its own location for the entire pass.
    let colos: BTreeSet<_> = opened.iter().filter_map(|d| d.colo.clone()).collect();
    // A single start and deadline for every stream. Neither the SOCKS/TLS
    // startup nor a failed partial set of four streams counts as throughput.
    let start = Instant::now();
    let mut samples = Vec::new();
    let deadline=start+spec.period.unwrap_or(Duration::from_secs(86400));
    for result in parallel(opened, |d| sample(d, deadline,spec.bytes))? {
        match result {
            Ok(s) => samples.push(s),
            Err(e @ (CF_DENIED | CF_BUSY)) => return Err(e),
            Err(e) => {
                if !errors.contains(&e) {
                    errors.push(e);
                }
            }
        }
    }
    stop.check()?;
    let mbps = if samples.len() == streams {
        throughput(start, &samples,spec)
    } else {
        None
    };
    let mut result = json!({"mbps":mbps,"bytes":samples.iter().map(|s|s.bytes as u64).sum::<u64>(),"opened":streams,"completed":samples.len(),"errors":errors,"retries":retries});
    if !colos.is_empty() {
        result["colos"] = json!(colos);
    }
    Ok(result)
}

struct Session {
    report: Value,
    cancel: Option<Arc<Stop>>,
}
fn session() -> MutexGuard<'static, Session> {
    static RUN: OnceLock<Mutex<Session>> = OnceLock::new();
    lock(RUN.get_or_init(|| {
        Mutex::new(Session {
            report: json!({"ok":true,"status":"idle","running":false,"routes":[]}),
            cancel: None,
        })
    }))
}
fn initial(active: &Active, routes: &[Route], id: u64) -> Value {
    let rows: Vec<_> = routes
        .iter()
        .map(|r| {
            json!({"route":r.key,"label":r.label,"results":[
        {"streams":1,"passes":[]},{"streams":4,"passes":[]}]})
        })
        .collect();
    json!({"ok":true,"status":"running","running":true,"run_id":id,"selected":active.channel,
        "scenario":active.id,"routes":rows,"done":0,"total":4*rows.len()})
}
fn measure(active_at_start: &Active, routes: &[Route], stop: &Arc<Stop>, server: Server, spec:Pass) -> Checked<()> {
    let tls = tls_config()?;
    let mut done = 0;
    for (index, r) in routes.iter().enumerate() {
        let mut ready = Ok(());
        for (group, streams) in [1, 4].into_iter().enumerate() {
            for pass in 1..=2 {
                stop.check()?;
                if active()? != *active_at_start {
                    return Err(CHANGED);
                }
                session().report["current"] = json!({"route":r.key,"streams":streams,"pass":pass});
                if r.port == CHANNEL_INPUT.port && group == 0 && pass == 1 {
                    ready = select_channel(&r.key);
                    stop.check()?;
                }
                let result = match ready {
                    Ok(()) => measure_pass(server,spec,r.port, streams, &tls, stop)?,
                    Err(e) => {
                        json!({"mbps":null,"opened":0,"completed":0,"errors":[e],"retries":0})
                    }
                };
                if active()? != *active_at_start {
                    return Err(CHANGED);
                }
                let mut s = session();
                stop.check()?;
                s.report["routes"][index]["results"][group]["passes"]
                    .as_array_mut()
                    .ok_or(WORKER)?
                    .push(result);
                done += 1;
                s.report["done"] = done.into();
            }
        }
    }
    Ok(())
}
fn finish(s: &mut Session, result: Checked<()>) {
    let canceled = s.cancel.take().is_some_and(|c| c.check().is_err());
    let status = if canceled {
        "canceled"
    } else {
        match result {
            Ok(()) => "done",
            Err(e) => {
                s.report["error"] = e.into();
                "error"
            }
        }
    };
    s.report["status"] = status.into();
    s.report["running"] = false.into();
    s.report["current"] = Value::Null;
}
fn cancel(s: &mut Session, args: &Value) -> Checked<Value> {
    if let Some(stop) = &s.cancel {
        if s.report["run_id"] != args["run_id"] {
            return Err("Замер уже сменился. Обновите состояние");
        }
        stop.stop();
        s.report["status"] = "stopping".into();
    }
    Ok(s.report.clone())
}
pub(crate) fn busy() -> bool {
    session().cancel.is_some() || client::BUSY_CLIENT.load(Ordering::Acquire)
}

pub fn status() -> Value {
    let mut report=session().report.clone();
    report["history_version"]=history::version().into();
    report
}
pub fn run(action: &str, args: &Value, base: &Value) -> Checked<Value> {
    match action {
        "status" => Ok(status()),
        "stop" => cancel(&mut session(), args),
        "start" => {
            static COUNTER: AtomicU64 = AtomicU64::new(1);
            let mut s = session();
            if s.cancel.is_some() || client::BUSY_CLIENT.load(Ordering::Acquire) {
                return Err("Другой замер уже выполняется");
            }
            let server = Server::parse(args)?;
            let current = active()?;
            if base["generation"] != current.generation
                || base["id"] != current.id
                || base["channel"] != current.channel
            {
                return Err(CHANGED);
            }
            let requested = args
                .get("route")
                .map(|v| v.as_str().ok_or("Проверьте маршрут"))
                .transpose()?
                .unwrap_or("basic");
            let routes = plan(&current, &base["view"], requested)?;
            let limits=match args.get("limits"){
                Some(v)=>Limits::parse(v)?,
                None=>Limits{seconds:20,mib:160}
            };
            let stop = Arc::new(Stop::default());
            s.report = initial(&current, &routes, COUNTER.fetch_add(1, Ordering::Relaxed));
            s.report["server"]=json!(server);
            s.report["limits"]=json!(limits);
            s.cancel = Some(stop.clone());
            if thread::Builder::new()
                .name("diag-speed".into())
                .spawn(move || {
                    let result = measure(&current, &routes, &stop, server, limits.router());
                    // Leave the dedicated listener closed to traffic between runs.
                    if routes.iter().any(|r| r.port == CHANNEL_INPUT.port) {
                        let _ = select_channel("REJECT");
                    }
                    let mut s=session();
                    finish(&mut s, result);
                    match history::router(&s.report){
                        Ok(id)=>s.report["history_id"]=id.into(),
                        Err(_)=>s.report["history_error"]=true.into()
                    }
                })
                .is_err()
            {
                finish(&mut s, Err(WORKER));
                return Err(WORKER);
            }
            Ok(s.report.clone())
        }
        _ => Err("Неизвестная операция измерения"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::TcpListener;

    #[test]
    fn router_servers_are_fixed_and_preserve_legacy_requests() {
        assert_eq!(Server::parse(&json!({})), Ok(Server::Wtnet));
        for bad in [json!(false), Value::Null, json!("https://example.org"), json!("")] {
            assert!(Server::parse(&json!({"server":bad})).is_err());
        }
        let cf = Server::parse(&json!({"server":"cloudflare"})).unwrap();
        assert_eq!(json!(cf), "cloudflare");
        assert_eq!(cf.block(999_999_999), 8 * 1024 * 1024);
        assert_eq!(cf.block(512), 512);
        assert!(cf.request(512).starts_with("GET /__down?bytes=512 HTTP/1.1\r\nHost: speed.cloudflare.com\r\n"));
        assert!(!cf.request(512).contains("Range:"));
        assert!(Server::Wtnet.request(512).contains("Host: speedtest.wtnet.de\r\nRange: bytes=0-511\r\n"));
    }

    #[test]
    fn cloudflare_checks_length_and_reports_only_the_actual_location() {
        let parse = |headers:&str| -> Checked<Option<String>> {
            let reply = format!("HTTP/1.1 200 OK\r\n{headers}\r\n\r\ndata");
            let mut reader = BufReader::new(Cursor::new(reply.as_bytes()));
            let colo = validate_header(&mut reader, Server::Cloudflare, 4)?;
            assert_eq!(reader.fill_buf().unwrap(), b"data");
            Ok(colo)
        };
        assert_eq!(parse("Content-Length: 4\r\nCF-RAY: abcd-HEL").unwrap().as_deref(), Some("HEL"));
        assert_eq!(parse("Content-Length: 4\r\ncf-meta-colo: AMS\r\ncf-ray: abcd-HEL").unwrap().as_deref(), Some("AMS"));
        for bad in ["CF-Ray: abcd-HEL", "Content-Length: 4", "Content-Length: 4\r\nCF-Ray: abc-H3L",
            "Content-Length: 3\r\ncf-meta-colo: HEL","Content-Length: 4\r\ncf-meta-colo: HEL\r\nTransfer-Encoding: chunked",
            "Content-Length: 4\r\ncf-meta-colo: HEL\r\nContent-Encoding: gzip"] {
            assert!(parse(bad).is_err());
        }
        for (code, error) in [(403, CF_DENIED), (429, CF_BUSY), (206, CF_INVALID)] {
            let reply = format!("HTTP/1.1 {code} Error\r\nContent-Length: 4\r\n\r\n");
            assert_eq!(validate_header(&mut Cursor::new(reply.as_bytes()), Server::Cloudflare, 4), Err(error));
        }
    }

    // Run all four passes through an installed listener without changing
    // selectors or writing test runs into the operator's history.
    #[cfg(target_arch = "aarch64")]
    #[test]
    #[ignore = "requires installed gateway and loopback speed listeners"]
    fn ax3_cloudflare_download() {
        assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("speed-cloudflare"));
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let route = std::env::var("UVPNC_LAB_ROUTE").unwrap_or("DIRECT".into());
        assert!(matches!(route.as_str(), "DIRECT" | "selected"));
        let installed = active().unwrap();
        let routes = plan(&installed, &json!({}), &route).unwrap();
        session().report = initial(&installed, &routes, 1);
        let stop = Arc::new(Stop::default());
        measure(&installed, &routes, &stop, Server::Cloudflare, Limits{seconds:0,mib:5}.router()).unwrap();
        let report = status();
        assert_eq!(report["done"], 4);
        for group in report["routes"][0]["results"].as_array().unwrap() {
            for pass in group["passes"].as_array().unwrap() {
                println!("{} streams: {pass}", group["streams"]);
                assert!(pass["mbps"].is_number() && pass["colos"][0].is_string());
                assert_eq!(pass["bytes"], 524288 * group["streams"].as_u64().unwrap());
            }
        }
        let spec = Pass { bytes: 8 * 1024 * 1024 + 65536, period: None };
        let next = measure_pass(Server::Cloudflare, spec, routes[0].port, 1, &tls_config().unwrap(), &stop).unwrap();
        println!("Two blocks: {next}");
        assert_eq!(next["bytes"], spec.bytes);
        assert!(active().unwrap() == installed);
    }
    // Opt in on an installed ARM64 lab router. The direct socket avoids
    // changing the production or per-channel selector during cancellation.
    #[cfg(target_arch = "aarch64")]
    #[test]
    #[ignore = "requires installed gateway and loopback speed listeners"]
    fn ax3_diagnostics_cancel() {
        assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("speed-stop"));
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let base = crate::native::read(crate::native::ACTIVE).unwrap();
        let installed = active().unwrap();
        let routes = plan(&installed, &base["view"], "all").unwrap();
        assert!(routes.iter().any(|r| r.key == "DIRECT"));
        println!("Available test routes: {}", routes.len());
        let reply = run("start", &json!({"route":"DIRECT"}), &base).unwrap();
        assert_eq!(reply["running"], true);
        let id = &reply["run_id"];
        for _ in 0..50 {
            if status()["current"]["route"] == "DIRECT" {break;}
            thread::sleep(Duration::from_millis(5));
        }
        let was_measuring = status()["current"]["route"] == "DIRECT";
        run("stop", &json!({"run_id":id}), &base).unwrap();
        for _ in 0..100 {
            if status()["running"] == false {break;}
            thread::sleep(Duration::from_millis(25));
        }
        assert!(was_measuring);
        assert_eq!(status()["status"], "canceled");
        assert_eq!(status()["run_id"], *id);
        assert!(active().unwrap() == installed);
    }

    #[test]
    fn selectable_per_channel_budget(){
        for seconds in [0,5,10,20]{
            for mib in [0,5,10,20,40,80,160]{
                let p=Limits::parse(&json!({"seconds":seconds,"mib":mib}));
                if mib==0 && seconds==0{assert!(p.is_err()); continue;}
                let pass=p.unwrap().router();
                assert_eq!(pass.period.map(|v|v*4), (seconds!=0).then(||Duration::from_secs(seconds)));
                if mib!=0{assert_eq!(pass.bytes*10,mib as usize*1048576);}
            }
        }
        assert!(Limits::parse(&json!({"seconds":3,"mib":44})).is_err());
    }
    fn current() -> Active {
        Active {
            id: "p".into(),
            generation: 2,
            channel: "CHANNEL-a".into(),
        }
    }
    #[test]
    fn basic_measurements_keep_three_loopback_listeners_without_enabled_nodes() {
        let view = json!({});
        let mut cfg = json!({"proxy-groups":[{"name":"SELECTOR","proxies":["CHANNEL-a","CHANNEL-b","CHANNEL-c"]}],
          "listeners":[{"name":"old","port":19899}]});
        configure(&mut cfg, &view).unwrap();
        configure(&mut cfg, &view).unwrap();
        assert_eq!(cfg["listeners"].as_array().unwrap().len(), 4);
        for i in 1..4 {
            assert_eq!(cfg["listeners"][i]["listen"], "127.0.0.1");
            assert_eq!(cfg["listeners"][i]["udp"], false);
        }
        assert!(cfg["listeners"][1]["proxy"].is_null());
        assert_eq!(cfg["listeners"][2]["proxy"], "DIRECT");
        assert_eq!(cfg["listeners"][3]["proxy"], "SELECTOR");
        let routes = plan(&current(), &view, "all").unwrap();
        let data = initial(&current(), &routes, 11);
        assert_eq!(data["total"], 12);
        assert_eq!(data["selected"], "CHANNEL-a");
        assert_eq!(plan(&current(), &view, "selected").unwrap().len(), 1);
        assert!(plan(&current(), &view, "CHANNEL-b").is_err());
        assert!(plan(&current(), &view, "channels").is_err());
        let mut direct = current();
        direct.channel = "DIRECT".into();
        assert_eq!(plan(&direct, &view, "all").unwrap().len(), 2);
        let mut conflict = json!({"proxy-groups":[{"name":"SELECTOR"}],"listeners":[{"name":"old","port":"19074"}]});
        assert!(configure(&mut conflict, &view).is_err());
        assert_eq!(conflict["listeners"].as_array().unwrap().len(), 1);
    }
    #[test]
    fn channel_tests_use_one_private_selector_and_only_enabled_applied_nodes() {
        let view = json!({"nodes":[
            {"channel":"CHANNEL-a","enabled":true,"label":"First"},
            {"channel":"CHANNEL-b","enabled":false},
            {"channel":"CHANNEL-profile-w","enabled":true,"warp":true,"label":"WARP"},
            {"channel":"CHANNEL-a","enabled":true},
            {"channel":"DIRECT","enabled":true}
        ]});
        let main = json!({"name":"SELECTOR","proxies":["BAL-main","CHANNEL-a","CHANNEL-b","CHANNEL-profile-w"]});
        let mut cfg = json!({"proxy-groups":[main,{"name":"CHANNEL-a"},{"name":"CHANNEL-b"},{"name":"CHANNEL-profile-w"}]});
        let mut conflict = cfg.clone();
        conflict["listeners"] = json!([{"name":"existing","port":19075}]);
        assert!(configure(&mut conflict, &view).is_err());
        configure(&mut cfg, &view).unwrap();
        configure(&mut cfg, &view).unwrap();
        assert_eq!(cfg["proxy-groups"][0], main);
        assert_eq!(cfg["proxy-groups"].as_array().unwrap().len(), 5);
        assert_eq!(
            cfg["proxy-groups"][4]["proxies"],
            json!(["REJECT", "CHANNEL-a", "CHANNEL-profile-w"])
        );
        assert_eq!(cfg["listeners"].as_array().unwrap().len(), 4);
        assert_eq!(
            cfg["listeners"][3],
            json!({"type":"socks","udp":false,"listen":"127.0.0.1",
            "port":19075,"name":"lab-speed-channel","proxy":TEST_GROUP})
        );
        let mut active = current();
        for bad in [
            "CHANNEL-b",
            "CHANNEL-unknown",
            "BAL-main",
            "SELECTOR",
            "REJECT",
            "",
        ] {
            assert!(plan(&active, &view, bad).is_err());
        }
        let one = plan(&active, &view, "CHANNEL-profile-w").unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].port, CHANNEL_INPUT.port);
        let batch = plan(&active, &view, "channels").unwrap();
        let report = initial(&active, &batch, 9);
        assert_eq!(report["total"], 8);
        assert_eq!(report["routes"][0]["route"], "CHANNEL-a");
        assert_eq!(report["routes"][1]["label"], "WARP");
        assert_eq!(plan(&active, &view, "basic").unwrap().len(), 3);
        assert_eq!(plan(&active, &view, "all").unwrap().len(), 4);
        active.channel = "BAL-main".into();
        assert_eq!(plan(&active, &view, "all").unwrap().len(), 5);
    }
    #[test]
    fn response_must_match_requested_range_and_preserve_prefetched_body() {
        let reply=format!("HTTP/1.1 206 Partial Content\r\ncontent-range: bytes 0-{}/1000000000\r\nContent-Length: {LIMIT}\r\n\r\nbody",LIMIT-1);
        let mut input = BufReader::new(Cursor::new(reply.as_bytes()));
        validate_header(&mut input,Server::Wtnet,LIMIT).unwrap();
        let mut body = String::new();
        input.read_to_string(&mut body).unwrap();
        assert_eq!(body, "body");
        for bad in [
            reply.replace("206", "200"),
            reply.replace("0-", "1-"),
            reply.replace("Length: ", "Length: 1"),
            reply.replace("Length: ", "Length: \r\nTransfer-Encoding: "),
            reply.replace("body", "").trim().to_owned(),
        ] {
            assert!(validate_header(&mut Cursor::new(bad.as_bytes()),Server::Wtnet,LIMIT).is_err());
        }
    }
    #[test]
    fn speed_uses_common_deadline_or_last_full_stream() {
        let start = Instant::now();
        let mut samples = vec![
            Sample {
                bytes: LIMIT,
                last: start + Duration::from_secs(1),
            },
            Sample {
                bytes: LIMIT,
                last: start + Duration::from_secs(2),
            },
        ];
        assert_eq!(throughput(start, &samples,LEGACY), Some(209.7));
        samples[0].bytes = LIMIT / 2;
        assert_eq!(throughput(start, &samples,LEGACY), Some(52.4));
        assert_eq!(throughput(start, &[],LEGACY), None);
    }
    #[test]
    fn cancellation_closes_blocked_sockets_preserves_results_and_rejects_stale_click() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        let token = Arc::new(Stop::default());
        let mut s = Session {
            report: initial(
                &current(),
                &plan(&current(), &Value::Null, "basic").unwrap(),
                5,
            ),
            cancel: Some(token.clone()),
        };
        s.report["done"] = 1.into();
        let mut guarded = token.register(socket).unwrap();
        let worker = thread::spawn(move || socks_host(&mut guarded, Server::Wtnet.host()));
        let mut greeting = [0u8; 3];
        peer.read_exact(&mut greeting).unwrap();
        assert_eq!(greeting, [5, 1, 0]);
        assert!(cancel(&mut s, &json!({"run_id":4})).is_err());
        assert!(token.check().is_ok());
        let started = Instant::now();
        cancel(&mut s, &json!({"run_id":5})).unwrap();
        assert!(worker.join().unwrap().is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(lock(&token.sockets).is_empty());
        finish(&mut s, Err(CANCELED));
        assert_eq!(s.report["status"], "canceled");
        assert_eq!(s.report["done"], 1);
        assert_eq!(s.report["running"], false);
    }
    #[test]
    fn socks_forwards_hostname_without_local_resolution() {
        struct Mock {
            reader: Cursor<Vec<u8>>,
            sent: Vec<u8>,
        }
        impl Read for Mock {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.reader.read(out)
            }
        }
        impl Write for Mock {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.sent.extend(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for (typ, address) in [
            (1, vec![127, 0, 0, 1]),
            (3, vec![2, b'a', b'b']),
            (4, vec![0; 16]),
        ] {
            let mut answer = vec![5, 0, 5, 0, 0, typ];
            answer.extend(address);
            answer.extend([0, 80, 11]);
            let mut io = Mock {
                reader: Cursor::new(answer),
                sent: vec![],
            };
            let host = Server::Cloudflare.host();
            socks_host(&mut io,host).unwrap();
            assert_eq!(&io.sent[..8], &[5, 1, 0, 5, 1, 0, 3, host.len() as u8]);
            assert_eq!(&io.sent[8..8 + host.len()], host.as_bytes());
            assert_eq!(&io.sent[8 + host.len()..], &[1, 187]);
            let mut next = [0];
            io.read_exact(&mut next).unwrap();
            assert_eq!(next, [11]);
        }
    }
}
