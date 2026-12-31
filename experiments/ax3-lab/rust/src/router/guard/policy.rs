//! The installed Netwatch and its learned scope are read-only. The only
//! writable objects are v1 lock entries and its two emergency DNS targets.
use super::*;

const CLIENTS: &str = "Укажите 1–128 разных частных IPv4-адресов или сетей /24–/32";
const RESOLVER: &str = "Укажите независимый IPv4-адрес резервного DNS или выберите DNS роутера";
const STALE: &str = "Состояние аварийного режима изменилось. Нажмите «Проверить режим»";
const PARTIAL_DNS:&str="Не удалось подтвердить смену DNS. Проверьте цепочку uvpn-guard-dns в RouterOS. Список защиты не менялся";
const PARTIAL_LOCKS:&str="Изменения подтверждены не полностью. Проверьте резервный DNS и список uvpn-guard-lock в RouterOS";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    confirm: bool,
    token: String,
    mode: String,
    locks: Vec<String>,
    dns: String,
}

fn client(text: &str) -> Checked<String> {
    let (a, b) = net_parts(text, true).map_err(|_| CLIENTS)?;
    let address = Ipv4Addr::from(a);
    let canonical = canonical_destination(text).map_err(|_| CLIENTS)?;
    if !address.is_private() || b - a > 255 || (text.contains('/') && canonical != text) {
        return Err(CLIENTS);
    }
    Ok(if a == b {
        address.to_string()
    } else {
        canonical
    })
}
pub(super) fn protections(mode: &str, locks: &[String]) -> Checked<BTreeSet<String>> {
    match mode {
        "open" if locks.is_empty() => Ok(BTreeSet::new()),
        "closed" if locks.is_empty() || locks == [ALL] => Ok(BTreeSet::from([ALL.to_owned()])),
        "individual" if (1..=128).contains(&locks.len()) => {
            let mut out = BTreeSet::new();
            for entry in locks {
                if !out.insert(client(entry)?) {
                    return Err(CLIENTS);
                }
            }
            Ok(out)
        }
        _ => Err(CLIENTS),
    }
}
pub(super) fn binding(row: &Value) -> Checked<(String, String)> {
    if row["list"] != LOCK
        || row["comment"] != OWNER
        || yes(&row["disabled"])
        || yes(&row["dynamic"])
        || yes(&row["invalid"])
        || !matches!(s(row, "timeout"), "" | "none-static")
    {
        return Err(INVALID);
    }
    let address = s(row, "address");
    let key = if address == ALL {
        ALL.into()
    } else {
        client(address)?
    };
    Ok((key, rid(row)?.into()))
}

pub(super) fn resolver(dns: &str) -> Checked<Ipv4Addr> {
    let net = crate::veth::current();
    if dns == "router" {
        return net.gateway.parse().map_err(|_| RESOLVER);
    }
    let addr: Ipv4Addr = dns.parse().map_err(|_| RESOLVER)?;
    if net.contains(addr)
        || addr.is_loopback()
        || addr.is_link_local()
        || matches!(
            addr.octets(),
            [0, ..] | [224..=255, ..] | [198, 18 | 19, ..]
        )
    {
        return Err(RESOLVER);
    }
    Ok(addr)
}

fn single(value: &Value) -> Checked<&Value> {
    if value.is_object() {
        return Ok(value);
    }
    match list(value)?.as_slice() {
        [row] if row.is_object() => Ok(row),
        _ => Err(INVALID),
    }
}
fn uses_container(value: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(uses_container),
        Value::String(values) => values.split(',').any(|text| {
            let host = text
                .trim()
                .trim_start_matches("https://")
                .split(['@', ':', '/'])
                .next();
            host == Some(veth_ip())
        }),
        Value::Null => false,
        _ => true,
    }
}

// A restore can recreate its LAN scope and DNS interception after checking
// the target device. Do not require the old rules to be intact at preflight.
pub(super) fn device(api: &impl Rest, mode: &str) -> Checked<()> {
    limits::owner(api)?;
    if !yes(&single(&api.get("system/device-mode?.proplist=fetch")?)?["fetch"]) {
        return Err("Для работы контроля включите Fetch в RouterOS");
    }
    let links = select::one_of(
        api,
        select::MEMBERS,
        "list,interface,disabled,invalid",
        "list",
        ["LAN", "WAN"],
    )?;
    let active = |r: &Value| !yes(&r["disabled"]) && !yes(&r["invalid"]);
    let links = list(&links)?;
    if !["LAN", "WAN"].iter().all(|&group| {
        links
            .iter()
            .any(|r| active(r) && r["list"] == group && !s(r, "interface").is_empty())
    }) {
        return Err("Проверьте списки LAN, WAN и список адресов клиентов");
    }
    if mode != "open" {
        let defaults =
            api.get("ipv6/route?dst-address=%3A%3A%2F0&.proplist=dst-address,active,disabled")?;
        if list(&defaults)?
            .iter()
            .any(|r| r["dst-address"] != "::/0" || yes(&r["active"]))
        {
            return Err(
                "Сначала защитите IPv6. На роутере есть активный маршрут IPv6 по умолчанию",
            );
        }
    }
    Ok(())
}

pub(super) fn prerequisites(api: &impl Rest, mode: &str) -> Checked<()> {
    device(api, mode)?;
    let scope = select::rows(
        api,
        ACL,
        "list,address,disabled,invalid",
        select::eq("list", crate::install_profile::lan()),
    )?;
    if !list(&scope)?.iter().any(|r| {
        !yes(&r["disabled"]) && !yes(&r["invalid"]) && r["list"] == crate::install_profile::lan() && !s(r, "address").is_empty()
    }) {
        return Err("Проверьте списки LAN, WAN и список адресов клиентов");
    }
    let nat = select::rows(api, NAT, "", select::eq("comment", "uvpn-main: routing"))?;
    let nat = list(&nat)?;
    if nat.len()!=2 || !["tcp","udp"].iter().all(|proto|nat.iter().any(|row| rules::matches(row,&json!({
        "comment":"uvpn-main: routing","chain":"dstnat","action":"dst-nat","in-interface-list":"LAN",
        "src-address-list":crate::install_profile::lan(),"to-addresses":veth_ip(),"protocol":proto,"dst-port":"53","to-ports":"53"
    })))){
        return Err("Проверьте перехват DNS по TCP и UDP в RouterOS")
    }
    Ok(())
}

pub(super) fn check_resolver(api: &impl Rest, dns: &str) -> Checked<()> {
    if dns == "router" {
        let data = api
            .get("ip/dns?.proplist=allow-remote-requests,servers,dynamic-servers,use-doh-server")?;
        let config = single(&data)?;
        if !yes(&config["allow-remote-requests"])
            || ["servers", "dynamic-servers", "use-doh-server"]
                .iter()
                .any(|k| uses_container(&config[*k]))
        {
            return Err("DNS роутера должен принимать запросы из LAN и работать без контейнера");
        }
    }
    Ok(())
}

pub(super) fn apply(
    api: &impl Rest,
    args: &Value,
    check_dns: impl FnOnce(Ipv4Addr) -> Checked<()>,
) -> Checked<Value> {
    let edit: Edit = serde_json::from_value(args.clone())
        .map_err(|_| "Проверьте параметры аварийного режима")?;
    if !edit.confirm {
        return Err("Подтвердите изменение аварийного режима");
    }
    let wanted = protections(&edit.mode, &edit.locks)?;
    let address = resolver(&edit.dns)?;
    api.check_write()?;
    let current = read(api, false)?;
    if current.editable()? != edit.token {
        return Err(STALE);
    }
    if edit.dns == current.dns && current.locks.keys().eq(wanted.iter()) {
        return Ok(current.status);
    }
    prerequisites(api, &edit.mode)?;
    check_resolver(api, &edit.dns)?;
    check_dns(address)?;
    // Re-read after the network round trip, before the first write.
    if read(api, false)?.editable()? != edit.token {
        return Err(STALE);
    }
    if edit.dns != current.dns {
        replace_dns(api, &current, &edit.dns).map_err(|_| PARTIAL_DNS)?;
    }
    replace_locks(api, &current, &edit.dns, &wanted).map_err(|_| PARTIAL_LOCKS)
}

// The only allowed intermediate chain is a prefix of our replacement pair,
// the still-present suffix of the old pair and the original return anchor.
fn staged_dns(
    api: &impl Rest,
    old: &Snapshot,
    dns: &str,
    added: usize,
    retired: usize,
) -> Checked<Vec<String>> {
    // RouterOS may briefly flag a just-added NAT rule as invalid while
    // activating it. Only retry reads, never the PUT or DELETE.
    let mut data = select::rows(api, NAT, "", select::eq("chain", rules::CHAIN))?;
    if retired == 0 && added > 0 {
        for delay in [100, 200, 400, 800, 1000] {
            let rows = list(&data)?;
            if rows.len() != 3 + added || !yes(&rows[added - 1]["invalid"]) {
                break;
            }
            let id = rid(&rows[added - 1])?;
            std::thread::sleep(Duration::from_millis(delay));
            let next = select::rows(api, NAT, "", select::eq("chain", rules::CHAIN))?;
            if next[added - 1][".id"] != id {
                return Err(STALE);
            }
            data = next;
        }
    }
    let rows = list(&data)?;
    let Some((last, rules)) = rows.split_last() else {
        return Err(STALE);
    };
    if rules.len() != added + 2 - retired
        || rid(last)? != old.dns_return
        || !rules::matches(
            last,
            &json!({"comment":OWNER,"chain":rules::CHAIN,"action":"return"}),
        )
    {
        return Err(STALE);
    }
    let protocols = ["tcp", "udp"];
    let mut fresh = Vec::new();
    for (i, row) in rules.iter().enumerate() {
        let id = rid(row)?;
        if i < added {
            if !rules::matches(row, &rules::dns_rule(protocols[i], dns))
                || id == old.dns_return
                || old.redirects.iter().chain(&fresh).any(|s| s == id)
            {
                return Err(STALE);
            }
            fresh.push(id.to_owned());
        } else {
            let j = i - added + retired;
            if id != old.redirects[j]
                || !rules::matches(row, &rules::dns_rule(protocols[j], &old.dns))
            {
                return Err(STALE);
            }
        }
    }
    Ok(fresh)
}

// Never remove an unverified addition on a lost response. Revert only our
// acknowledged ids, while both original active redirects are still intact.
fn undo_dns(api: &impl Rest, old: &Snapshot, dns: &str, mut fresh: Vec<String>) -> Checked<()> {
    while !fresh.is_empty() {
        if staged_dns(api, old, dns, fresh.len(), 0)? != fresh {
            return Err(STALE);
        }
        let id = fresh.pop().ok_or(STALE)?;
        api.send(&format!("{NAT}/{id}"), "DELETE", &Value::Null)?;
    }
    staged_dns(api, old, dns, 0, 0)?;
    Ok(())
}

// New redirects precede the old pair. Never release a single lock before
// both protocols have been read back and confirmed on this installation.
fn replace_dns(api: &impl Rest, old: &Snapshot, dns: &str) -> Checked<()> {
    let mut fresh = Vec::new();
    let mut replace = || -> Checked<()> {
        for protocol in ["tcp", "udp"] {
            let mut row = rules::dns_rule(protocol, dns);
            row["place-before"] = old.redirects[0].clone().into();
            api.send(NAT, "PUT", &row)?;
            let added = staged_dns(api, old, dns, fresh.len() + 1, 0)?;
            if !added.starts_with(&fresh) {
                return Err(STALE);
            }
            fresh = added;
        }
        for (i, id) in old.redirects.iter().enumerate() {
            if i > 0 && staged_dns(api, old, dns, 2, i)? != fresh {
                return Err(STALE);
            }
            api.send(&format!("{NAT}/{id}"), "DELETE", &Value::Null)?;
        }
        Ok(())
    };
    if replace().is_err() {
        let _ = undo_dns(api, old, dns, fresh);
        return Err(PARTIAL_DNS);
    }
    let now = read(api, false)?;
    now.editable()?;
    if now.identity != old.identity
        || now.locks != old.locks
        || now.dns != dns
        || now.redirects.as_slice() != fresh.as_slice()
    {
        return Err(STALE);
    }
    Ok(())
}

fn replace_locks(
    api: &impl Rest,
    old: &Snapshot,
    dns: &str,
    wanted: &BTreeSet<String>,
) -> Checked<Value> {
    for address in wanted.iter().filter(|v| !old.locks.contains_key(*v)) {
        api.send(
            ACL,
            "PUT",
            &json!({"list":LOCK,"address":address,"comment":OWNER}),
        )?;
    }
    let staged = read(api, true)?;
    staged.editable()?;
    if staged.identity != old.identity
        || staged.dns != dns
        || old
            .locks
            .iter()
            .any(|(k, id)| staged.locks.get(k) != Some(id))
        || wanted.iter().any(|k| !staged.locks.contains_key(k))
        || staged
            .locks
            .keys()
            .any(|k| !old.locks.contains_key(k) && !wanted.contains(k))
    {
        return Err(STALE);
    }
    let mut expected = staged.locks.clone();
    for (address, id) in old.locks.iter().filter(|(k, _)| !wanted.contains(*k)) {
        // IDs may be reused. Verify ownership and all replacement protections
        // immediately before each removal, even when a batch is interrupted.
        let data = select::rows(api, ACL, select::ACL_FIELDS, select::eq("list", LOCK))?;
        let rows = list(&data)?;
        if rows.len() != expected.len()
            || rows
                .iter()
                .map(binding)
                .collect::<Checked<BTreeMap<_, _>>>()?
                != expected
        {
            return Err(STALE);
        }
        api.send(&format!("{ACL}/{id}"), "DELETE", &Value::Null)?;
        expected.remove(address);
    }
    let now = read(api, false)?;
    now.editable()?;
    if now.identity != old.identity
        || now.redirects != staged.redirects
        || now.dns != dns
        || now.locks != expected
    {
        return Err(STALE);
    }
    Ok(now.status)
}
