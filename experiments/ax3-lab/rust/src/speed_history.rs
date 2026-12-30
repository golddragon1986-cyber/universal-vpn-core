//! Shared, bounded measurement ledger on the data volume. No live samples,
//! subscription URLs, transport cookies or client-provided timestamps.
use super::{json, lock, AtomicU64, Checked, Mutex, Ordering, Value};
use serde::Deserialize;
use std::path::PathBuf;

const FILE: &str = "/etc/mihomo/native/speed-history.json";
const COUNT: usize = 10;
const MAX_ENTRY: usize = 256 * 1024;
const INVALID: &str = "Некорректный результат измерения";
const DAMAGED: &str = "Не удалось прочитать историю замеров";
static WRITE: Mutex<()> = Mutex::new(());
static SEQ: AtomicU64 = AtomicU64::new(0);

pub(super) fn version() -> u64 {
    SEQ.load(Ordering::Acquire)
}
fn file() -> PathBuf {
    #[cfg(test)]
    if let Some(dir) = std::env::var_os("UVPNC_ACCESS_TEST") {
        return PathBuf::from(dir).join("speed-history.json");
    }
    FILE.into()
}
fn load(path: &std::path::Path) -> Checked<Vec<Value>> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Ok(m) if m.is_file() && m.len() <= ((MAX_ENTRY + 8) * COUNT) as u64 => {
            let rows: Vec<Value> =
                serde_json::from_slice(&std::fs::read(path).map_err(|_| DAMAGED)?)
                    .map_err(|_| DAMAGED)?;
            if rows.len() > COUNT
                || rows
                    .iter()
                    .any(|r| !r["id"].is_string() || !r["routes"].is_array() || !r["at"].is_u64())
            {
                return Err(DAMAGED);
            }
            Ok(rows)
        }
        _ => Err(DAMAGED),
    }
}
pub(crate) fn list() -> Checked<Value> {
    let _guard = lock(&WRITE);
    Ok(json!({"ok":true,"history":load(&file())?,"version":version()}))
}
fn append(path: &std::path::Path, mut entry: Value) -> Checked<Value> {
    let _guard = lock(&WRITE);
    let mut previous = load(path)?;
    if !previous.iter().any(|r| r["id"] == entry["id"]) {
        entry["at"] = ((crate::dashboard::timestamp() * 1000.) as u64).into();
        if serde_json::to_vec(&entry).map_err(|_| INVALID)?.len() > MAX_ENTRY {
            return Err(INVALID);
        }
        previous.truncate(COUNT - 1);
        previous.insert(0, entry);
        crate::native::save(path.to_str().ok_or(DAMAGED)?, &Value::Array(previous))?;
        SEQ.fetch_add(1, Ordering::Release);
    }
    Ok(json!({"ok":true,"version":version()}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ClientRow {
    name: String,
    route: String,
    phase: String,
    streams: Option<usize>,
    ip: Option<std::net::IpAddr>,
    colo: Option<String>,
    hops: Option<Vec<String>>,
    down: Option<f64>,
    up: Option<f64>,
    ping: Option<f64>,
    jitter: Option<f64>,
    down_bytes: Option<u64>,
    up_bytes: Option<u64>,
    error: Option<String>,
}
fn text(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && !s.contains("://") && !s.chars().any(char::is_control)
}
fn client_row(data: &Value, limits: super::Limits, count: usize, family: u64) -> Checked<Value> {
    let r: ClientRow = serde_json::from_value(data.clone()).map_err(|_| INVALID)?;
    if r.streams.is_some_and(|s| !matches!(s, 1 | 4 | 8 | 16) || (count != 0 && s != count))
        || (r.phase == "done" && count == 0 && r.streams.is_none())
        || (family != 0 && r.ip.is_some_and(|ip| ip.is_ipv4() != (family == 4)))
        || !text(&r.name)
        || !text(&r.route)
        || !(matches!(r.route.as_str(), "selected" | "scenario" | "DIRECT")
            || r.route.starts_with("CHANNEL-"))
        || !matches!(r.phase.as_str(), "done" | "error" | "canceled")
        || r.error.as_deref().is_some_and(|s| !text(s))
        || r.colo
            .as_ref()
            .is_some_and(|s| s.len() != 3 || !s.bytes().all(|c| c.is_ascii_uppercase()))
        || r.hops
            .as_ref()
            .is_some_and(|a| a.len() > 32 || a.iter().any(|s| !text(s)))
        || [r.down, r.up, r.ping, r.jitter]
            .into_iter()
            .flatten()
            .any(|n| !n.is_finite() || !(0.0..=1e9).contains(&n))
        || (r.phase == "done"
            && (r.down.is_none() || r.up.is_none() || r.ip.is_none() || r.colo.is_none()))
    {
        return Err(INVALID);
    }
    let down = r.down_bytes.unwrap_or(0);
    let up = r.up_bytes.unwrap_or(0);
    if down.checked_add(up).is_none()
        || down + up > 9_007_199_254_740_991
        || limits.mib != 0
            && (down > limits.mib * 1048576 * 3 / 5 || up > limits.mib * 1048576 * 2 / 5)
    {
        return Err(INVALID);
    }
    Ok(data.clone())
}
fn client_entry(args: &Value) -> Checked<Value> {
    let id = args["id"]
        .as_str()
        .filter(|v| v.len() == 32 && v.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or(INVALID)?;
    let limits = super::Limits::parse(&args["limits"])?;
    let family = super::client::family(&args["limits"]).map_err(|_| INVALID)?;
    let streams = if args["limits"]["streams"] == 0 { 0 } else {
        super::client::streams(&args["limits"]).map_err(|_| INVALID)?
    };
    let items = args["routes"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 1024)
        .ok_or(INVALID)?;
    let rows = items
        .iter()
        .map(|r| client_row(r, limits, streams, family))
        .collect::<Checked<Vec<_>>>()?;
    let status = if args["canceled"] == true || rows.iter().any(|r| r["phase"] == "canceled") {
        "canceled"
    } else if rows.iter().all(|r| r["phase"] == "error") {
        "error"
    } else if rows.iter().any(|r| r["phase"] == "error") {
        "partial"
    } else {
        "done"
    };
    let bytes = rows
        .iter()
        .map(|r| r["downBytes"].as_u64().unwrap_or(0) + r["upBytes"].as_u64().unwrap_or(0))
        .sum::<u64>();
    Ok(
        json!({"id":format!("c-{id}"),"source":"client","family":family,"streams":streams,"status":status,"routes":rows,"limits":limits,"bytes":bytes}),
    )
}
pub(crate) fn record(args: &Value) -> Checked<Value> {
    append(&file(), client_entry(args)?)
}

pub(super) fn router(report: &Value) -> Checked<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut nonce = [0u8; 16];
    SystemRandom::new().fill(&mut nonce).map_err(|_| INVALID)?;
    let id = format!("r-{:032x}", u128::from_be_bytes(nonce));
    let mut entry = report.clone();
    entry["id"] = id.clone().into();
    entry["source"] = "router".into();
    let mut bytes = 0u64;
    let mut ok = 0;
    for row in entry["routes"].as_array().into_iter().flatten() {
        for group in row["results"].as_array().into_iter().flatten() {
            for pass in group["passes"].as_array().into_iter().flatten() {
                bytes += pass["bytes"].as_u64().unwrap_or(0);
                if pass["mbps"].is_number() {
                    ok += 1;
                }
            }
        }
    }
    if entry["status"] == "done" && entry["total"] != ok {
        entry["status"] = if ok == 0 { "error" } else { "partial" }.into();
    }
    entry["bytes"] = bytes.into();
    append(&file(), entry)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ten_persistent_runs_not_channels() {
        let path = std::env::temp_dir().join(format!(
            "uvpnc-history-{}-{}.json",
            std::process::id(),
            crate::dashboard::timestamp()
        ));
        for i in 0..12 {
            let item = json!({"id":format!("{i:032x}"),"limits":{"seconds":10,"mib":40},
              "routes":[{"name":"A","route":"CHANNEL-1","phase":"done","down":12.3,"up":1.1,"ip":"192.0.2.1","colo":"FRA","downBytes":123,"upBytes":12},
              {"name":"B","route":"CHANNEL-2","phase":"error","error":"TLS"}]});
            for _ in 0..2 {
                append(&path, client_entry(&item).unwrap()).unwrap();
            }
        }
        let rows = load(&path).unwrap();
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0]["id"], format!("c-{:032x}", 11));
        assert_eq!(rows[9]["id"], format!("c-{:032x}", 2));
        assert_eq!(rows[0]["status"], "partial");
        assert_eq!(rows[0]["bytes"], 135);
        assert!(rows[0]["at"].as_u64().unwrap() > 0);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn history_validates_auto_counts_and_requested_ip_without_breaking_legacy() {
        let mut item = json!({"id":"00000000000000000000000000000001","limits":{"seconds":20,"mib":0,"streams":0,"family":6},
            "routes":[{"name":"SV","route":"CHANNEL-1","phase":"done","down":12.3,"up":1.1,"ip":"2001:db8::1","colo":"HEL","streams":16}]});
        let entry = client_entry(&item).unwrap();
        assert_eq!(entry["family"], 6);
        assert_eq!(entry["streams"], 0);
        assert_eq!(entry["routes"][0]["streams"], 16);
        item["limits"]["family"]=4.into();
        assert!(client_entry(&item).is_err());
        item["limits"]["family"]=0.into();
        item["limits"]["streams"]=8.into();
        assert!(client_entry(&item).is_err());
        item["routes"][0]["streams"]=8.into();
        assert!(client_entry(&item).is_ok());
        item["routes"][0]["streams"]=2.into();
        assert!(client_entry(&item).is_err());
    }
    #[test]
    fn invalid_or_private_input_is_not_stored() {
        let limits = super::super::Limits { seconds: 0, mib: 5 };
        for r in [
            json!({"name":"A","route":"DIRECT","phase":"error","key":"private"}),
            json!({"name":"https://private.invalid","route":"DIRECT","phase":"error"}),
            json!({"name":"test","route":"DIRECT","phase":"error","downBytes":3145729}),
        ] {
            assert!(client_row(&r, limits, 1, 0).is_err());
        }
    }
}
