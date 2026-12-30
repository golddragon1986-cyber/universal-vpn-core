//! Fixed diagnostic operations and optional loopback-only sequential DNS.
//! Only enabled multi-server serial groups start a listener, after commit.
use super::{dns::Endpoint, *};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream, UdpSocket};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex, OnceLock, RwLock,
};
use std::thread;
use std::time::{Duration, Instant};

#[path = "cache.rs"]
mod cache;
pub(super) fn new_scope() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(super) fn cached(
    scope: usize,
    request: &[u8],
    resolve: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    cache::through(scope, request, resolve)
}

pub(super) fn stats() -> Value {
    cache::stats()
}

pub(super) fn flush() -> Checked<Value> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .into();
    let res = agent
        .post("http://127.0.0.1:9090/cache/dns/flush")
        .send_empty()
        .map_err(|_| "Не удалось очистить кеш DNS")?;
    if !res.status().is_success() {
        return Err("Ядро не подтвердило очистку кеша");
    }
    cache::clear();
    Ok(json!({"ok":true,"cleared":true}))
}

fn respond(endpoint: &Endpoint, packet: &[u8], timeout: Duration) -> Option<Vec<u8>> {
    match endpoint {
        Endpoint::Udp(socket) => {
            let s = UdpSocket::bind(if socket.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }).ok()?;
            s.connect(socket).ok()?;
            s.set_read_timeout(Some(timeout)).ok()?;
            s.send(packet).ok()?;
            let mut answer = vec![0; 4096];
            let n = s.recv(&mut answer).ok()?;
            answer.truncate(n);
            if answer.get(2).is_some_and(|v| v & 2 != 0) {
                return respond(&Endpoint::Tcp(*socket), packet, timeout);
            }
            Some(answer)
        }
        Endpoint::Tcp(socket) => {
            let mut s = TcpStream::connect_timeout(socket, timeout).ok()?;
            s.set_read_timeout(Some(timeout)).ok()?;
            s.set_write_timeout(Some(timeout)).ok()?;
            s.write_all(&(packet.len() as u16).to_be_bytes()).ok()?;
            s.write_all(packet).ok()?;
            let mut len = [0u8; 2];
            s.read_exact(&mut len).ok()?;
            let len = u16::from_be_bytes(len) as usize;
            if len > 4096 {
                return None;
            }
            let mut reply = vec![0; len];
            s.read_exact(&mut reply).ok()?;
            Some(reply)
        }
        Endpoint::Doh(url) => {
            use ureq::unversioned::transport::DefaultConnector;
            static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
            let agent = AGENT.get_or_init(|| {
                let cfg = ureq::Agent::config_builder()
                    .proxy(None)
                    .https_only(true)
                    .max_redirects(0)
                    .timeout_global(Some(Duration::from_secs(2)))
                    .build();
                ureq::Agent::with_parts(cfg, DefaultConnector::default(), crate::fetch::External)
            });
            let mut query = packet.to_vec();
            query[..2].fill(0);
            let mut reply = agent
                .post(url)
                .config()
                .timeout_global(Some(timeout))
                .build()
                .header("Content-Type", "application/dns-message")
                .header("Accept", "application/dns-message")
                .send(query.as_slice())
                .ok()?;
            if reply.status().as_u16() != 200 {
                return None;
            }
            let mut bytes = reply
                .body_mut()
                .with_config()
                .limit(4096)
                .read_to_vec()
                .ok()?;
            bytes.get_mut(..2)?.copy_from_slice(&packet[..2]);
            Some(bytes)
        }
        Endpoint::Tls(_) | Endpoint::Quic(_) | Endpoint::H3(_) => None,
    }
}
fn number(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?) as usize)
}
fn skip_name(data: &[u8], mut at: usize, ptr: bool) -> Option<usize> {
    let origin = at;
    loop {
        let n = *data.get(at)? as usize;
        at += 1;
        if n == 0 {
            return Some(at);
        }
        if ptr && n >= 192 {
            let jump = ((n & 0x3f) << 8) | (*data.get(at)? as usize);
            if jump < 12 || jump >= origin {
                return None;
            }
            return Some(at + 1);
        }
        if n > 63 || at + n - origin > 254 {
            return None;
        }
        at += n;
    }
}
pub(super) fn question(packet: &[u8]) -> Option<usize> {
    if number(packet, 4)? != 1 {
        return None;
    }
    let end = skip_name(packet, 12, false)?;
    if number(packet, end + 2)? != 1 {
        return None;
    }
    Some(end + 4)
}

// Keep the transaction ID and validated question only. Echo RD and CD but
// never advertise records or copy a request's additional section (EDNS).
pub(super) fn empty_reply(question: &[u8], rcode: u8) -> Vec<u8> {
    let mut reply = question.to_vec();
    reply[2] = 0x80 | (reply[2] & 1);
    reply[3] = 0x80 | (reply[3] & 0x10) | rcode;
    reply[6..12].fill(0);
    reply
}

pub(super) fn deliver(packet: &[u8], servers: &[Endpoint]) -> Option<Vec<u8>> {
    let end = question(packet)?;
    if packet[2] & 0xf8 != 0 {
        return None;
    }
    let until = Instant::now() + Duration::from_secs(4);
    for (i, server) in servers.iter().enumerate() {
        let left = until.saturating_duration_since(Instant::now());
        // Reserve time for the rest of the list, as in dns_forwarder.py.
        let budget = (left / (servers.len() - i) as u32).min(Duration::from_millis(1250));
        if budget.is_zero() {
            break;
        }
        let Some(reply) = respond(server, packet, budget) else {
            continue;
        };
        if reply.len() >= end
            && reply[..2] == packet[..2]
            && reply[2] & 0x80 != 0
            && matches!(reply[3] & 15, 0 | 3)
            && number(&reply, 4) == Some(1)
            && reply[12..end].eq_ignore_ascii_case(&packet[12..end])
        {
            return Some(reply);
        }
    }
    Some(empty_reply(&packet[..end], 2))
}

struct Group {
    scope: usize,
    servers: Vec<Endpoint>,
}
type Pool = Arc<RwLock<Arc<Group>>>;
struct Forwarder {
    port: u16,
    pool: Pool,
    done: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}
impl Drop for Forwarder {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Ok(s) = UdpSocket::bind("127.0.0.1:0") {
            let _ = s.send_to(&[0], (Ipv4Addr::LOCALHOST, self.port));
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
fn listener(port: u16) -> Checked<Forwarder> {
    let socket = Arc::new(
        UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| "Служебный DNS-порт занят")?,
    );
    socket
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| "Невозможно настроить DNS")?;
    let pool: Pool = Arc::new(RwLock::new(Arc::new(Group {
        scope: 0,
        servers: vec![],
    })));
    let servers = pool.clone();
    let done = Arc::new(AtomicBool::new(false));
    let stop = done.clone();
    let handle = thread::Builder::new()
        .name("dns-serial".into())
        .stack_size(128 * 1024)
        .spawn(move || {
            static BUSY: AtomicUsize = AtomicUsize::new(0);
            let mut buf = [0u8; 4096];
            while !stop.load(Ordering::Acquire) {
                let Ok((n, peer)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                if n < 12 || !peer.ip().is_loopback() || BUSY.fetch_add(1, Ordering::Relaxed) >= 16
                {
                    if n >= 12 && peer.ip().is_loopback() {
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                    }
                    continue;
                }
                let packet = buf[..n].to_vec();
                let jobs = Arc::clone(&servers.read().unwrap_or_else(|e| e.into_inner()));
                let current = Arc::clone(&servers);
                let stopped = Arc::clone(&stop);
                let sender = Arc::downgrade(&socket);
                if thread::Builder::new()
                    .name("dns-request".into())
                    .stack_size(512 * 1024)
                    .spawn(move || {
                        if let Some(answer) =
                            cache::through(jobs.scope, &packet, || deliver(&packet, &jobs.servers))
                        {
                            // The same port can be reused by the next scenario.
                            // Drop replies that completed after a pool replacement.
                            let active = current.read().unwrap_or_else(|e| e.into_inner());
                            if active.scope == jobs.scope && !stopped.load(Ordering::Acquire) {
                                if let Some(socket) = sender.upgrade() {
                                    let _ = socket.send_to(&answer, peer);
                                }
                            }
                        }
                        BUSY.fetch_sub(1, Ordering::Relaxed);
                    })
                    .is_err()
                {
                    BUSY.fetch_sub(1, Ordering::Relaxed);
                }
            }
        })
        .map_err(|_| "Невозможно запустить DNS")?;
    Ok(Forwarder {
        port,
        pool,
        done,
        handle: Some(handle),
    })
}

pub(super) fn activate(net: &Network) -> Checked<()> {
    static ACTIVE: Mutex<Vec<Forwarder>> = Mutex::new(Vec::new());
    let desired = dns::forwarders(net)?;
    let mut current = ACTIVE.lock().map_err(|_| "Нет доступа к службе DNS")?;
    let mut additional = Vec::new();
    for (port, _) in &desired {
        if !current.iter().any(|f| f.port == *port) {
            additional.push(listener(*port)?);
        }
    }
    current.extend(additional);
    current.retain(|f| desired.iter().any(|(port, _)| *port == f.port));
    cache::clear();
    for (port, endpoints) in desired {
        if let Some(f) = current.iter().find(|f| f.port == port) {
            *f.pool.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(Group {
                scope: new_scope(),
                servers: endpoints,
            });
        }
    }
    Ok(())
}

pub(super) fn packet(name: &str, kind: &str) -> Vec<u8> {
    let mut p = vec![0x75, 0x76, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.split('.') {
        p.push(label.len() as u8);
        p.extend(label.as_bytes());
    }
    p.extend_from_slice(&[0, 0, if kind == "A" { 1 } else { 28 }, 0, 1]);
    p
}
fn addresses(data: &[u8]) -> Option<Vec<IpAddr>> {
    let mut pos = question(data)?;
    let mut result = Vec::new();
    for _ in 0..number(data, 6)?.min(128) {
        pos = skip_name(data, pos, true)?;
        let kind = number(data, pos)?;
        let size = number(data, pos + 8)?;
        pos += 10;
        let part = data.get(pos..pos + size)?;
        match (kind, size) {
            (1, 4) => result.push(Ipv4Addr::from(<[u8; 4]>::try_from(part).ok()?).into()),
            (28, 16) => result.push(Ipv6Addr::from(<[u8; 16]>::try_from(part).ok()?).into()),
            _ => {}
        }
        pos += size;
    }
    Some(result)
}

// Probe the proposed fallback directly. A cached core answer, SERVFAIL,
// or a synthetic address cannot demonstrate usable DNS during an outage.
fn real_answer(reply: &[u8]) -> bool {
    if !reply.get(2).is_some_and(|b| b & 0x82 == 0x80)
        || !reply.get(3).is_some_and(|b| b & 15 == 0)
    {
        return false;
    }
    addresses(reply).is_some_and(|records| {
        !records.is_empty() && records.iter().all(|ip| match ip {
            IpAddr::V4(addr) => !matches!(addr.octets(), [0 | 127 | 224..=255, ..]
                | [169, 254, ..] | [198, 18 | 19, ..]),
            _ => false,
        })
    })
}

pub(crate) fn guard_dns_test(server: Ipv4Addr) -> Checked<()> {
    let endpoint = Endpoint::Udp(std::net::SocketAddr::from((server, 53)));
    if deliver(&packet("example.org", "A"), &[endpoint]).as_deref().is_some_and(real_answer) {
        Ok(())
    } else {
        Err("Резервный DNS не вернул реальный IPv4 для example.org")
    }
}

pub(super) fn lookup(args: &Value, net: &Network) -> Checked<Value> {
    let name = args["domain"]
        .as_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let kind = args["type"].as_str().unwrap_or("A");
    if !dns::domain(&name) || !matches!(kind, "A" | "AAAA") {
        return Err("Проверьте доменное имя и тип записи");
    }
    let start = Instant::now();
    let (answers, status): (Vec<IpAddr>, i64) = match args["server"].as_str().unwrap_or("core") {
        "client" if args["client"].is_string() => {
            let answer = super::client_dns::probe_client(net,args["client"].as_str().unwrap(),&packet(&name,kind))?;
            (addresses(&answer).ok_or("Некорректный ответ DNS")?, i64::from(answer[3] & 15))
        }
        "core" => {
            let answer = crate::native::query(&format!("/dns/query?name={name}&type={kind}"))?;
            let values = answer["Answer"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| r["data"].as_str()?.parse().ok())
                .take(128)
                .collect();
            (values, answer["Status"].as_i64().unwrap_or(0))
        }
        key => {
            let servers = match key {
                "router" => vec![Endpoint::Udp(
                    format!("{}:53", crate::veth::current().gateway)
                        .parse()
                        .map_err(|_| "Неверный адрес шлюза RouterOS")?,
                )],
                "listener" => vec![Endpoint::Udp("127.0.0.1:53".parse().unwrap())],
                _ => {
                    let group = net
                        .groups
                        .iter()
                        .find(|g| g.id == key && g.route == "DIRECT")
                        .ok_or("Недоступная DNS-группа")?;
                    let index = args["index"].as_u64().unwrap_or_default() as usize;
                    let dest =
                        Endpoint::parse(group.addresses.get(index).ok_or("Не выбран DNS-сервер")?)?;
                    if matches!(dest, Endpoint::Tls(_) | Endpoint::Quic(_) | Endpoint::H3(_)) {
                        return Err("Для DoT, DoQ и HTTP/3 выберите проверку через ядро");
                    }
                    vec![dest]
                }
            };
            let answer = deliver(&packet(&name, kind), &servers).ok_or("Нет ответа DNS")?;
            (
                addresses(&answer).ok_or("Некорректный ответ DNS")?,
                i64::from(answer[3] & 15),
            )
        }
    };
    let fake = answers
        .iter()
        .any(|ip| matches!(ip,IpAddr::V4(v) if v.octets()[..2]==[198,18]));
    Ok(
        json!({"ok":true,"answers":answers,"status":status,"fake_ip":fake,"ms":start.elapsed().as_millis()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_dns_records_and_reject_truncated_input() {
        let mut reply = packet("example.org", "A");
        reply[2] = 0x81;
        reply[7] = 1;
        reply.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 18, 1, 5]);
        assert_eq!(addresses(&reply).unwrap()[0].to_string(), "198.18.1.5");
        for i in 0..reply.len() {
            assert!(addresses(&reply[..i]).is_none());
        }
    }
    #[test]
    fn fallback_needs_a_complete_real_answer() {
        let mut reply = empty_reply(&packet("example.org", "A"), 0);
        assert!(!real_answer(&reply));
        reply[7] = 1;
        reply.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 19, 1, 5]);
        assert!(!real_answer(&reply));
        let end = reply.len();
        reply[end - 4] = 93;
        assert!(real_answer(&reply));
        assert!(!real_answer(&reply[..end - 1]));
        reply[3] |= 2;
        assert!(!real_answer(&reply));
    }
    #[test]
    fn empty_pool_returns_servfail() {
        let reply = deliver(&packet("example.org", "AAAA"), &[]).unwrap();
        assert_eq!(reply[3] & 15, 2);
        assert!(deliver(&reply, &[]).is_none());
    }
    #[test]
    fn loopback_falls_back_from_servfail() {
        let a = UdpSocket::bind("127.0.0.1:0").unwrap();
        let b = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = |s: &UdpSocket| Endpoint::Udp(s.local_addr().unwrap());
        let endpoints = [addr(&a), addr(&b)];
        let worker = thread::spawn(move || {
            for (socket, code) in [(a, 2), (b, 3)] {
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut buf = [0; 512];
                let (n, peer) = socket.recv_from(&mut buf).unwrap();
                buf[2] |= 128;
                buf[3] = 0x80 | code;
                socket.send_to(&buf[..n], peer).unwrap();
            }
        });
        let result = deliver(&packet("example.org", "A"), &endpoints).unwrap();
        worker.join().unwrap();
        assert_eq!(result[3] & 15, 3);
    }
}
