//! Service addresses belong to RouterOS. Only read them from the container
//! environment at boot, never from a client-supplied URL or imported backup.
use ring::rand::{SecureRandom, SystemRandom};
use serde::Serialize;
use serde_json::{json, Value};
use std::net::Ipv4Addr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type Checked<T> = Result<T, &'static str>;
const ADDRESS: &str = "UVPNC_VETH_CIDR";
const GW: &str = "UVPNC_VETH_GATEWAY";
const WORKER: &str = "uvpn-main-veth-change";
#[cfg(test)]
const BRIDGE: &str = "uvpn-main-br";
#[cfg(test)]
const VETH: &str = "uvpn-main-veth";
const BASE: &str = "uvpn-main: base";
const INVALID: &str = "Укажите IPv4-адрес контейнера с маской от /8 до /30";
const PRIVATE: &str = "Вся служебная подсеть должна быть частной";
const HOST: &str = "Укажите разные адреса узлов одной подсети для контейнера и шлюза";
const CHANGED: &str = "Сеть контейнера изменилась. Обновите страницу и повторите проверку";
const UNAVAILABLE: &str = "В RouterOS нет активного задания смены адреса VETH";
const BUSY: &str = "Дождитесь завершения текущей операции";
const TAKEN: &str = "Подсеть пересекается с сетью RouterOS. Укажите другой адрес";
const USED: &str = "Адрес или подсеть уже заняты. Укажите другой адрес";
const RETRY: &str = "Повторите проверку адреса перед применением";
const NOT_MANAGED: &str = "Для смены адреса требуется установка с поддержкой настройки VETH";
const WAIT: &str = "RouterOS меняет настройки контейнера. Дождитесь перезапуска";
const ROLLBACK: &str = "Проверка не прошла. RouterOS вернула прежние настройки контейнера";
const RECOVERY: &str = "Не удалось восстановить настройки контейнера. Проверьте журнал RouterOS";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Network {
    pub ip: String,
    pub gateway: String,
    pub cidr: String,
    pub bridge: String,
    pub network: String,
    #[serde(skip)]
    range: (u32, u32),
}

fn v4(s: &str) -> Option<u32> {
    s.parse::<Ipv4Addr>().ok().map(u32::from)
}
fn ip(n: u32) -> String {
    Ipv4Addr::from(n).to_string()
}
fn range(n: u32, p: u8) -> (u32, u32) {
    let mask = u32::MAX.checked_shl(32 - u32::from(p)).unwrap_or(0);
    (n & mask, n | !mask)
}
fn interval(s: &str) -> Option<(u32, u32)> {
    let s = s.trim().split(['%', '@']).next()?;
    if let Some((a, z)) = s.split_once('-') {
        return Some((v4(a)?, v4(z)?));
    }
    let (a, p) = s.split_once('/').unwrap_or((s, "32"));
    let p = p.parse::<u8>().ok().filter(|p| *p <= 32)?;
    Some(range(v4(a)?, p))
}
impl Network {
    pub(crate) fn parse(cidr: &str, gateway: &str) -> Checked<Self> {
        let (host, p) = cidr.trim().split_once('/').ok_or(INVALID)?;
        let n = v4(host).ok_or(INVALID)?;
        let bits = p
            .parse::<u8>()
            .ok()
            .filter(|v| (8..=30).contains(v) && p == v.to_string())
            .ok_or(INVALID)?;
        let (a, z) = range(n, bits);
        if !Ipv4Addr::from(a).is_private() || !Ipv4Addr::from(z).is_private() {
            return Err(PRIVATE);
        }
        let gw = match gateway.trim() {
            "" => {
                if n == a + 1 {
                    a + 2
                } else {
                    a + 1
                }
            }
            val => v4(val).ok_or(HOST)?,
        };
        if n == gw || n <= a || n >= z || gw <= a || gw >= z {
            return Err(HOST);
        }
        let gateway = ip(gw);
        Ok(Self {
            ip: ip(n),
            cidr: format!("{host}/{bits}"),
            bridge: format!("{gateway}/{bits}"),
            gateway,
            network: format!("{}/{bits}", ip(a)),
            range: (a, z),
        })
    }
    pub(crate) fn contains(&self, address: Ipv4Addr) -> bool {
        (self.range.0..=self.range.1).contains(&u32::from(address))
    }
    pub(crate) fn is_router_dns(&self, addr: &str) -> bool {
        let endpoint = addr
            .strip_prefix("udp://")
            .or_else(|| addr.strip_prefix("tcp://"))
            .unwrap_or(addr);
        endpoint.strip_suffix(":53").unwrap_or(endpoint) == self.gateway
    }
    fn intersects(&self, value: &str) -> bool {
        interval(value).is_some_and(|(lo, hi)| lo <= self.range.1 && hi >= self.range.0)
    }
}
pub(crate) fn default_network() -> &'static Network {
    static DEFAULT: OnceLock<Network> = OnceLock::new();
    DEFAULT.get_or_init(|| Network::parse("172.31.41.2/24", "172.31.41.1").unwrap())
}
fn from_env(addr: Option<String>, gw: Option<String>) -> Checked<Option<Network>> {
    match (addr, gw) {
        (None, None) => Ok(None),
        (Some(c), Some(g)) if !g.is_empty() => Network::parse(&c, &g).map(Some),
        _ => Err(INVALID),
    }
}
fn provisioned() -> &'static Checked<Option<Network>> {
    static ENV: OnceLock<Checked<Option<Network>>> = OnceLock::new();
    ENV.get_or_init(|| from_env(std::env::var(ADDRESS).ok(), std::env::var(GW).ok()))
}
pub(crate) fn validate_on_boot() -> Checked<()> {
    provisioned().as_ref().map(|_| ()).map_err(|e| *e)
}
pub(crate) fn managed() -> bool {
    matches!(provisioned(), Ok(Some(_)))
}
pub(crate) fn current() -> &'static Network {
    if let Ok(Some(value)) = provisioned() {
        value
    } else {
        default_network()
    }
}

fn s<'a>(row: &'a Value, k: &str) -> &'a str {
    row[k].as_str().unwrap_or("")
}
fn disabled(row: &Value) -> bool {
    row["disabled"] == true || matches!(s(row, "disabled"), "true" | "yes")
}
fn rows(v: &Value) -> Checked<&[Value]> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or("Не удалось прочитать параметры RouterOS")
}
fn values(v: &Value) -> Vec<&str> {
    if let Some(s) = v.as_str() {
        s.split(',').map(str::trim).collect()
    } else {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    }
}
// Check both ends of a range, including wider and narrower prefixes. Never
// silently discard a different address just because it is on our bridge.
fn worker_mode(read: impl Fn(&str) -> Checked<Value>) -> Checked<bool> {
    let tasks = read("system/scheduler")?;
    let owned = |r: &Value| s(r, "name") == WORKER && s(r, "comment") == "uvpn-main: veth worker";
    let manual = match rows(&tasks)? {
        [t] if owned(t) && !disabled(t) && t["invalid"] != true && t["invalid"] != "true" => false,
        [] if rows(&read("system/script")?)?.iter().any(owned) => true,
        _ => return Err(UNAVAILABLE),
    };
    Ok(manual)
}

#[cfg(test)]
fn preflight(old: &Network, new: &Network, read: impl Fn(&str) -> Checked<Value>) -> Checked<bool> {
    preflight_names(old, new, false, read)
}
fn preflight_names(old: &Network, new: &Network, rename: bool, read: impl Fn(&str) -> Checked<Value>) -> Checked<bool> {
    let names = crate::install_profile::current();
    let veth = names.veth.as_str();
    let bridge = names.bridge.as_str();
    if old == new && !rename {
        return Err("Эти адреса уже используются контейнером");
    }
    let manual = worker_mode(&read)?;
    let interfaces = read("interface/veth")?;
    let mut matched = false;
    for r in rows(&interfaces)? {
        let addresses = values(&r["address"]);
        if s(r, "name") == veth {
            if s(r, "comment") != BASE
                || disabled(r)
                || addresses != [old.cidr.as_str()]
                || s(r, "gateway") != old.gateway
            {
                return Err(CHANGED);
            }
            matched = true;
        } else if addresses.iter().any(|ip| new.intersects(ip)) {
            return Err(USED);
        }
    }
    if !matched {
        return Err(CHANGED);
    }
    let interfaces = read("ip/address")?;
    // A disabled, owned bridge port is the direct VETH installation. Do
    // not treat unrelated VETH addresses as owned or mix both topologies.
    let gateway_iface = if rows(&interfaces)?.iter().any(|r| s(r, "interface") == veth) {
        let ports = read("interface/bridge/port")?;
        let binding: Vec<_> = rows(&ports)?.iter()
            .filter(|r| s(r, "interface") == veth || s(r, "bridge") == bridge)
            .collect();
        if binding.len() != 1 || !disabled(binding[0])
            || s(binding[0],"bridge") != bridge || s(binding[0],"interface") != veth
            || s(binding[0],"comment") != BASE || rows(&interfaces)?.iter().any(|r| s(r,"interface")==bridge)
        {
            return Err(CHANGED);
        }
        veth
    } else {
        bridge
    };
    let mut found = false;
    for r in rows(&interfaces)? {
        if s(r, "interface") == gateway_iface {
            if found || s(r, "address") != old.bridge || disabled(r) || s(r, "comment") != BASE {
                return Err(CHANGED);
            }
            found = true;
        } else if new.intersects(s(r, "address")) {
            return Err(TAKEN);
        }
    }
    if !found {
        return Err(CHANGED);
    }
    for r in rows(&read("ip/route")?)? {
        let dst = s(r, "dst-address");
        if dst == "0.0.0.0/0"
            || (dst == old.network
                && s(r, "gateway") == gateway_iface
                && (r["dynamic"] == true || matches!(s(r, "dynamic"), "true" | "yes")))
        {
            continue;
        }
        if new.intersects(dst) {
            return Err(TAKEN);
        }
    }
    for (path, key) in [
        ("ip/dhcp-server/lease", "address"),
        ("ip/pool", "ranges"),
        ("ip/arp", "address"),
        ("ip/firewall/address-list", "address"),
    ] {
        for r in rows(&read(path)?)? {
            if path == "ip/arp" && s(r, "interface") == gateway_iface && s(r, key) == old.ip {
                continue;
            }
            if path == "ip/firewall/address-list"
                && s(r, "list") != crate::install_profile::lan() && s(r, "list") != "uvpn-main-management"
                && !s(r, "comment").starts_with("uvpn-main: rust clients ")
            {
                continue;
            }
            if values(&r[key]).iter().any(|a| new.intersects(a))
                || (path == "ip/dhcp-server/lease" && new.intersects(s(r, "active-address")))
            {
                return Err(USED);
            }
        }
    }
    let dns = read("ip/dns")?;
    let dns = if dns.is_object() {
        &dns
    } else {
        rows(&dns)?.first().ok_or(TAKEN)?
    };
    for k in ["servers", "dynamic-servers"] {
        if values(&dns[k]).iter().any(|a| new.intersects(a)) {
            return Err("Подсеть содержит DNS-сервер RouterOS. Укажите другой адрес");
        }
    }
    Ok(manual)
}

// Approval is per pair and tied to the active generation. Only a short
// transaction identifier crosses the restart boundary, not the capability.
struct Preview {
    key: String,
    target: Network,
    profile: crate::install_profile::Profile,
    revision: Value,
    started: Instant,
}
impl Preview {
    fn accepts(&self, token: &str, target: &Network, revision: &Value) -> bool {
        self.started.elapsed() < Duration::from_secs(180)
            && self.key == token
            && self.target == *target
            && &self.revision == revision
    }
}
static PREVIEW: Mutex<Option<Preview>> = Mutex::new(None);
fn random() -> Checked<String> {
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).map_err(|_| RETRY)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}
fn code(c: &str) -> &'static str {
    match c {
        "conflict" => USED,
        "rollback" => ROLLBACK,
        "recovery" => RECOVERY,
        "profile" => "Проверьте служебные объекты и имена в RouterOS",
        "stale" => CHANGED,
        _ => "Проверьте служебные объекты и журнал RouterOS",
    }
}
fn outcome(note: &str) -> Value {
    let mut fields = note.split(',');
    let (state, id) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
    if id.len() != 16 || !id.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')) {
        return json!({"id":"","state":"idle","message":""});
    }
    let (state, message) = match state {
        "applied" => ("applied", ""),
        "failed" => ("failed", code(fields.next().unwrap_or(""))),
        "manual" | "pending" | "running" => ("pending", WAIT),
        _ => ("idle", ""),
    };
    json!({"id":id,"state":state,"message":message,"manual":note.starts_with("manual,")})
}
#[derive(Default)]
struct Watch {
    note: String,
    at: Option<Instant>,
    reading: bool,
}
static WATCH: Mutex<Watch> = Mutex::new(Watch {
    note: String::new(),
    at: None,
    reading: false,
});
fn record(note: String) {
    let mut w = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    w.note = note;
    w.at = Some(Instant::now());
}
fn watch() -> Value {
    let mut w = WATCH.lock().unwrap_or_else(|e| e.into_inner());
    let change = outcome(&w.note);
    // REST is off the dashboard request path. Suppress stale observations
    // racing an accepted submission, including the first load after restart.
    let delay = if change["state"] == "pending" || w.note.is_empty() {
        2
    } else {
        60
    };
    if managed()
        && !w.reading
        && w.at
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(delay))
    {
        w.reading = true;
        let epoch = Instant::now();
        w.at = Some(epoch);
        if std::thread::Builder::new()
            .name("veth-state".into())
            .spawn(move || {
                let reply = crate::router::veth_comment();
                let mut w = WATCH.lock().unwrap_or_else(|e| e.into_inner());
                w.reading = false;
                if w.at == Some(epoch) {
                    if let Ok(v) = reply {
                        w.note = v;
                    }
                }
            })
            .is_err()
        {
            w.reading = false
        }
    }
    change
}
fn describe(n: &Network) -> Value {
    let mut view = json!(n);
    view["managed"] = managed().into();
    view
}
pub(crate) fn status() -> Value {
    let mut v = describe(current());
    v["profile"] = json!(crate::install_profile::current());
    v["profile_managed"] = (managed() && crate::install_profile::configured()).into();
    v["profile_pending"] = crate::router::profile_upgrade::pending().into();
    v["change"] = watch();
    v
}
pub(crate) fn moving() -> bool {
    managed() && watch()["state"] == "pending"
}
pub(crate) fn health() -> Value {
    // Successful authenticated read on the new network confirms the TLS
    // name, CA, service restriction and REST user's source address.
    match crate::router::veth_comment() {
        Ok(note) => {
            let result = outcome(&note);
            record(note);
            // This probe is reachable without an administrator session.
            // Confirm the profile to RouterOS without returning object names.
            use sha2::{Digest, Sha512};
            let digest = Sha512::digest(crate::install_profile::current().csv().as_bytes());
            json!({"ok":true,"id":result["id"],"cidr":current().cidr,"gateway":current().gateway,
                "profile_hash":format!("{digest:x}"),"profile_managed":crate::install_profile::configured()})
        }
        Err(_) => json!({"ok":false}),
    }
}
fn guard(base: &Value) -> Checked<()> {
    if crate::queue::busy()
        || crate::upgrade::pending()
        || crate::components::component_busy()
        || std::path::Path::new("/etc/mihomo/native/router-pending.json").exists()
    {
        return Err(BUSY);
    }
    if base["staged"].is_object() || base["restore"].is_object() || !base["view"]["draft"].is_null()
    {
        return Err("Сначала примените или отмените общий черновик");
    }
    Ok(())
}
pub(crate) fn action(action: &str, args: &Value, base: &Value) -> Checked<Value> {
    if !managed() {
        return Err(NOT_MANAGED);
    }
    if action == "veth-cancel" {
        crate::router::veth_cancel(s(args, "id"))?;
        record("idle".into());
        return Ok(json!({"ok":true}));
    }
    if action == "veth-apply" && args.get("repair_token").is_some() {
        let _lock = crate::native::CHANGE.try_lock().map_err(|_| BUSY)?;
        let active = crate::native::read(crate::native::ACTIVE)?;
        guard(&active)?;
        if args.as_object().is_none_or(|o| o.len()!=1) || active["id"]!=base["id"]
            || active["view"]["revision"]!=base["view"]["revision"]
            || crate::router::image_update::busy() || moving() { return Err(RETRY); }
        let manual = worker_mode(crate::router::veth_read)?;
        let actual = crate::router::profile::repair_source(s(args,"repair_token"))?;
        let expected = crate::install_profile::current();
        let id = random()?[..16].to_owned();
        let n = current();
        let pending = format!("{},{id},{},{},{},{},{},{},repair", if manual {"manual"} else {"pending"},
            n.cidr,n.gateway,n.cidr,n.gateway,expected.csv(),actual.csv());
        crate::router::veth_submit(&pending)?;
        record(pending);
        return Ok(json!({"ok":true,"pending":true,"id":id,"manual":manual}));
    }
    let new = Network::parse(s(args, "cidr"), s(args, "gateway"))?;
    let old = current();
    let before = crate::install_profile::current();
    let profile = match args.get("profile") {
        None => before.clone(),
        Some(raw) => serde_json::from_value(raw.clone()).map_err(|_| crate::install_profile::BAD)?,
    };
    profile.validate()?;
    let rename = &profile != before;
    if rename && !crate::install_profile::configured() {
        return Err("Для переименования нужен обработчик профиля установки на RouterOS");
    }
    let revision = &base["view"]["revision"];
    let applying = action == "veth-apply";
    guard(base)?;
    if (old != &new || before.lan != profile.lan) && crate::panel::networks::enabled() {
        return Err("Перед переносом VETH отключите ограничения доступа в разделе «Безопасность»");
    }
    if crate::router::guard::installed()? {
        if old != &new {
            return Err("Перед переносом VETH снимите аварийную политику RouterOS. После переноса установите её с новыми адресами.");
        }
        let status = crate::router::guard::status()?;
        if !matches!(s(&status, "state"), "normal" | "emergency") {
            return Err("Сначала проверьте аварийный режим RouterOS");
        }
        if before.lan != profile.lan && status["mode"] != "open" {
            return Err("Перед переименованием защищённого списка LAN снимите аварийную политику RouterOS");
        }
    }
    if applying {
        let mut stored = PREVIEW.lock().map_err(|_| BUSY)?;
        if !stored
            .as_ref()
            .is_some_and(|p| p.profile == profile && p.accepts(s(args, "token"), &new, revision))
        {
            return Err(RETRY);
        }
        *stored = None;
    }
    let note = crate::router::veth_comment()?;
    if note != "idle" && !note.starts_with("applied,") && !note.starts_with("failed,") {
        return Err(BUSY);
    }
    let manual = preflight_names(old, &new, rename, crate::router::veth_read)?;
    if rename { crate::router::check_profile(&profile)?; }
    if !applying {
        let key = random()?;
        *PREVIEW.lock().map_err(|_| BUSY)? = Some(Preview {
            key: key.clone(),
            target: new.clone(),
            profile: profile.clone(),
            revision: revision.clone(),
            started: Instant::now(),
        });
        return Ok(
            json!({"ok":true,"current":describe(old),"target":describe(&new),"profile":profile,
                "before_profile":before,"token":key,"manual":manual}),
        );
    }
    let _guard = crate::native::CHANGE.try_lock().map_err(|_| BUSY)?;
    let active = crate::native::read(crate::native::ACTIVE)?;
    guard(&active)?;
    if active["view"]["revision"] != *revision || active["id"] != base["id"] {
        return Err(RETRY);
    }
    let id = random()?[..16].to_owned();
    let mut pending = format!(
        "{},{id},{},{},{},{}",
        if manual { "manual" } else { "pending" },
        new.cidr,
        new.gateway,
        old.cidr,
        old.gateway
    );
    if crate::install_profile::configured() {
        pending.push_str(&format!(",{},{}", profile.csv(), before.csv()));
    }
    crate::router::veth_submit(&pending)?;
    record(pending);
    Ok(json!({"ok":true,"pending":true,"id":id,"manual":manual}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> (Network, Network) {
        (
            default_network().clone(),
            Network::parse("10.77.88.10/29", "10.77.88.9").unwrap(),
        )
    }
    fn fixture(old: &Network, path: &str) -> Value {
        match path {
            "system/scheduler" => {
                json!([{"name":WORKER,"comment":"uvpn-main: veth worker","disabled":"false"}])
            }
            "interface/veth" => {
                json!([{"name":VETH,"comment":BASE,"address":old.cidr,"gateway":old.gateway}])
            }
            "ip/address" => {
                json!([{"address":old.bridge,"interface":BRIDGE,"comment":BASE},{"address":"192.168.10.1/24","interface":"LAN"}])
            }
            "ip/route" => {
                json!([{"dst-address":old.network,"gateway":BRIDGE,"dynamic":"true"},{"dst-address":"0.0.0.0/0","gateway":"192.168.10.254"}])
            }
            "ip/dns" => json!({"servers":"1.1.1.1,8.8.8.8"}),
            "ip/arp" => json!([{"interface":BRIDGE,"address":old.ip}]),
            _ => json!([]),
        }
    }
    #[test]
    fn legacy_defaults_and_invalid_environment() {
        assert_eq!(from_env(None, None).unwrap(), None);
        assert!(from_env(Some("10.1.1.1/24".into()), None).is_err());
        assert!(from_env(None, Some("10.1.1.1".into())).is_err());
        assert_eq!(default_network().bridge, "172.31.41.1/24");
        assert!(from_env(Some("x".into()), Some("1".into())).is_err());
    }
    #[test]
    fn subnet_hosts_and_boundaries() {
        let n = Network::parse("192.168.22.253/30", "").unwrap();
        assert_eq!(n.gateway, "192.168.22.254");
        assert_eq!(n.network, "192.168.22.252/30");
        assert!(n.is_router_dns("tcp://192.168.22.254:53"));
        assert!(!n.is_router_dns("tcp://192.168.22.254:54"));
        assert!(Network::parse("172.31.255.254/12", "").is_ok());
        assert!(Network::parse("10.0.0.2/8", "").is_ok());
        for v in [
            "172.30.0.2/11",
            "192.168.0.3/15",
            "169.254.1.2/24",
            "8.8.8.8/8",
            "198.18.1.2/24",
            "0.0.0.0/0",
            "10.1.2.3/31",
            "10.0.0.2/32",
            "10.0.0.0/24",
            "10.0.0.255/24",
            "10.0.0.2/24,",
            "10.0.0.2/24;",
            "10.0.0.2/00",
            "::1/128",
        ] {
            assert!(Network::parse(v, "").is_err(), "{v}");
        }
        for g in [
            "10.77.88.7",
            "10.77.88.8",
            "10.77.88.10",
            "10.77.88.15",
            "10.77.88.16",
            "10.77.88.9/29",
            "invalid",
        ] {
            assert!(Network::parse("10.77.88.10/29", g).is_err(), "{g}");
        }
    }
    #[test]
    fn permits_only_owned_resources_on_existing_subnet() {
        let (old, new) = pair();
        for n in [
            &new,
            &Network::parse("172.31.41.42/24", "").unwrap(),
            &Network::parse(&old.cidr, "172.31.41.254").unwrap(),
        ] {
            assert_eq!(preflight(&old, n, |p| Ok(fixture(&old, p))), Ok(false))
        }
        assert!(preflight(&old, &old, |_| panic!()).is_err());
        for path in ["interface/veth", "ip/address", "system/scheduler"] {
            assert!(preflight(&old, &new, |p| {
                let mut v = fixture(&old, p);
                if p == path {
                    v[0]["comment"] = "someone else".into()
                }
                Ok(v)
            })
            .is_err());
        }
    }
    #[test]
    fn direct_port_requires_a_single_owned_disabled_bridge_binding() {
        let (old, _) = pair();
        let new = Network::parse("172.31.41.42/24", "").unwrap();
        for enabled in [false,true] {
            let result=preflight(&old,&new,|path|{
                let mut v=fixture(&old,path);
                match path {
                    "interface/bridge/port" => v=json!([{"interface":VETH,"bridge":BRIDGE,"disabled":!enabled,"comment":BASE}]),
                    "ip/address" | "ip/arp" => v[0]["interface"]=VETH.into(),
                    "ip/route" => v[0]["gateway"]=VETH.into(),
                    _=>{}
                }
                Ok(v)
            });
            assert_eq!(result,if enabled {Err(CHANGED)} else {Ok(false)});
        }
    }
    #[test]
    fn rejects_conflicts_before_handoff() {
        let (old, new) = pair();
        for (path, row) in [
            (
                "interface/veth",
                json!({"name":"other","address":["10.77.88.14/30"]}),
            ),
            ("ip/address", json!({"address":"10.77.88.1/24"})),
            ("ip/route", json!({"dst-address":"10.77.88.8/30"})),
            ("ip/arp", json!({"address":new.ip})),
            (
                "ip/pool",
                json!({"ranges":"10.0.0.1-10.0.0.5,10.77.88.5-10.77.88.9"}),
            ),
            (
                "ip/dhcp-server/lease",
                json!({"active-address":new.gateway}),
            ),
            (
                "ip/firewall/address-list",
                json!({"list":"uvpn-main-lan","address":"10.77.0.0/16"}),
            ),
            (
                "ip/dns",
                json!({"dynamic-servers":"1.1.1.1,10.77.88.11%eth0"}),
            ),
        ] {
            let result = preflight(&old, &new, |p| {
                let mut v = fixture(&old, p);
                if p == path {
                    if let Some(a) = v.as_array_mut() {
                        a.push(row.clone())
                    } else {
                        v = row.clone()
                    }
                }
                Ok(v)
            });
            assert!(result.is_err(), "{path}");
        }
    }
    #[test]
    fn challenge_bound_to_target_time_and_revision() {
        let (old, new) = pair();
        let mut p = Preview {
            profile: crate::install_profile::current().clone(),
            key: random().unwrap(),
            target: new.clone(),
            revision: json!(4),
            started: Instant::now(),
        };
        assert!(p.accepts(&p.key, &new, &json!(4)));
        assert!(!p.accepts(&p.key, &old, &json!(4)));
        assert!(!p.accepts(&p.key, &new, &json!(5)));
        assert!(!p.accepts("invalid", &new, &json!(4)));
        p.started -= Duration::from_secs(181);
        assert!(!p.accepts(&p.key, &new, &json!(4)));
    }
    #[test]
    fn scheduler_disabled_requires_owned_script_and_manual_confirmation() {
        let (old, new) = pair();
        let manual = |p: &str| {
            Ok(match p {
                "system/scheduler" => json!([]),
                "system/script" => json!([{"name":WORKER,"comment":"uvpn-main: veth worker"}]),
                _ => fixture(&old, p),
            })
        };
        assert_eq!(preflight(&old, &new, manual), Ok(true));
        assert_eq!(outcome("manual,000000000000000a,x")["manual"], true);
        assert_eq!(outcome("running,000000000000000a,x")["manual"], false);
        assert_eq!(preflight(&old, &new, |_| Ok(json!([]))), Err(UNAVAILABLE));
    }

    #[test]
    fn outcomes_do_not_echo_arbitrary_router_text() {
        let id = "000000000000000a";
        for (prefix, state) in [
            ("pending", "pending"),
            ("running", "pending"),
            ("applied", "applied"),
            ("failed", "failed"),
        ] {
            let v = outcome(&format!("{prefix},{id},not-public"));
            assert_eq!(v["state"], state);
            assert!(!v.to_string().contains("not-public"));
        }
        assert_eq!(outcome("failed,not-an-id,rollback")["state"], "idle");
        assert_eq!(
            outcome("failed,000000000000000a,rollback")["message"],
            ROLLBACK
        );
    }
}
