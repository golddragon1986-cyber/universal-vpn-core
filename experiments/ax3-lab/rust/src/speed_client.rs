//! Browser TLS records for a single fixed Cloudflare destination.
//! No caller-supplied host, destination port, user credentials or external proxy.
use super::*;
use sha2::{Digest, Sha256};
use std::net::IpAddr;

const HOST: &str = "speed.cloudflare.com";
const MAX_TIME: Duration = Duration::from_secs(60);
// Encrypted wire bytes include handshakes, headers and TLS records.
// The UI enforces the exact 3:2 split on the measured plaintext payload.
fn wire_budget(mib: u64, shares: u64) -> u64 {
    if mib == 0 {
        return u64::MAX;
    }
    let bytes = mib * 1048576 * shares / 5;
    bytes + bytes / 8 + 1048576
}
pub(crate) const BODY_LIMIT: u64 = 2 * 1024 * 1024;
const BAD: &str = "Недопустимый запрос замера";
const LOST: &str = "Сеанс измерения завершён";
const PROOF: &str = "Mihomo не подтвердил канал теста";
const BUSY: &str = "Другой замер уже выполняется";
const NET: &str = "Нет соединения с Cloudflare через этот канал";

static LINK: Mutex<Option<Arc<Link>>> = Mutex::new(None);
// The same selector is also used by the legacy test. Its lock serializes
// acquisition, but is never held while streaming or waiting for the browser.
pub(super) static BUSY_CLIENT: AtomicBool = AtomicBool::new(false);
struct Lease(bool);
impl Lease {
    fn take() -> Checked<Self> {
        let legacy = session();
        if legacy.cancel.is_some() || BUSY_CLIENT.swap(true, Ordering::AcqRel) {
            return Err(BUSY);
        }
        Ok(Self(false))
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(link) = lock(&LINK).take() {
            let _ = link.socket.shutdown(Shutdown::Both);
        }
        if self.0 {
            let _ = select_channel("REJECT");
        }
        BUSY_CLIENT.store(false, Ordering::Release)
    }
}
struct Link {
    id: [u8; 32],
    socket: TcpStream,
    deadline: Option<Instant>,
    receive_limit: u64,
    send_limit: u64,
    at: Active,
    route: Route,
    sending: Mutex<u64>,
    proof: OnceLock<Value>,
}
fn identity(peer: IpAddr, cookie: &[u8], nonce: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(peer.to_string())
        .chain_update([0])
        .chain_update(cookie)
        .chain_update(nonce)
        .finalize()
        .into()
}
fn verify_path(active: &Value, route: &Route, source: u16) -> Checked<Value> {
    let listener = INPUTS
        .iter()
        .chain(std::iter::once(&CHANNEL_INPUT))
        .find(|r| r.port == route.port)
        .ok_or(PROOF)?
        .listener;
    let row = active["connections"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| {
            let m = &r["metadata"];
            m["inboundName"] == listener
                && m["host"] == HOST
                && (m["sourcePort"] == source
                    || m["sourcePort"].as_str().and_then(|v| v.parse().ok()) == Some(source))
        })
        .ok_or(PROOF)?;
    let hops = row["chains"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or(PROOF)?;
    if (route.key.starts_with("CHANNEL-") || route.key == "DIRECT")
        && !hops.iter().any(|v| v == &route.key)
    {
        return Err(PROOF);
    }
    Ok(json!({"ok":true,"route":route.key,"chains":hops,"rule":row["rule"]}))
}

fn initial_record(data: &[u8]) -> Checked<(&[u8], Value)> {
    if data.len() < 3 {
        return Err(BAD);
    }
    let n = usize::from(u16::from_be_bytes([data[0], data[1]]));
    if n > 1024 || n + 2 >= data.len() {
        return Err(BAD);
    }
    let control = serde_json::from_slice(&data[2..2 + n]).map_err(|_| BAD)?;
    let hello = &data[2 + n..];
    // Accept only a complete TLS ClientHello for the dedicated endpoint.
    let mut parser = rustls::server::Acceptor::default();
    let mut reader = hello;
    while !reader.is_empty() {
        if parser.read_tls(&mut reader).map_err(|_| BAD)? == 0 {
            return Err(BAD);
        }
    }
    let accepted = parser.accept().map_err(|_| BAD)?.ok_or(BAD)?;
    if accepted.client_hello().server_name() != Some(HOST) {
        return Err(BAD);
    }
    Ok((hello, control))
}

fn open(id: [u8; 32], data: &[u8]) -> Checked<(Lease, Arc<Link>)> {
    let (hello, req) = initial_record(data)?;
    let limits = match req.get("limits") {
        Some(v) => Limits::parse(v)?,
        None => Limits {
            seconds: 10,
            mib: 40,
        },
    };
    let mut guard = Lease::take()?;
    let base = crate::native::read(crate::native::ACTIVE)?;
    crate::native::current_revision(&base, &req)?;
    let at = active()?;
    if base["generation"] != at.generation {
        return Err(CHANGED);
    }
    let name = req["route"].as_str().ok_or(BAD)?;
    if matches!(name, "channels" | "all" | "basic") {
        return Err(BAD);
    }
    let route = plan(&at, &base["view"], name)?.pop().ok_or(BAD)?;
    drop(base);
    if route.port == CHANNEL_INPUT.port {
        guard.0 = true;
        select_channel(&route.key)?;
    }
    let mut socket = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, route.port).into(), CONNECT)
        .map_err(|_| UNAVAILABLE)?;
    socket.set_nodelay(true).map_err(|_| NET)?;
    socket.set_write_timeout(Some(CONNECT)).map_err(|_| NET)?;
    socket.set_read_timeout(Some(CONNECT)).map_err(|_| NET)?;
    socks_host(&mut socket, HOST).map_err(|_| NET)?;
    socket.write_all(hello).map_err(|_| NET)?;
    socket
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| NET)?;
    let link = Arc::new(Link {
        id,
        socket,
        deadline: (limits.seconds != 0).then(|| Instant::now() + MAX_TIME),
        receive_limit: wire_budget(limits.mib, 3),
        send_limit: wire_budget(limits.mib, 2),
        at,
        route,
        sending: Mutex::new(0),
        proof: OnceLock::new(),
    });
    *lock(&LINK) = Some(link.clone());
    Ok((guard, link))
}
fn stream(w: &mut impl Write, link: &Link, authorized: impl Fn() -> bool) -> io::Result<()> {
    write!(w,"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n")?;
    w.flush()?;
    let mut sock = &link.socket;
    let mut buf = [0; 32768];
    let mut remaining = link.receive_limit;
    let mut checked = Instant::now();
    let mut last = checked;
    while remaining > 0
        && link.deadline.is_none_or(|v| Instant::now() < v)
        && last.elapsed() < Duration::from_secs(12)
    {
        if checked.elapsed() >= Duration::from_secs(1) {
            if !authorized() || active().as_ref() != Ok(&link.at) {
                break;
            }
            checked = Instant::now();
        }
        let max = remaining.min(buf.len() as u64) as usize;
        match sock.read(&mut buf[..max]) {
            Ok(0) => break,
            Ok(n) => {
                w.write_all(&buf[..n])?;
                remaining -= n as u64;
                last = Instant::now();
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                continue
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
fn push(id: [u8; 32], op: &str, r: &mut impl Read, length: u64) -> Checked<Value> {
    let link = lock(&LINK)
        .as_ref()
        .filter(|l| l.id == id)
        .cloned()
        .ok_or(LOST)?;
    if op == "close" {
        let _ = link.socket.shutdown(Shutdown::Both);
        for _ in 0..50 {
            if !BUSY_CLIENT.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        return Ok(json!({"ok":true}));
    }
    if link.deadline.is_some_and(|v| Instant::now() >= v) {
        return Err(LOST);
    }
    if op == "path" {
        if active()? != link.at {
            return Err(CHANGED);
        }
        if let Some(path) = link.proof.get() {
            return Ok(path.clone());
        }
        let source = link.socket.local_addr().map_err(|_| NET)?.port();
        let reply = verify_path(&crate::native::query("/connections")?, &link.route, source)?;
        let _ = link.proof.set(reply.clone());
        return Ok(reply);
    }
    if op != "send" || length == 0 {
        return Err(BAD);
    }
    let mut total = link.sending.try_lock().map_err(|_| BAD)?;
    if *total + length > link.send_limit {
        return Err(BAD);
    }
    *total += length;
    let mut remaining = length;
    let mut buf = [0u8; 32768];
    let mut sock = &link.socket;
    while remaining > 0 {
        if link.deadline.is_some_and(|v| Instant::now() >= v) {
            return Err(LOST);
        }
        let n = buf.len().min(remaining as usize);
        r.read_exact(&mut buf[..n]).map_err(|_| LOST)?;
        sock.write_all(&buf[..n]).map_err(|_| NET)?;
        remaining -= n as u64;
    }
    Ok(json!({"ok":true}))
}
pub(crate) fn serve(
    w: &mut impl Write,
    r: &mut impl Read,
    op: &str,
    peer: IpAddr,
    cookie: &[u8],
    length: u64,
    authorized: impl Fn() -> bool,
) -> io::Result<()> {
    let mut nonce = [0u8; 16];
    if !(16..=BODY_LIMIT).contains(&length) || !authorized() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    r.read_exact(&mut nonce)?;
    let id = identity(peer, cookie, &nonce);
    let bytes = length - 16;
    let result = if op == "open" && bytes <= 16384 {
        let mut data = vec![0; bytes as usize];
        r.read_exact(&mut data)?;
        match open(id, &data) {
            Ok((_guard, link)) => return stream(w, &link, authorized),
            Err(e) => Err(e),
        }
    } else {
        push(id, op, r, bytes)
    };
    match result {
        Ok(v) => crate::panel::send_json(w, "200 OK", v),
        Err(e) => crate::panel::send_json(w, "400 Bad Request", json!({"ok":false,"message":e})),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_route_proof_uses_socket_destination_and_selected_channel() {
        let route = Route {
            key: "CHANNEL-one".into(),
            port: 19075,
            label: None,
        };
        let snapshot = json!({"connections":[{"metadata":{"host":HOST,"sourcePort":"1234","inboundName":"lab-speed-channel"},"chains":["node","CHANNEL-one",TEST_GROUP],"rule":"Match"}]});
        assert!(verify_path(&snapshot, &route, 1234).is_ok());
        assert!(verify_path(&snapshot, &route, 4321).is_err());
        let other = Route {
            key: "CHANNEL-two".into(),
            ..route
        };
        assert!(verify_path(&snapshot, &other, 1234).is_err());
        assert!(initial_record(&[0, 2, 123, 125, 1, 2, 3, 4]).is_err());
    }
    #[test]
    fn token_is_bound_to_session_and_peer() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let id = identity(ip, b"a", b"token");
        assert_ne!(id, identity(ip, b"b", b"token"));
        assert_ne!(id, identity("192.0.2.1".parse().unwrap(), b"a", b"token"));
    }
}

// Smoke test with two independent halves of the client protocol. No new
// listener or account on the router. No URLs, keys or exit addresses in logs.
#[cfg(all(test, target_arch = "aarch64"))]
#[test]
#[ignore = "opt-in lab test through an enabled VPN channel"]
fn ax3_cloudflare() {
    assert_eq!(
        std::env::var("UVPNC_LAB_CHECK").as_deref(),
        Ok("client-speed")
    );
    let selected =
        || crate::native::query(&format!("/proxies/{TEST_GROUP}")).unwrap()["now"].clone();
    assert_eq!(selected(), "REJECT");
    let base = crate::native::read(crate::native::ACTIVE).unwrap();
    let at = active().unwrap();
    let routes = plan(&at, &base["view"], "channels").unwrap();
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    fn execute(base: &Value, route: &Route) -> Checked<()> {
        let control =
            json!({"id":base["id"],"revision":base["view"]["revision"],"route":route.key})
                .to_string();
        let mut data = (control.len() as u16).to_be_bytes().to_vec();
        data.extend(control.as_bytes());
        let mut tls = ClientConnection::new(tls_config()?, HOST.try_into().unwrap()).unwrap();
        tls.write_tls(&mut data).map_err(|_| NET)?;
        let key = [11u8; 32];
        let (lease, link) = open(key, &data)?;
        let mut socket = &link.socket;
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|_| NET)?;
        let tx = |conn: &mut ClientConnection| -> Checked<()> {
            while conn.wants_write() {
                let mut out = vec![];
                conn.write_tls(&mut out).map_err(|_| NET)?;
                push(key, "send", &mut &out[..], out.len() as u64)?;
            }
            Ok(())
        };
        let mut rx = |conn: &mut ClientConnection| -> Checked<()> {
            if conn.read_tls(&mut socket).map_err(|_| NET)? == 0 {
                return Err(NET);
            }
            conn.process_new_packets().map_err(|_| "TLS")?;
            Ok(())
        };
        while tls.is_handshaking() {
            rx(&mut tls)?;
            tx(&mut tls)?;
        }
        let proof = push(key, "path", &mut &[][..], 0)?;
        if proof["route"] != route.key {
            return Err(PROOF);
        }
        for up in [false, true] {
            let payload = if up { vec![0u8; 8192] } else { vec![] };
            let kind = if up {
                "POST /__up?bytes=8192"
            } else {
                "GET /__down?bytes=32768"
            };
            let request=format!("{kind} HTTP/1.1\r\nHost: {HOST}\r\nConnection: keep-alive\r\nAccept-Encoding: identity\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",payload.len());
            tls.writer()
                .write_all(request.as_bytes())
                .map_err(|_| NET)?;
            tls.writer().write_all(&payload).map_err(|_| NET)?;
            tx(&mut tls)?;
            let mut answer = vec![];
            loop {
                rx(&mut tls)?;
                let mut tmp = [0u8; 32768];
                while let Ok(n) = tls.reader().read(&mut tmp) {
                    if n == 0 {
                        break;
                    }
                    answer.extend(&tmp[..n]);
                }
                if answer.len() > 65536 {
                    return Err("limit");
                }
                if let Some(i) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&answer[..i]).to_ascii_lowercase();
                    let n = header
                        .lines()
                        .find_map(|s| s.strip_prefix("content-length: "))
                        .and_then(|n| n.parse::<usize>().ok())
                        .ok_or("length")?;
                    if !header.starts_with("http/1.1 200 ") || (!up && n != 32768) {
                        return Err("status");
                    }
                    if answer.len() >= i + 4 + n {
                        break;
                    }
                }
            }
        }
        drop(lease);
        Ok(())
    }
    let mut ok = 0;
    for (i, route) in routes.iter().take(3).enumerate() {
        let result = execute(&base, route);
        println!("channel {}: {:?}", i + 1, result);
        if result.is_ok() {
            ok += 1;
        }
        assert_eq!(selected(), "REJECT");
    }
    assert!(active().unwrap() == at);
    assert!(ok > 0);
}
