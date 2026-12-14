//! Submit a complete candidate to the private core. There is deliberately no
//! public HTTP route for this. The panel's transaction owns locking and rollback.
use serde_json::{json, Value};
use std::time::Duration;

const CONTROLLER: &str = "http://127.0.0.1:9090/configs?force=true";
const CANDIDATE: &str = "/etc/mihomo/default_config_candidate.yaml";

fn submit(endpoint: &str, body: Value) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let response = agent
        .put(endpoint)
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|_| "Mihomo reload failed")?;
    if response.status().as_u16() != 204 {
        return Err("Unexpected reload status".into());
    }
    Ok(())
}

pub(crate) fn reload(config: &Value) -> Result<(), String> {
    submit(CONTROLLER, json!({"payload":config.to_string()}))
}

pub fn run(merged: bool) -> Result<(), String> {
    let body = if merged {
        let config = super::merge::read_candidate()?;
        json!({"payload":config.to_string()})
    } else {
        json!({"path":CANDIDATE})
    };
    submit(CONTROLLER, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;
    #[test]
    fn only_a_confirmed_reload_succeeds() {
        for status in [204, 302, 400, 503] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!(
                "http://{}/configs?force=true",
                listener.local_addr().unwrap()
            );
            let server = thread::spawn(move || {
                let (mut client, _) = listener.accept().unwrap();
                let mut raw = BufReader::new(&client);
                let mut line = String::new();
                raw.read_line(&mut line).unwrap();
                assert!(line.starts_with("PUT /configs?force=true "));
                let mut size = 0;
                loop {
                    line.clear();
                    raw.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                        size = n.trim().parse::<usize>().unwrap();
                    }
                }
                let mut body = vec![0; size];
                raw.read_exact(&mut body).unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&body).unwrap(),
                    json!({"path":CANDIDATE})
                );
                write!(
                    client,
                    "HTTP/1.1 {status} Result\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            });
            assert_eq!(
                submit(&url, json!({"path":CANDIDATE})).is_ok(),
                status == 204
            );
            server.join().unwrap();
        }
    }
}
