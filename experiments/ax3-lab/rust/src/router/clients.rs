//! Explicit edits of the DNS ingress address lists. The router's row IDs and
//! writable REST paths are resolved only from the current, verified snapshot.
use super::*;
#[path = "lan_sync.rs"]
pub(super) mod lan_sync;
#[path = "panel_ports.rs"]
pub(in crate::router) mod panel_ports;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const NAT: &str = "ip/firewall/nat";
const FILTER: &str = "ip/firewall/filter";
const MARKER: &str = "uvpn-main: clients list marker";
const PREFIX: &str = "uvpn-main: client ";
const ADMIN: &str = "uvpn-main-management";
const STALE: &str = "Состав или привязки клиентов RouterOS изменились. Обновите список и черновик";
const BAD: &str = "Проверьте параметры записи клиента RouterOS";
const LOCKED: &str = "Эту запись RouterOS можно только просматривать";
const SHARE: &str = "Не удалось безопасно отделить список доступа к управлению RouterOS";
const DUP: &str = "В этом списке RouterOS уже есть такой адрес";
static CACHE: Mutex<Option<Value>> = Mutex::new(None);

fn digest(v: impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&v).unwrap_or_default())
    )
}
fn hash(v: &str) -> bool {
    v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
}
fn title(v: &str) -> bool {
    !v.trim().is_empty()
        && v.chars().count() <= 100
        && !v.chars().any(char::is_control)
        && !v.starts_with('!')
}
fn address(raw: &str) -> Checked<String> {
    let value = raw.trim();
    let (a, z) = if let Some((a, b)) = value.split_once('-') {
        let a = u32::from(a.parse::<Ipv4Addr>().map_err(|_| BAD)?);
        let b = u32::from(b.parse::<Ipv4Addr>().map_err(|_| BAD)?);
        if a > b {
            return Err(BAD);
        }
        (a, b)
    } else {
        net_parts(value, true)?
    };
    if a == 0
        || z >= 0xe0000000
        || overlaps((a, z), net_parts("127.0.0.0/8", true)?)
        || overlaps((a, z), net_parts(&crate::veth::current().network, true)?)
    {
        return Err(BAD);
    }
    if a == z {
        return Ok(Ipv4Addr::from(a).to_string());
    }
    Ok(value.into())
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Captured {
    id: String,
    action: String,
    #[serde(default)]
    baseline: String,
    #[serde(default)]
    list: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}
pub(crate) fn validate_captured(actions: &[Captured]) -> Checked<()> {
    let mut ids = BTreeSet::new();
    if actions.len() > 512 {
        return Err("За одно применение доступно до 512 операций с клиентами RouterOS");
    }
    for a in actions {
        if !hash(&a.id)
            || !ids.insert(&a.id)
            || !matches!(a.action.as_str(), "add" | "edit" | "delete")
        {
            return Err(BAD);
        }
        if a.action == "delete" {
            continue;
        }
        if a.action == "add" && !hash(&a.baseline)
            || !title(&a.list)
            || a.enabled.is_none()
            || a.name.chars().count() > 100
            || a.name.chars().any(char::is_control)
        {
            return Err(BAD);
        }
        address(&a.address)?;
    }
    Ok(())
}
pub(super) fn requests(data: &Value) -> Checked<Vec<Captured>> {
    if data["captured"].is_null() {
        return Ok(vec![]);
    }
    let ops = Vec::<Captured>::deserialize(&data["captured"]).map_err(|_| BAD)?;
    validate_captured(&ops)?;
    Ok(ops)
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Entry {
    id: String,
    list: String,
    address: String,
    comment: String,
    disabled: bool,
    dynamic: bool,
    readonly: bool,
}
impl Entry {
    fn from(r: &Value) -> Self {
        let raw = s(r, "address");
        let parsed = address(raw);
        let dynamic = yes(&r["dynamic"]);
        let comment = s(r, "comment");
        let readonly = dynamic
            || yes(&r["invalid"])
            || rid(r).is_err()
            || !matches!(s(r, "timeout"), "" | "none" | "none-static")
            || comment == MARKER
            || comment.starts_with("uvpn-main: rust clients ")
            || parsed.is_err();
        Self {
            id: s(r, ".id").into(),
            list: s(r, "list").into(),
            address: parsed.unwrap_or_else(|_| raw.into()),
            comment: comment.into(),
            disabled: yes(&r["disabled"]),
            dynamic,
            readonly,
        }
    }
    fn name(&self) -> &str {
        self.comment
            .strip_prefix(PREFIX)
            .and_then(|v| v.split_once(" | "))
            .filter(|(token, _)| hash(token))
            .map_or(&self.comment, |(_, n)| n)
    }
    fn editable(&self) -> bool {
        !self.readonly
            && self.name().chars().count() <= 100
            && !self.name().chars().any(char::is_control)
    }
    fn signature(&self) -> (&str, &str, bool, bool) {
        (&self.address, &self.comment, self.disabled, self.dynamic)
    }
    fn payload(&self) -> Value {
        json!({"list":self.list,"address":self.address,"comment":self.comment,"disabled":self.disabled})
    }
    fn path(&self) -> Checked<String> {
        rid(&json!({".id":self.id}))?;
        Ok(format!("{ACL}/{}", self.id))
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Binding {
    nat: bool,
    id: String,
    signature: String,
}
impl Binding {
    fn from(nat: bool, row: &Value) -> Self {
        // Counters can change between the preview and the transaction.
        let fields: BTreeMap<_, _> = row
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(k, _)| {
                !matches!(
                    k.as_str(),
                    "src-address-list" | "bytes" | "packets" | "last-logged" | "last-seen"
                )
            })
            .collect();
        Self {
            nat,
            id: s(row, ".id").into(),
            signature: digest(fields),
        }
    }
    fn table(&self) -> &'static str {
        if self.nat {
            NAT
        } else {
            FILTER
        }
    }
    fn current(&self, api: &impl Rest) -> Checked<String> {
        // Binding signatures include every nonvolatile field, including
        // matchers introduced by a newer RouterOS. Keep the entire pinned row.
        rid(&json!({".id":self.id}))?;
        let rows = select::rows(api, self.table(), "", select::eq(".id", &self.id))?;
        let [row] = list(&rows)?.as_slice() else { return Err(STALE) };
        rid(row)?;
        if Self::from(self.nat, row) != *self {
            return Err(STALE);
        }
        Ok(s(row, "src-address-list").into())
    }
    fn switch(&self, api: &impl Rest, from: &str, to: &str, undo: bool) -> Checked<()> {
        let current = self.current(api)?;
        if current == to && undo {
            return Ok(());
        }
        if current != from {
            return Err(STALE);
        }
        api.send(
            &format!("{}/{}", self.table(), self.id),
            "PATCH",
            &json!({"src-address-list":to}),
        )?;
        if self.current(api)? != to {
            return Err(SHARE);
        }
        Ok(())
    }
}
fn admin_name(list: &str) -> String {
    if list == crate::install_profile::lan() {
        ADMIN.into()
    } else {
        format!(
            "uvpn-management-{}",
            &format!("{:x}", Sha256::digest(list.as_bytes()))[..12]
        )
    }
}
fn port(v: &Value, p: &str) -> bool {
    v == p || v.as_u64().is_some_and(|n| n.to_string() == p)
}
fn client_dns_filter(r: &Value) -> bool {
    r["chain"] == "uvpn-main-in" && r["action"] == "accept"
        && r["comment"] == "uvpn-main: base"
        && matches!(s(r,"protocol"), "tcp" | "udp") && port(&r["dst-port"], "53")
}
fn managed(nat: bool, r: &Value) -> bool {
    if nat {
        r["action"] == "dst-nat"
            && r["to-addresses"] == veth_ip()
            && ["9090", "9091"].iter().any(|t| port(&r["to-ports"], t))
    } else {
        r["action"] == "accept" && s(r, "comment").starts_with("uvpn-main: base")
    }
}
#[derive(Serialize, Default)]
struct Group {
    active: bool,
    interfaces: BTreeSet<String>,
    routes: Vec<Binding>,
    management: Vec<Binding>,
    members: Vec<Entry>,
    blocked: bool,
}
struct State {
    groups: BTreeMap<String, Group>,
    baseline: String,
}
fn acl<'a>(api: &impl Rest, names: impl IntoIterator<Item = &'a str>) -> Checked<Vec<Entry>> {
    let data = select::one_of(api, ACL, select::ACL_FIELDS, "list", names)?;
    Ok(list(&data)?.iter().map(Entry::from).collect())
}
#[cfg(test)]
pub(super) fn group_count(api: &impl Rest) -> Checked<usize> {
    Ok(snapshot(api)?.groups.len())
}
fn snapshot(api: &impl Rest) -> Checked<State> {
    // Discovery, management and undo use the same unabridged binding
    // signature. Only DNAT to the current container can own a DNS group.
    let nat = select::rows(api, NAT, "", vec![
        "action=dst-nat".into(), format!("to-addresses={}", veth_ip()),
        "#&".into(), "src-address-list".into(), "#&".into(),
    ])?;
    let mut groups = BTreeMap::<String, Group>::new();
    let mut used = BTreeSet::new();
    for row in list(&nat)? {
        let name = s(row, "src-address-list");
        if row["action"] != "dst-nat"
            || row["chain"] != "dstnat"
            || row["to-addresses"] != veth_ip()
            || !port(&row["dst-port"], "53")
            || !(row["to-ports"].is_null() || row["to-ports"] == "" || port(&row["to-ports"], "53"))
            || !title(name)
            || name == VETH_REQUEST
            || name.starts_with("uvpn-rc-")
        {
            continue;
        }
        let entry = groups.entry(name.into()).or_default();
        let interface = ["in-interface-list", "in-interface"]
            .iter()
            .map(|k| s(row, k))
            .find(|x| !x.is_empty())
            .unwrap_or("Все");
        entry.interfaces.insert(interface.into());
        entry.active |= !yes(&row["disabled"]) && !yes(&row["invalid"]);
        entry.routes.push(Binding::from(true, row));
        entry.blocked |= rid(row).is_err() || yes(&row["dynamic"]);
    }
    if groups.is_empty() {
        let group = groups.entry(crate::install_profile::lan().into()).or_default();
        group.interfaces.insert("LAN".into());
        group.blocked = true;
    }
    let filter = select::one_of(api, FILTER, "", "src-address-list", groups.keys().map(String::as_str))?;
    for (nat, rows) in [(true, &nat), (false, &filter)] {
        for row in list(rows)? {
            let name = s(row, "src-address-list");
            let Some(group) = groups.get_mut(name) else {
                continue;
            };
            // The installer tags panel access and DNS alike. Only management
            // may move to the isolated ACL. DNS must follow new LAN clients.
            if !nat && client_dns_filter(row) {
                group.routes.push(Binding::from(false,row));
            } else if managed(nat, row) {
                group.management.push(Binding::from(nat, row));
                group.blocked |= rid(row).is_err() || yes(&row["dynamic"]);
            } else if !nat
                && row["action"] == "accept"
                && row["chain"] == "forward"
                && crate::install_profile::current().service_link(s(row,"out-interface"))
            {
                group.routes.push(Binding::from(nat, row))
            }
        }
    }
    // Before splitting DNS and management check ALL references, including
    // negations and rules writing to a list. No rule payload is needed here.
    let mut names: BTreeSet<_> = groups.keys().cloned().collect();
    let management: BTreeSet<_> = groups.iter().filter(|(_, g)| !g.management.is_empty())
        .map(|(name, _)| admin_name(name)).collect();
    for table in [NAT, FILTER] {
        used.extend(select::used_management(api, table, &management)?);
    }
    names.extend(management);
    for row in acl(api, names.iter().map(String::as_str))? {
        used.insert(row.list.clone());
        if let Some(group) = groups.get_mut(&row.list) {
            group.members.push(row)
        }
    }
    for (name, g) in &mut groups {
        g.members.sort();
        g.routes.sort();
        g.management.sort();
        if !g.management.is_empty() {
            g.blocked |= g.members.is_empty()
                || used.contains(&admin_name(name))
                || g.members
                    .iter()
                    .any(|r| r.dynamic || r.readonly && r.comment != MARKER)
                || g.members.len() > 512;
        }
    }
    Ok(State {
        baseline: digest(&groups),
        groups,
    })
}
impl State {
    fn token(&self, e: &Entry) -> String {
        digest((&self.baseline, &e.id, &e.list))
    }
    fn view(&self) -> Value {
        let mut lists = json!({});
        let mut clients = Vec::new();
        let mut protected = Vec::new();
        for (name, g) in &self.groups {
            let shared = !g.management.is_empty();
            if shared {
                protected.push(name)
            }
            lists[name] = json!({"interfaces":g.interfaces,"protected":shared,"active":g.active,"editable":!g.blocked});
            for row in &g.members {
                if row.comment == MARKER {
                    continue;
                }
                let editable = !g.blocked && row.editable();
                clients.push(json!({"id":self.token(row),"address":row.address,"list":name,"name":row.name(),"enabled":!row.disabled,"active":g.active&&!row.disabled,
                    "protected":shared,"dynamic":row.dynamic,"interfaces":g.interfaces,"editable":editable,"readonly":!editable}))
            }
        }
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        json!({"ok":true,"live":true,"observed":at,"baseline":self.baseline,"clients":clients,"lists":lists,"protected":protected})
    }
}
pub(super) fn clients() -> Checked<Value> {
    let current = Session::new()
        .and_then(|api| snapshot(&api))
        .map(|s| s.view());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    match current {
        Ok(v) => {
            *cache = Some(v.clone());
            Ok(v)
        }
        Err(e) => {
            let mut view = cache.clone().ok_or(e)?;
            view["live"] = false.into();
            view["error"] = e.into();
            Ok(view)
        }
    }
}

// The inverse journal records only affected rows and a digest of every rule
// being moved. A browser cannot supply a raw RouterOS ID or an arbitrary path.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Delta(Operation);
#[derive(Clone, Serialize, Deserialize)]
enum Operation {
    PanelPort(panel_ports::Change),
    Separate {
        list: String,
        bindings: Vec<Binding>,
        members: Vec<Entry>,
        nonce: String,
    },
    Row {
        routes: String,
        before: Option<Entry>,
        after: Option<Entry>,
    },
}
impl Delta {
    pub(super) fn display(&self) -> Value {
        match &self.0 {
            Operation::PanelPort(op) => op.display(),
            Operation::Separate { list, .. } => {
                json!({"what":"Доступ к управлению","key":list,"action":"Выделить отдельный список","to":admin_name(list)})
            }
            Operation::Row { before, after, .. } => {
                let row = after.as_ref().or(before.as_ref());
                let action = match (before, after) {
                    (_, None) => "Удалить",
                    (None, _) => "Добавить",
                    (Some(a), Some(b)) if a.disabled != b.disabled => {
                        if b.disabled {
                            "Отключить"
                        } else {
                            "Включить"
                        }
                    }
                    _ => "Изменить",
                };
                json!({"what":"Клиент RouterOS","key":row.map(|r|&r.list),"from":before.as_ref().map(|r|&r.address),"to":after.as_ref().map(|r|&r.address),"action":action})
            }
        }
    }
}
pub(super) fn plan(api: &impl Rest, data: &Value) -> Checked<Vec<Delta>> {
    let actions = requests(data)?;
    if actions.is_empty() {
        return Ok(vec![]);
    }
    let state = snapshot(api)?;
    plan_rows(&state,actions)
}

fn plan_rows(state:&State,actions:Vec<Captured>) -> Checked<Vec<Delta>> {
    let mut changes = vec![];
    let mut touched = BTreeSet::new();
    let mut seen = BTreeSet::<(String, String)>::new();
    for a in actions {
        let before = if a.action == "add" {
            if a.baseline != state.baseline {
                return Err(STALE);
            }
            None
        } else {
            let entry = state
                .groups
                .values()
                .flat_map(|g| g.members.iter())
                .find(|r| state.token(r) == a.id)
                .ok_or(STALE)?;
            if !entry.editable() {
                return Err(LOCKED);
            }
            if a.action == "edit" && (entry.list != a.list || entry.name() != a.name) {
                return Err("Список и комментарий RouterOS изменять нельзя");
            }
            Some(entry.clone())
        };
        let name = before
            .as_ref()
            .map_or_else(|| a.list.clone(), |r| r.list.clone());
        let group = state.groups.get(&name).ok_or(STALE)?;
        if group.blocked {
            return Err(if group.management.is_empty() {
                LOCKED
            } else {
                SHARE
            });
        }
        let after = if a.action == "delete" {
            None
        } else {
            let addr = address(&a.address)?;
            let id = before.as_ref().map(|r| r.id.clone()).unwrap_or_default();
            if !seen.insert((name.clone(), addr.clone()))
                || group
                    .members
                    .iter()
                    .any(|r| r.address == addr && r.id != id)
            {
                return Err(DUP);
            }
            let token = digest((&state.baseline, &a.id, &name, &addr));
            let comment = before.as_ref().map_or_else(
                || format!("{PREFIX}{token} | {}", a.name),
                |r| r.comment.clone(),
            );
            Some(Entry {
                id,
                list: name.clone(),
                address: addr,
                comment,
                disabled: !a.enabled.ok_or(BAD)?,
                dynamic: false,
                readonly: false,
            })
        };
        if before == after {
            continue;
        }
        touched.insert(name);
        changes.push(Delta(Operation::Row {
            routes: digest(&group.routes),
            before,
            after,
        }));
    }
    let mut result = Vec::new();
    for name in touched {
        let g = &state.groups[&name];
        if g.management.is_empty() {
            continue;
        }
        let nonce = digest((&name, g));
        result.push(Delta(Operation::Separate {
            list: name,
            members: g.members.clone(),
            bindings: g.management.clone(),
            nonce,
        }));
    }
    // Preserve a nonempty ACL until any replacements have been installed.
    changes.sort_by_key(|d| matches!(d.0, Operation::Row { after: None, .. }));
    result.extend(changes);
    Ok(result)
}
fn same(actual: &[Entry], expected: &[Entry]) -> bool {
    let mut a: Vec<_> = actual.iter().map(Entry::signature).collect();
    let mut b: Vec<_> = expected.iter().map(Entry::signature).collect();
    a.sort();
    b.sort();
    a == b
}
fn named(rows: &[Entry], name: &str) -> Vec<Entry> {
    rows.iter().filter(|r| r.list == name).cloned().collect()
}
fn separate(
    api: &impl Rest,
    name: &str,
    bindings: &[Binding],
    members: &[Entry],
    nonce: &str,
    undo: bool,
) -> Checked<()> {
    let target = admin_name(name);
    if !hash(nonce) || bindings.is_empty() || name == target || members.is_empty() {
        return Err(SHARE);
    }
    if !undo {
        let state = snapshot(api)?;
        let group = state.groups.get(name).ok_or(STALE)?;
        if group.blocked || digest((name, group)) != nonce {
            return Err(STALE);
        }
    }
    let copies: Vec<_> = members
        .iter()
        .enumerate()
        .map(|(i, row)| Entry {
            id: String::new(),
            list: target.clone(),
            comment: format!("uvpn-main: management {nonce} {i}"),
            ..row.clone()
        })
        .collect();
    let rows = acl(api, [name, &target])?;
    let original = named(&rows, name);
    let cloned = named(&rows, &target);
    if undo {
        // Never point management back to an ACL that is missing members.
        if !same(&original, members) {
            return Err(SHARE);
        }
        for b in bindings {
            b.switch(api, &target, name, true)?
        }
        for row in cloned {
            if copies.iter().any(|x| x.signature() == row.signature()) {
                api.send(&row.path()?, "DELETE", &Value::Null)?;
            }
        }
        return Ok(());
    }
    if !cloned.is_empty() || !same(&original, members) {
        return Err(SHARE);
    }
    for copy in &copies {
        api.send(ACL, "PUT", &copy.payload())?;
    }
    let current = acl(api, [name, &target])?;
    if !same(&named(&current, &target), &copies) || !same(&named(&current, name), members) {
        return Err(SHARE);
    }
    for b in bindings {
        b.switch(api, name, &target, false)?
    }
    let current = snapshot(api)?;
    let group = current.groups.get(name).ok_or(SHARE)?;
    if !group.management.is_empty()
        || !same(&group.members, members)
        || !same(&named(&acl(api, [target.as_str()])?, &target), &copies)
    {
        return Err(SHARE);
    }
    for b in bindings {
        if b.current(api)? != target {
            return Err(SHARE);
        }
    }
    Ok(())
}
fn alter(
    api: &impl Rest,
    before: Option<&Entry>,
    after: Option<&Entry>,
    routes: Option<&str>,
) -> Checked<()> {
    let entry = before.or(after).ok_or(BAD)?;
    let undo = routes.is_none();
    let list = if let Some(expected) = routes {
        // Use the same fresh snapshot for membership and binding checks.
        let mut current = snapshot(api)?;
        let group = current.groups.remove(&entry.list).ok_or(STALE)?;
        if group.blocked || !group.management.is_empty() {
            return Err(SHARE);
        }
        if digest(group.routes) != expected {
            return Err(STALE);
        }
        group.members
    } else {
        named(&acl(api, [entry.list.as_str()])?, &entry.list)
    };
    let expected = |v: &Entry| {
        list.iter()
            .find(|r| r.signature() == v.signature() && (v.id.is_empty() || v.id == r.id))
    };
    if undo {
        if let Some(target) = after {
            if list.iter().any(|r| {
                r.signature() == target.signature() && (before.is_none() || target.id == r.id)
            }) {
                return Ok(());
            }
        } else if let Some(old) = before {
            if expected(old).is_none() {
                if list.iter().any(|r| (!old.id.is_empty() && old.id==r.id) || old.address==r.address) {
                    return Err(STALE);
                }
                return Ok(());
            }
        }
    }
    if let Some(target) = after {
        if list
            .iter()
            .any(|r| r.address == target.address && before.is_none_or(|old| r.id != old.id))
        {
            return Err(DUP);
        }
    }
    match (before, after) {
        (Some(old), next) => {
            let actual = expected(old).ok_or(STALE)?;
            if actual.readonly {
                return Err(LOCKED);
            }
            if let Some(next) = next {
                if actual.id != next.id
                    || actual.comment != next.comment
                    || actual.list != next.list
                {
                    return Err(STALE);
                }
                api.send(
                    &actual.path()?,
                    "PATCH",
                    &json!({"address":next.address,"disabled":next.disabled}),
                )?;
            } else {
                api.send(&actual.path()?, "DELETE", &Value::Null)?;
            }
        }
        (None, Some(next)) => {
            api.send(ACL, "PUT", &next.payload())?;
        }
        _ => return Err(BAD),
    }
    let check = named(&acl(api, [entry.list.as_str()])?, &entry.list);
    if let Some(next) = after {
        if !check
            .iter()
            .any(|r| r.signature() == next.signature() && (before.is_none() || r.id == next.id))
        {
            return Err(STALE);
        }
    } else if check.iter().any(|r| r.signature() == entry.signature()) {
        return Err(STALE);
    }
    Ok(())
}
pub(super) fn execute(api: &impl Rest, delta: &Delta, undo: bool) -> Checked<()> {
    api.phase(match &delta.0 {
        Operation::PanelPort(_) => "доступ к панели",
        Operation::Separate { .. } => "разделение списков доступа",
        Operation::Row { .. } => "изменение записи списка адресов",
    });
    match &delta.0 {
        Operation::PanelPort(op) => op.execute(api, undo),
        Operation::Separate {
            list,
            bindings,
            members,
            nonce,
        } => separate(api, list, bindings, members, nonce, undo),
        Operation::Row { before, after, .. } if undo => {
            alter(api, after.as_ref(), before.as_ref(), None)
        }
        Operation::Row {
            before,
            after,
            routes,
        } => alter(api, before.as_ref(), after.as_ref(), Some(routes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    const LAN: &str = "uvpn-main-lan";
    #[test]
    fn service_network_is_never_an_editable_client_or_a_client_list() {
        let net = crate::veth::current();
        let (lo, hi) = net_parts(&net.network, true).unwrap();
        let span = format!("{}-{}", Ipv4Addr::from(lo), Ipv4Addr::from(hi));
        for value in [&net.ip, &net.gateway, &net.network, &span] {
            assert!(address(value).is_err(), "{value}");
            assert!(!Entry::from(&json!({".id":"*C","address":value})).editable());
        }
        let api = Mock::new();
        api.db.borrow_mut()[NAT][0]["src-address-list"] = VETH_REQUEST.into();
        assert!(!snapshot(&api).unwrap().groups.contains_key(VETH_REQUEST));
    }

    struct Mock {
        db: RefCell<Value>,
        sequence: Cell<usize>,
        fail: Cell<usize>,
    }
    impl Mock {
        fn new() -> Self {
            Self {
                db: RefCell::new(json!({
                    (NAT):[
                        {".id":"*1","chain":"dstnat","action":"dst-nat","dst-port":"53","to-ports":"53","src-address-list":LAN,"in-interface-list":"LAN","to-addresses":veth_ip()},
                        {".id":"*2","chain":"dstnat","action":"dst-nat","dst-port":53,"to-ports":53,"src-address-list":LAN,"in-interface":"bridge","to-addresses":veth_ip(),"disabled":true},
                        {".id":"*3","chain":"dstnat","action":"dst-nat","dst-port":"19091","to-ports":"9091","src-address-list":LAN,"to-addresses":veth_ip()}
                    ],
                    (FILTER):[
                        {".id":"*4","chain":"forward","action":"accept","src-address-list":LAN,"comment":"uvpn-main: base administration"},
                        {".id":"*5","chain":"forward","action":"accept","src-address-list":LAN,"out-interface":"uvpn-main-br"}
                    ],
                    (ACL):[
                        {".id":"*6","list":LAN,"address":"10.0.0.35","comment":"PC"},
                        {".id":"*7","list":"private","address":"10.0.0.66","comment":"external"},
                        {".id":"*8","list":LAN,"address":"0.0.0.0","comment":MARKER,"disabled":"true"}
                    ]
                })),
                sequence: Cell::new(0),
                fail: Cell::new(usize::MAX),
            }
        }
        fn view(&self) -> Value {
            snapshot(self).unwrap().view()
        }
        fn edit(&self) -> Value {
            json!({"captured":[{"id":self.view()["clients"][0]["id"],"action":"edit","list":LAN,"name":"PC","address":"10.0.0.35","enabled":false}]})
        }
        fn check_access(&self) {
            let rows = self.db.borrow();
            for binding in [&rows[NAT][2], &rows[FILTER][0]] {
                assert!(rows[ACL]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["list"] == binding["src-address-list"]
                        && r["address"] == "10.0.0.35"
                        && !yes(&r["disabled"])));
            }
        }
        fn restored(&self) {
            self.check_access();
            let rows = self.db.borrow();
            assert_eq!(rows[NAT][2]["src-address-list"], LAN);
            assert_eq!(rows[FILTER][0]["src-address-list"], LAN);
            assert_eq!(rows[ACL].as_array().unwrap().len(), 3);
            assert!(rows[ACL]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["comment"] == "external" && r["list"] == "private"))
        }
    }
    impl Rest for Mock {
        fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
            if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
            if method == "GET" {
                return Ok(self.db.borrow()[path].clone());
            }
            let i = self.sequence.get() + 1;
            self.sequence.set(i);
            if self.fail.get() == i {
                return Err("Mock interrupted");
            }
            let mut rows = self.db.borrow_mut();
            if method == "PUT" {
                assert!(matches!(path, ACL | NAT));
                let mut row = body.clone();
                row[".id"] = format!("*{:X}", 0xF0 + i).into();
                rows[path].as_array_mut().unwrap().push(row);
            } else {
                let (table, id) = path.rsplit_once('/').unwrap();
                let entries = rows[table].as_array_mut().unwrap();
                let index = entries
                    .iter()
                    .position(|v| v[".id"] == id)
                    .ok_or("missing")?;
                match method {
                    "PATCH" => {
                        for (k, v) in body.as_object().unwrap() {
                            entries[index][k] = v.clone()
                        }
                    }
                    "DELETE" => {
                        entries.remove(index);
                    }
                    _ => panic!("unexpected method"),
                }
            }
            drop(rows);
            self.check_access();
            Ok(Value::Null)
        }
    }
    #[test]
    fn sync_only_reconciles_owned_networks_and_preserves_management() {
        let api = Mock::new();
        {
            let mut rows = api.db.borrow_mut();
            rows["ip/service"] = json!([]);
            rows[NAT][2]["dst-address"] = "10.0.0.250".into();
            rows["interface/list/member"] = json!([
                {"list":"LAN","interface":"bridge"},{"list":"LAN","interface":"guests"},
                {"list":"WAN","interface":"ether1"},{"list":"LAN","interface":"ether1"}
            ]);
            rows["ip/address"] = json!([
                {"interface":"bridge","address":"10.0.0.253/24","network":"10.0.0.0"},
                {"interface":"bridge","address":"10.0.0.1/24"},
                {"interface":"guests","address":"192.168.88.1/24"},
                {"interface":"ether1","address":"192.168.66.1/24"},
                {"interface":"bridge","address":"172.31.41.2/24"},
                {"interface":"bridge","address":"10.99.0.1/24","disabled":"true"}
            ]);
            for protocol in ["udp", "tcp"] {
                let id = if protocol=="udp" {"*E"} else {"*F"};
                rows[FILTER].as_array_mut().unwrap().push(json!({
                    ".id":id,"chain":"uvpn-main-in","protocol":protocol,"dst-port":"53",
                    "src-address-list":LAN,"comment":"uvpn-main: base","action":"accept"
                }));
            }
            rows[ACL].as_array_mut().unwrap().extend([
                json!({".id":"*9","address":"10.0.0.0/24","comment":"uvpn-main: base","list":LAN}),
                json!({".id":"*A","address":"192.168.77.0/24","comment":"uvpn-main: base","list":LAN}),
                json!({".id":"*B","address":"10.99.0.0/24","comment":"uvpn-main: base","list":LAN}),
                json!({".id":"*C","address":"10.55.0.0/24","comment":"uvpn-main: base","list":LAN})
            ]);
        }
        let config=json!({"modules":{"network":{"clients":[{"address":"10.55.0.0/24","route":"DIRECT"}]}}});
        let (changes,report)=lan_sync::prepare(&api,&config).unwrap();
        assert_eq!(report["added"],json!(["192.168.88.0/24"]));
        assert_eq!(report["panel_added"],json!(["10.0.0.1","10.0.0.253","192.168.88.1"]));
        assert_eq!(report["removed"],json!(["192.168.77.0/24"]));
        assert_eq!(report["unchanged"],json!(["10.0.0.0/24"]));
        assert_eq!(report["management_separated"],true);
        assert_eq!(report["kept"],json!(["10.0.0.35","10.55.0.0/24","10.99.0.0/24"]));
        for op in &changes {execute(&api,op,false).unwrap();}
        lan_sync::verify(&api,&report).unwrap();
        assert_eq!(api.db.borrow()[FILTER].as_array().unwrap().iter()
            .filter(|f| f["src-address-list"]==LAN && client_dns_filter(f)).count(), 2);
        assert!(lan_sync::prepare(&api,&config).unwrap().0.is_empty());
        assert!(!api.db.borrow()[ACL].as_array().unwrap().iter().any(|r|r["list"]==ADMIN && r["address"]=="192.168.88.0/24"));
        api.db.borrow_mut()["ip/address"].as_array_mut().unwrap().remove(2);
        let (remove,r)=lan_sync::prepare(&api,&config).unwrap();
        assert_eq!(r["removed"],json!(["192.168.88.0/24"]));
        assert_eq!(r["panel_removed"],json!(["192.168.88.1"]));
        assert_eq!(remove.len(),2);
        for op in &remove {execute(&api,op,false).unwrap();}
        lan_sync::verify(&api,&r).unwrap();
        api.check_access();
    }

    #[test]
    fn panel_sync_replaces_an_alias_in_one_subnet_and_can_roll_back() {
        let api = Mock::new();
        {
            let mut rows = api.db.borrow_mut();
            rows["interface/list/member"]=json!([{"list":"LAN","interface":"bridge"}]);
            rows["ip/service"]=json!([{"port":"19091","disabled":true}]);
            rows["ip/address"]=json!([
                {"interface":"bridge","address":"10.0.0.253/24"},
                {"interface":"bridge","address":"10.0.0.2/24"},
                {"interface":"bridge","address":"10.0.0.2/24"}]);
            rows[ACL].as_array_mut().unwrap().push(json!({".id":"*C","list":LAN,
                "address":"10.0.0.0/24","comment":"uvpn-main: base"}));
            rows[NAT][2]["dst-address"]="10.0.0.250".into();
            for (id,addr) in [("*E","10.0.0.253"),("*F","10.0.0.1")] {
                rows[NAT].as_array_mut().unwrap().push(json!({".id":id,"comment":"uvpn-main: base",
                    "chain":"dstnat","action":"dst-nat","in-interface-list":"LAN","protocol":"tcp",
                    "dst-address":addr,"dst-port":19091,"to-addresses":veth_ip(),"to-ports":9091,
                    "disabled":"false","dynamic":false,"invalid":false,"bytes":"5","packets":"1"}));
            }
        }
        let (ops,report)=lan_sync::prepare(&api,&json!({})).unwrap();
        assert_eq!(report["added"],json!([]));
        assert_eq!(report["removed"],json!([]));
        assert_eq!(report["panel_added"],json!(["10.0.0.2"]));
        assert_eq!(report["panel_removed"],json!(["10.0.0.1"]));
        assert_eq!(report["panel_unchanged"],json!(["10.0.0.253"]));
        assert_eq!(ops.len(),2);
        for op in &ops {execute(&api,op,false).unwrap();}
        lan_sync::verify(&api,&report).unwrap();
        assert!(lan_sync::prepare(&api,&Value::Null).unwrap().0.is_empty());
        for _ in 0..2 {
            for op in ops.iter().rev(){execute(&api,op,true).unwrap();}
        }
        let (_,again)=lan_sync::prepare(&api,&Value::Null).unwrap();
        assert_eq!(again,report);
        api.check_access();
    }

    #[test]
    fn panel_sync_respects_filtered_foreign_disabled_and_conflicting_forwards() {
        let api=Mock::new();
        {
            let mut rows=api.db.borrow_mut();
            rows["interface/list/member"]=json!([{"list":"LAN","interface":"bridge"}]);
            rows["ip/service"]=json!([]);
            rows["ip/address"]=json!([{"interface":"bridge","address":"10.0.0.253/24"}]);
        }
        let (_,report)=lan_sync::prepare(&api,&Value::Null).unwrap();
        assert_eq!(report["panel_conflicts"],json!(["10.0.0.253"]));
        let mut restricted=json!({".id":"*A","chain":"dstnat","action":"dst-nat",
            "comment":"uvpn-main: base","in-interface-list":"LAN","protocol":"tcp",
            "dst-address":"10.0.0.253","dst-port":"19091","to-addresses":veth_ip(),"to-ports":"9091"});
        for (key,value) in [("src-address-list",json!("private")),("comment",json!("admin")),
            ("disabled",json!(true)),("dst-port",json!("22,19090-19092")),("to-addresses",json!("10.0.0.40"))] {
            let mut row=restricted.clone();
            row[key]=value;
            api.db.borrow_mut()[NAT][2]=row;
            let (_,r)=lan_sync::prepare(&api,&Value::Null).unwrap();
            assert_eq!(r["panel_conflicts"],json!(["10.0.0.253"]));
            assert_eq!(r["panel_removed"],json!([]));
        }
        restricted["dst-address"]="10.0.0.240".into();
        restricted["src-address-list"]="private".into();
        api.db.borrow_mut()[NAT][2]=restricted;
        api.db.borrow_mut()["ip/service"]=json!([{"port":"19091"}]);
        let (_,r)=lan_sync::prepare(&api,&Value::Null).unwrap();
        assert_eq!(r["panel_conflicts"],json!(["10.0.0.253"]));
        assert_eq!(r["panel_removed"],json!([]));
        assert_eq!(api.sequence.get(),0);
    }

    #[test]
    fn sync_rejects_empty_or_inconsistent_inventory_before_writing() {
        let api=Mock::new();
        api.db.borrow_mut()["interface/list/member"]=json!([{"list":"LAN","interface":"bridge"}]);
        for value in [Value::Null,json!([]),json!([{}]),json!([{"interface":"bridge","address":"bad"}]),
            json!([{"interface":"ether1","address":"10.0.0.2/24"}])] {
            api.db.borrow_mut()["ip/address"]=value;
            assert!(lan_sync::prepare(&api,&json!({})).is_err());
        }
        assert_eq!(api.sequence.get(),0);
    }

    #[test]
    fn protected_list_is_split_before_capture_and_restored_in_reverse() {
        let api = Mock::new();
        let initial = api.view();
        assert_eq!(initial["clients"].as_array().unwrap().len(), 1);
        assert!(
            initial["clients"][0]["editable"] == true && initial["clients"][0]["protected"] == true
        );
        assert_eq!(
            initial["lists"][LAN]["interfaces"],
            json!(["LAN", "bridge"])
        );
        assert!(initial["lists"][LAN]["active"] == true);
        assert!(!initial.to_string().contains("external"));
        let changes = plan(&api, &api.edit()).unwrap();
        assert_eq!(changes.len(), 2);
        for change in &changes {
            execute(&api, change, false).unwrap()
        }
        let v = api.view();
        assert_eq!(v["clients"][0]["enabled"], false);
        assert_eq!(v["clients"][0]["protected"], false);
        assert_eq!(api.db.borrow()[NAT][0]["src-address-list"], LAN);
        assert_eq!(api.db.borrow()[FILTER][1]["src-address-list"], LAN);
        for change in changes.iter().rev() {
            execute(&api, change, true).unwrap()
        }
        api.restored();
    }
    #[test]
    fn every_interruption_preserves_access_and_journal_is_replayable() {
        for n in 1..=5 {
            let api = Mock::new();
            api.fail.set(n);
            let changes = plan(&api, &api.edit()).unwrap();
            let mut started = 0;
            let mut failed = false;
            for step in &changes {
                started += 1;
                if execute(&api, step, false).is_err() {
                    failed = true;
                    break;
                }
            }
            assert!(failed);
            for _ in 0..2 {
                for change in changes[..started].iter().rev() {
                    execute(&api, change, true).unwrap()
                }
                api.restored();
            }
        }
    }
    #[test]
    fn stale_foreign_dynamic_and_malformed_requests_do_not_write() {
        let api = Mock::new();
        let mut op = api.edit();
        op["captured"][0]["list"] = "private".into();
        assert!(plan(&api, &op).is_err());
        let op = api.edit();
        api.db.borrow_mut()[NAT][2]["dst-port"] = "19090".into();
        assert!(plan(&api, &op).is_err());
        api.db.borrow_mut()[ACL][0]["dynamic"] = true.into();
        assert_eq!(api.view()["clients"][0]["readonly"], true);
        assert!(plan(&api, &api.edit()).is_err());
        api.db.borrow_mut()[ACL][0]["dynamic"] = false.into();
        api.db.borrow_mut()[ACL][1]["list"] = ADMIN.into();
        assert!(plan(&api, &api.edit()).is_err());
        assert_eq!(api.sequence.get(), 0);
        assert!(plan(&api, &json!({})).unwrap().is_empty());
    }
    #[test]
    fn changed_interface_between_planning_and_execution_blocks_writes() {
        let api = Mock::new();
        let changes = plan(&api, &api.edit()).unwrap();
        api.db.borrow_mut()[NAT][0]["in-interface-list"] = "Other".into();
        assert!(execute(&api, &changes[0], false).is_err());
        assert_eq!(api.sequence.get(), 0);
        api.db.borrow_mut()[NAT][0]["in-interface-list"] = "LAN".into();
        execute(&api, &changes[0], false).unwrap();
        let writes = api.sequence.get();
        api.db.borrow_mut()[NAT][0]["in-interface-list"] = "Other".into();
        assert!(execute(&api, &changes[1], false).is_err());
        assert_eq!(api.sequence.get(), writes);
        execute(&api, &changes[0], true).unwrap();
        api.restored();
        assert!(address("10.0.0.35/32/32").is_err());
    }
    #[test]
    fn add_and_delete_use_baseline_and_leave_other_lists_untouched() {
        let api = Mock::new();
        let mut add = json!({"captured":[{"id":"a".repeat(64),"action":"add","baseline":api.view()["baseline"],"list":LAN,"address":"10.0.0.44/32","name":"New","enabled":true}]});
        let changes = plan(&api, &add).unwrap();
        for change in &changes {
            execute(&api, change, false).unwrap()
        }
        let live = api.view();
        assert!(plan(&api, &add).is_err());
        let new = live["clients"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == "New")
            .unwrap();
        assert_eq!(new["address"], "10.0.0.44");
        add["captured"][0] = json!({"id":new["id"],"action":"delete"});
        let remove = plan(&api, &add).unwrap();
        execute(&api, &remove[0], false).unwrap();
        assert_eq!(api.view()["clients"].as_array().unwrap().len(), 1);
        execute(&api, &remove[0], true).unwrap();
        for change in changes.iter().rev() {
            execute(&api, change, true).unwrap()
        }
        api.restored()
    }
}
