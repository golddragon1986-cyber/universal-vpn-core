//! Browser TLS records for a single fixed Cloudflare destination.
//! No caller-supplied host, destination port, user credentials or external proxy.
use super::*;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, ToSocketAddrs};

pub(super) const HOST: &str = "speed.cloudflare.com";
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
pub(crate) const BODY_LIMIT: u64 = 2 * 1024 * 1024 + 128 * 1024;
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
            link.stop();
        }
        if self.0 {
            let _ = select_channel("REJECT");
        }
        BUSY_CLIENT.store(false, Ordering::Release)
    }
}
struct Link {
    id: [u8; 32],
    lanes: Vec<Lane>,
    destination: Option<IpAddr>,
    deadline: Option<Instant>,
    receive_limit: u64,
    send_limit: u64,
    at: Active,
    route: Route,
    sent: Mutex<u64>,
    proof: OnceLock<Value>,
}
struct Lane {
    socket: TcpStream,
    sending: Mutex<()>,
}
impl Link {
    fn stop(&self) {
        for lane in &self.lanes {
            let _ = lane.socket.shutdown(Shutdown::Both);
        }
    }
}
pub(super) fn streams(limits: &Value) -> Result<usize, &'static str> {
    match limits.get("streams") {
        None => Ok(1), // A previously opened tab speaks the unframed protocol.
        Some(v) => match v.as_u64() {
            Some(n @ (1 | 4 | 8 | 16)) => Ok(n as usize),
            _ => Err(BAD),
        },
    }
}
pub(super) fn family(limits: &Value) -> Result<u64, &'static str> {
    match limits.get("family") {
        None => Ok(0),
        Some(v) => v.as_u64().filter(|n| matches!(*n, 0 | 4 | 6)).ok_or(BAD),
    }
}

// Only addresses from the fixed measurement hostname within Cloudflare's
// published ranges are eligible. No address or host comes from the UI.
// https://www.cloudflare.com/ips-v4/ and https://www.cloudflare.com/ips-v6/
fn measurement_ip(ip: IpAddr, family: u64) -> bool {
    match ip {
        IpAddr::V4(v) if family == 4 => [
            ([173,245,48,0],20), ([103,21,244,0],22), ([103,22,200,0],22),
            ([103,31,4,0],22), ([141,101,64,0],18), ([108,162,192,0],18),
            ([190,93,240,0],20), ([188,114,96,0],20), ([197,234,240,0],22),
            ([198,41,128,0],17), ([162,158,0,0],15), ([104,16,0,0],13),
            ([104,24,0,0],14), ([172,64,0,0],13), ([131,0,72,0],22),
        ].into_iter().any(|(net, bits)| (u32::from(v) ^ u32::from_be_bytes(net)).leading_zeros() >= bits),
        IpAddr::V6(v) if family == 6 => {
            let prefix = (u128::from(v) >> 96) as u32;
            matches!(prefix, 0x2400cb00 | 0x26064700 | 0x2803f800 | 0x2405b500 |
                0x24058100 | 0x2c0ff248) || prefix & 0xfffffff8 == 0x2a0698c0
        }
        _ => false,
    }
}

fn destination(family: u64) -> Checked<Option<IpAddr>> {
    if family == 0 {
        return Ok(None);
    }
    // Resolve once per route, outside the transfer timer. A VPN exit can have
    // IPv6 even when the router only has IPv4 in its own routing table.
    let err = if family == 6 { "Нет адреса IPv6 для теста Cloudflare" }
              else { "Нет адреса IPv4 для теста Cloudflare" };
    (HOST, 443).to_socket_addrs().map_err(|_| err)?
        .map(|s| s.ip()).find(|ip| measurement_ip(*ip, family)).map(Some).ok_or(err)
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
fn verify_path(active: &Value, route: &Route, source: u16, destination: Option<IpAddr>) -> Checked<Value> {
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
            let target = match destination {
                None => m["host"] == HOST,
                Some(ip) => m["destinationIP"].as_str().and_then(|v| v.parse::<IpAddr>().ok()) == Some(ip)
                    && m["host"].as_str().is_none_or(|h| h.is_empty() || h == HOST || h.parse::<IpAddr>() == Ok(ip)),
            };
            m["inboundName"] == listener && target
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

fn initial_record(data: &[u8]) -> Checked<(Vec<&[u8]>, Value)> {
    if data.len() < 3 {
        return Err(BAD);
    }
    let n = usize::from(u16::from_be_bytes([data[0], data[1]]));
    if n > 1024 || n + 2 >= data.len() {
        return Err(BAD);
    }
    let control: Value = serde_json::from_slice(&data[2..2 + n]).map_err(|_| BAD)?;
    let count = streams(&control["limits"])?;
    let hellos = split_hellos(&data[2 + n..], count)?;
    for hello in &hellos {
        validate_hello(hello)?;
    }
    Ok((hellos, control))
}
fn split_hellos(mut data: &[u8], count: usize) -> Checked<Vec<&[u8]>> {
    if count == 1 {
        return Ok(vec![data]);
    }
    let mut result = Vec::with_capacity(count);
    for _ in 0..count {
        let header = data.get(..2).ok_or(BAD)?;
        let len = u16::from_be_bytes([header[0], header[1]]) as usize;
        if len == 0 || data.len() < 2 + len {
            return Err(BAD);
        }
        result.push(&data[2..2 + len]);
        data = &data[2 + len..];
    }
    if !data.is_empty() {
        return Err(BAD);
    }
    Ok(result)
}
fn validate_hello(hello: &[u8]) -> Checked<()> {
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
    Ok(())
}

fn open(id: [u8; 32], data: &[u8]) -> Checked<(Lease, Arc<Link>)> {
    let (hellos, req) = initial_record(data)?;
    let limits = match req.get("limits") {
        Some(v) => Limits::parse(v)?,
        None => Limits {
            seconds: 10,
            mib: 40,
        },
    };
    let family = family(&req["limits"])?;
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
    let destination = destination(family)?;
    let address = destination.map(|ip| ip.to_string());
    if route.port == CHANNEL_INPUT.port {
        guard.0 = true;
        select_channel(&route.key)?;
    }
    // One selector lease spans every socket, including partial setup failures.
    let lanes = parallel(hellos, |hello| connect_lane(route.port, address.as_deref().unwrap_or(HOST), hello))?
        .into_iter().collect::<Checked<Vec<_>>>()?;
    let link = Arc::new(Link {
        id,
        lanes,
        destination,
        deadline: (limits.seconds != 0).then(|| Instant::now() + MAX_TIME),
        receive_limit: wire_budget(limits.mib, 3),
        send_limit: wire_budget(limits.mib, 2),
        at,
        route,
        sent: Mutex::new(0),
        proof: OnceLock::new(),
    });
    *lock(&LINK) = Some(link.clone());
    Ok((guard, link))
}
fn connect_lane(port: u16, target: &str, hello: &[u8]) -> Checked<Lane> {
    let mut socket = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), CONNECT)
        .map_err(|_| UNAVAILABLE)?;
    socket.set_nodelay(true).map_err(|_| NET)?;
    socket.set_write_timeout(Some(CONNECT)).map_err(|_| NET)?;
    socket.set_read_timeout(Some(CONNECT)).map_err(|_| NET)?;
    socks_host(&mut socket, target).map_err(|_| NET)?;
    socket.write_all(hello).map_err(|_| NET)?;
    socket
        .set_read_timeout(Some(Duration::from_secs(1)))
        .map_err(|_| NET)?;
    Ok(Lane { socket, sending: Mutex::new(()) })
}

// Use one long-lived HTTP response so the browser has connections left for
// sends, cancel and panel events. Frames are [lane:u8, length:u16 BE, TLS].
fn stream(w: &mut (impl Write + Send), link: &Link, authorized: impl Fn() -> bool + Sync) -> io::Result<()> {
    write!(w,"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n")?;
    w.flush()?;
    let output = Mutex::new((w, link.receive_limit, Instant::now()));
    let checked = Mutex::new(Instant::now());
    let read = |(index, lane): (usize, &Lane)| -> io::Result<()> {
        let mut sock = &lane.socket;
        let mut buf = vec![0u8; 32768 + 3];
        buf[0] = index as u8;
        while link.deadline.is_none_or(|v| Instant::now() < v) {
            {
                let mut last = lock(&checked);
                if last.elapsed() >= Duration::from_secs(1) {
                    if !authorized() || active().as_ref() != Ok(&link.at) {
                        break;
                    }
                    *last = Instant::now();
                }
            }
            let n = match sock.read(&mut buf[3..]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                    if lock(&output).2.elapsed() >= Duration::from_secs(12) {
                        break;
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            let mut out = lock(&output);
            if n as u64 > out.1 {
                break;
            }
            out.1 -= n as u64;
            out.2 = Instant::now();
            let start = if link.lanes.len() == 1 { 3 } else { 0 };
            buf[1..3].copy_from_slice(&(n as u16).to_be_bytes());
            out.0.write_all(&buf[start..3 + n])?;
        }
        Ok(())
    };
    thread::scope(|scope| {
        let mut handles = Vec::new();
        for pair in link.lanes.iter().enumerate().skip(1) {
            let read = &read;
            match thread::Builder::new().name("speed-rx".into()).spawn_scoped(scope, move || {
                let result = read(pair);
                link.stop();
                result
            }) {
                Ok(h) => handles.push(h),
                Err(e) => { link.stop(); return Err(e); }
            }
        }
        let result = read((0, &link.lanes[0]));
        link.stop();
        for handle in handles {
            handle.join().map_err(|_| io::Error::other(WORKER))??;
        }
        result
    })
}
fn push(id: [u8; 32], op: &str, r: &mut impl Read, length: u64) -> Checked<Value> {
    let link = lock(&LINK)
        .as_ref()
        .filter(|l| l.id == id)
        .cloned()
        .ok_or(LOST)?;
    if op == "close" {
        link.stop();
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
        let snapshot = crate::native::query("/connections")?;
        let mut proofs = Vec::new();
        for lane in &link.lanes {
            let source = lane.socket.local_addr().map_err(|_| NET)?.port();
            proofs.push(verify_path(&snapshot, &link.route, source, link.destination)?);
        }
        let mut reply = proofs.into_iter().next().ok_or(PROOF)?;
        reply["streams"] = link.lanes.len().into();
        let _ = link.proof.set(reply.clone());
        return Ok(reply);
    }
    if op != "send" || length == 0 {
        return Err(BAD);
    }
    let (index, mut remaining) = if link.lanes.len() == 1 {
        (0, length)
    } else {
        let mut id = [0u8];
        r.read_exact(&mut id).map_err(|_| BAD)?;
        (id[0] as usize, length - 1)
    };
    let lane = link.lanes.get(index).ok_or(BAD)?;
    let _sending = lane.sending.try_lock().map_err(|_| BAD)?;
    {
        let mut total = lock(&link.sent);
        if remaining == 0 || remaining > link.send_limit - *total {
            return Err(BAD);
        }
        *total += remaining;
    }
    let mut buf = [0u8; 32768];
    let mut sock = &lane.socket;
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
    w: &mut (impl Write + Send),
    r: &mut impl Read,
    op: &str,
    peer: IpAddr,
    cookie: &[u8],
    length: u64,
    authorized: impl Fn() -> bool + Sync,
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
        assert!(verify_path(&snapshot, &route, 1234, None).is_ok());
        assert!(verify_path(&snapshot, &route, 4321, None).is_err());
        let other = Route {
            key: "CHANNEL-two".into(),
            ..route
        };
        assert!(verify_path(&snapshot, &other, 1234, None).is_err());
        assert!(initial_record(&[0, 2, 123, 125, 1, 2, 3, 4]).is_err());
    }
    #[test]
    fn legacy_and_supported_stream_counts() {
        assert_eq!(streams(&json!({})), Ok(1));
        assert_eq!(streams(&json!({"streams":1})), Ok(1));
        for streams_count in [4, 8, 16] {
            assert_eq!(streams(&json!({"streams":streams_count})), Ok(streams_count));
        }
        for n in [json!(0), json!(2), json!(5), json!(null), json!("4")] {
            assert_eq!(streams(&json!({"streams":n})), Err(BAD));
        }
        let mut bytes = vec![0, 1, 1].repeat(4);
        assert_eq!(split_hellos(&bytes, 4).unwrap().len(), 4);
        assert!(split_hellos(&bytes[1..], 4).is_err());
        bytes.push(0);
        assert!(split_hellos(&bytes, 4).is_err());
    }
    #[test]
    fn fixed_cloudflare_targets_and_address_families() {
        assert_eq!(family(&json!({})), Ok(0));
        assert_eq!(family(&json!({"family":5})), Err(BAD));
        assert_eq!(family(&json!({"family":"4"})), Err(BAD));
        for (addr, f) in [("172.66.0.218",4),("162.159.140.220",4),("2a06:98c1:58::da",6),("2606:4700:7::da",6)] {
            let ip = addr.parse().unwrap();
            assert!(measurement_ip(ip, f));
            assert!(!measurement_ip(ip, 10-f));
            let route = Route { key: "DIRECT".into(), port: 19073, label: None };
            let state = json!({"connections":[{"metadata":{"host":"","destinationIP":addr,"sourcePort":"1234",
                "inboundName":"lab-speed-direct"},"chains":["DIRECT"]}]});
            assert!(verify_path(&state, &route, 1234, Some(ip)).is_ok());
            assert!(verify_path(&state, &route, 1234, None).is_err());
            assert!(verify_path(&state, &route, 1234, Some("127.0.0.1".parse().unwrap())).is_err());
        }
        for addr in ["127.0.0.1","192.168.1.1","198.18.0.1","172.72.0.1","::1","fc00::1","2a06:98c8::1"] {
            let ip = addr.parse().unwrap();
            assert!(!measurement_ip(ip,4) && !measurement_ip(ip,6));
        }
    }
    #[test]
    fn each_lane_requires_its_own_valid_cloudflare_hello() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let control = br#"{"limits":{"streams":16}}"#;
        for last in [HOST, "other.example"] {
            let mut data = (control.len() as u16).to_be_bytes().to_vec();
            data.extend(control);
            for host in std::iter::repeat_n(HOST, 15).chain([last]) {
                let mut tls = ClientConnection::new(tls_config().unwrap(), host.try_into().unwrap()).unwrap();
                let mut hello = vec![];
                tls.write_tls(&mut hello).unwrap();
                data.extend((hello.len() as u16).to_be_bytes());
                data.extend(hello);
            }
            assert_eq!(initial_record(&data).is_ok(), last == HOST);
        }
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
#[cfg(all(test, any(target_arch = "aarch64", target_arch = "arm")))]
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
    fn execute(base: &Value, route: &Route, count: usize, family: u64) -> Checked<()> {
        let control = json!({"id":base["id"],"revision":base["view"]["revision"],
                             "route":route.key,"limits":{"streams":count,"seconds":20,"mib":5,"family":family}}).to_string();
        let mut data = (control.len() as u16).to_be_bytes().to_vec();
        data.extend(control.as_bytes());
        let mut clients = Vec::new();
        for _ in 0..count {
            let mut tls = ClientConnection::new(tls_config()?, HOST.try_into().unwrap()).unwrap();
            let mut hello = vec![];
            tls.write_tls(&mut hello).unwrap();
            if count > 1 {
                data.extend((hello.len() as u16).to_be_bytes());
            }
            data.extend(hello);
            clients.push(tls);
        }
        let key = [11u8; 32];
        let (lease, link) = open(key, &data)?;
        // The controller lists connections only after the upstream handshake.
        // Match the browser's order and verify each egress without printing it.
        let clients = parallel(clients.into_iter().enumerate().collect::<Vec<_>>(), |(i, tls)| {
            exchange(&link, key, i, tls, Some(family))
        })?.into_iter().collect::<Checked<Vec<_>>>()?;
        let proof = push(key, "path", &mut &[][..], 0)?;
        if proof["route"] != route.key || proof["streams"] != count {
            return Err(PROOF);
        }
        let samples = parallel(clients.into_iter().enumerate().collect::<Vec<_>>(), |(i, tls)| {
            exchange(&link, key, i, tls, None)
        })?;
        drop(lease);
        for sample in samples {
            sample?;
        }
        Ok(())
    }
    fn exchange(link: &Link, key: [u8;32], index: usize, mut tls: ClientConnection, trace: Option<u64>) -> Checked<ClientConnection> {
        let mut socket = &link.lanes[index].socket;
        socket.set_read_timeout(Some(Duration::from_secs(5))).map_err(|_| NET)?;
        let tx = |conn: &mut ClientConnection| -> Checked<()> {
            while conn.wants_write() {
                let mut out = vec![];
                if link.lanes.len() > 1 { out.push(index as u8); }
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
        for up in [false, true] {
            let payload = if up { vec![0u8; 8192] } else { vec![] };
            let kind = if trace.is_some() {
                "GET /cdn-cgi/trace"
            } else if up {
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
                    if !header.starts_with("http/1.1 200 ") || (trace.is_none() && !up && n != 32768) {
                        return Err("status");
                    }
                    if answer.len() >= i + 4 + n {
                        if let Some(expected) = trace {
                            let body = std::str::from_utf8(&answer[i + 4..]).map_err(|_| BAD)?;
                            let ip = body.lines().find_map(|s| s.strip_prefix("ip="))
                                .and_then(|v| v.parse::<IpAddr>().ok()).ok_or(BAD)?;
                            if expected != 0 && ip.is_ipv4() != (expected == 4) {
                                return Err("wrong IP family");
                            }
                            return Ok(tls);
                        }
                        break;
                    }
                }
            }
        }
        Ok(tls)
    }
    if let Ok(key) = std::env::var("UVPNC_LAB_CHANNEL") {
        // Explicit opt-in checks only this applied route. Do not retry on a different VPN.
        let route = routes.iter().find(|r| r.key == key).expect("missing test channel");
        let family = std::env::var("UVPNC_LAB_FAMILY").unwrap_or("0".into()).parse().unwrap();
        for n in [8, 16] {
            let result = execute(&base, route, n, family);
            println!("{n} streams, requested family {family}: {result:?}");
            assert_eq!(selected(), "REJECT");
            assert!(result.is_ok());
        }
        assert!(active().unwrap() == at);
        return;
    }
    let mut ok = 0;
    for (i, route) in routes.iter().take(3).enumerate() {
        let mut complete = true;
        for n in [1, 4] {
            let result = execute(&base, route, n, 0);
            println!("channel {}, {} streams: {:?}", i + 1, n, result);
            assert_eq!(selected(), "REJECT");
            if result.is_err() {
                complete = false;
                break;
            }
        }
        if complete {
            ok += 1;
            break;
        }
    }
    assert!(active().unwrap() == at);
    assert!(ok > 0);
}
