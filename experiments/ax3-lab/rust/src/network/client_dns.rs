//! DNS for explicit RouterOS client routes. Shared (RULES) clients stay on
//! Mihomo port 53 with its existing FakeIP policy. No direct external retry.
use super::{
    dns::{self, Endpoint},
    policy, probe, Checked, Network,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering::*},
    Arc, Mutex, OnceLock, RwLock,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DNS_PORT: u16 = 1055;
const FIRST_PORT: u16 = 24000;
const MAX_PACKET: usize = 4096;
const MAX_WORKERS: usize = 16;
type Ranges = Vec<(u32, u32, String)>;

fn ranges(net: &Network) -> Checked<Ranges> {
    let mut rows = policy::client_policies(net)?;
    rows.retain(|(_, _, route)| !matches!(route.as_str(), "BYPASS" | "RULES"));
    rows.sort_unstable_by_key(|r| r.0);
    Ok(rows)
}

fn pinned(rows: &Ranges, cfg: &Value) -> Checked<Vec<Value>> {
    let names = rows
        .iter()
        .map(|r| r.2.as_str())
        .filter(|r| *r != "REJECT" && !crate::personal::is_route(r))
        .collect::<BTreeSet<_>>();
    let mut listeners = Vec::new();
    for (i, route) in names.into_iter().enumerate() {
        if route != "DIRECT"
            && !cfg["proxy-groups"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|g| g["name"] == route)
        {
            return Err("Нет выбранного канала DNS клиента");
        }
        let port = FIRST_PORT + i as u16;
        listeners.push(
            json!({"name":format!("client-dns-{port}"),"listen":"127.0.0.1",
                      "port":port,"type":"socks","udp":false,"proxy":route}),
        );
    }
    Ok(listeners)
}

pub(super) fn compile(net: &Network, cfg: &mut Value) -> Checked<()> {
    let rows = ranges(net)?;
    if rows.is_empty() {
        return Ok(());
    }
    let mut listeners = cfg["listeners"].as_array().cloned().unwrap_or_default();
    for row in pinned(&rows, cfg)? {
        let port = row["port"].to_string();
        let same_port = |v: &Value| v == &row["port"] || v.as_str() == Some(port.as_str());
        if listeners
            .iter()
            .any(|l| l["name"] == row["name"] || same_port(&l["port"]))
            || [
                "port",
                "socks-port",
                "mixed-port",
                "redir-port",
                "tproxy-port",
            ]
            .iter()
            .any(|key| same_port(&cfg[*key]))
        {
            return Err("Конфликт локального порта DNS клиента");
        }
        listeners.push(row);
    }
    cfg["listeners"] = listeners.into();
    Ok(())
}

// Keep the provider data in Mihomo. Only the policy key crosses loopback,
// never an arbitrary resolver address. A missing reply differs from no match.
const MATCH_API: &str = "http://127.0.0.1:9090/connections/uvpnc-match";

fn match_policy(url: &str, name: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Reply {
        policy: String,
    }
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let agent = AGENT.get_or_init(|| {
        ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_millis(500)))
            .build()
            .into()
    });
    let mut res = agent
        .post(url)
        .header("Content-Type", "application/json")
        .send(json!({"domain":name}).to_string())
        .ok()?;
    if res.status().as_u16() != 200 {
        return None;
    }
    let body = res
        .body_mut()
        .with_config()
        .limit(2048)
        .read_to_vec()
        .ok()?;
    Some(serde_json::from_slice::<Reply>(&body).ok()?.policy)
}

fn special_key(key: &str) -> Option<(&'static str, &str)> {
    let (kind, payload) = key.split_once(':')?;
    if kind.eq_ignore_ascii_case("geosite") {
        Some(("geosite", payload))
    } else if kind.eq_ignore_ascii_case("rule-set") {
        Some(("rule-set", payload))
    } else {
        None
    }
}

fn index_key(kind: &str, payload: &str) -> String {
    if kind == "geosite" {
        format!("geosite:{}", payload.to_ascii_lowercase())
    } else {
        format!("rule-set:{payload}")
    }
}

enum Selection<'a> {
    Shared,
    Routed(&'a [Endpoint]),
    NameError,
    Unavailable,
}

#[derive(Clone)]
enum Policy {
    Forward(Arc<[Endpoint]>),
    NameError,
}

impl Policy {
    fn select(&self) -> Selection<'_> {
        match self {
            Self::Forward(servers) => Selection::Routed(servers),
            Self::NameError => Selection::NameError,
        }
    }
}

struct Plan {
    rows: Ranges,
    relays: BTreeMap<String, Ipv4Addr>,
    allow_aaaa: bool,
    ports: BTreeMap<String, (u16, usize)>,
    exact: BTreeMap<String, Policy>,
    suffix: BTreeMap<String, Policy>,
    // None means local authority. An empty address set is a failed policy.
    matched: BTreeMap<String, Option<Policy>>,
    servers: Vec<Endpoint>,
    hosts: BTreeSet<String>,
    zones: BTreeSet<String>,
    live: AtomicBool,
}

fn upstream(raw: &str, serial: &[(u16, Vec<Endpoint>)]) -> Vec<Endpoint> {
    // A TCP-only client relay must never downgrade HTTP/3 or use a direct resolver.
    if raw
        .split_once('#')
        .is_some_and(|(_, flags)| flags.split('&').any(|f| matches!(f, "h3" | "h3=true")))
    {
        return Vec::new();
    }
    let s = raw.split('#').next().unwrap_or("");
    if let Some(port) = s
        .strip_prefix("udp://127.0.0.1:")
        .and_then(|v| v.parse::<u16>().ok())
    {
        return serial
            .iter()
            .find(|f| f.0 == port)
            .map(|f| f.1.clone())
            .unwrap_or_default();
    }
    Endpoint::parse(s)
        .into_iter()
        .filter(|v| !matches!(v, Endpoint::Quic(_) | Endpoint::H3(_)))
        .collect()
}

impl Plan {
    fn new(rows: Ranges, net: &Network, cfg: &Value) -> Checked<Self> {
        let mut relays = BTreeMap::new();
        for (_, _, route) in &rows {
            if !crate::personal::is_route(route) || relays.contains_key(route) {
                continue;
            }
            let key = crate::personal::branch(route);
            let relay = cfg[crate::personal::DNS].as_array().into_iter().flatten()
                .find(|r| r["name"] == key)
                .and_then(|r| r["relay"].as_str())
                .and_then(|ip| ip.parse::<Ipv4Addr>().ok())
                .filter(|ip| matches!(ip.octets(), [127, 77, 0, 1..=254]))
                .ok_or("Нет персональной политики DNS клиента")?;
            relays.insert(route.clone(), relay);
        }
        let mut ports = BTreeMap::new();
        for row in pinned(&rows, cfg)? {
            if !cfg["listeners"]
                .as_array()
                .is_some_and(|ls| ls.contains(&row))
            {
                return Err("Не настроен локальный канал DNS клиента");
            }
            ports.insert(
                row["proxy"].as_str().unwrap().to_owned(),
                (row["port"].as_u64().unwrap() as u16, probe::new_scope()),
            );
        }
        let serial = dns::forwarders(net)?;
        let servers: Vec<_> = cfg["dns"]["nameserver"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .flat_map(|s| upstream(s, &serial))
            .take(32)
            .collect();
        if !ports.is_empty() && servers.is_empty() {
            return Err("Нет поддерживаемых DNS-серверов для клиентов");
        }
        let mut hosts = BTreeSet::new();
        let mut zones = BTreeSet::new();
        let mut exact = BTreeMap::new();
        let mut suffix = BTreeMap::new();
        let mut matched = BTreeMap::new();
        for (name, target) in cfg["hosts"]
            .as_object()
            .into_iter()
            .flat_map(|obj| obj.keys().map(|name| (name, None)))
            .chain(
                cfg["dns"]["nameserver-policy"]
                    .as_object()
                    .into_iter()
                    .flat_map(|obj| obj.iter().map(|(name, v)| (name, Some(v)))),
            )
        {
            let choices = target.and_then(|value| {
                let targets = value
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_else(|| std::slice::from_ref(value));
                let local = targets.iter().filter_map(Value::as_str).any(dns::router_dns);
                if local {
                    return None;
                }
                // This is a terminal DNS action, not an upstream URL. Never
                // retry a blocked name with another server in the group.
                if targets.iter().filter_map(Value::as_str)
                    .any(|s| s.split('#').next() == Some("rcode://name_error"))
                {
                    return Some(Policy::NameError);
                }
                Some(Policy::Forward(
                    targets
                        .iter()
                        .filter_map(Value::as_str)
                        .flat_map(|s| upstream(s, &serial))
                        .take(32)
                        .collect::<Vec<_>>()
                        .into(),
                ))
            });
            if target.is_some() {
                if let Some((kind, keys)) = special_key(name) {
                    // Mihomo expands rule-set:A,B into two consecutive matchers.
                    // Retain provider name case and the first occurrence.
                    for key in keys.split(',') {
                        matched
                            .entry(index_key(kind, key.trim()))
                            .or_insert_with(|| choices.clone());
                    }
                    continue;
                }
            }
            for raw in name.split(',') {
                let key = raw.trim().trim_end_matches('.').to_ascii_lowercase();
                let zone = key.strip_prefix("+.").or_else(|| key.strip_prefix("*."));
                match (&choices, zone) {
                    (None, Some(z)) => {
                        zones.insert(z.to_owned());
                    }
                    (None, None) => {
                        hosts.insert(key);
                    }
                    (Some(list), Some(z)) => {
                        suffix.insert(z.to_owned(), list.clone());
                    }
                    (Some(list), None) => {
                        exact.insert(key, list.clone());
                    }
                }
            }
        }
        Ok(Self {
            rows,
            relays,
            allow_aaaa: cfg["ipv6"] == true && cfg["dns"]["ipv6"] == true,
            ports,
            matched,
            exact,
            suffix,
            servers,
            hosts,
            zones,
            live: AtomicBool::new(true),
        })
    }

    fn route(&self, addr: SocketAddr) -> Option<&str> {
        let SocketAddr::V4(peer) = addr else {
            return None;
        };
        let ip = *peer.ip();
        if !self.live.load(Acquire) || !ip.is_private() || crate::veth::current().contains(ip) {
            return None;
        }
        let n = u32::from(ip);
        let index = self.rows.partition_point(|r| r.0 <= n).checked_sub(1)?;
        let row = &self.rows[index];
        (n <= row.1).then_some(row.2.as_str())
    }

    fn local(&self, name: &str) -> bool {
        if !name.contains('.') || self.hosts.contains(name) {
            return true;
        }
        let mut suffix = name;
        loop {
            if matches!(
                suffix,
                "local" | "lan" | "home" | "localhost" | "internal" | "localdomain" | "arpa"
            ) || self.zones.contains(suffix)
            {
                return true;
            }
            let Some((_, tail)) = suffix.split_once('.') else {
                return false;
            };
            suffix = tail;
        }
    }

    fn domain_policy(&self, name: &str) -> Selection<'_> {
        if let Some(policy) = self.exact.get(name) {
            return policy.select();
        }
        let mut suffix = name;
        loop {
            if let Some(policy) = self.suffix.get(suffix) {
                return policy.select();
            }
            let Some((_, tail)) = suffix.split_once('.') else {
                return Selection::Routed(&self.servers);
            };
            suffix = tail;
        }
    }

    fn select(&self, name: &str, lookup: impl FnOnce(&str) -> Option<String>) -> Selection<'_> {
        if !self.matched.is_empty() {
            let Some(policy) = lookup(name) else {
                return Selection::Unavailable;
            };
            if !policy.is_empty() {
                let Some((kind, payload)) = special_key(&policy) else {
                    return Selection::Unavailable;
                };
                return match self.matched.get(&index_key(kind, payload)) {
                    Some(None) => Selection::Shared,
                    Some(Some(policy)) => policy.select(),
                    None => Selection::Unavailable,
                };
            }
        }
        self.domain_policy(name)
    }

    fn shared(packet: &[u8]) -> Option<Vec<u8>> {
        probe::deliver(
            packet,
            &[Endpoint::Udp((Ipv4Addr::LOCALHOST, 53).into())],
        )
    }

    fn answer(&self, peer: SocketAddr, packet: &[u8]) -> Option<Vec<u8>> {
        self.answer_with(peer, packet, |name| match_policy(MATCH_API, name))
    }

    fn answer_with(
        &self,
        peer: SocketAddr,
        packet: &[u8],
        lookup: impl FnOnce(&str) -> Option<String>,
    ) -> Option<Vec<u8>> {
        let route = self.route(peer)?;
        let end = probe::question(packet)?;
        if packet[2] & 0xf8 != 0 || packet.len() > MAX_PACKET {
            return None;
        }
        if route == "REJECT" {
            return Some(probe::empty_reply(&packet[..end], 5));
        }
        // The per-scenario resolver owns both AAAA filtering and local overrides.
        // Never send a failed request through the main scenario's resolver.
        if let Some(ip) = self.relays.get(route) {
            return self.relay(*ip, packet, end)
                .or_else(|| Some(probe::empty_reply(&packet[..end], 2)));
        }
        // The per-client listener bypasses Mihomo's DNS server. Mirror both
        // IPv6 switches before using a cached answer, local authority or SOCKS.
        if !self.allow_aaaa && packet[end - 4..end - 2] == 28u16.to_be_bytes() {
            return Some(probe::empty_reply(&packet[..end], 0));
        }
        let mut name = String::new();
        let mut pos = 12;
        while packet[pos] != 0 {
            let n = packet[pos] as usize;
            let label = std::str::from_utf8(&packet[pos + 1..pos + n + 1]).ok()?;
            if !label
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            {
                return None;
            }
            if !name.is_empty() {
                name.push('.')
            }
            name.push_str(label);
            pos += n + 1;
        }
        name.make_ascii_lowercase();
        if self.local(&name) {
            return Self::shared(packet);
        }
        let (port, scope) = *self.ports.get(route)?;
        probe::cached(scope, packet, || match self.select(&name, lookup) {
            Selection::Shared => Self::shared(packet),
            Selection::Routed(servers) => self.resolve(port, servers, packet, end),
            Selection::NameError => Some(probe::empty_reply(&packet[..end], 3)),
            Selection::Unavailable => Some(probe::empty_reply(&packet[..end], 2)),
        })
    }

    fn relay(&self, ip: Ipv4Addr, packet: &[u8], end: usize) -> Option<Vec<u8>> {
        let _snapshot = crate::personal::DNS_CHANGE.try_read().ok()?;
        if !self.live.load(Acquire) {
            return None;
        }
        let socket = UdpSocket::bind((ip, 0)).ok()?;
        socket.connect((Ipv4Addr::LOCALHOST, 53)).ok()?;
        socket.set_read_timeout(Some(Duration::from_secs(4))).ok()?;
        socket.send(packet).ok()?;
        let mut buf = vec![0; MAX_PACKET];
        let n = socket.recv(&mut buf).ok()?;
        if !self.live.load(Acquire) || n < end || buf[2] & 0x80 == 0
            || buf[..2] != packet[..2] || !buf[12..end].eq_ignore_ascii_case(&packet[12..end]) {
            return None;
        }
        buf.truncate(n);
        Some(buf)
    }

    fn resolve(
        &self,
        port: u16,
        servers: &[Endpoint],
        packet: &[u8],
        end: usize,
    ) -> Option<Vec<u8>> {
        let until = Instant::now() + Duration::from_secs(4);
        for endpoint in servers {
            if !self.live.load(Acquire) || Instant::now() >= until {
                break;
            }
            let deadline = until.min(Instant::now() + Duration::from_millis(1800));
            if let Some(reply) = exchange(port, endpoint, packet, deadline) {
                if reply.len() >= end
                    && reply[..2] == packet[..2]
                    && reply[2] & 0xf8 == 0x80
                    && matches!(reply[3] & 15, 0 | 3)
                    && reply[4..6] == [0, 1]
                    && reply[12..end].eq_ignore_ascii_case(&packet[12..end])
                {
                    return Some(reply);
                }
            }
        }
        Some(probe::empty_reply(&packet[..end], 2))
    }
}

// Bound the entire request, including a peer that trickles individual bytes.
struct Timed(TcpStream, Instant);
impl Timed {
    fn left(&self) -> io::Result<Duration> {
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .ok_or(io::ErrorKind::TimedOut.into())
    }
}
impl Read for Timed {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(Some(self.left()?))?;
        self.0.read(b)
    }
}
impl Write for Timed {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(Some(self.left()?))?;
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn frame(s: &mut impl Read) -> Option<Vec<u8>> {
    let mut len = [0u8; 2];
    s.read_exact(&mut len).ok()?;
    let n = u16::from_be_bytes(len) as usize;
    if !(12..=MAX_PACKET).contains(&n) {
        return None;
    }
    let mut packet = vec![0; n];
    s.read_exact(&mut packet).ok()?;
    Some(packet)
}

fn send(s: &mut impl Write, packet: &[u8]) -> Option<()> {
    s.write_all(&(packet.len() as u16).to_be_bytes()).ok()?;
    s.write_all(packet).ok()?;
    s.flush().ok()
}

fn socks(s: &mut (impl Read + Write), host: &str, port: u16) -> Option<()> {
    s.write_all(&[5, 1, 0]).ok()?;
    let mut auth = [0; 2];
    s.read_exact(&mut auth).ok()?;
    if auth != [5, 0] {
        return None;
    }
    let mut req = vec![5, 1, 0];
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        req.push(1);
        req.extend(ip.octets());
    } else if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        req.push(4);
        req.extend(ip.octets());
    } else {
        req.extend([3, u8::try_from(host.len()).ok()?]);
        req.extend(host.as_bytes());
    }
    req.extend(port.to_be_bytes());
    s.write_all(&req).ok()?;
    let mut head = [0; 4];
    s.read_exact(&mut head).ok()?;
    if head[..3] != [5, 0, 0] {
        return None;
    }
    let n = match head[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut b = [0];
            s.read_exact(&mut b).ok()?;
            b[0] as usize
        }
        _ => return None,
    };
    s.read_exact(&mut [0u8; 257][..n + 2]).ok()
}

fn doh(s: &mut (impl Read + Write), url: &url::Url, packet: &[u8]) -> Option<Vec<u8>> {
    let authority = &url[url::Position::BeforeHost..url::Position::AfterPort];
    write!(s,"POST {} HTTP/1.1\r\nHost: {authority}\r\nAccept: application/dns-message\r\nContent-Type: application/dns-message\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",url.path(),packet.len()).ok()?;
    let mut body = packet.to_vec();
    body[..2].fill(0);
    s.write_all(&body).ok()?;
    s.flush().ok()?;
    let mut data = [0u8; 8192];
    let mut len = 0;
    loop {
        let n = s.read(&mut data[len..]).ok()?;
        if n == 0 {
            return None;
        }
        len += n;
        let mut headers = [httparse::EMPTY_HEADER; 48];
        let mut response = httparse::Response::new(&mut headers);
        let httparse::Status::Complete(offset) = response.parse(&data[..len]).ok()? else {
            continue;
        };
        if response.code != Some(200) {
            return None;
        }
        let length = response
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("content-length"))?;
        let size = std::str::from_utf8(length.value)
            .ok()?
            .trim()
            .parse::<usize>()
            .ok()?;
        if !(12..=MAX_PACKET).contains(&size) || len > offset + size {
            return None;
        }
        let mut out = vec![0; size];
        out[..len - offset].copy_from_slice(&data[offset..len]);
        s.read_exact(&mut out[len - offset..]).ok()?;
        if out[..2] != [0, 0] {
            return None;
        }
        out[..2].copy_from_slice(&packet[..2]);
        return Some(out);
    }
}

fn exchange(port: u16, server: &Endpoint, packet: &[u8], deadline: Instant) -> Option<Vec<u8>> {
    let socket = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        deadline.checked_duration_since(Instant::now())?,
    )
    .ok()?;
    socket.set_nodelay(true).ok()?;
    let mut raw = Timed(socket, deadline);
    // DNS over TCP uses the same server and port for UDP-configured resolvers.
    let url = match server {
        Endpoint::Tcp(addr) | Endpoint::Udp(addr) => {
            socks(&mut raw, &addr.ip().to_string(), addr.port())?;
            send(&mut raw, packet)?;
            return frame(&mut raw);
        }
        Endpoint::Quic(_) | Endpoint::H3(_) => return None,
        Endpoint::Doh(url) | Endpoint::Tls(url) => url::Url::parse(url).ok()?,
    };
    let host = url.host_str()?;
    socks(
        &mut raw,
        host,
        url.port()
            .unwrap_or(if url.scheme() == "tls" { 853 } else { 443 }),
    )?;
    static TLS: OnceLock<Option<Arc<rustls::ClientConfig>>> = OnceLock::new();
    let config = TLS
        .get_or_init(|| {
            let mut cfg = rustls::ClientConfig::builder_with_provider(
                rustls::crypto::CryptoProvider::get_default().cloned()?,
            )
            .with_safe_default_protocol_versions()
            .ok()?
            .with_root_certificates(rustls::RootCertStore::from_iter(
                webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
            ))
            .with_no_client_auth();
            cfg.resumption = rustls::client::Resumption::disabled();
            Some(Arc::new(cfg))
        })
        .as_ref()?;
    let client =
        rustls::ClientConnection::new(config.clone(), host.to_owned().try_into().ok()?).ok()?;
    let mut tls = rustls::StreamOwned::new(client, raw);
    if url.scheme() == "tls" {
        send(&mut tls, packet)?;
        frame(&mut tls)
    } else {
        doh(&mut tls, &url, packet)
    }
}

static LOAD: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        LOAD.fetch_sub(1, Relaxed);
    }
}
fn spawn(f: impl FnOnce() + Send + 'static) {
    if LOAD
        .fetch_update(Relaxed, Relaxed, |n| (n < MAX_WORKERS).then_some(n + 1))
        .is_err()
    {
        return;
    }
    let slot = Slot;
    let _ = thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(move || {
            let _slot = slot;
            f()
        });
}

type Current = Arc<RwLock<Arc<Plan>>>;
struct Service {
    current: Current,
    thread: JoinHandle<()>,
}
static SERVICE: Mutex<Option<Service>> = Mutex::new(None);

// Use the very same relay as the applied client, never a browser-supplied server.
pub(super) fn probe_client(net:&Network,id:&str,packet:&[u8])->Checked<Vec<u8>> {
    let (ip,key)=policy::dns_source(net,id)?;
    let plan={
        let service=SERVICE.lock().map_err(|_|"Служба DNS недоступна")?;
        let current=&service.as_ref().ok_or("Не запущен DNS клиентов")?.current;
        let snapshot=current.read().map_err(|_|"DNS переключается")?;
        Arc::clone(&snapshot)
    };
    let peer=SocketAddr::from((ip,0));
    if plan.route(peer)!=Some(key.as_str()) || !plan.relays.contains_key(&key) {
        return Err("Политика DNS изменилась. Повторите проверку");
    }
    plan.answer(peer,packet).ok_or("Нет ответа DNS клиента")
}

fn serve(current: Current, udp: UdpSocket, tcp: TcpListener) {
    let udp = Arc::new(udp);
    let mut buf = [0; MAX_PACKET + 1];
    loop {
        let plan = current.read().unwrap_or_else(|e| e.into_inner()).clone();
        if !plan.live.load(Acquire) {
            // A replacement may have won the race after this snapshot.
            if Arc::ptr_eq(&plan, &*current.read().unwrap_or_else(|e| e.into_inner())) {
                break;
            }
            continue;
        }
        let mut idle = true;
        if let Ok((n, peer)) = udp.recv_from(&mut buf) {
            idle = false;
            if n <= MAX_PACKET && plan.route(peer).is_some() && probe::question(&buf[..n]).is_some()
            {
                let plan = plan.clone();
                let socket = Arc::downgrade(&udp);
                let packet = buf[..n].to_vec();
                spawn(move || {
                    if let Some(mut answer) = plan.answer(peer, &packet) {
                        if answer.len() > 512 {
                            // Let clients retry via TCP rather than fragmenting the reply.
                            answer.truncate(probe::question(&packet).unwrap());
                            answer[2] |= 2;
                            answer[6..12].fill(0);
                        }
                        if plan.live.load(Acquire) {
                            if let Some(socket) = socket.upgrade() {
                                let _ = socket.send_to(&answer, peer);
                            }
                        }
                    }
                })
            }
        }
        if let Ok((stream, peer)) = tcp.accept() {
            idle = false;
            if plan.route(peer).is_some() {
                spawn(move || {
                    if stream.set_nonblocking(false).is_err() {
                        return;
                    }
                    let mut stream = Timed(stream, Instant::now() + Duration::from_secs(8));
                    for _ in 0..32 {
                        let Some(packet) = frame(&mut stream) else {
                            break;
                        };
                        let Some(answer) = plan.answer(peer, &packet) else {
                            break;
                        };
                        if !plan.live.load(Acquire) || send(&mut stream, &answer).is_none() {
                            break;
                        }
                    }
                })
            }
        }
        if idle {
            thread::sleep(Duration::from_millis(10))
        }
    }
}

pub(super) fn activate(net: &Network, cfg: &Value) -> Checked<()> {
    let rows = ranges(net)?;
    let mut service = SERVICE.lock().unwrap_or_else(|e| e.into_inner());
    if rows.is_empty() || !crate::router::configured() {
        if let Some(old) = service.take() {
            old.current
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .live
                .store(false, Release);
            let _ = old.thread.join();
        }
        return Ok(());
    }
    let next = Arc::new(Plan::new(rows, net, cfg)?);
    if let Some(old) = service.as_ref() {
        let mut current = old.current.write().unwrap_or_else(|e| e.into_inner());
        current.live.store(false, Release);
        *current = next;
        return Ok(());
    }
    let bind = (crate::veth::current().ip.as_str(), DNS_PORT);
    let udp = UdpSocket::bind(bind).map_err(|_| "Не удалось открыть UDP 1055 для DNS клиентов")?;
    let tcp =
        TcpListener::bind(bind).map_err(|_| "Не удалось открыть TCP 1055 для DNS клиентов")?;
    udp.set_nonblocking(true)
        .and_then(|_| tcp.set_nonblocking(true))
        .map_err(|_| "Недоступен DNS клиентов")?;
    let current = Arc::new(RwLock::new(next));
    let state = current.clone();
    let thread = thread::Builder::new()
        .name("client-dns".into())
        .spawn(move || serve(state, udp, tcp))
        .map_err(|_| "Не удалось запустить DNS клиентов")?;
    *service = Some(Service { current, thread });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: &str, address: &str, route: &str) -> Value {
        json!({"id":id,"name":"device","address":address,"route":route,"enabled":true})
    }
    fn config() -> Value {
        json!({"dns":{"enhanced-mode":"fake-ip","nameserver":["https://1.1.1.1/dns-query#DIRECT"],
            "nameserver-policy":{"+.office.org":[format!("udp://{}:53", crate::veth::current().gateway)],"+.site.org":["9.9.9.9#DIRECT"]}},
            "hosts":{"db.site.org":"10.0.0.5"},"proxy-groups":[{"name":"CHANNEL-vpn"}]})
    }
    #[test]
    fn personal_dns_uses_its_own_loopback_not_the_shared_or_pinned_resolver() {
        let route = "SCENARIO:1111111111111111:DIRECT";
        let mut cfg = config();
        let net = super::super::read(&json!({"clients":[
            row("a","10.0.0.0/24",route),row("b","10.0.0.99","RULES"),
            row("c","10.0.0.120","CHANNEL-vpn")]})).unwrap();
        compile(&net,&mut cfg).unwrap();
        assert!(Plan::new(ranges(&net).unwrap(), &net, &cfg).is_err());
        cfg[crate::personal::DNS]=json!([{"name":crate::personal::branch(route),"relay":"127.77.0.7"}]);
        let p=Plan::new(ranges(&net).unwrap(),&net,&cfg).unwrap();
        assert_eq!(p.relays[route],Ipv4Addr::new(127,77,0,7));
        assert!(!p.ports.contains_key(route));
        assert_eq!(p.route("10.0.0.35:1234".parse().unwrap()),Some(route));
        assert_eq!(p.route("10.0.0.99:1234".parse().unwrap()),None);
        assert_eq!(p.route("10.0.0.120:1234".parse().unwrap()),Some("CHANNEL-vpn"));
        cfg[crate::personal::DNS][0]["relay"]="192.168.1.1".into();
        assert!(Plan::new(ranges(&net).unwrap(),&net,&cfg).is_err());
    }

    #[test]
    fn scoped_manual_rule_uses_a_separate_dns_relay_for_the_same_route() {
        let route="SCENARIO:1111111111111111:DIRECT";
        let data=json!({"clients":[row("net","10.0.0.0/24",route),row("pc","10.0.0.35",route)],
            "rules":[{"id":"x","name":"scope","members":["pc"],"enabled":true,
            "condition":{"kind":"DOMAIN","value":"test.example.org"},"target":"DIRECT"}]});
        let net=super::super::read(&data).unwrap();
        let mut cfg=config();
        let table=super::super::client_table(&data,"pc","1111111111111111").unwrap().unwrap();
        cfg[crate::personal::DNS]=json!([
            {"name":table,"relay":"127.77.0.1"},
            {"name":crate::personal::branch(route),"relay":"127.77.0.2"}
        ]);
        let plan=Plan::new(ranges(&net).unwrap(),&net,&cfg).unwrap();
        for (ip,last) in [("10.0.0.35:1234",1),("10.0.0.36:1234",2)] {
            let assignment=plan.route(ip.parse().unwrap()).unwrap();
            assert_eq!(plan.relays[assignment],Ipv4Addr::new(127,77,0,last));
        }
    }

    #[test]
    fn pinned_client_expands_scenario_serial_dns_inside_the_selected_channel() {
        let groups = json!([{"id":"a","name":"ordered","mode":"serial","route":"DIRECT",
            "zones":[],"addresses":["9.9.9.9","tcp://1.1.1.1"],"enabled":true,"fake_ip":null}]);
        let mut cfg = config();
        super::super::scenario_groups(&groups, &mut cfg, &json!([{"value":"DIRECT"}])).unwrap();
        let mut net = super::super::read(&json!({"clients":[
            row("a","10.0.0.35","CHANNEL-vpn"),row("b","10.0.0.36","DIRECT")]}))
        .unwrap();
        net.scenario_serial = dns::scenario_forwarders(&json!({"dns_groups":groups})).unwrap();
        compile(&net, &mut cfg).unwrap();
        let plan = Plan::new(ranges(&net).unwrap(), &net, &cfg).unwrap();
        let route = plan.route("10.0.0.35:53000".parse().unwrap()).unwrap();
        assert_eq!(route, "CHANNEL-vpn");
        let (port, scope) = plan.ports[route];
        assert_ne!(scope, plan.ports["DIRECT"].1);
        assert!(cfg["listeners"]
            .as_array()
            .unwrap()
            .iter()
            .any(|listener| listener["port"] == port && listener["proxy"] == "CHANNEL-vpn"));
        // Pinned DNS must send the real endpoints through SOCKS, never query
        // the direct loopback forwarder or use it as an external fallback.
        let Selection::Routed(servers) = plan.select("www.example.org", |_| None) else {
            panic!("expected routed DNS");
        };
        assert_eq!(servers.len(), 2);
        assert!(matches!(&servers[0], Endpoint::Udp(a) if a.to_string() == "9.9.9.9:53"));
        assert!(matches!(&servers[1], Endpoint::Tcp(a) if a.to_string() == "1.1.1.1:53"));
        let next = Plan::new(ranges(&net).unwrap(), &net, &cfg).unwrap();
        assert_ne!(next.ports[route].1, scope);
    }

    #[test]
    fn only_effective_forced_clients_share_a_route_listener() {
        let net = super::super::read(&json!({"clients":[
          row("a","10.0.0.0/24","CHANNEL-vpn"),row("b","10.0.0.5","BYPASS"),
          row("c","10.0.0.6","RULES"),row("d","10.0.0.7","REJECT"),
          row("e","10.0.0.8","DIRECT")]}))
        .unwrap();
        let mut cfg = config();
        compile(&net, &mut cfg).unwrap();
        assert_eq!(cfg["dns"], config()["dns"]);
        assert_eq!(cfg["listeners"].as_array().unwrap().len(), 2);
        for l in cfg["listeners"].as_array().unwrap() {
            assert_eq!(l["listen"], "127.0.0.1");
            assert_eq!(l["type"], "socks");
            assert_eq!(l["udp"], false);
        }
        let plan = Plan::new(ranges(&net).unwrap(), &net, &cfg).unwrap();
        let route = |s: &str| plan.route(s.parse().unwrap());
        for excluded in [
            "10.0.0.5:50500",
            "10.0.0.6:50501",
            "10.0.1.4:53",
            &format!("{}:53", crate::veth::current().gateway),
            "[::1]:3000",
            "9.9.9.9:5300",
        ] {
            assert_eq!(route(excluded), None);
        }
        assert_eq!(route("10.0.0.35:43000"), Some("CHANNEL-vpn"));
        assert_eq!(route("10.0.0.8:43000"), Some("DIRECT"));
        assert_ne!(plan.ports["DIRECT"], plan.ports["CHANNEL-vpn"]);
        assert!(
            plan.local("db.site.org") && plan.local("printer.office.org") && plan.local("nas.lan")
        );
        assert!(!plan.local("not-office.org"));
        assert!(!plan.local("www.site.org"));
        assert!(
            matches!(plan.domain_policy("www.site.org"), Selection::Routed([Endpoint::Udp(addr)]) if addr.ip()==Ipv4Addr::new(9,9,9,9))
        );
        assert!(matches!(
            plan.domain_policy("unrelated.org"),
            Selection::Routed([Endpoint::Doh(_)])
        ));
        let peer = "10.0.0.7:43512".parse().unwrap();
        let packet = probe::packet("example.org", "A");
        assert_eq!(plan.answer(peer, &packet).unwrap()[3] & 15, 5);
        assert!(plan.answer(peer, &packet[..12]).is_none());
        let mut invalid = packet;
        invalid[2] |= 128;
        assert!(plan.answer(peer, &invalid).is_none());
        plan.live.store(false, Release);
        assert_eq!(route("10.0.0.35:43000"), None);
    }
    #[test]
    fn no_listener_without_forced_dns_no_collision_or_self_forward() {
        let net = super::super::read(
            &json!({"clients":[row("a","10.0.0.8","RULES"),row("b","10.0.0.9","BYPASS")]}),
        )
        .unwrap();
        let mut cfg = config();
        compile(&net, &mut cfg).unwrap();
        assert_eq!(cfg, config());
        let forced =
            super::super::read(&json!({"clients":[row("d","10.0.0.8","DIRECT")]})).unwrap();
        cfg["listeners"] = json!([{"name":"existing","port":"24000"}]);
        assert!(compile(&forced, &mut cfg).is_err());
        assert_eq!(cfg["listeners"].as_array().unwrap().len(), 1);
        for raw in [
            "127.0.0.1:1055",
            &format!("{}:{DNS_PORT}#DIRECT", crate::veth::current().ip),
            "udp://127.0.0.1:11500#DIRECT",
        ] {
            assert!(upstream(raw, &[]).is_empty());
        }
    }

    fn policy_plan(policies: Value) -> Plan {
        let net =
            super::super::read(&json!({"clients":[row("a","10.0.0.35","CHANNEL-vpn")]})).unwrap();
        let mut cfg = config();
        cfg["dns"]["nameserver-policy"] = policies;
        compile(&net, &mut cfg).unwrap();
        Plan::new(ranges(&net).unwrap(), &net, &cfg).unwrap()
    }

    #[test]
    fn client_aaaa_follows_both_ipv6_switches_before_dns_or_policy_lookup() {
        let net = super::super::read(&json!({"clients":[
            row("vpn","10.0.0.35","CHANNEL-vpn"), row("deny","10.0.0.36","REJECT")
        ]})).unwrap();
        let peer = "10.0.0.35:50222".parse().unwrap();
        let denied = "10.0.0.36:50222".parse().unwrap();
        let mut cfg = config();
        cfg["dns"]["nameserver-policy"] = json!({"rule-set:stop":["rcode://name_error"]});
        compile(&net, &mut cfg).unwrap();
        let mut packet = probe::packet("ExaMple.org", "AAAA");
        let end = packet.len();
        packet[11] = 1;
        packet.extend([0, 0, 41, 4, 208, 0, 0, 128, 0, 0, 0]);
        for (global, dns) in [(true, false), (false, true), (false, false), (true, true)] {
            cfg["ipv6"] = global.into();
            cfg["dns"]["ipv6"] = dns.into();
            let plan = Plan::new(ranges(&net).unwrap(), &net, &cfg).unwrap();
            // A deterministic terminal policy proves that enabled AAAA and
            // ordinary A questions take the regular resolver path.
            let stop = |_: &str| Some("rule-set:stop".to_owned());
            let a = probe::packet("example.org", "A");
            assert_eq!(plan.answer_with(peer, &a, stop).unwrap()[3] & 15, 3);
            assert_eq!(plan.answer_with(denied, &packet, stop).unwrap()[3] & 15, 5);
            if !global || !dns {
                let mut cached = probe::empty_reply(&packet[..end], 0);
                cached[7] = 1;
                cached.extend([192, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
                cached.extend("2001:db8::42".parse::<std::net::Ipv6Addr>().unwrap().octets());
                probe::cached(plan.ports["CHANNEL-vpn"].1, &packet, || Some(cached)).unwrap();
            }
            let reply = plan.answer_with(peer, &packet, |name| {
                assert!(global && dns, "disabled AAAA reached policy lookup");
                stop(name)
            }).unwrap();
            assert_eq!(reply[..2], packet[..2]);
            assert_eq!(reply[2], 0x81);
            assert_eq!(reply[3], if global && dns { 0x83 } else { 0x80 });
            assert_eq!(reply[4..12], [0, 1, 0, 0, 0, 0, 0, 0]);
            assert_eq!(reply[12..], packet[12..end]);
        }
    }

    #[test]
    fn client_nxdomain_is_terminal_for_domains_suffixes_and_named_policies() {
        let net = super::super::read(&json!({
            "clients":[row("vpn","10.0.0.35","CHANNEL-vpn")],
            "domains":{"answers":{"blocked.example.org":"NODOMAIN"}}
        })).unwrap();
        let mut cfg = config();
        cfg["rules"] = json!(["MATCH,DIRECT"]);
        cfg["dns"]["fake-ip-filter-mode"] = "rule".into();
        cfg["dns"]["fake-ip-filter"] = json!(["MATCH,fake-ip"]);
        cfg["dns"]["nameserver-policy"] = json!({
            "exact.example.org":"rcode://name_error",
            "rule-set:deny":["rcode://name_error"],
            "geosite:stop":["rcode://name_error#DIRECT","9.9.9.9"],
            "+.bad.example.org":["unsupported://invalid"]
        });
        super::super::domain::apply(net.domains.as_ref().unwrap(), &mut cfg, false, &mut Value::Null).unwrap();
        compile(&net, &mut cfg).unwrap();
        let plan = Plan::new(ranges(&net).unwrap(), &net, &cfg).unwrap();
        let peer = "10.0.0.35:50222".parse().unwrap();
        for (name, policy) in [
            ("exact.example.org", ""),
            ("blocked.example.org", ""),
            ("cdn.blocked.example.org", ""),
            ("ads.example.org", "rule-set:deny"),
            ("tracker.example.org", "geosite:stop"),
        ] {
            let lookup = |_: &str| Some(policy.to_owned());
            assert!(matches!(plan.select(name, lookup), Selection::NameError));
            let packet = probe::packet(name, "A");
            let reply = plan.answer_with(peer, &packet, lookup).unwrap();
            assert_eq!(reply[3] & 15, 3, "{name}");
            assert_eq!(reply[6..12], [0; 6]);
            assert_eq!(reply[12..], packet[12..]);
        }
        assert!(matches!(plan.domain_policy("sub.exact.example.org"), Selection::Routed([Endpoint::Doh(_)])));
        let bad = probe::packet("bad.example.org", "A");
        assert_eq!(plan.answer_with(peer, &bad, |_| Some(String::new())).unwrap()[3] & 15, 2);
    }

    #[test]
    fn named_policy_match_routes_preserve_case_and_local_authority() {
        let plan = policy_plan(json!({
            "GeoSite:video,chat":["8.8.8.8#DIRECT"],
            "rule-set:VPN-A,VPN-B":["tcp://1.0.0.1:53#SELECTOR"],
            "rule-set:LAN":format!("udp://{}:53", crate::veth::current().gateway),
            "rule-set:VPN-B":"4.4.4.4",
            "site.org.,+.example.org.":"9.9.9.9",
            "+.branch.lan.":crate::veth::current().gateway,
        }));
        let choose = |key: &str| plan.select("www.example.org", |_| Some(key.to_owned()));
        for key in ["geosite:video", "geosite:CHAT"] {
            assert!(
                matches!(choose(key), Selection::Routed([Endpoint::Udp(addr)]) if addr.ip()==Ipv4Addr::new(8,8,8,8))
            );
        }
        for key in ["rule-set:VPN-A", "rule-set:VPN-B"] {
            assert!(
                matches!(choose(key), Selection::Routed([Endpoint::Tcp(addr)]) if addr.ip()==Ipv4Addr::new(1,0,0,1))
            );
        }
        assert!(matches!(choose("rule-set:LAN"), Selection::Shared));
        assert!(
            matches!(choose(""), Selection::Routed([Endpoint::Udp(addr)]) if addr.ip()==Ipv4Addr::new(9,9,9,9))
        );
        assert!(
            matches!(plan.select("site.org",|_|Some(String::new())),Selection::Routed([Endpoint::Udp(addr)]) if addr.ip()==Ipv4Addr::new(9,9,9,9))
        );
        assert!(matches!(
            plan.select("unknown.com", |_| Some(String::new())),
            Selection::Routed([Endpoint::Doh(_)])
        ));
        assert!(plan.local("client.branch.lan"));
        for key in ["rule-set:vpn-a", "rule-set:missing", "http://other", " "] {
            assert!(matches!(choose(key), Selection::Unavailable));
        }
        let plain = policy_plan(json!({"plain.org":"9.9.9.9"}));
        assert!(matches!(
            plain.select("plain.org", |_| panic!("unexpected IPC")),
            Selection::Routed([Endpoint::Udp(_)])
        ));
    }

    #[test]
    fn missing_ipc_or_unknown_policy_returns_servfail() {
        let plan = policy_plan(json!({"rule-set:server":["9.9.9.9"]}));
        let peer = "10.0.0.35:50222".parse().unwrap();
        let packet = probe::packet("ExaMple.org", "A");
        for policy in [None, Some("rule-set:stale".into())] {
            let response = plan
                .answer_with(peer, &packet, |name| {
                    assert_eq!(name, "example.org");
                    policy
                })
                .unwrap();
            assert_eq!(response[3] & 15, 2);
            assert_eq!(response[..2], packet[..2]);
        }
        let unknown = "10.0.0.36:44231".parse().unwrap();
        assert!(plan
            .answer_with(unknown, &packet, |_| panic!("unexpected IPC"))
            .is_none());
    }

    #[test]
    fn loopback_api_distinguishes_empty_policy_from_failure() {
        use std::io::{BufRead, BufReader};
        let sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/connections/uvpnc-match",
            sock.local_addr().unwrap()
        );
        let worker = thread::spawn(move || {
            for (status, body) in [
                (200, r#"{"policy":"rule-set:VPN"}"#),
                (200, r#"{"policy":""}"#),
                (200, r#"{"error":"unavailable"}"#),
                (500, r#"{"policy":""}"#),
            ] {
                let (stream, _) = sock.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut stream = BufReader::new(stream);
                let mut start = String::new();
                stream.read_line(&mut start).unwrap();
                assert!(start.starts_with("POST /connections/uvpnc-match HTTP/"));
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    assert!(stream.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse::<usize>().unwrap()
                    }
                }
                let mut data = vec![0; size];
                stream.read_exact(&mut data).unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&data).unwrap(),
                    json!({"domain":"example.com"})
                );
                write!(stream.get_mut(),"HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        for expected in [Some("rule-set:VPN"), Some(""), None, None] {
            assert_eq!(match_policy(&url, "example.com").as_deref(), expected);
        }
        worker.join().unwrap();
    }
    #[test]
    fn dns_goes_to_requested_server_through_socks() {
        let sock = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = sock.local_addr().unwrap().port();
        let worker = thread::spawn(move || {
            let (mut stream, _) = sock.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut hello = [0; 3];
            stream.read_exact(&mut hello).unwrap();
            assert_eq!(hello, [5, 1, 0]);
            stream.write_all(&[5, 0]).unwrap();
            let mut req = [0; 10];
            stream.read_exact(&mut req).unwrap();
            assert_eq!(req, [5, 1, 0, 1, 9, 9, 9, 9, 0, 53]);
            stream
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 53])
                .unwrap();
            let mut answer = frame(&mut stream).unwrap();
            answer[2] |= 128;
            send(&mut stream, &answer).unwrap();
        });
        let mut packet = probe::packet("example.org", "A");
        let answer = exchange(
            port,
            &Endpoint::parse("9.9.9.9").unwrap(),
            &packet,
            Instant::now() + Duration::from_secs(2),
        )
        .unwrap();
        packet[2] |= 128;
        assert_eq!(answer, packet);
        worker.join().unwrap();
    }
}
