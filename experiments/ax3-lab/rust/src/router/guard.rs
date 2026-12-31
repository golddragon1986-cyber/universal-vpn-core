//! The watchdog is administered by RouterOS. Only the exact entry rules
//! precede our generated policy. They are never adopted or deleted by it.
use super::select::{FILTER, MANGLE, NAT, RAW};
use super::*;
mod install;
pub(crate) use install::install;
#[cfg(test)]
pub(super) use install::install_with;
mod policy;
mod rules;
#[cfg(test)]
mod tests;

const INSTALLER: &str = include_str!("../../../veth/guard.rsc");
const LOCK: &str = "uvpn-guard-lock";
const ALL: &str = "0.0.0.0/0";
const INVALID: &str = "Проверьте установку и состояние аварийного режима RouterOS";
const OWNER: &str = "uvpn-guard/v1";
const PROBE: &str = concat!(
    "tool/netwatch?name=uvpn-guard&.proplist=.id,name,comment,type,disabled,invalid,status,",
    "dns-server,src-address,host,record-type,timeout,interval,test-script,up-script,down-script"
);

// The v1 monitor body is fixed. RouterOS normalizes line endings on import.
// Never return script contents or evaluate any router-supplied source.
fn monitor_body() -> &'static str {
    static SOURCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let source = SOURCE.get_or_init(|| crate::install_profile::script(INSTALLER));
    let Some((_, script)) = source.split_once("test-script={") else { return "" };
    let Some((body, _)) = script.split_once("\n} do={") else { return "" };
    body.trim_end().strip_suffix('}').unwrap_or("").trim()
}
#[cfg(test)]
const SCOPE: &str = "uvpn-main-lan";
const LIVE: &str = "!uvpn-guard-ok";

pub(super) fn head(path: &str, r: &Value) -> bool {
    if r["src-address-list"] != crate::install_profile::lan()
        || r["in-interface-list"] != "LAN"
        || yes(&r["disabled"])
        || yes(&r["invalid"])
        || yes(&r["dynamic"])
    {
        return false;
    }
    let (comment, chain, action, jump, dst, out) = match path {
        FILTER => (
            "uvpn-guard/v1 wan",
            "forward",
            "jump",
            "uvpn-guard-wan",
            "",
            "WAN",
        ),
        NAT => (
            "uvpn-guard/v1 dns",
            "dstnat",
            "jump",
            "uvpn-guard-dns",
            LIVE,
            "",
        ),
        MANGLE => ("uvpn-guard/v1 route", "prerouting", "accept", "", LIVE, ""),
        RAW => (
            "uvpn-guard/v1 raw",
            "prerouting",
            "jump",
            "uvpn-guard-down",
            LIVE,
            "",
        ),
        _ => return false,
    };
    r["comment"] == comment
        && r["chain"] == chain
        && r["action"] == action
        && s(r, "jump-target") == jump
        && s(r, "dst-address-list") == dst
        && s(r, "out-interface-list") == out
        && r.as_object().is_some_and(|fields| {
            fields.iter().all(|(k, v)| {
                matches!(
                    k.as_str(),
                    ".id"
                        | "bytes"
                        | "packets"
                        | "dynamic"
                        | "disabled"
                        | "invalid"
                        | "comment"
                        | "chain"
                        | "action"
                        | "in-interface-list"
                        | "out-interface-list"
                        | "src-address-list"
                        | "dst-address-list"
                        | "jump-target"
                        | "log-prefix"
                        | "log"
                        | "last-logged"
                ) || v == ""
                    || v.is_null()
            })
        })
}

pub(crate) fn status() -> Checked<Value> {
    let api = Session::new()?;
    inspect(&api)
}

// Archive only the validated policy. Reading it does not depend on working
// DNS interception, which the restore itself may need to repair.
pub(super) fn backup_status(api: &impl Rest) -> Checked<Value> {
    Ok(read(api, false)?.status)
}

// After a restore the Netwatch task may still reference the preceding
// generation of client rules. Never return that scope in the archive.
pub(super) fn restored_status(api: &impl Rest, scope: &str) -> Checked<Value> {
    let mut snapshot = read(api, false)?;
    if snapshot.scope != scope {
        snapshot.status["token"] = Value::Null;
    }
    Ok(snapshot.status)
}

pub(super) fn backup_policy(mode: &str, locks: &[String], dns: &str) -> Checked<Vec<String>> {
    policy::resolver(dns)?;
    Ok(policy::protections(mode, locks)?.into_iter().collect())
}

pub(super) fn backup_target(api: &impl Rest, mode: &str, dns: &str) -> Checked<()> {
    policy::device(api, mode)?;
    policy::check_resolver(api, dns)
}
pub(crate) fn installed() -> Checked<bool> {
    let api = Session::new()?;
    Ok(
        !list(&api.get("ip/firewall/address-list?list=uvpn-guard-meta&.proplist=list")?)?
            .is_empty(),
    )
}

pub(crate) fn check_dns(dns: &str) -> Checked<()> {
    let address = policy::resolver(dns)?;
    if dns == "router" {
        policy::check_resolver(&Session::new()?, dns)?;
    }
    crate::network::guard_dns_test(address)
}

pub(crate) fn update(args: &Value) -> Checked<Value> {
    update_with(&Session::new()?, args, crate::network::guard_dns_test)
}
pub(super) fn update_with(
    api: &impl Rest,
    args: &Value,
    check_dns: impl FnOnce(Ipv4Addr) -> Checked<()>,
) -> Checked<Value> {
    policy::apply(api, args, check_dns)
}
pub(super) fn inspect(api: &impl Rest) -> Checked<Value> {
    let mut status = read(api, false)?.status;
    if matches!(s(&status, "state"), "normal" | "emergency") {
        if let Err(reason) = policy::prerequisites(api, s(&status, "mode")) {
            status["prerequisite"] = reason.into();
            status["token"] = Value::Null;
        }
    }
    Ok(status)
}

#[derive(Default)]
struct Snapshot {
    status: Value,
    scope: String,
    identity: String,
    locks: BTreeMap<String, String>, // canonical address -> validated RouterOS id
    dns: String,
    redirects: [String; 2],
    dns_return: String,
}
impl Snapshot {
    fn editable(&self) -> Checked<&str> {
        self.status["token"].as_str().ok_or(INVALID)
    }
}

fn snapshot_name(comment: &str) -> bool {
    let Some((key, flag)) = comment
        .strip_prefix("uvpn-guard/v1 scope ")
        .and_then(|v| v.rsplit_once('-'))
    else {
        return false;
    };
    matches!(flag, "true" | "false")
        && (key == "none"
            || key
                .strip_prefix("uvpn-rc-")
                .is_some_and(|id| id.len() == 12 && id.bytes().all(|c| c.is_ascii_hexdigit())))
}

fn read(api: &impl Rest, staging: bool) -> Checked<Snapshot> {
    let probes = api.get(PROBE)?;
    let probes = list(&probes)?;
    let entries = select::guard_addresses(api)?;
    let entries = list(&entries)?;
    let mut guard = Snapshot::default();
    let mut identity = Sha256::new();
    let mut live = false;
    let mut damaged = false;
    let mut snapshot = false;
    let mut bound = 0;
    let mut full = false;
    let mut known = 0;
    let mut miss = false;
    let mut keys = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for row in entries {
        let name = s(row, "list");
        let address = s(row, "address");
        let Ok(id) = rid(row) else {
            damaged = true;
            continue;
        };
        if !ids.insert(id) || !keys.insert((name, address)) || yes(&row["invalid"]) {
            damaged = true;
            continue;
        }
        let dynamic = yes(&row["dynamic"]);
        let comment = s(row, "comment");
        if !dynamic && name != LOCK {
            // Leases, visit counters and remaining lifetimes are volatile.
            // Never disclose administrative records (including disk UUIDs).
            identity.update(json!([name, id, address, comment]).to_string());
        }
        if name == "uvpn-guard-drive"
            && !dynamic
            && yes(&row["disabled"])
            && matches!(address, "127.0.0.11" | "127.0.0.12" | "127.0.0.13")
            && comment.starts_with("uvpn-guard/v1 disk,")
        {
            bound += 1;
            continue;
        }
        if name == "uvpn-guard-meta" && !dynamic && yes(&row["disabled"]) && address == "127.0.0.1"
        {
            snapshot = snapshot_name(comment);
            guard.scope = comment.to_owned();
            continue;
        }
        if comment != OWNER || yes(&row["disabled"]) {
            damaged = true;
            continue;
        }
        match name {
            "uvpn-guard-ok" if dynamic && address == ALL => live = true,
            LOCK => match policy::binding(row) {
                Ok((key, value)) if !guard.locks.contains_key(&key) => {
                    guard.locks.insert(key, value);
                }
                _ => damaged = true,
            },
            "uvpn-guard-full" if !dynamic => full |= address == ALL,
            "uvpn-guard-prefix" if !dynamic => known += 1,
            "uvpn-guard-bypass" if !dynamic => {}
            "uvpn-guard-proof" | "uvpn-guard-miss" if dynamic && address == "127.0.0.1" => {
                miss = true
            }
            _ => damaged = true,
        }
    }
    let mut hooks = 0;
    for path in [MANGLE, NAT, FILTER, RAW] {
        let rows = select::guard_firewall(api, path)?;
        match rules::inspect(path, list(&rows)?, &mut guard, &mut identity) {
            Ok(true) => hooks += 1,
            Ok(false) => {}
            Err(_) => damaged = true,
        }
    }
    if hooks == 0 && probes.is_empty() && entries.is_empty() && !damaged {
        guard.status = json!({"ok":true,"state":"off"});
        return Ok(guard);
    }
    let healthy_probe = probes.len() == 1
        && probes[0]["name"] == "uvpn-guard"
        && probes[0]["comment"] == OWNER
        && !yes(&probes[0]["disabled"])
        && !yes(&probes[0]["invalid"])
        && probes[0]["type"] == "dns"
        && probes[0]["host"] == "example.org"
        && probes[0]["record-type"] == "A"
        && probes[0]["interval"] == "5s"
        && probes[0]["timeout"] == "2s"
        && s(&probes[0], "up-script").is_empty()
        && s(&probes[0], "down-script").is_empty()
        && !monitor_body().is_empty()
        && s(&probes[0], "test-script").trim().lines().eq(monitor_body().lines())
        && probes[0]["dns-server"] == veth_ip()
        && probes[0]["src-address"] == crate::veth::current().gateway
        && rid(&probes[0]).is_ok();
    let dns_up = healthy_probe && probes[0]["status"] == "up";
    let mode = if guard.locks.is_empty() {
        "open"
    } else if guard.locks.contains_key(ALL) {
        "closed"
    } else {
        "individual"
    };
    // During a change we briefly keep both complete policies. Refuse such
    // mixed states on every public read and before starting another change.
    if !staging && (guard.locks.len() > 128 || mode == "closed" && guard.locks.len() != 1) {
        damaged = true;
    }
    let state = if damaged || hooks != 4 || !healthy_probe || !snapshot {
        "check"
    } else if live {
        "normal"
    } else {
        "emergency"
    };
    guard.status = json!({"ok":true,"state":state,"mode":mode,"locks":guard.locks.keys().collect::<Vec<_>>(),
        "volumes":bound,"full":full,"prefixes":known,"dns_up":dns_up,"dns":guard.dns});
    if state == "normal" && dns_up && !miss {
        identity.update(
            json!([rid(&probes[0])?, veth_ip(), crate::veth::current().gateway]).to_string(),
        );
        guard.identity = format!("{:x}", identity.finalize());
        let policy = json!([guard.identity, guard.locks, guard.dns, guard.redirects]);
        guard.status["token"] = format!("{:x}", Sha256::digest(policy.to_string())).into();
    }
    Ok(guard)
}
