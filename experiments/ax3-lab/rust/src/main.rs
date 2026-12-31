//! Experimental controller for a single loopback-only Mihomo instance.
use serde::{de::IgnoredAny, Deserialize};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

mod apply;
mod migrate083;
mod automation;
mod bootstrap;
mod components;
mod corelog;
mod dashboard;
mod diagnostics;
mod fetch;
mod geo;
mod legacy_scenario;
mod library;
mod merge;
mod meter;
mod native;
mod personal;
#[cfg(all(test, target_arch = "aarch64"))]
mod ipv6_probe;
mod upgrade;
mod network;
mod panel;
mod pool;
mod queue;
mod rank;
mod router;
mod rule_catalog;
mod rule_ids;
mod rule_lookup;
mod scenario_capture;
mod scenario_geo;
mod scenario;
mod settings;
mod speed;
mod storage;
mod system;
mod tcp_ingress;
mod install_profile;
mod veth;
mod vpn;

const CONFIG: &str = "/lab/runtime/config.json";
const MAX_CONFIG: u64 = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct Version {
    version: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connections {
    // IgnoredAny is zero-sized. Skip the metadata while counting the entries.
    connections: Option<Vec<IgnoredAny>>,
    upload_total: u64,
    download_total: u64,
}

struct Controller {
    agent: ureq::Agent,
    upstream: SocketAddr,
    last_success: Option<Vec<u8>>,
}

impl Controller {
    fn new(upstream: SocketAddr) -> Self {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        Self {
            agent,
            upstream,
            last_success: None,
        }
    }

    fn get<T: serde::de::DeserializeOwned>(&self, path: &str, limit: u64) -> Option<T> {
        let mut response = self
            .agent
            .get(format!("http://{}{path}", self.upstream))
            .config()
            .timeout_global(Some(Duration::from_secs(4)))
            .build()
            .call()
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let reader = response.body_mut().with_config().limit(limit).reader();
        serde_json::from_reader(BufReader::new(reader)).ok()
    }

    fn status(&self) -> Option<Value> {
        let info: Version = self.get("/version", 8192)?;
        let totals: Connections = self.get("/connections", 16 * 1024 * 1024)?;
        Some(json!({
            "ok": true,
            "version": info.version,
            "connections": totals.connections.map_or(0, |v| v.len()),
            "uploadTotal": totals.upload_total,
            "downloadTotal": totals.download_total,
        }))
    }

    fn reload(&mut self, file: &Path) -> Option<bool> {
        let bytes = snapshot(file)?;
        if self.last_success.as_ref() == Some(&bytes) {
            return Some(false);
        }
        // A timeout may occur after the core accepted a new file.
        // Never skip the next submission in that case, even after a rollback.
        self.last_success = None;
        let response = self
            .agent
            .put(format!("http://{}/configs?force=true", self.upstream))
            .header("Content-Type", "application/json")
            .send(json!({"path": CONFIG}).to_string())
            .ok()?;
        if !response.status().is_success() || snapshot(file)? != bytes {
            return None;
        }
        self.last_success = Some(bytes);
        Some(true)
    }

    fn handle(&mut self, action: Option<Action>) -> (&'static str, Value) {
        match action {
            Some(Action::Status) => match self.status() {
                Some(body) => ("200 OK", body),
                None => {
                    self.last_success = None;
                    (
                        "502 Bad Gateway",
                        json!({"ok":false, "error":"core unavailable"}),
                    )
                }
            },
            Some(Action::Reload) => match self.reload(Path::new(CONFIG)) {
                Some(applied) => ("200 OK", json!({"ok":true, "applied":applied})),
                None => (
                    "502 Bad Gateway",
                    json!({"ok":false, "error":"reload failed"}),
                ),
            },
            None => (
                "400 Bad Request",
                json!({"ok":false, "error":"invalid request"}),
            ),
        }
    }
}

fn snapshot(file: &Path) -> Option<Vec<u8>> {
    read_snapshot(file).ok()
}

fn read_snapshot(file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(MAX_CONFIG + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_CONFIG {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}

#[derive(PartialEq, Debug)]
enum Action {
    Status,
    Reload,
}

// One request per connection. Never accept a path, payload, or remote URL from callers.
fn parse(bytes: &[u8]) -> Option<Action> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut req = httparse::Request::new(&mut headers);
    if req.parse(bytes).ok()? != httparse::Status::Complete(bytes.len()) {
        return None;
    }
    for h in req.headers.iter() {
        if h.name.eq_ignore_ascii_case("transfer-encoding")
            || h.name.eq_ignore_ascii_case("origin")
            || h.name.eq_ignore_ascii_case("sec-fetch-site")
            || (h.name.eq_ignore_ascii_case("content-length") && h.value != b"0")
        {
            return None;
        }
    }
    match (req.method?, req.path?) {
        ("GET", "/status") => Some(Action::Status),
        ("POST", "/reload") => Some(Action::Reload),
        _ => None,
    }
}

fn request(stream: &mut TcpStream) -> Option<Action> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut buf = [0; 8192];
    let mut end = 0;
    while end < buf.len() {
        stream
            .set_read_timeout(Some(deadline.checked_duration_since(Instant::now())?))
            .ok()?;
        let n = stream.read(&mut buf[end..]).ok()?;
        if n == 0 {
            break;
        }
        end += n;
        if buf[..end].windows(4).any(|s| s == b"\r\n\r\n") {
            return parse(&buf[..end]);
        }
    }
    None
}

fn loopback(s: &str) -> Option<SocketAddr> {
    s.parse::<SocketAddr>()
        .ok()
        .filter(|a| a.ip().is_loopback() && a.port() != 0)
}

fn main() -> io::Result<()> {
    install_profile::load().map_err(io::Error::other)?;
    veth::validate_on_boot().map_err(io::Error::other)?;
    #[allow(deprecated)] // ring supports the portable ARM64 musl toolchain.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 2 {
        match args[1].as_str() {
            cmd if cmd.starts_with("native-image-probe:") => return router::image_update::probe::run(&cmd["native-image-probe:".len()..]).map_err(io::Error::other),
            "apply" => return apply::run(true).map_err(io::Error::other),
            "apply-standard" => return apply::run(false).map_err(io::Error::other),
            "panel" => return panel::serve(),
            "native-flush" => return meter::flush().map_err(io::Error::other),
            #[cfg(target_os = "linux")]
            "native-supervise" => return upgrade::supervise().map_err(io::Error::other),
            "native-ram-abi" => {println!("UVPNC-RAM-1");return Ok(())},
            "native-router-preflight" => {
                router::check_access().map_err(io::Error::other)?;
                println!("ROUTEROS-ACCESS-OK");
                return Ok(());
            }
            "native-abi" => {println!("{}",upgrade::abi());return Ok(())},
            "native-redirect-abi" => {
                tcp_ingress::validate_mode().map_err(io::Error::other)?;
                println!("{}",upgrade::REDIRECT_ABI);
                return Ok(());
            }
            "native-prepare" => return native::prepare().map_err(io::Error::other),
            "native-copy-083" => return migrate083::copy_volume().map_err(io::Error::other),
            "native-accept-083" => return migrate083::accept().map_err(io::Error::other),
            "native" => return native::serve().map_err(|e| io::Error::other(router::transaction::message(e).into_owned())),
            "merge" => return merge::run().map_err(io::Error::other),
            "rank" => return rank::run().map_err(io::Error::other),
            _ => {}
        }
    }
    if args.len() != 4 || args[1] != "serve" {
        return Err(io::Error::other(
            "usage: uvpnc-lab serve 127.0.0.1:19092 127.0.0.1:9090",
        ));
    }
    let listen = loopback(&args[2]).ok_or(io::Error::other("invalid local endpoint"))?;
    let upstream = loopback(&args[3]).ok_or(io::Error::other("invalid core endpoint"))?;
    if listen == upstream {
        return Err(io::Error::other("identical endpoints"));
    }
    let mut controller = Controller::new(upstream);
    // Sequential handling also serializes reloads and the success cache.
    for stream in TcpListener::bind(listen)?.incoming() {
        let mut stream = stream?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let (status, body) = controller.handle(request(&mut stream));
        let body = body.to_string();
        let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn restrict_endpoints() {
        assert!(loopback("0.0.0.0:19999").is_none());
        assert!(loopback("localhost:123").is_none());
        assert!(loopback("127.0.0.1:19092").is_some());
        assert!(loopback("[::1]:9090").is_some());
        assert_eq!(
            parse(b"GET /status HTTP/1.1\r\nHost: localhost\r\n\r\n"),
            Some(Action::Status)
        );
        assert_eq!(
            parse(b"POST /reload HTTP/1.1\r\nContent-Length: 0\r\n\r\n"),
            Some(Action::Reload)
        );
        assert_eq!(
            parse(b"POST /reload HTTP/1.1\r\n\r\n"),
            Some(Action::Reload)
        );
        assert_eq!(
            parse(b"POST /reload HTTP/1.1\r\nContent-Length: 1\r\n\r\nx"),
            None
        );
        assert_eq!(
            parse(b"POST /reload HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n"),
            None
        );
        assert_eq!(
            parse(b"POST /reload HTTP/1.1\r\nOrigin: https://example.com\r\n\r\n"),
            None
        );
        assert_eq!(parse(b"GET /reload HTTP/1.1\r\n\r\n"), None);
        assert_eq!(parse(b"POST /reload?path=/other HTTP/1.1\r\n\r\n"), None);
    }

    fn mock(
        responses: Vec<(&'static str, u16, &'static str)>,
    ) -> (Controller, thread::JoinHandle<()>) {
        use std::io::BufRead;
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let controller = Controller::new(server.local_addr().unwrap());
        let handle = thread::spawn(move || {
            for (endpoint, code, body) in responses {
                let (mut client, _) = server.accept().unwrap();
                client
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(&client);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line.trim(), format!("{endpoint} HTTP/1.1"));
                let mut size = 0;
                loop {
                    line.clear();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(len) = line.to_lowercase().strip_prefix("content-length:") {
                        size = len.trim().parse::<usize>().unwrap();
                    }
                }
                if endpoint.starts_with("PUT") {
                    let mut buf = vec![0; size];
                    reader.read_exact(&mut buf).unwrap();
                    assert_eq!(
                        serde_json::from_slice::<Value>(&buf).unwrap(),
                        json!({"path":CONFIG})
                    );
                }
                write!(
                    client,
                    "HTTP/1.1 {code} Test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (controller, handle)
    }

    #[test]
    fn exposes_only_totals() {
        let (controller, handle) = mock(vec![
            (
                "GET /version",
                200,
                r#"{"version":"v1","secret":"ignored"}"#,
            ),
            (
                "GET /connections",
                200,
                r#"{"connections":[{"metadata":{"host":"private"}},{}],"uploadTotal":5,"downloadTotal":8}"#,
            ),
        ]);
        assert_eq!(
            controller.status(),
            Some(
                json!({"ok":true,"version":"v1","connections":2,"uploadTotal":5,"downloadTotal":8})
            )
        );
        handle.join().unwrap();
    }

    #[test]
    fn successful_files_only_are_deduplicated() {
        let put = "PUT /configs?force=true";
        let (mut controller, handle) = mock(vec![
            (put, 204, ""),
            (put, 400, "bad config"),
            (put, 204, ""),
        ]);
        let file = std::env::temp_dir().join(format!("uvpnc-lab-{}.json", std::process::id()));
        fs::write(&file, br#"{"v":1}"#).unwrap();
        assert_eq!(controller.reload(&file), Some(true));
        assert_eq!(controller.reload(&file), Some(false));
        fs::write(&file, br#"{"v":2}"#).unwrap();
        assert_eq!(controller.reload(&file), None);
        assert_eq!(controller.reload(&file), Some(true));
        assert_eq!(controller.reload(&file), Some(false));
        fs::remove_file(&file).unwrap();
        handle.join().unwrap();
    }
}
