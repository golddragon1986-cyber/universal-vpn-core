//! Explicit LAN refresh. Only the installer list is eligible. The browser
//! cannot nominate a source network, a deletion target or an access list.
use super::*;


const MEMBERS: &str = "interface/list/member";
const ADDRESSES: &str = "ip/address";
const INCOMPLETE: &str = "Не удалось подтвердить состав LAN. Список клиентов не изменён";
const CONFLICT: &str = "Сети LAN изменились во время сверки. Обновите список повторно";

#[derive(Default, Debug, PartialEq, Eq)]
struct Inventory {
    active: BTreeSet<String>,
    paused: BTreeSet<String>,
    interfaces: BTreeSet<String>,
    // Two IPs on one LAN prefix share a client ACL, but need separate DNAT.
    hosts: BTreeSet<Ipv4Addr>,
}

pub(in crate::router) fn panel_hosts(api: &impl Rest) -> Checked<BTreeSet<Ipv4Addr>> {
    Ok(inventory(api)?.hosts)
}

pub(in crate::router) fn access_inventory(
    api: &impl Rest,
) -> Checked<(BTreeSet<String>, BTreeSet<Ipv4Addr>, BTreeSet<String>)> {
    let data = inventory(api)?;
    if data.interfaces.is_empty() || data.hosts.is_empty() {
        return Err(INCOMPLETE);
    }
    Ok((data.active, data.hosts, data.interfaces))
}

fn inventory(api: &impl Rest) -> Checked<Inventory> {
    let membership = select::rows(api, MEMBERS, "interface,list,disabled,invalid",
        select::any([select::eq("list","LAN"), select::eq("list","WAN")]))?;
    let mut lan = BTreeSet::new();
    let mut wan = BTreeSet::new();
    let mut paused = BTreeSet::new();
    for row in list(&membership)? {
        let interface = s(row, "interface");
        if s(row, "list").is_empty() || interface.is_empty() {
            return Err(INCOMPLETE);
        }
        match s(row, "list") {
            "LAN" if yes(&row["disabled"]) || yes(&row["invalid"]) => {
                paused.insert(interface);
            }
            "LAN" => {
                lan.insert(interface);
            }
            "WAN" if !yes(&row["disabled"]) => {
                wan.insert(interface);
            }
            _ => {}
        }
    }
    if lan.is_empty() {
        return Err(INCOMPLETE);
    }
    let mut sets = Inventory::default();
    // An ambiguous interface list cannot prove that a new port is LAN only.
    // Keep the existing inventory semantics for unrelated client operations.
    if lan.is_disjoint(&wan) && !lan.iter().any(|name| crate::install_profile::current().service_link(name)) {
        sets.interfaces = lan.iter().map(|name| (*name).to_owned()).collect();
    }
    let mut excluded = BTreeSet::new();
    let service = net_parts(&crate::veth::current().network, true)?;
    let addresses = select::fields(api, ADDRESSES, select::IP_FIELDS)?;
    for row in list(&addresses)? {
        let iface = s(row, "interface");
        let raw = s(row, "address");
        if iface.is_empty() || raw.is_empty() {
            return Err(INCOMPLETE);
        }
        let host = raw
            .split('/')
            .next()
            .and_then(|v| v.parse::<Ipv4Addr>().ok())
            .ok_or(INCOMPLETE)?;
        let enabled = !yes(&row["invalid"]) && !yes(&row["disabled"]);
        if enabled && (wan.contains(iface) || crate::install_profile::current().service_link(iface)) {
            excluded.insert(host);
        }
        if !lan.contains(iface) && !paused.contains(iface) {
            continue;
        }
        if enabled && lan.contains(iface) && panel_ports::valid_host(host) {
            sets.hosts.insert(host);
        }
        let (lo, hi) = net_parts(raw, false).map_err(|_| INCOMPLETE)?;
        let ip = Ipv4Addr::from(lo);
        let bits = 32 - (hi ^ lo).count_ones();
        let cidr = if bits == 32 {
            ip.to_string()
        } else {
            format!("{ip}/{bits}")
        };
        if !ip.is_private()
            || !Ipv4Addr::from(hi).is_private()
            || lo >> 24 != hi >> 24
            || overlaps((lo, hi), service)
            || crate::install_profile::current().service_link(iface)
            || wan.contains(iface)
            || !lan.contains(iface)
            || yes(&row["invalid"])
            || yes(&row["disabled"])
            || (!s(row, "network").is_empty() && s(row, "network") != ip.to_string())
        {
            sets.paused.insert(cidr);
            continue;
        }
        sets.active.insert(cidr);
    }
    // A failed/empty API reply must not become a bulk deletion.
    sets.hosts.retain(|ip| !excluded.contains(ip));
    if sets.active.is_empty() && sets.hosts.is_empty() {
        return Err(INCOMPLETE);
    }
    sets.paused.retain(|n| !sets.active.contains(n));
    Ok(sets)
}

fn comment(cidr: &str) -> String {
    // Match the existing uninstaller's managed-client format. An operator's
    // normal client row uses a different, transaction-specific token.
    format!(
        "{PREFIX}{} | LAN · {cidr}",
        // Keep existing row identifiers stable when only the list is renamed.
        digest(("uvpn-lan-v1", "uvpn-main-lan", cidr))
    )
}

fn explicit(state: &Value, cidr: &str) -> bool {
    ["modules", "staged"].iter().any(|k| {
        state[*k]["network"]["clients"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|client| {
                let raw = s(client, "address");
                raw.strip_suffix("/32").unwrap_or(raw) == cidr
            })
    })
}

pub(crate) fn prepare(api: &impl Rest, old: &Value) -> Checked<(Vec<Delta>, Value)> {
    let nets = inventory(api)?;
    let state = snapshot(api)?;
    let group = state
        .groups
        .get(crate::install_profile::lan())
        .filter(|g| g.active && g.interfaces.contains("LAN"))
        .ok_or(INCOMPLETE)?;
    let mut actions = vec![];
    let mut added = vec![];
    let mut removed = vec![];
    let mut kept = BTreeSet::new();
    let mut same = BTreeSet::new();
    for cidr in &nets.active {
        if group.members.iter().any(|r| r.address == *cidr) {
            same.insert(cidr.clone());
            continue;
        }
        if explicit(old, cidr) {
            kept.insert(cidr.clone());
            continue;
        }
        actions.push(Captured {
            id: digest(("sync-add", &state.baseline, cidr)),
            action: "add".into(),
            baseline: state.baseline.clone(),
            list: crate::install_profile::lan().into(),
            address: cidr.clone(),
            name: format!("LAN · {cidr}"),
            enabled: Some(true),
        });
        added.push(cidr.clone());
    }
    for row in &group.members {
        let cidr = &row.address;
        if nets.active.contains(cidr) || row.comment == MARKER {
            continue;
        }
        if nets.active.is_empty()
            || row.disabled
            || !row.editable()
            || nets.paused.contains(cidr)
            || explicit(old, cidr)
            || (row.comment != "uvpn-main: base" && row.comment != comment(cidr))
        {
            if address(cidr).is_ok() {
                kept.insert(cidr.clone());
            }
            continue;
        }
        actions.push(Captured {
            id: state.token(row),
            action: "delete".into(),
            baseline: String::new(),
            list: crate::install_profile::lan().into(),
            address: cidr.clone(),
            name: String::new(),
            enabled: None,
        });
        removed.push(cidr.clone());
    }
    validate_captured(&actions)?;
    let mut plan = plan_rows(&state, actions)?;
    for delta in &mut plan {
        if let Operation::Row {
            before: None,
            after: Some(entry),
            ..
        } = &mut delta.0
        {
            entry.comment = comment(&entry.address);
        }
    }
    let mut report = json!({"added":added,"removed":removed,"unchanged":same,"kept":kept,
        "skipped":nets.paused,"management_separated":plan.iter().any(|d|matches!(d.0,Operation::Separate{..}))});
    panel_ports::plan(api, &nets.hosts, &mut plan, &mut report)?;
    // Re-read before the first write, then again before journal publication.
    if !plan.is_empty() && inventory(api)? != nets {
        return Err(CONFLICT);
    }
    Ok((plan, report))
}

pub(crate) fn verify(api: &impl Rest, report: &Value) -> Checked<()> {
    let current = inventory(api)?;
    panel_ports::verify(api, &current.hosts, report)?;
    let after = snapshot(api)?;
    let group = after
        .groups
        .get(crate::install_profile::lan())
        .filter(|g| g.active && (report["management_separated"] != true || g.management.is_empty()))
        .ok_or(CONFLICT)?;
    for name in list(&report["added"])?
        .iter()
        .chain(list(&report["unchanged"])?)
    {
        let addr = name.as_str().ok_or(CONFLICT)?;
        if !current.active.contains(addr) || !group.members.iter().any(|m| m.address == addr) {
            return Err(CONFLICT);
        }
    }
    for name in list(&report["removed"])? {
        let addr = name.as_str().ok_or(CONFLICT)?;
        if current.active.contains(addr)
            || current.paused.contains(addr)
            || group.members.iter().any(|m| m.address == addr)
        {
            return Err(CONFLICT);
        }
    }
    for addr in current.active {
        if !list(&report["kept"])?.iter().any(|a| a == &addr)
            && !group.members.iter().any(|m| m.address == addr)
        {
            return Err(CONFLICT);
        }
    }
    Ok(())
}
