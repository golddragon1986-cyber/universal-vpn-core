//! Same-origin, read-only server-sent events. A connection has a single writer
//! and no backlog: lagging clients skip samples instead of blocking samplers.
use super::{failure, lab_status, Ordering, TcpStream, Write, SERVER_TAG};
use crate::{components, corelog, dashboard, meter, native, speed, system};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::sync::{atomic::AtomicUsize, Mutex};
use std::time::{Duration, Instant};

mod connections;

const MAX_STREAMS: usize = 8; // reserve the rest of the HTTP listener for operations
const ACCOUNTING: u64 = 60;
static STREAMS: AtomicUsize = AtomicUsize::new(0);

struct Viewer;
impl Viewer {
    fn enter() -> Option<Self> {
        STREAMS
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                (v < MAX_STREAMS).then_some(v + 1)
            })
            .ok()
            .map(|_| Self)
    }
}
impl Drop for Viewer {
    fn drop(&mut self) {
        STREAMS.fetch_sub(1, Ordering::Relaxed);
    }
}

// /proc includes the PSS of each process. Share one sample among tabs and
// old HTTP clients so their reads cannot interfere with each other's CPU deltas.
pub(crate) fn processes() -> Value {
    static CACHE: Mutex<Option<(Instant, Value)>> = Mutex::new(None);
    let mut cached = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, value)) = &*cached {
        if at.elapsed() < Duration::from_millis(1800) {
            return value.clone();
        }
    }
    let data = lab_status();
    *cached = Some((Instant::now(), data.clone()));
    data
}

struct Scope<'a> {
    tab: &'a str,
    charts: bool,
    channels: bool,
    queue: bool,
    connections: bool,
    monitor: bool,
    speed: bool,
    since: Option<f64>,
}

impl<'a> Scope<'a> {
    fn parse(target: &'a str) -> Self {
        let query = target.split_once('?').map_or("", |(_, q)| q);
        let param = |name| {
            query
                .split('&')
                .filter_map(|s| s.split_once('='))
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v)
        };
        let tab = param("tab").unwrap_or("overview");
        Self {
            tab,
            charts: matches!(tab, "overview" | "core"),
            channels: tab == "overview" && param("channels") == Some("1"),
            queue: matches!(tab, "queue" | "logs") || param("queue") == Some("1"),
            connections: tab == "logs" && param("connections") == Some("1"),
            monitor: tab == "diagnostics" && param("monitor") == Some("1"),
            speed: tab == "diagnostics" && param("speed") == Some("1"),
            since: param("since")
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|s| s.is_finite() && *s > 0.),
        }
    }
}

#[derive(Default)]
struct Stream {
    reader:bool,
    hashes: HashMap<&'static str, u64>,
    log_cursor: Value,
    sampled: Option<f64>,
    rate: Option<f64>,
    channel: Option<f64>,
    connection_at: Option<Instant>,
}
impl Stream {
    // Never retain an entire copy of a potentially large journal per browser.
    fn changed(&mut self, frame: &mut Value, key: &'static str, value: Value, force: bool) {
        let mut h = DefaultHasher::new();
        value.hash(&mut h);
        let fingerprint = h.finish();
        if self.hashes.insert(key, fingerprint) != Some(fingerprint) || force {
            frame[key] = value;
        }
    }

    fn state(&mut self, frame: &mut Value, accounting: bool) {
        let mut data = native::telemetry(accounting,self.reader);
        let mut delta = json!({"revision":data["revision"],"uptime":data["uptime"]});
        for key in ["queue", "pool", "runtime", "clients", "subs", "traffic", "router_pending", "router_retry"] {
            if let Some(field) = data.get_mut(key) {
                self.changed(&mut delta, key, field.take(), false);
            }
        }
        frame["state"] = delta;
    }

    fn logs(&mut self, frame: &mut Value) {
        if let Ok(data) = corelog::run("logs", &self.log_cursor) {
            self.log_cursor = json!({"epoch":data["epoch"],"after":data["cursor"]});
            self.changed(frame, "logs", data, false);
        }
    }

    fn frame(&mut self, view: &Scope, tick: u64) -> Value {
        let mut frame = json!({});
        if view.charts {
            if let Some(point) = dashboard::traffic::latest(self.rate) {
                if self.rate != Some(point.0) {
                    self.rate = Some(point.0);
                    frame["rate"] = json!(point);
                }
            } else if self.rate.take().is_some() {
                frame["rate"] = Value::Null;
            }
            if let Some(point) = dashboard::resource_point() {
                self.changed(&mut frame, "resource", point, false);
            }
            if view.channels {
                if let Some(point) = meter::live::latest() {
                    if self.channel != Some(point.0) {
                        self.channel = Some(point.0);
                        frame["channel"] = json!(point);
                    }
                }
            }
        }
        if view.charts || view.tab == "quick-setup" {
            let since = self.sampled.or(view.since);
            if let Some(mut stats) = dashboard::change(&mut self.sampled, since) {
                stats["channels"] = meter::since(since);
                frame["stats"] = stats;
            }
        }
        if tick % 2 == 0 {
            self.state(
                &mut frame,
                tick % ACCOUNTING == 0
                    && matches!(view.tab, "overview" | "clients" | "vpn" | "quick-setup"),
            );
            if view.tab == "core" {
                frame["lab"] = processes();
            }
            if view.queue {
                let entries = if self.reader{system::observed_entries()}else{system::entries()};
                let busy = entries.as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|r| r["state"] == "queued" || r["state"] == "running")
                });
                self.changed(&mut frame, "entries", entries, busy);
            }
        }
        match view.tab {
            "diagnostics" if view.monitor => {
                if let Some((stamp, data)) = connections::monitor(self.connection_at) {
                    self.connection_at = Some(stamp);
                    frame["monitor"] = data.unwrap_or_else(|e|json!({"ok":false,"error":e}));
                }
            }
            "logs" => {
                self.logs(&mut frame);
                if view.connections {
                    if let Some((stamp, data)) = connections::latest(self.connection_at) {
                        self.connection_at = Some(stamp);
                        match data {
                            Ok(rows) => frame["connections"] = rows,
                            Err(error) => frame["connection_error"] = error.into(),
                        }
                    }
                }
            }
            "diagnostics" if view.speed => {
                self.changed(&mut frame, "speed", speed::status(), false);
            }
            "components" => self.changed(
                &mut frame,
                "component",
                components::progress_report(),
                false,
            ),
            _ => {}
        }
        frame["now"] = dashboard::timestamp().into();
        frame
    }
}

fn send(w: &mut impl Write, data: &Value) -> io::Result<()> {
    let mut body = b"data: ".to_vec();
    serde_json::to_writer(&mut body, data)?;
    body.extend_from_slice(b"\n\n");
    w.write_all(&body)?;
    w.flush()
}

// A browser cancels its old stream when changing tabs. Wake on FIN or
// reset immediately, rather than occupying a slot until another write fails.
// There is no request body or further request on this close-delimited stream.
fn wait_for_tick(client: &TcpStream, until: Instant) -> io::Result<bool> {
    loop {
        let delay = until.saturating_duration_since(Instant::now());
        if delay.is_zero() {
            return Ok(true);
        }
        client.set_read_timeout(Some(delay))?;
        match client.peek(&mut [0]) {
            Ok(_) => return Ok(false),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
    }
}

pub(super) fn serve(mut client: &TcpStream, target: &str, reader:bool, authorized: impl Fn()->bool) -> io::Result<()> {
    let Some(_viewer) = Viewer::enter() else {
        return failure(&mut client, "503 Service Unavailable");
    };
    let scope = Scope::parse(target);
    let _resources = scope.charts.then(dashboard::resources::subscribe);
    let mut stream = Stream{reader,..Stream::default()};
    stream_frames(client,|tick|authorized().then(||{
        let mut frame=stream.frame(&scope,tick);
        if reader {native::reader::sanitize(&mut frame)}
        frame
    }))
}

// A guest cannot select native stream scopes or provide an address.
pub(super) fn guest(mut client:&TcpStream,peer:std::net::IpAddr,permitted:impl Fn()->bool)->io::Result<()>{
    static GUESTS:AtomicUsize=AtomicUsize::new(0);
    struct Guest;
    impl Drop for Guest{
        fn drop(&mut self){GUESTS.fetch_sub(1,Ordering::Relaxed);}
    }
    let count=GUESTS.fetch_add(1,Ordering::Relaxed);
    let _guard=Guest;
    if count>=6{return failure(&mut client,"503 Service Unavailable")}
    let _resources=dashboard::resources::subscribe();
    let mut sampled=None;
    let mut last=None;
    stream_frames(client,|tick|{
        if !permitted() {return None}
        let mut frame=json!({});
        if let Some((at,rates,totals,_))=dashboard::traffic::latest(last){
            if Some(at)!=last{
                frame["rate"]=json!([at,rates,totals]);
                last=Some(at);
            }
        }else if last.take().is_some(){frame["rate"]=Value::Null}
        if let Some(point)=dashboard::resource_point(){frame["resource"]=point}
        if let Some(stats)=dashboard::change(&mut sampled,None){
            frame["stats"]=super::overview::public_stats(stats);
        }
        if tick%5==0{frame["summary"]=super::overview::summary(peer)?}
        frame["now"]=dashboard::timestamp().into();
        Some(frame)
    })
}

fn stream_frames(mut client:&TcpStream,mut frame:impl FnMut(u64)->Option<Value>)->io::Result<()>{
    client.set_write_timeout(Some(Duration::from_secs(4)))?;
    client.set_nodelay(true)?;
    write!(client,"HTTP/1.1 200 OK\r\n{SERVER_TAG}Content-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store, no-transform\r\nX-Accel-Buffering: no\r\nX-Content-Type-Options: nosniff\r\n\r\nretry: 3000\n\n")?;
    let mut due = Instant::now();
    for tick in 0.. {
        let Some(data)=frame(tick) else{return Ok(())};
        send(&mut client,&data)?;
        due += Duration::from_secs(1);
        // Keep timer rounding from accumulating; skip catch-up bursts.
        if due < Instant::now() {
            due = Instant::now() + Duration::from_secs(1);
        }
        if !wait_for_tick(client, due)? {
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_stream_waits_for_tick_and_cancelled_stream_releases_immediately() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let viewer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (client, _) = listener.accept().unwrap();
        assert!(wait_for_tick(&client, Instant::now() + Duration::from_millis(10)).unwrap());
        viewer.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(!wait_for_tick(&client, Instant::now() + Duration::from_secs(1)).unwrap());
    }

    #[test]
    fn only_explicit_interests_enable_expensive_readers() {
        assert!(Scope::parse("/?tab=diagnostics&monitor=1").monitor);
        assert!(!Scope::parse("/?tab=diagnostics").monitor);
        assert!(Scope::parse("/?tab=diagnostics&speed=1").speed);
        assert!(!Scope::parse("/?tab=diagnostics&monitor=1").speed);
        assert!(!Scope::parse("/?tab=quick-setup&speed=1").speed);
        assert!(!Scope::parse("/?tab=logs&monitor=1").monitor);
        let view = Scope::parse("/api/native/stream?tab=overview&connections=1&channels=1");
        assert!(view.charts && view.channels && !view.connections && !view.queue);
        assert!(Scope::parse("/?since=NaN").since.is_none());
        assert_eq!(Scope::parse("/?since=120.75").since, Some(120.75));
        let view = Scope::parse("/api/native/stream?tab=logs&channels=1&connections=1");
        assert!(!view.charts && !view.channels && view.connections && view.queue);
        let view = Scope::parse("/api/native/stream?tab=vpn&queue=1");
        assert!(!view.charts && !view.channels && !view.connections && view.queue);
    }
    #[test]
    fn framing_escapes_newlines_and_sends_only_changed_sections() {
        let mut stream = Stream::default();
        for (msg, force, sent) in [
            ("я\n\ndata: 42", false, true),
            ("я\n\ndata: 42", false, false),
            ("ok", false, true),
            ("ok", true, true),
        ] {
            let mut frame = json!({});
            stream.changed(&mut frame, "entries", json!([msg]), force);
            assert_eq!(frame.get("entries").is_some(), sent);
            let mut buf = Vec::new();
            send(&mut buf, &frame).unwrap();
            let utf = std::str::from_utf8(&buf).unwrap();
            assert!(utf.starts_with("data: ") && utf.ends_with("\n\n"));
            assert_eq!(utf.lines().count(), 2);
            assert_eq!(serde_json::from_slice::<Value>(&buf[6..]).unwrap(), frame);
        }
    }
    #[test]
    fn stream_requires_same_origin() {
        assert!(matches!(super::super::parse(b"GET /api/native/stream?tab=logs HTTP/1.1\r\nHost: device\r\nOrigin: https://other\r\n\r\n","127.0.0.1".parse().unwrap()),Err("403 Forbidden")));
        assert!(matches!(super::super::parse(b"GET /api/native/stream HTTP/1.1\r\nHost: device\r\nSec-Fetch-Site: cross-site\r\n\r\n","127.0.0.1".parse().unwrap()),Err("403 Forbidden")));
    }
}
