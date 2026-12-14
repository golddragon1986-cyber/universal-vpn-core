//! Opt-in ARM64 test of the actual DNS listener. No TUN, controller,
// external upstream, live panel state or persistent cache is involved.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use std::fs;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Fixture {
    home: PathBuf,
    child: Option<Child>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn loopback() -> UdpSocket {
    UdpSocket::bind("127.0.0.1:0").unwrap()
}

fn run(enabled: bool) {
    let mock = loopback();
    let client = loopback();
    let listener = loopback();
    let address = listener.local_addr().unwrap();
    let mut cfg = json!({
        "mode":"rule","log-level":"error","ipv6":false,"allow-lan":false,
        "geo-auto-update":false,"tun":{"enable":false},"rules":["MATCH,DIRECT"],
        "profile":{"store-selected":false,"store-fake-ip":false},
        "dns":{"enable":true,"ipv6":false,"enhanced-mode":"redir-host",
               "use-hosts":false,"use-system-hosts":false,
               "listen":address.to_string(),"nameserver":["1.1.1.1"]}
    });
    let mut settings = crate::settings::defaults(&cfg).unwrap();
    settings["ipv6"] = enabled.into();
    crate::settings::apply(&mut cfg, &settings, &json!([])).unwrap();
    assert_eq!(cfg["dns"]["ipv6"], enabled);
    assert_eq!(cfg["ipv6"], enabled);
    let server = format!("udp://{}", mock.local_addr().unwrap());
    for key in [
        "nameserver",
        "default-nameserver",
        "proxy-server-nameserver",
    ] {
        cfg["dns"][key] = json!([server]);
    }
    let home = PathBuf::from(format!(
        "/tmp/ax3-aaaa-{}-{}",
        std::process::id(),
        address.port()
    ));
    fs::create_dir(&home).unwrap();
    let mut fixture = Fixture { home, child: None };
    drop(listener);
    fixture.child = Some(
        Command::new("/mihomo")
            .env_clear()
            .env("GOMAXPROCS", "1")
            .arg("-d")
            .arg(&fixture.home)
            .arg("-config")
            .arg(STANDARD.encode(cfg.to_string()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    mock.set_nonblocking(true).unwrap();
    client.set_nonblocking(true).unwrap();
    let mut buffer = [0; 2048];
    for kind in [1u8, 28] {
        let data = if kind == 1 {
            vec![192, 0, 2, 8]
        } else {
            "2001:db8::8"
                .parse::<std::net::Ipv6Addr>()
                .unwrap()
                .octets()
                .to_vec()
        };
        let mut query =
            b"\x7d\x00\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x05probe\x04test\x00\x00".to_vec();
        query[1] = kind;
        query.extend([kind, 0, 1]);
        let mut seen = false;
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut next = Instant::now();
        loop {
            assert!(Instant::now() < deadline, "DNS timeout for type {kind}");
            assert!(fixture
                .child
                .as_mut()
                .unwrap()
                .try_wait()
                .unwrap()
                .is_none());
            if Instant::now() >= next {
                client.send_to(&query, address).unwrap();
                next = Instant::now() + Duration::from_millis(150);
            }
            if let Ok((len, peer)) = mock.recv_from(&mut buffer) {
                if len >= query.len() && buffer[12..query.len()] == query[12..] {
                    seen = true;
                    let mut reply = query.clone();
                    reply[..2].copy_from_slice(&buffer[..2]);
                    reply[2..4].copy_from_slice(&[0x81, 0x80]);
                    reply[7] = 1;
                    reply.extend([0xc0, 12, 0, kind, 0, 1, 0, 0, 0, 30, 0, data.len() as u8]);
                    reply.extend(&data);
                    mock.send_to(&reply, peer).unwrap();
                }
            }
            if let Ok((len, peer)) = client.recv_from(&mut buffer) {
                if peer == address && len >= query.len() && buffer[..2] == query[..2] {
                    let allowed = kind == 1 || enabled;
                    assert_eq!(buffer[3] & 15, 0, "DNS error");
                    assert_eq!(
                        u16::from_be_bytes([buffer[6], buffer[7]]),
                        u16::from(allowed)
                    );
                    assert_eq!(seen, allowed);
                    if allowed {
                        assert!(buffer[query.len()..len]
                            .windows(data.len())
                            .any(|a| a == data));
                    }
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    println!("IPv6={enabled}, A=1 AAAA={}", u8::from(enabled));
}

#[test]
#[ignore = "isolated Mihomo binary and loopback ports required"]
fn ax3_mihomo_aaaa() {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("ipv6"));
    run(false);
    run(true);
}
