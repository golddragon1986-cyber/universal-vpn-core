//! Match the installer, its VETH worker and its uninstaller. A client subnet
//! is not a panel endpoint: only individual IPs assigned to LAN interfaces are.
use super::*;

const TAG: &str = "uvpn-main: base";
const PORT: u16 = 19091;
const CHANGED: &str = "Пробросы панели изменились во время сверки. Обновите список повторно";

pub(super) fn valid_host(ip: Ipv4Addr) -> bool {
    let n = u32::from(ip);
    ip.octets()[0] != 0
        && ip.octets()[0] < 224
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.octets().starts_with(&[198, 18])
        && net_parts(&crate::veth::current().network, true).is_ok_and(|(lo, hi)| n < lo || n > hi)
}

pub(in crate::router) fn payload(host: Ipv4Addr) -> Value {
    json!({"chain":"dstnat","action":"dst-nat","in-interface-list":"LAN",
        "dst-address":host,"protocol":"tcp","dst-port":"19091",
        "to-addresses":veth_ip(),"to-ports":"9091","comment":TAG})
}

// An extra match condition (such as a manually set source ACL) changes
// ownership. Ignore only read-only metadata, counters and default flags.
fn owned(row: &Value) -> Option<Ipv4Addr> {
    let raw = s(row, "dst-address");
    let host: Ipv4Addr = raw.strip_suffix("/32").unwrap_or(raw).parse().ok()?;
    if rid(row).is_err()
        || !valid_host(host)
        || row["comment"] != TAG
        || row["chain"] != "dstnat"
        || row["action"] != "dst-nat"
        || row["protocol"] != "tcp"
        || row["in-interface-list"] != "LAN"
        || !port(&row["dst-port"], "19091")
        || row["to-addresses"] != veth_ip()
        || !port(&row["to-ports"], "9091")
    {
        return None;
    }
    for (field, val) in row.as_object()? {
        match field.as_str() {
            ".id" | ".nextid" | "bytes" | "packets" | "last-logged" | "last-seen" | "chain"
            | "action" | "protocol" | "in-interface-list" | "dst-address" | "dst-port"
            | "to-addresses" | "to-ports" | "comment" => {}
            "dynamic" | "disabled" | "invalid" | "log"
                if val == false || val == "false" || val == "no" => {}
            _ if val == "" || val.is_null() => {}
            _ => return None,
        }
    }
    Some(host)
}

fn includes_port(value: &Value) -> bool {
    if let Some(n) = value.as_u64() {
        return n == u64::from(PORT);
    }
    let ports = value.as_str().unwrap_or("");
    if ports.is_empty() || ports.starts_with('!') {
        return true;
    }
    ports.split(',').any(|entry| {
        let p = entry.trim();
        let (a, b) = p.split_once('-').unwrap_or((p, p));
        match (a.parse::<u16>(), b.parse::<u16>()) {
            (Ok(lo), Ok(hi)) => lo <= PORT && PORT <= hi,
            _ => true,
        }
    })
}

pub(in crate::router) fn overlaps_panel(row: &Value, host: Ipv4Addr) -> bool {
    if row["chain"] != "dstnat"
        || row["in-interface-list"] == "WAN"
        || matches!(s(row, "protocol"), "udp" | "icmp" | "icmpv6" | "17")
        || !includes_port(&row["dst-port"])
    {
        return false;
    }
    let addr = s(row, "dst-address");
    let ip = u32::from(host);
    if let Some((a, z)) = addr.split_once('-') {
        if let (Ok(a), Ok(z)) = (a.parse::<Ipv4Addr>(), z.parse::<Ipv4Addr>()) {
            return a <= host && host <= z;
        }
    }
    net_parts(addr, false).map_or(true, |(lo, hi)| lo <= ip && ip <= hi)
}

// Wildcards, negated ports and ranges can conflict with the panel. Keep
// their predicates, but fetch unknown matchers only for ownership candidates.
fn port_rows(api: &impl Rest) -> Checked<Value> {
    let index = select::rows(api, NAT, ".id,chain,in-interface-list,protocol,dst-port,dst-address",
        select::eq("chain","dstnat"))?;
    let full = select::rows(api, NAT, "", vec![
        "chain=dstnat".into(), format!("comment={TAG}"), "#&".into(),
    ])?;
    select::merge(index,full)
}

fn matching(rows: &[Value], host: Ipv4Addr) -> impl Iterator<Item = &Value> {
    rows.iter().filter(move |r| owned(r) == Some(host))
}

pub(in crate::router) fn port_busy(api: &impl Rest) -> Checked<bool> {
    let services = select::fields(api,"ip/service","disabled,dynamic,proto,port")?;
    Ok(list(&services)?.iter().any(|r| {
        !yes(&r["disabled"])
            && !yes(&r["dynamic"])
            && r["proto"] != "udp"
            && port(&r["port"], "19091")
    }))
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Change {
    host: Ipv4Addr,
    target: Ipv4Addr,
    // None means a new binding. A deletion is pinned to the original row ID.
    previous: Option<String>,
}
impl Change {
    fn new(host: Ipv4Addr, previous: Option<String>) -> Checked<Self> {
        Ok(Self {
            host,
            target: veth_ip().parse().map_err(|_| CHANGED)?,
            previous,
        })
    }
    pub(super) fn display(&self) -> Value {
        json!({"what":"Проброс панели","key":format!("{}:{PORT}",self.host),
            "action":if self.previous.is_none(){"Добавить"}else{"Удалить"}})
    }
    pub(super) fn execute(&self, api: &impl Rest, undo: bool) -> Checked<()> {
        if !valid_host(self.host) || self.target.to_string() != veth_ip() {
            return Err(CHANGED);
        }
        let nat = port_rows(api)?;
        let rows = list(&nat)?;
        let mut found = matching(rows, self.host);
        let current = found.next();
        if found.next().is_some() {
            return Err(CHANGED);
        }
        let add = self.previous.is_none() != undo;
        if add {
            if current.is_some() {
                return if undo { Ok(()) } else { Err(CHANGED) };
            }
            if rows.iter().any(|r| overlaps_panel(r, self.host)) || port_busy(api)? {
                return Err(CHANGED);
            }
            api.send(NAT, "PUT", &payload(self.host))?;
        } else {
            let Some(entry) = current else {
                return if undo { Ok(()) } else { Err(CHANGED) };
            };
            let id = rid(entry)?;
            if self
                .previous
                .as_deref()
                .is_some_and(|expected| expected != id)
            {
                return Err(CHANGED);
            }
            api.send(&format!("{NAT}/{id}"), "DELETE", &Value::Null)?;
        }
        let after = port_rows(api)?;
        if matching(list(&after)?, self.host).count() != usize::from(add) {
            return Err(CHANGED);
        }
        Ok(())
    }
}

pub(super) fn plan(
    api: &impl Rest,
    hosts: &BTreeSet<Ipv4Addr>,
    changes: &mut Vec<Delta>,
    report: &mut Value,
) -> Checked<()> {
    let nat = port_rows(api)?;
    let rows = list(&nat)?;
    let mut existing = BTreeMap::new();
    for row in rows {
        if let Some(ip) = owned(row) {
            if existing.insert(ip, rid(row)?.to_owned()).is_some() {
                return Err(CHANGED);
            }
        }
    }
    let mut added = vec![];
    let mut removed = vec![];
    let mut kept = vec![];
    let mut conflicts = vec![];
    let mut busy = None;
    for &host in hosts {
        if existing.remove(&host).is_some() {
            kept.push(host);
            continue;
        }
        if busy.is_none() {
            busy = Some(port_busy(api)?)
        }
        if busy == Some(true) || rows.iter().any(|r| overlaps_panel(r, host)) {
            conflicts.push(host);
            continue;
        }
        changes.push(Delta(Operation::PanelPort(Change::new(host, None)?)));
        added.push(host);
    }
    // Never remove the last working endpoint when all replacements conflict.
    if kept.is_empty() && added.is_empty() && !existing.is_empty() {
        return Err("Нет доступного адреса LAN для проброса панели. Проверьте порт 19091");
    }
    for (host, id) in existing {
        changes.push(Delta(Operation::PanelPort(Change::new(host, Some(id))?)));
        removed.push(host);
    }
    report["panel_added"] = json!(added);
    report["panel_removed"] = json!(removed);
    report["panel_unchanged"] = json!(kept);
    report["panel_conflicts"] = json!(conflicts);
    Ok(())
}

pub(super) fn verify(api: &impl Rest, hosts: &BTreeSet<Ipv4Addr>, report: &Value) -> Checked<()> {
    let mut current = json!({});
    let mut leftover = Vec::new();
    plan(api, hosts, &mut leftover, &mut current)?;
    let expected: BTreeSet<_> = list(&report["panel_added"])?
        .iter()
        .chain(list(&report["panel_unchanged"])?)
        .filter_map(Value::as_str)
        .collect();
    let actual: BTreeSet<_> = list(&current["panel_unchanged"])?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if !leftover.is_empty()
        || expected != actual
        || current["panel_conflicts"] != report["panel_conflicts"]
    {
        return Err(CHANGED);
    }
    Ok(())
}
