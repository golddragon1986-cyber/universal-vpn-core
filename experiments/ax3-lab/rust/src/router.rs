//! Fixed RouterOS REST operations. A durable inverse journal brackets publication
//! of the new panel generation. Existing ACLs, management lists and foreign routes
//! are never managed implicitly.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;
use ureq::tls::{Certificate, RootCerts, TlsConfig};
use ureq::unversioned::{
    resolver::{ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

mod select;
pub(crate) mod profile;
pub(crate) mod profile_upgrade;
mod capture;
pub(crate) mod guard;
pub(crate) mod backup;
pub(crate) mod panel_access;
pub(crate) mod transaction;
pub(crate) mod recovery;
pub(crate) use capture::audit::{check as audit, diagnostics as diagnostic_audit, disable as disable_conflicts};
pub(crate) mod image_update;
mod clients;
mod diagnose;
pub(crate) use diagnose::diagnose;
pub(crate) mod limits;
#[cfg(test)]
mod veth_tests;
#[cfg(all(test, target_os = "linux", target_arch = "aarch64"))]
mod chr_faults;
pub(crate) use clients::validate_captured;
pub use clients::Captured;

type Checked<T> = Result<T, &'static str>;
const REST_NAME: &str = "uvpn-main-router.invalid";
const REST_PORT: u16 = 8443;
const VETH_REQUEST: &str = "uvpn-main-veth-request";
const BYPASS: &str = "uvpn-main-direct";
const LEASE: &str = "ip/dhcp-server/lease";
const ROUTE: &str = "ip/route";
const RULE: &str = "routing/rule";
const ACL: &str = "ip/firewall/address-list";
const PIN: &str = "uvpn-main: dhcp-pin";
const ROUTE_TAG: &str = "uvpn-main: native route";
const RETURN_TAG: &str = "uvpn-main: native return";
const CONFIG: &str = "/etc/mihomo/clients/routeros.json";
const JOURNAL: &str = "/etc/mihomo/native/router-pending.json";
const REST_PASSWORD: &str = "MIHOMO_ROUTEROS_REST_PASSWORD";
const REST_CA: &str = "MIHOMO_ROUTEROS_REST_CA";

// From RouterOS's point of view the gateway for client routes is the veth IP.
fn veth_ip() -> &'static str {
    &crate::veth::current().ip
}

/// Keep the TLS identity stable across network changes. Never send this name
/// to the system resolver or accept an alternate destination from a redirect.
#[derive(Debug)]
struct RouterEndpoint {
    authority: String,
    socket: SocketAddr,
}

impl RouterEndpoint {
    fn new(gateway: &str, managed: bool) -> Checked<Self> {
        let ip = gateway.parse::<Ipv4Addr>().map_err(|_| "Проверьте шлюз RouterOS")?;
        let host = if managed { REST_NAME } else { gateway };
        Ok(Self {
            authority: format!("{host}:{REST_PORT}"),
            socket: (ip, REST_PORT).into(),
        })
    }

    fn current() -> Checked<Self> {
        Self::new(&crate::veth::current().gateway, crate::veth::managed())
    }

    fn base(&self) -> String {
        format!("https://{}/rest", self.authority)
    }

    fn destination(&self, uri: &ureq::http::Uri) -> Result<SocketAddr, ureq::Error> {
        if uri.scheme_str() != Some("https")
            || uri.authority().map(|a| a.as_str()) != Some(self.authority.as_str())
        {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(self.socket)
    }
}

impl Resolver for RouterEndpoint {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        _: &ureq::config::Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.empty();
        addresses.push(self.destination(uri)?);
        Ok(addresses)
    }
}

fn env_ready() -> bool {
    [REST_PASSWORD, REST_CA]
        .iter()
        .all(|k| std::env::var(k).is_ok_and(|s| !s.trim().is_empty()))
}
pub fn configured() -> bool {
    env_ready() || Path::new(CONFIG).is_file()
}

fn credentials(endpoint: &RouterEndpoint) -> Checked<(String, String, String)> {
    if env_ready() {
        return Ok((
            crate::install_profile::current().user.clone(),
            std::env::var(REST_PASSWORD).map_err(|_| "Нет пароля RouterOS")?,
            std::env::var(REST_CA)
                .map_err(|_| "Нет сертификата RouterOS")?
                .replace("\\n", "\n"),
        ));
    }
    let file = crate::native::read(CONFIG).map_err(|_| "Не задано подключение к RouterOS")?;
    if file["gateway"] != veth_ip()
        || (file["url"] != endpoint.base()
            && file["url"] != format!("https://{}/rest", endpoint.socket))
    {
        return Err("Проверьте параметры RouterOS");
    }
    let field = |k: &str| {
        file[k]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or("Заполните параметры подключения RouterOS")
    };
    let ca = Path::new(field("ca")?)
        .canonicalize()
        .map_err(|_| "Нет сертификата RouterOS")?;
    if !ca.starts_with("/etc/mihomo/clients")
        || !ca
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() < 128 * 1024)
    {
        return Err("Проверьте сертификат RouterOS");
    }
    Ok((
        field("user")?.into(),
        field("password")?.into(),
        std::fs::read_to_string(ca).map_err(|_| "Ошибка чтения сертификата RouterOS")?,
    ))
}

struct Session {
    agent: ureq::Agent,
    auth: String,
    user: String,
    base: String,
    status: std::cell::Cell<Option<u16>>,
}
impl Session {
    fn new() -> Checked<Self> {
        let endpoint = RouterEndpoint::current()?;
        Self::from_credentials(credentials(&endpoint)?, endpoint, Duration::from_secs(8))
    }
    fn from_credentials(
        (user, pass, pem): (String, String, String),
        endpoint: RouterEndpoint,
        timeout: Duration,
    ) -> Checked<Self> {
        let cert =
            Certificate::from_pem(pem.as_bytes()).map_err(|_| "Ошибка сертификата RouterOS")?;
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::new_with_certs(&[cert]))
            .build();
        let config = ureq::Agent::config_builder()
            .proxy(None)
            .https_only(true)
            .tls_config(tls)
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .build();
        Ok(Self {
            status: std::cell::Cell::new(None),
            base: endpoint.base(),
            agent: ureq::Agent::with_parts(config, DefaultConnector::default(), endpoint),
            auth: format!("Basic {}", STANDARD.encode(format!("{user}:{pass}"))),
            user,
        })
    }
}
// Read the actual group of the authenticated account. Never request password
// fields, accept a menu from the browser, or test permissions with a write.
fn check_policy(api: &impl Rest, user: &str) -> Checked<()> {
    let encode = |name: &str| url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();
    let users = api.get(&format!("user?name={}&.proplist=name,group,disabled",encode(user)))?;
    let mut matching = list(&users)?.iter().filter(|row|row["name"]==user);
    let account = matching.next().ok_or("Учётная запись REST не найдена в RouterOS")?;
    let group = s(account,"group");
    if matching.next().is_some() || yes(&account["disabled"]) || group.is_empty() {
        return Err("Не удалось подтвердить активную учётную запись RouterOS");
    }
    let groups = api.get(&format!("user/group?name={}&.proplist=name,policy",encode(group)))?;
    let mut matches = list(&groups)?.iter().filter(|row|row["name"]==group);
    let row = matches.next().ok_or("Не найдена группа прав REST в RouterOS")?;
    if matches.next().is_some() || s(row,"policy").is_empty() {
        return Err("RouterOS не подтвердил права группы REST");
    }
    let allowed = |key:&str| s(row,"policy").split(',').any(|p|p.trim()==key);
    if !allowed("read") || !allowed("rest-api") {
        return Err("В группе RouterOS необходимы права read и rest-api");
    }
    if !allowed("write") {
        return Err("У группы REST нет права write. Изменения в RouterOS не отправлены");
    }
    Ok(())
}
pub(crate) fn check_access() -> Checked<()> {
    let api = Session::new()?;
    check_policy(&api,&api.user)
}
trait Rest {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value>;
    fn status_code(&self) -> Option<u16> { None }
    fn check_write(&self) -> Checked<()> { Ok(()) }
    fn phase(&self, _name: &'static str) {}
    fn get(&self, path: &str) -> Checked<Value> {
        self.send(path, "GET", &Value::Null)
    }
}
impl Rest for Session {
    fn check_write(&self) -> Checked<()> { check_policy(self,&self.user) }
    fn status_code(&self) -> Option<u16> { self.status.get() }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        let result=self.send_inner(path,method,body);
        crate::system::command::record(||{
            let target=path.split('?').next().unwrap_or("");
            let command=transaction::request(target,method,self.status.get());
            let suffix=if result.is_err() {" · ошибка"} else {" · успешно"};
            format!("{command}{suffix}")
        });
        result
    }
}
impl Session {
    fn send_inner(&self,path:&str,method:&str,body:&Value)->Checked<Value>{
        self.status.set(None);
        let url = format!("{}/{path}", self.base);
        let limits_patch = method == "PATCH" && path.starts_with("container/");
        let mut response = match method {
            "GET" => self
                .agent
                .get(url)
                .header("Authorization", &self.auth)
                .call(),
            "DELETE" => self
                .agent
                .delete(url)
                .header("Authorization", &self.auth)
                .call(),
            "POST" => self
                .agent
                .post(url)
                .header("Authorization", &self.auth)
                .header("Content-Type", "application/json")
                .send(body.to_string()),
            "PUT" => self
                .agent
                .put(url)
                .header("Authorization", &self.auth)
                .header("Content-Type", "application/json")
                .send(body.to_string()),
            "PATCH" => self
                .agent
                .patch(url)
                .header("Authorization", &self.auth)
                .header("Content-Type", "application/json")
                .send(body.to_string()),
            _ => return Err("Недоступная операция RouterOS"),
        }
        .inspect_err(|e| {
            if let ureq::Error::StatusCode(code) = e { self.status.set(Some(*code)); }
        })
        .map_err(|e| match e {
            ureq::Error::StatusCode(401) => "RouterOS не принял учётные данные",
            ureq::Error::StatusCode(403) => "Проверьте права пользователя RouterOS",
            ureq::Error::StatusCode(408 | 500..=599) if limits_patch => limits::UNCONFIRMED,
            ureq::Error::StatusCode(_) => "RouterOS отклонил запрос",
            _ if limits_patch => limits::UNCONFIRMED,
            ureq::Error::Timeout(_) => "Истекло время ожидания RouterOS",
            ureq::Error::Rustls(_) | ureq::Error::Tls(_) => "Ошибка TLS при подключении к RouterOS",
            ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused =>
                "RouterOS отказал в подключении по HTTPS",
            _ => "Нет соединения с RouterOS по HTTPS",
        })?;
        self.status.set(Some(response.status().as_u16()));
        if !response.status().is_success() {
            return Err("RouterOS не подтвердил операцию");
        }
        // A container PATCH may echo its complete configuration. Never read
        // that body, even to reuse the connection. Only acknowledge submission.
        if limits_patch {
            return Ok(Value::Null);
        }
        if method != "GET" && path != "execute" && !select::is_print(path, method, body) {
            // Drain the reply to reuse the TLS session across a policy batch.
            let _ = response
                .body_mut()
                .with_config()
                .limit(128 * 1024)
                .read_to_vec();
            return Ok(Value::Null);
        }
        serde_json::from_reader(
            response
                .body_mut()
                .with_config()
                .limit(if path == "system/resource" {
                    64 * 1024
                } else {
                    4 * 1024 * 1024
                })
                .reader(),
        )
        .map_err(|_| "Ошибка ответа RouterOS")
    }
}
fn yes(v: &Value) -> bool {
    v == true || v == "true" || v == "yes"
}
fn list(v: &Value) -> Checked<&Vec<Value>> {
    v.as_array().ok_or("Некорректный список RouterOS")
}
fn s<'a>(row: &'a Value, k: &str) -> &'a str {
    row[k].as_str().unwrap_or_default()
}
fn rid(r: &Value) -> Checked<&str> {
    let id = s(r, ".id");
    if (2..=18).contains(&id.len())
        && id.starts_with('*')
        && id[1..].bytes().all(|c| c.is_ascii_hexdigit())
    {
        Ok(id)
    } else {
        Err("Некорректный идентификатор RouterOS")
    }
}

const VETH_SLOT_ERROR: &str = "Проверьте служебную запись смены сети контейнера на RouterOS";
const VETH_BUSY: &str = "Дождитесь завершения предыдущей смены сети контейнера";

// Keep the list of allowed resources closed. In particular, do not fetch
// scheduler scripts, arbitrary record IDs, user accounts or an injected query.
fn veth_resource(path: &str) -> Checked<&str> {
    match path {
        "ip/address" | ROUTE | "interface/veth" | ACL | LEASE | "ip/arp" | "ip/dns"
        | "ip/pool" | "interface/bridge/port" => Ok(path),
        "system/scheduler" => Ok("system/scheduler?name=uvpn-main-veth-change&.proplist=.id,name,disabled,invalid,comment,interval,next-run"),
        "system/script" => Ok("system/script?name=uvpn-main-veth-change&.proplist=.id,name,comment"),
        _ => Err("Недоступная операция RouterOS"),
    }
}

pub(crate) fn veth_read(path: &str) -> Checked<Value> {
    let resource = veth_resource(path)?;
    let api = Session::new()?;
    // Overlap checks need every prefix but never full ARP/lease metadata.
    match resource {
        ACL => select::rows(&api, ACL, "list,address,comment", select::any([
            select::eq("list",crate::install_profile::lan()), select::eq("list","uvpn-main-management"), select::tagged(),
        ])),
        LEASE => select::fields(&api, LEASE, "address,active-address"),
        ROUTE => select::fields(&api, ROUTE, "dst-address,gateway,dynamic"),
        "ip/address" => select::fields(&api, resource, "interface,address,disabled,comment"),
        "interface/bridge/port" => select::fields(&api, resource, "interface,bridge,disabled,comment"),
        "interface/veth" => select::fields(&api, resource, "name,address,gateway,disabled,comment"),
        "ip/arp" => select::fields(&api, resource, "interface,address"),
        "ip/pool" => select::fields(&api, resource, "ranges"),
        _ => api.get(resource),
    }
}

fn veth_slot(api: &impl Rest) -> Checked<(String, String)> {
    let data = api.get(&format!(
        "{ACL}?list={VETH_REQUEST}&.proplist=.id,list,address,disabled,dynamic,comment"
    ))?;
    let [row] = list(&data)?.as_slice() else {
        return Err(VETH_SLOT_ERROR);
    };
    if row["list"] != VETH_REQUEST
        || row["address"] != "127.0.0.1"
        || !yes(&row["disabled"])
        || yes(&row["dynamic"])
    {
        return Err(VETH_SLOT_ERROR);
    }
    let comment = row["comment"].as_str().ok_or(VETH_SLOT_ERROR)?;
    Ok((rid(row)?.into(), comment.into()))
}

pub(crate) fn veth_comment() -> Checked<String> {
    if !crate::veth::managed() {
        return Err(VETH_SLOT_ERROR);
    }
    Ok(veth_slot(&Session::new()?)?.1)
}

pub(crate) fn check_profile(profile: &crate::install_profile::Profile) -> Checked<()> {
    profile.validate()?;
    let api = Session::new()?;
    let old = crate::install_profile::current();
    // Narrow, read-only queries. Never request environment values or user secrets.
    let tables = [
        ("container", "name"), ("interface", "name"), ("interface", "name"),
        ("container/mounts", "list"), ("container/envs", "list"), (ACL, "list"), ("user", "name"),
    ];
    for ((table, key), (from, to)) in tables.into_iter().zip(old.fields().into_iter().zip(profile.fields())) {
        if from == to { continue; }
        let rows = api.get(&format!("{table}?{key}={to}&.proplist={key}"))?;
        if !list(&rows)?.is_empty() { return Err("Одно из выбранных имён уже занято в RouterOS"); }
    }
    Ok(())
}

fn validate_veth_request(value: &str) -> Checked<()> {
    const BAD: &str = "Проверьте параметры заявки на смену сети контейнера";
    if value.len() > 560 {
        return Err(BAD);
    }
    let mut fields = value.split(',');
    let (Some("pending" | "manual"), Some(id), Some(cidr), Some(gateway)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return Err(BAD);
    };
    let current = crate::veth::current();
    if id.len() != 16
        || !id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        || fields.next() != Some(current.cidr.as_str())
        || fields.next() != Some(current.gateway.as_str())
    {
        return Err(BAD);
    }
    let names = fields.collect::<Vec<_>>();
    if crate::install_profile::configured() {
        let expected = crate::install_profile::current().fields();
        if names.len()==15 && names[14]=="repair" {
            if names[..7]!=expected || names[13]!=expected[6] || cidr!=current.cidr || gateway!=current.gateway {
                return Err(BAD);
            }
            crate::install_profile::Profile::parse(&names[7..14].join(","))?;
        } else {
            if names.len()!=14 || names[7..]!=expected { return Err(BAD); }
            crate::install_profile::Profile::parse(&names[..7].join(","))?;
        }
    } else if !names.is_empty() { return Err(BAD); }
    let proposed = crate::veth::Network::parse(cidr, gateway)?;
    if proposed.cidr != cidr || proposed.gateway != gateway {
        return Err(BAD);
    }
    Ok(())
}

fn enqueue_veth(api: &impl Rest, value: &str) -> Checked<()> {
    validate_veth_request(value)?;
    let (id, comment) = veth_slot(api)?;
    if comment != "idle" && !comment.starts_with("applied,") && !comment.starts_with("failed,") {
        return Err(VETH_BUSY);
    }
    // The RouterOS worker can restart this container immediately after PATCH.
    // Never replay it here. A later status read resolves an ambiguous response.
    api.send(&format!("{ACL}/{id}"), "PATCH", &json!({"comment": value}))?;
    Ok(())
}

static VETH_SUBMIT:std::sync::Mutex<()>=std::sync::Mutex::new(());
pub(crate) fn veth_cancel(request:&str)->Checked<()> {
    if !crate::veth::managed() || request.len()!=16 || !request.bytes().all(|c|c.is_ascii_hexdigit()) {return Err(VETH_SLOT_ERROR)}
    let _guard=VETH_SUBMIT.try_lock().map_err(|_|VETH_BUSY)?;
    let api=Session::new()?;
    let (id,comment)=veth_slot(&api)?;
    if !comment.starts_with(&format!("manual,{request},")){return Err(VETH_BUSY)}
    api.send(&format!("{ACL}/{id}"),"PATCH",&json!({"comment":"idle"}))?;
    Ok(())
}
pub(crate) fn veth_submit(value: &str) -> Checked<()> {
    if !crate::veth::managed() {
        return Err(VETH_SLOT_ERROR);
    }
    let _guard = VETH_SUBMIT.try_lock().map_err(|_| VETH_BUSY)?;
    enqueue_veth(&Session::new()?, value)
}

/// Mirror RouterOS local authority. Values are display-only, DNS requests
/// always go to the router itself, including when a FWD rule names a group.
pub fn dns_zones() -> Checked<Value> {
    let api = Session::new()?;
    let records = select::fields(&api, "ip/dns/static",
        "name,regexp,type,forward-to,address,cname,text,mx-exchange,srv-target,ns,ptr,disabled,match-subdomain")?;
    let records = list(&records)?;
    let groups = if records.iter().any(|r| r["type"] == "FWD") {
        let names = records.iter().filter(|r| r["type"]=="FWD")
            .map(|r|s(r,"forward-to")).filter(|name| !name.is_empty());
        select::one_of(&api, "ip/dns/forwarders", "name,dns-servers", "name", names)
            .unwrap_or_else(|_| json!([]))
    } else {
        json!([])
    };
    let mut result = local_dns_rows(records, list(&groups)?)?;
    // One user refresh serves both views. The upstream list is informational
    // and may be unavailable even when reading static records is permitted.
    result["router_dns"] = router_dns(&api).unwrap_or(Value::Null);
    Ok(result)
}

fn router_dns(api: &impl Rest) -> Checked<Value> {
    use std::net::IpAddr;
    let data = api.get("ip/dns")?;
    let dns = data.as_array().and_then(|v| v.first()).unwrap_or(&data);
    if !dns.is_object() {
        return Err("Не удалось прочитать параметры DNS RouterOS");
    }
    let mut servers = Vec::new();
    for field in ["servers", "dynamic-servers"] {
        let values = &dns[field];
        for value in values.as_array().map(Vec::as_slice).unwrap_or_else(|| std::slice::from_ref(values)) {
            for part in value.as_str().unwrap_or_default().split(',') {
                if let Ok(ip) = part.trim().parse::<IpAddr>() {
                    if !servers.contains(&ip) {
                        servers.push(ip);
                    }
                }
            }
        }
    }
    // Never return the raw DoH URL. Its path, credentials or query may be secret.
    let doh = url::Url::parse(s(dns, "use-doh-server").trim()).ok().filter(|u| u.scheme() == "https");
    let mut own = BTreeSet::new();
    let mut addresses = |path| -> Checked<()> {
        for row in list(&select::fields(api,path,"address")?)? {
            if let Some(ip) = s(row, "address").split('/').next().and_then(|v| v.parse::<IpAddr>().ok()) {
                own.insert(ip);
            }
        }
        Ok(())
    };
    addresses("ip/address")?;
    if servers.iter().any(IpAddr::is_ipv6) || matches!(doh.as_ref().and_then(url::Url::host), Some(url::Host::Ipv6(_))) {
        addresses("ipv6/address")?;
    }
    let usable = |ip: &IpAddr| {
        if own.contains(ip) || ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
            return false;
        }
        match ip {
            IpAddr::V4(v) => !v.is_link_local() && !v.is_broadcast()
                && !matches!(v.octets(), [198, 18, _, _])
                && !crate::veth::current().contains(*v),
            IpAddr::V6(v) => !v.is_unicast_link_local() && v.to_ipv4_mapped().is_none(),
        }
    };
    servers.retain(usable);
    let doh_host = doh.as_ref().and_then(|u| match u.host()? {
        url::Host::Ipv4(v) if usable(&v.into()) => Some(v.to_string()),
        url::Host::Ipv6(v) if usable(&v.into()) => Some(v.to_string()),
        url::Host::Domain(name) if name != "localhost" && !servers.is_empty() => Some(name.to_string()),
        _ => None,
    });
    Ok(json!({"servers":servers, "doh_host":doh_host}))
}

#[cfg(test)]
#[test]
fn router_dns_excludes_local_addresses_and_never_exposes_doh_secrets() {
    struct Mock;
    impl Rest for Mock {
        fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
            if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
            assert_eq!(method, "GET");
            Ok(match path {
                "ip/dns" => json!([{
                    "servers":format!("10.0.0.254, 1.1.1.1,{},{},127.0.0.1,198.18.1.2",veth_ip(),crate::veth::current().gateway),
                    "dynamic-servers":["1.1.1.1","8.8.8.8","::1","fe80::1","2001:db8::1","2001:db8::2"],
                    "use-doh-server":"https://name:password@dns.example.org/private?token=secret"
                }]),
                "ip/address" => json!([{"address":"10.0.0.254/24"}]),
                "ipv6/address" => json!([{"address":"2001:db8::1/64"}]),
                _ => panic!("unexpected RouterOS request"),
            })
        }
    }
    assert_eq!(router_dns(&Mock).unwrap(), json!({
        "servers":["1.1.1.1","8.8.8.8","2001:db8::2"], "doh_host":"dns.example.org"
    }));
}

fn local_dns_rows(records: &[Value], groups: &[Value]) -> Checked<Value> {
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    for row in records {
        let name = s(row, "name").trim().trim_end_matches('.').to_ascii_lowercase();
        let regexp = s(row, "regexp");
        let supported = regexp.is_empty() && crate::network::local_domain(&name);
        let kind = match s(row, "type") {
            "" => "A",
            other => other,
        };
        let mut upstreams = BTreeSet::new();
        let value = if kind == "FWD" {
            let target = s(row, "forward-to");
            let addresses = groups.iter().find(|r| s(r, "name") == target)
                .and_then(|r| r.get("dns-servers")).unwrap_or(&row["forward-to"]);
            for item in addresses.as_array().map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(addresses)) {
                for raw in item.as_str().unwrap_or_default().split(',') {
                    if let Ok(ip) = raw.trim().parse::<Ipv4Addr>() {
                        if !ip.is_loopback() && !crate::veth::current().contains(ip) {
                            upstreams.insert(ip.to_string());
                        }
                    }
                }
            }
            target
        } else {
            ["address", "cname", "text", "mx-exchange", "srv-target", "ns", "ptr"]
                .iter().map(|k| s(row, k)).find(|v| !v.is_empty()).unwrap_or("")
        };
        let entry = json!({"name":if name.is_empty() { regexp } else { &name },
            "subdomains":yes(&row["match-subdomain"]), "type":kind,
            "value":value.chars().take(256).collect::<String>(), "upstreams":upstreams,
            "enabled":!yes(&row["disabled"]), "supported":supported});
        if seen.insert(entry.to_string()) {
            rows.push(entry);
        }
    }
    Ok(json!({"ok":true,"rows":rows}))
}

#[cfg(test)]
#[test]
fn router_dns_rows_preserve_exact_names_forwarders_and_unusable_records() {
    let fwd = json!({"name":"Example.Org.", "type":"FWD", "forward-to":"office", "match-subdomain":"true"});
    let records = [fwd.clone(), fwd, json!({"name":"example.org","disabled":"yes"}),
        json!({"regexp":"^test","type":"A"})];
    let groups = [json!({"name":"office","dns-servers":format!("10.0.0.1,{},127.0.0.1,10.0.0.1",veth_ip())})];
    let out = local_dns_rows(&records, &groups).unwrap();
    let rows = out["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["name"], "example.org");
    assert_eq!(rows[0]["subdomains"], true);
    assert_eq!(rows[0]["upstreams"], json!(["10.0.0.1"]));
    assert_eq!(rows[1]["enabled"], false);
    assert_eq!(rows[2]["supported"], false);
}

fn lease_info(r: &Value) -> Value {
    let pick = |key, alternate| {
        let text = s(r, key);
        if !text.is_empty() {
            text
        } else {
            s(r, alternate)
        }
    };
    let bound = r["status"] == "bound";
    let address = if bound {
        pick("active-address", "address")
    } else {
        s(r, "address")
    };
    let mac = pick("active-mac-address", "mac-address").to_ascii_uppercase();
    let server = pick("active-server", "server");
    let client = pick("active-client-id", "client-id");
    let owner = if address.parse::<Ipv4Addr>().is_ok() && !mac.is_empty() {
        format!(
            "{:x}",
            Sha256::digest(json!([server, mac, client, address]).to_string())
        )
    } else {
        String::new()
    };
    let fingerprint = format!(
        "{:x}",
        Sha256::digest(
            json!([
                r[".id"],
                address,
                mac,
                server,
                client,
                r["comment"],
                yes(&r["dynamic"]),
                yes(&r["disabled"])
            ])
            .to_string()
        )
    );
    json!({"owner":owner,"address":address,"mac":mac,"host":s(r,"host-name"),"comment":s(r,"comment"),"server":server,
        "active":bound&&!yes(&r["disabled"]),"status":s(r,"status"),"disabled":yes(&r["disabled"]),
        "dynamic":yes(&r["dynamic"]),"seen":s(r,"last-seen"),"expires":s(r,"expires-after"),"id":fingerprint})
}
pub fn leases() -> Checked<Value> {
    let data = select::fields(&Session::new()?, LEASE, select::LEASE_FIELDS)?;
    let mut result: Vec<_> = list(&data)?.iter().map(lease_info).collect();
    result.sort_by_key(|r| {
        (
            s(r, "server").to_owned(),
            s(r, "host").to_lowercase(),
            s(r, "address").parse::<Ipv4Addr>().ok(),
        )
    });
    Ok(json!({"ok":true,"leases":result}))
}
pub fn clients() -> Checked<Value> {
    clients::clients()
}

/// Dedicated to the resource sampler. Reuse its TLS connection, but never
/// carry a session across a credentials/CA change or a failed request.
#[derive(Default)]
pub(crate) struct DashboardSession {
    cached: Option<([u8; 32], Session)>,
}

impl DashboardSession {
    pub(crate) fn resources(&mut self) -> Checked<Value> {
        let cached = self.cached.take();
        let endpoint = RouterEndpoint::current()?;
        let creds = credentials(&endpoint)?;
        let mut hash = Sha256::new();
        let destination = endpoint.socket.to_string();
        for part in [&creds.0, &creds.1, &creds.2, &endpoint.authority, &destination] {
            hash.update(part.len().to_le_bytes());
            hash.update(part.as_bytes());
        }
        let key: [u8; 32] = hash.finalize().into();
        let session = match cached {
            Some((old, session)) if old == key => session,
            _ => Session::from_credentials(creds, endpoint, Duration::from_millis(1500))?,
        };
        let row = session.get("system/resource")?;
        self.cached = Some((key, session));
        Ok(row)
    }
}

// Return only the installation medium. Never publish paths or environment
// variables from the RouterOS container inventory.
fn root_medium(rows: &Value) -> Option<&'static str> {
    let mut matched = rows.as_array()?.iter().filter(|row| {
        row["name"] == crate::install_profile::current().container && yes(&row["running"])
    });
    let row = matched.next()?;
    if matched.next().is_some() {
        return None;
    }
    let dir = row["root-dir"].as_str()?.trim_matches('/');
    match dir.split('/').collect::<Vec<_>>().as_slice() {
        ["universal-vpn", "rootfs" | "rootfs-09"] | ["flash", "universal-vpn", "rootfs" | "rootfs-09"] => Some("internal"),
        [disk, "universal-vpn", "rootfs" | "rootfs-redir83" | "rootfs-09"] if !matches!(*disk, "" | "." | ".." | "flash") => Some("external"),
        _ => None,
    }
}

#[test]
fn wizard_detects_known_installation_layouts_only() {
    let row = |dir: &str| json!({"running":"true","name":"universal-vpn-core","root-dir":dir});
    for (path, medium) in [
        ("/universal-vpn/rootfs", Some("internal")),
        ("flash/universal-vpn/rootfs/", Some("internal")),
        ("/usb1-part1/universal-vpn/rootfs", Some("external")),
        ("/usb1-part1/universal-vpn/rootfs-redir83", Some("external")),
        ("/other/path", None),
    ] {
        assert_eq!(root_medium(&json!([row(path)])), medium);
    }
    let item = row("universal-vpn/rootfs");
    assert_eq!(root_medium(&json!([item, item])), None);
    assert_eq!(root_medium(&Value::Null), None);
}

pub fn inspect(state: &Value) -> Checked<Value> {
    let api = Session::new()?;
    let resources = api.get("system/resource")?;
    let resources = resources
        .as_array()
        .and_then(|v| v.first())
        .unwrap_or(&resources);
    let dns = api.get("ip/dns").unwrap_or(Value::Null);
    let dns = dns.as_array().and_then(|v| v.first()).unwrap_or(&dns);
    let route = select::fields(&api, ROUTE, "gateway,dst-address,active,routing-table,distance,comment")?;
    let mut routes = vec![];
    for r in list(&route)? {
        if s(r, "gateway").split(['%', '@']).next() == Some(veth_ip()) {
            let mut item = json!({"network":r["dst-address"],"active":yes(&r["active"]),"table":r["routing-table"],"distance":r["distance"],"comment":r["comment"]});
            if r["dst-address"] == "0.0.0.0/0" {
                if let Some(scope) = capture::route_scope(state, r) {
                    item["scope"] = scope;
                }
            } else if r["comment"] == ROUTE_TAG || capture::managed_prefix(r) {
                item["managed_export"] = true.into();
                if state["published_scenario_routes"].as_array()
                    .is_some_and(|nets| nets.contains(&r["dst-address"])) {
                    item["scenario_export"] = true.into();
                }
            }
            routes.push(item)
        }
    }
    let mut installation = crate::dashboard::installation();
    installation["medium"] = api
        .get(&format!("container?interface={}&.proplist=name,running,root-dir", crate::install_profile::current().veth))
        .ok()
        .and_then(|rows| root_medium(&rows))
        .into();
    Ok(
        json!({"ok":true,"installation":installation,"model":resources["board-name"],"version":resources["version"],"architecture":resources["architecture-name"],
        "free_memory":resources["free-memory"],"free_disk":resources["free-hdd-space"],"routes":routes,
        "total_memory":resources["total-memory"],"total_disk":resources["total-hdd-space"],"cores":resources["cpu-count"],
        "cpu_load":resources["cpu-load"],"cpu_mhz":resources["cpu-frequency"],"cache_used":dns["cache-used"],"cache_limit":dns["cache-size"]}),
    )
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Dhcp {
    id: String,
    action: String,
    address: Ipv4Addr,
    mac: String,
}
pub fn validate(actions: &[Dhcp]) -> Checked<()> {
    if actions.len() > 64 {
        return Err("За одно применение доступно до 64 действий DHCP");
    }
    let mut seen = BTreeSet::new();
    for a in actions {
        if crate::veth::current().contains(a.address)
            || a.id.len() != 64
            || !a.id.bytes().all(|c| c.is_ascii_hexdigit())
            || !seen.insert(&a.id)
            || !matches!(a.action.as_str(), "pin" | "unpin" | "enable" | "disable")
            || a.mac.len() != 17
            || !a
                .mac
                .split(':')
                .all(|n| n.len() == 2 && n.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("Проверьте выбранные действия DHCP");
        }
    }
    Ok(())
}
fn requests(data: &Value) -> Checked<Vec<Dhcp>> {
    if data["dhcp"].is_null() {
        return Ok(vec![]);
    }
    let rows = Vec::<Dhcp>::deserialize(&data["dhcp"]).map_err(|_| "Неверный формат DHCP")?;
    validate(&rows)?;
    Ok(rows)
}

fn net_parts(text: &str, strict: bool) -> Checked<(u32, u32)> {
    let (a, b) = text.split_once('/').unwrap_or((text, "32"));
    let ip = u32::from(a.parse::<Ipv4Addr>().map_err(|_| "Проверьте IPv4-адрес")?);
    let len = b
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=32).contains(n))
        .ok_or("Неверная маска IPv4")?;
    let mask = u32::MAX << (32 - len);
    if strict && ip & mask != ip {
        return Err("Проверьте адрес сети RouterOS");
    }
    Ok((ip & mask, ip | !mask))
}
fn overlaps(a: (u32, u32), b: (u32, u32)) -> bool {
    a.0 <= b.1 && a.1 >= b.0
}
pub(crate) const EXPORT_LIMIT: usize = 128;
pub(crate) const EXPORT_LIMIT_MESSAGE: &str =
    "В этой сборке доступно до 128 маршрутов RouterOS вместе с сетями из правил";

pub(crate) fn canonical_destination(value: &str) -> Checked<String> {
    let (start, end) = net_parts(value, true)?;
    Ok(format!("{}/{}", Ipv4Addr::from(start), 32 - (end ^ start).count_ones()))
}

/// Derive the RouterOS input only. Never copy these rows into editable manual
/// routes, which are inserted before scenario rules in Mihomo's ordered policy.
pub(crate) fn with_scenario(data: &Value, prefixes: &Value) -> Checked<Value> {
    let mut combined = if data.is_null() { json!({}) } else { data.clone() };
    if prefixes.is_null() {
        return Ok(combined);
    }
    let nets = prefixes.as_array().ok_or("Проверьте сети сценария")?;
    if !nets.is_empty() {
        if combined["routes"].is_null() {
            combined["routes"] = json!([]);
        }
        let rows = combined["routes"].as_array_mut().ok_or("Проверьте список маршрутов")?;
        for prefix in nets {
            rows.push(json!({"network":prefix,"metric":100,"enabled":true,"export":true}));
        }
    }
    Ok(combined)
}

pub(crate) fn exports(data: &Value) -> Checked<BTreeMap<String, u16>> {
    if data["routes"].as_array().into_iter().flatten().any(|r| r["export"] == true &&
        r.get("members").is_some_and(|m| !m.as_array().is_some_and(|a| a.iter().any(|v| v=="*")))) {
        return Err("Личный маршрут нельзя экспортировать на весь роутер");
    }
    let mut result = BTreeMap::new();
    for (net, metric) in data["routes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["enabled"] == true && r["export"] == true)
        .map(|r| (s(r, "network").to_owned(), r["metric"].as_u64()))
        .chain(
            crate::network::rule_exports(data)?
                .into_iter()
                .map(|prefix| (prefix, Some(100))),
        )
    {
        let text = if net.contains('/') {
            net
        } else {
            format!("{net}/32")
        };
        let prefix = net_parts(&text, true)?;
        for blocked in [
            "0.0.0.0/8",
            "10.0.0.0/8",
            "100.64.0.0/10",
            "127.0.0.0/8",
            "169.254.0.0/16",
            "172.16.0.0/12",
            "192.0.0.0/24",
            "192.0.2.0/24",
            "192.168.0.0/16",
            "192.88.99.0/24",
            "198.18.0.0/15",
            "198.51.100.0/24",
            "203.0.113.0/24",
            "224.0.0.0/3",
            "1.1.1.1",
            "8.8.8.8",
        ] {
            if overlaps(prefix, net_parts(blocked, true)?) {
                return Err(
                    "Маршрут пересекается со служебной сетью, DNS, FakeIP или локальным адресом",
                );
            }
        }
        let metric = metric
            .filter(|n| (1..=254).contains(n))
            .ok_or("Неверная метрика RouterOS")? as u16;
        if result.insert(text, metric).is_some() {
            return Err("Маршрут уже экспортируется в RouterOS");
        }
    }
    if result.len() > EXPORT_LIMIT {
        return Err(EXPORT_LIMIT_MESSAGE);
    }
    Ok(result)
}

fn protected(cfg: &Value, addresses: &Value) -> Checked<Vec<(u32, u32)>> {
    let mut ranges = vec![];
    for addr in list(addresses)? {
        ranges.push(net_parts(s(addr, "address"), false)?);
    }
    let mut hosts = BTreeSet::<String>::new();
    for proxy in cfg["proxies"].as_array().into_iter().flatten() {
        for entity in std::iter::once(proxy).chain(proxy["peers"].as_array().into_iter().flatten())
        {
            let host = s(entity, "server");
            if !host.is_empty() && !host.contains(':') {
                hosts.insert(host.to_owned());
            }
        }
    }
    for key in [
        "nameserver",
        "proxy-server-nameserver",
        "direct-nameserver",
        "default-nameserver",
        "fallback",
    ] {
        for server in cfg["dns"][key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let text = server.split_once("://").map_or(server, |(_, v)| v);
            let host = text.split([':', '/', '#', '?']).next().unwrap_or("");
            if !host.is_empty() && host != "system" {
                hosts.insert(host.to_owned());
            }
        }
    }
    if hosts.len() > 256 {
        return Err("Слишком много адресов для безопасной проверки маршрута");
    }
    if hosts.is_empty() {
        return Ok(ranges);
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("route-guard".into())
        .spawn(move || {
            let mut endpoints = vec![];
            for host in hosts {
                let Ok(addrs) = (host.as_str(), 0).to_socket_addrs() else {
                    return;
                };
                for addr in addrs {
                    if let std::net::IpAddr::V4(ip) = addr.ip() {
                        if ip.octets()[..2] == [198, 18] {
                            return;
                        }
                        let n = u32::from(ip);
                        endpoints.push((n, n));
                    }
                }
            }
            let _ = tx.send(endpoints);
        })
        .map_err(|_| "Нет ресурсов для проверки маршрута")?;
    ranges.extend(
        rx.recv_timeout(Duration::from_secs(8))
            .map_err(|_| "Не удалось проверить адреса VPN-серверов и DNS")?,
    );
    Ok(ranges)
}

#[derive(Clone, Deserialize, Serialize)]
enum Change {
    Clients(capture::Delta),
    Captured(clients::Delta),
    Route {
        network: String,
        before: Option<u16>,
        after: Option<u16>,
    },
    Return {
        network: String,
        add: bool,
    },
    Lease {
        action: String,
        before: Value,
        // Older journals have only the panel's comment as evidence of a pin.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pinned: Option<String>,
    },
}
fn lease_matches(row: &Value, id: &Value) -> bool {
    let r = lease_info(row);
    !s(id, "owner").is_empty() && r["owner"] == id["owner"]
}
fn action_label(action: &str) -> &'static str {
    match action {
        "enable" => "Включить",
        "disable" => "Отключить",
        "pin" => "Закрепить",
        "unpin" => "Открепить",
        _ => "Изменить",
    }
}
impl Change {
    fn display(&self) -> Value {
        match self {
            Self::Clients(delta) => delta.summary(),
            Self::Captured(delta) => delta.display(),
            Self::Route {
                network,
                before,
                after,
            } => {
                json!({"what":"Маршрут","key":network,"action":if after.is_none(){"Удалить"}else if before.is_none(){"Добавить"}else{"Изменить"},"from":before,"to":after})
            }
            Self::Return { network, add } => {
                json!({"what":"Обратный путь","key":network,"action":if *add{"Добавить"}else{"Удалить"},"to":BYPASS})
            }
            Self::Lease { action, before, .. } => {
                json!({"what":"DHCP","key":lease_info(before)["address"],"action":action_label(action),"to":lease_info(before)["mac"]})
            }
        }
    }
}

fn current_route(rows: &Value, network: &str) -> Checked<Option<(String, u16)>> {
    let mut found = None;
    for r in list(rows)?
        .iter()
        .filter(|r| r["dst-address"] == network && matches!(s(r, "routing-table"), "" | "main"))
    {
        if found.is_some()
            || r["comment"] != ROUTE_TAG
            || r["gateway"] != veth_ip()
            || yes(&r["dynamic"])
            || yes(&r["disabled"])
        {
            return Err("В RouterOS уже есть независимый или изменённый маршрут для сети");
        }
        found = Some((
            rid(r)?.into(),
            s(r, "distance")
                .parse::<u16>()
                .ok()
                .filter(|n| (1..=254).contains(n))
                .ok_or("Неверная метрика активного маршрута")?,
        ));
    }
    Ok(found)
}
fn current_return(rows: &Value, network: &str) -> Checked<Option<String>> {
    let mut found = None;
    for r in list(rows)?.iter().filter(|r| {
        let source = s(r, "src-address");
        r["dst-address"] == network && source.strip_suffix("/32").unwrap_or(source) == veth_ip()
    }) {
        if found.is_some()
            || r["comment"] != RETURN_TAG
            || r["action"] != "lookup-only-in-table"
            || r["table"] != BYPASS
            || yes(&r["disabled"])
        {
            return Err("Обратный путь уже задан другим правилом RouterOS");
        }
        found = Some(rid(r)?.into());
    }
    Ok(found)
}
fn linked(data: &Value) -> bool {
    data["clients"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|r| !s(r, "dhcp_owner").is_empty())
}
// The lease ID can change after make-static. The owner token is a hash of
// server, MAC, client ID and the effective IP. Reject duplicates and owners
// that happen to have inherited the same IP since the editor was opened.
fn affected_leases(api: &impl Rest, data: &Value, actions: &[Dhcp]) -> Checked<Value> {
    // Match both possible representations of the effective address. The
    // filter deliberately includes competing owners and unbound leases.
    let mut keys = BTreeSet::new();
    for client in data["clients"].as_array().into_iter().flatten() {
        if !s(client, "dhcp_owner").is_empty() {
            let raw = s(client, "address");
            keys.insert(raw.strip_suffix("/32").unwrap_or(raw).to_owned());
        }
    }
    keys.extend(actions.iter().map(|a| a.address.to_string()));
    let keys = keys.into_iter().collect::<Vec<_>>();
    let mut rows = vec![];
    for group in keys.chunks(16) {
        let filters = group.iter().flat_map(|ip| [select::eq("address",ip), select::eq("active-address",ip)]);
        // The inverse journal needs all static settings when making changes.
        let fields = if actions.is_empty() { select::LEASE_FIELDS } else { "" };
        let found = select::rows(api, LEASE, fields, select::any(filters))?;
        for row in list(&found)? {
            // Different configured/active addresses may match two batches.
            let info = lease_info(row);
            if group.iter().any(|ip| info["address"] == *ip) {
                rows.push(row.clone());
            }
        }
    }
    Ok(Value::Array(rows))
}

fn verify_owners(data: &Value, leases: &Value, actions: &[Dhcp]) -> Checked<()> {
    let mut seen = BTreeSet::new();
    let rows = list(leases)?.iter().map(lease_info).collect::<Vec<_>>();
    for client in data["clients"].as_array().into_iter().flatten() {
        let owner = s(client, "dhcp_owner");
        if owner.is_empty() {
            continue;
        }
        let address = s(client, "address")
            .strip_suffix("/32")
            .unwrap_or(s(client, "address"));
        let mut matches = rows.iter().filter(|v| v["address"] == address);
        let row = matches
            .next()
            .ok_or("DHCP-аренда клиента отсутствует в RouterOS")?;
        if row["owner"] != owner || matches.next().is_some() || !seen.insert(owner) {
            return Err("Владелец DHCP-адреса изменился или адрес указан неоднозначно");
        }
        let action = actions
            .iter()
            .find(|r| row["id"] == r.id)
            .map(|a| a.action.as_str());
        if action == Some("unpin") {
            return Err("Сначала удалите маршрут DHCP-клиента");
        }
        if row["dynamic"] == true && !matches!(action, Some("pin" | "disable")) {
            return Err("Сначала закрепите динамическую DHCP-аренду");
        }
        if client["enabled"] == true
            && (action == Some("disable") || row["disabled"] == true && action != Some("enable"))
        {
            return Err("Отключите маршрут клиента перед отключением его DHCP-аренды");
        }
    }
    Ok(())
}
// Exports are part of the LAN generation. An old global route and its
// per-destination escape rule are removed only as a verified, owned pair,
// after the replacement is active. The inverse journal restores both.
fn plan_routes(api: &impl Rest, old: &Value, data: &Value, cfg: &Value) -> Checked<Vec<Change>> {
    let (before, after) = (exports(old)?, exports(data)?);
    let mut retired = Vec::new();
    if before.is_empty() && after.is_empty() { return Ok(retired); }
    let destinations = before.keys().chain(after.keys()).collect::<BTreeSet<_>>();
    let nets = || destinations.iter().map(|n| n.as_str());
    // Keep every competing row at a destination, including foreign and disabled entries.
    let routes = select::one_of(api, ROUTE, select::ROUTE_FIELDS, "dst-address", nets())?;
    let rules = select::one_of(api, RULE, select::RULE_FIELDS, "dst-address", nets())?;
    let guards = if before == after || after.is_empty() { vec![] } else {
        protected(cfg, &select::fields(api, select::ADDRESS, select::IP_FIELDS)?)?
    };
    for dest in destinations {
        let actual = current_route(&routes,dest)?.map(|(_,m)| m);
        let returned = current_return(&rules,dest)?.is_some();
        if after.contains_key(dest) {
            let prefix = net_parts(dest, true)?;
            if guards.iter().any(|guard| overlaps(prefix,*guard)) {
                return Err("Маршрут затрагивает адрес RouterOS, DNS или VPN-сервера");
            }
        }
        if actual.is_none() && !returned { continue; }
        if actual != before.get(dest).copied() || !returned || actual.is_none() {
            return Err("Маршруты RouterOS изменились, проверьте список перед применением");
        }
        retired.push(Change::Route { network:dest.clone(), before:actual, after:None });
        retired.push(Change::Return { network:dest.clone(), add:false });
    }
    Ok(retired)
}

fn plan(api: &impl Rest, old: &Value, data: &Value, cfg: &Value) -> Checked<Vec<Change>> {
    let retired = plan_routes(api, old, data, cfg)?;
    let mut output: Vec<_> = clients::plan(api, data)?.into_iter().map(Change::Captured).collect();
    if let Some(delta) = capture::plan(api, old, data)? {
        output.push(Change::Clients(delta));
    }
    output.extend(retired);
    let dhcp = requests(data)?;
    if !dhcp.is_empty() || linked(data) {
        let leases = affected_leases(api, data, &dhcp)?;
        verify_owners(data, &leases, &dhcp)?;
        for req in dhcp {
            let row = list(&leases)?
                .iter()
                .find(|r| lease_info(r)["id"] == req.id)
                .ok_or("DHCP-аренда изменилась, обновите список и черновик")?;
            rid(row)?;
            let info = lease_info(row);
            if info["mac"] != req.mac
                || info["address"] != req.address.to_string()
                || list(&leases)?
                    .iter()
                    .filter(|r| lease_matches(r, &info))
                    .count()
                    != 1
            {
                return Err("Не удалось однозначно определить DHCP-клиента");
            }
            if req.action == "pin" || (req.action == "disable" && info["dynamic"] == true) {
                if info["active"] != true
                    || info["dynamic"] != true
                    || s(row, "active-address").is_empty()
                {
                    return Err("Закрепить можно только активную динамическую аренду");
                }
            } else if info["dynamic"] == true {
                return Err("Сначала закрепите аренду DHCP");
            }
            if req.action == "disable" && info["disabled"] == true
                || req.action == "enable" && info["disabled"] == false
            {
                continue;
            }
            output.push(Change::Lease {
                action: req.action,
                before: row.clone(),
                pinned: None,
            });
        }
    }
    Ok(output)
}

// This flag is derived from the compiled rules, never from an editable
// network object. The published value is the rollback baseline, even if a
// newer compiler has already rebuilt the same active profile at boot.
fn router_input(data: &Value, prefixes: &Value, capture: bool) -> Checked<Value> {
    let mut result = with_scenario(data, prefixes)?;
    if let Some(fields) = result.as_object_mut() {
        fields.remove("scenario_capture");
        fields.remove("vpn_endpoints");
    }
    if capture {
        result["scenario_capture"] = true.into();
    }
    Ok(result)
}

fn published(state: &Value) -> Checked<Value> {
    let mut before = router_input(&state["modules"]["network"], &state["published_scenario_routes"],
        state["published_scenario_capture"] == true)?;
    if !state["published_vpn_endpoints"].is_null() {
        before["vpn_endpoints"] = state["published_vpn_endpoints"].clone();
    }
    Ok(before)
}

fn proposed(data: &Value, view: &Value) -> Checked<Value> {
    router_input(data, &view["network"]["scenario_exports"],
        view["network"]["scenario_capture"] == true)
}

// Only the compiled blocked preset can request automatic Telegram routes.
// check_ipv4 is emitted only when every other rule permits selective ingress.
fn resolve_ingress(api: &impl Rest, before: &Value, data: &mut Value, view: &Value) -> Checked<Vec<Value>> {
    let automatic = view["active"].is_string() && view["scenarios"].as_array()
        .is_some_and(|rows| rows.iter().any(|r| r["id"] == view["active"] && r["kind"] == "blocked"));
    check_ingress(api, before, data, view, automatic)
}

fn check_ingress(api: &impl Rest, before: &Value, data: &mut Value, view: &Value, automatic: bool) -> Checked<Vec<Value>> {
    let Some(required) = view["network"]["check_ipv4"].as_array() else { return Ok(vec![]) };
    let previous = exports(before)?;
    let mut next = exports(data)?;
    // A more specific foreign route can change the result. Inspect all
    // relevant prefixes and discard unrelated tables at the router.
    let routes = select::rows(api, ROUTE, "dst-address,routing-table,gateway,active,disabled,invalid",
        select::any([select::eq("routing-table","main"),select::eq("routing-table",BYPASS),
                     select::eq("routing-table",""),vec!["-routing-table".into()]]))?;
    let routes = list(&routes)?;
    let rules = select::fields(api, RULE, select::RULE_FIELDS)?;
    let rules = list(&rules)?;
    let gateway = veth_ip();
    let active = |r: &Value| yes(&r["active"]) && !yes(&r["disabled"]) && !yes(&r["invalid"]);
    let bypass = routes.iter().any(|r| {
        r["routing-table"] == BYPASS && r["dst-address"] == "0.0.0.0/0" && active(r)
    });
    let mut verified = BTreeSet::new();
    let mut diverted = BTreeSet::new();
    let mut conflicts = BTreeSet::new();
    for r in routes.iter().filter(|r| active(r)) {
        let prefix = s(r, "dst-address");
        let table = s(r,"routing-table");
        let main = matches!(table, "" | "main");
        if (main && r["gateway"] != gateway) || table == BYPASS {
            if let Ok((first, _)) = net_parts(prefix, false) {
                diverted.insert((first, prefix));
            }
        }
        if !main { continue; }
        if r["gateway"] != gateway || !verified.insert(prefix) {
            conflicts.insert(prefix);
        }
    }
    let mut returns = BTreeSet::new();
    for r in rules.iter().filter(|r| !yes(&r["disabled"]) && !yes(&r["invalid"])) {
        let src = s(r,"src-address");
        if src.strip_suffix("/32").unwrap_or(src) != gateway { continue; }
        let prefix = s(r,"dst-address");
        if r["action"] != "lookup-only-in-table" || r["table"] != BYPASS
            || !s(r, "interface").is_empty() || !s(r,"routing-mark").is_empty()
            || !returns.insert(prefix) {
            conflicts.insert(prefix);
        }
    }
    // Keep independent routes outside the journal. Only create a scoped
    // prefix when both halves are absent or the panel owns the old pair.
    let mut added = Vec::new();
    if automatic {
        for value in required {
            let prefix = value.as_str().ok_or("Проверьте сети Telegram")?;
            if next.contains_key(prefix) { continue; }
            if previous.contains_key(prefix) || (!verified.contains(prefix)
                && !returns.contains(prefix) && !conflicts.contains(prefix))
            {
                added.push(value.clone());
            }
        }
        if !added.is_empty() {
            *data = with_scenario(data, &json!(added))?;
            next = exports(data)?;
        }
    }
    let covered = !required.is_empty() && required.iter().all(|v| {
        let Some(p) = v.as_str() else { return false };
        let Ok((first,last)) = net_parts(p,true) else { return false };
        // A more specific active route wins even when the expected route exists.
        if diverted.range((first,"")..).take_while(|(ip,_)| *ip <= last)
            .any(|(_,key)| net_parts(key,false).is_ok_and(|(_,end)| end<=last)) {
            return false;
        }
        // Managed prefixes use the scoped LAN policy. Global paths are
        // accepted only for pre-existing, independently managed pairs.
        if next.contains_key(p) { return true; }
        !previous.contains_key(p) && bypass && !conflicts.contains(p)
            && verified.contains(p) && returns.contains(p)
    });
    if covered {
        if let Some(fields) = data.as_object_mut() { fields.remove("scenario_capture"); }
    } else if automatic {
        return Err("Не подтверждены маршруты Telegram для клиентов LAN. Проверьте конфликты в RouterOS.");
    } else {
        data["scenario_capture"] = true.into();
    }
    Ok(added)
}

fn store_scenario_routes(state: &mut Value, mut routes: Value, added: Vec<Value>) -> Checked<()> {
    if !added.is_empty() {
        if routes.is_null() { routes = json!([]); }
        routes.as_array_mut().ok_or("Проверьте сети сценария")?.extend(added);
    }
    state["view"]["network"]["scenario_exports"] = routes.clone();
    state["published_scenario_routes"] = routes;
    Ok(())
}

// Read back the entire policy including ordering, jumps and active routes.
// On a mixed installation also verify independently managed paths.
fn verify_selective_path(api: &impl Rest, state: &Value) -> Checked<()> {
    let data = published(state)?;
    if !exports(&data)?.is_empty() {
        capture::verified(api,&data)?;
    }
    let mut proof = data.clone();
    check_ingress(api, &data, &mut proof, &state["view"], false)?;
    if proof["scenario_capture"] == true {
        return Err("RouterOS не подтвердил маршруты Telegram для клиентов LAN");
    }
    Ok(())
}

// Read the same route and return-path evidence as commit, without publishing anything.
pub(crate) fn preview_capture(state: &Value, data: &Value, view: &Value) -> Checked<bool> {
    let mut input = proposed(data, view)?;
    if configured() && view["network"]["check_ipv4"].is_array() {
        resolve_ingress(&Session::new()?, &published(state)?, &mut input, view)?;
    }
    Ok(input["scenario_capture"] == true)
}

pub fn diff(data: &Value, view: &Value) -> Checked<Value> {
    let state = crate::native::read(crate::native::ACTIVE)?;
    if state["view"]["revision"] != view["revision"] {
        return Err("Черновик изменился. Обновите список маршрутов");
    }
    let baseline = published(&state)?;
    let mut data = proposed(data, view)?;
    let modules = if state["staged"].is_object() { &state["staged"] } else { &state["modules"] };
    data["vpn_endpoints"] = crate::vpn::endpoints::collect(&modules["vpn"], view)?;
    let api = Session::new()?;
    resolve_ingress(&api, &baseline, &mut data, view)?;
    let cfg = crate::native::read("/etc/mihomo/native/run.json")?;
    let edits = plan(&api, &baseline, &data, &cfg)?;
    let mut changes = vec![];
    for edit in edits {
        match edit {
            Change::Clients(d) => changes.extend(d.display()),
            _ => changes.push(edit.display()),
        }
    }
    Ok(json!({"ok":true,"changes":changes}))
}
fn lease(api: &impl Rest, id: &Value) -> Checked<Option<Value>> {
    let address = s(id, "address");
    if address.parse::<Ipv4Addr>().is_err() { return Err("Не удалось однозначно определить DHCP-клиента"); }
    let rows = select::rows(api, LEASE, "", select::any([
        select::eq("address",address), select::eq("active-address",address),
    ]))?;
    if list(&rows)?.iter().any(|r| {
        let v = lease_info(r);
        v["address"] == id["address"] && v["owner"] != id["owner"]
    }) {
        return Err("Владелец DHCP-адреса изменился во время применения");
    }
    let mut matching = list(&rows)?.iter().filter(|row| lease_matches(row, id));
    let first = matching.next().cloned();
    if matching.next().is_some() {
        return Err("Найдено несколько совпадающих аренд DHCP");
    }
    Ok(first)
}
fn patch(api: &impl Rest, row: &Value, fields: Value) -> Checked<()> {
    api.send(&format!("{LEASE}/{}", rid(row)?), "PATCH", &fields)
        .map(|_| ())
}
fn make_static(api: &impl Rest, row: &Value) -> Checked<()> {
    api.send(
        "ip/dhcp-server/lease/make-static",
        "POST",
        &json!({"numbers":rid(row)?}),
    )
    .map(|_| ())
}
fn restore_fields(r: &Value) -> Value {
    let mut obj = json!({});
    for key in [
        "address",
        "address-list",
        "agent-circuit-id",
        "agent-remote-id",
        "allow-dual-stack-queue",
        "always-broadcast",
        "block-access",
        "client-id",
        "comment",
        "dhcp-option",
        "dhcp-option-set",
        "disabled",
        "insert-queue-before",
        "lease-time",
        "mac-address",
        "parent-queue",
        "queue-type",
        "rate-limit",
        "routes",
        "server",
        "use-src-mac",
    ] {
        if !r[key].is_null() && r[key] != "" {
            obj[key] = r[key].clone();
        }
    }
    obj
}
// RouterOS may assign a new ID and update binding metadata on make-static.
// Neither proves ownership of administrative changes made before the next GET.
fn same_pin_settings(before: &Value, current: &Value) -> bool {
    let empty = |v: &Value| v.is_null() || v == "" || v.as_array().is_some_and(Vec::is_empty);
    ["disabled", "block-access"].iter().all(|&key| yes(&before[key]) == yes(&current[key]))
        && ["rate-limit", "routes", "address-list", "dhcp-option", "dhcp-option-set"]
            .iter()
            .all(|&key| before[key] == current[key] || empty(&before[key]) && empty(&current[key]))
}

// make-static may change the RouterOS row ID. Keep proof of the acknowledged
// row before PATCH, excluding only the fields changed by that PATCH.
fn pin_signature(row: &Value) -> Checked<String> {
    let mut fields = restore_fields(row);
    let obj = fields.as_object_mut().unwrap();
    obj.remove("comment");
    obj.remove("disabled");
    Ok(format!("{:x}", Sha256::digest(json!([rid(row)?, fields]).to_string())))
}

fn change_lease(
    api: &impl Rest,
    action: &str,
    before: &Value,
    rollback: bool,
    pinned: Option<&str>,
    mut checkpoint: impl FnMut(Option<String>) -> Checked<()>,
) -> Checked<()> {
    let id = lease_info(before);
    let pin_disabled = action == "disable" && id["dynamic"] == true;
    let action = if pin_disabled { "pin" } else { action };
    api.phase("сверка аренды");
    let mut actual = lease(api, &id)?;
    let comment = if s(before, "comment").is_empty() {
        PIN.to_owned()
    } else {
        format!("{PIN} | {}", s(before, "comment"))
    };
    if rollback && action == "unpin" {
        api.phase("восстановление статической аренды");
        if let Some(row) = &actual {
            if yes(&row["dynamic"]) {
                make_static(api, row)?;
                let saved = lease(api, &id)?.ok_or("Не удалось восстановить аренду DHCP")?;
                patch(api, &saved, restore_fields(before))?;
            } else if restore_fields(row) != restore_fields(before) {
                return Err("Аренда уже изменена другим пользователем");
            }
        } else {
            api.send(LEASE, "PUT", &restore_fields(before))?;
        }
        return lease(api, &id)?
            .filter(|r| !yes(&r["dynamic"]))
            .map(|_| ())
            .ok_or("Не удалось восстановить аренду DHCP");
    }
    if rollback && action == "pin" && actual.as_ref().is_none_or(|r| yes(&r["dynamic"])) {
        return Ok(());
    }
    let row = actual
        .take()
        .ok_or("DHCP-аренда изменилась во время применения")?;
    let info = lease_info(&row);
    if !rollback && info["id"] != id["id"] {
        return Err("Аренда DHCP уже изменилась");
    }
    if !rollback && action == "unpin" && restore_fields(&row) != restore_fields(before) {
        return Err("Параметры статической аренды DHCP уже изменились");
    }
    match action {
        "pin" if !rollback => {
            if info["active"] != true || info["dynamic"] != true {
                return Err("DHCP-клиент больше не активен");
            }
            if !same_pin_settings(before, &row) {
                return Err("Аренда DHCP уже изменилась");
            }
            // Until the new ID has been confirmed, a static row could belong
            // to a concurrent administrator. Never infer ownership from a MAC.
            checkpoint(Some("pending".into()))?;
            api.phase("создание статической аренды");
            make_static(api, &row)?;
            api.phase("подтверждение закрепления");
            let changed = lease(api, &id)?
                .filter(|r| !yes(&r["dynamic"]))
                .ok_or("RouterOS не подтвердил закрепление DHCP")?;
            if s(&changed, "comment") != s(before, "comment") {
                return Err("Комментарий DHCP изменился при закреплении");
            }
            if !same_pin_settings(before, &changed) {
                return Err("Параметры DHCP изменились при закреплении");
            }
            checkpoint(Some(pin_signature(&changed)?))?;
            api.phase("метка закрепления");
            let mut fields = json!({"comment":comment});
            if pin_disabled {
                fields["disabled"] = true.into();
            }
            patch(api, &changed, fields)?;
            if !lease(api, &id)?
                .is_some_and(|r| r["comment"] == comment && yes(&r["disabled"]) == pin_disabled)
            {
                return Err("RouterOS не подтвердил метку закрепления");
            }
        }
        "pin" | "unpin" => {
            if yes(&row["dynamic"]) {
                return Err("Проверьте состояние статической аренды DHCP");
            }
            if rollback {
                api.phase("проверка принадлежности аренды");
                let tagged = s(&row, "comment") == comment && yes(&row["disabled"]) == pin_disabled;
                let untagged = s(&row, "comment") == s(before, "comment") && !yes(&row["disabled"]);
                let ours = match pinned {
                    Some(signature) => (tagged || untagged) && pin_signature(&row)? == signature,
                    None => tagged, // Legacy journal, only after a successful panel PATCH.
                };
                if !ours {
                    return Err("Не подтверждена принадлежность статической аренды DHCP");
                }
            } else {
                checkpoint(None)?;
            }
            api.phase("удаление статической аренды");
            api.send(&format!("{LEASE}/{}", rid(&row)?), "DELETE", &Value::Null)?;
            api.phase("подтверждение удаления");
            if lease(api, &id)?.is_some_and(|r| !yes(&r["dynamic"])) {
                return Err("RouterOS не подтвердил открепление DHCP");
            }
        }
        "enable" | "disable" => {
            if yes(&row["dynamic"])
                || rollback
                    && (rid(&row)? != rid(before)? || s(&row, "comment") != s(before, "comment"))
            {
                return Err("Аренда DHCP изменилась");
            }
            let disabled = if rollback {
                yes(&before["disabled"])
            } else {
                action == "disable"
            };
            if yes(&row["disabled"]) != disabled {
                if !rollback {
                    checkpoint(None)?;
                }
                api.phase("изменение состояния аренды");
                patch(api, &row, json!({"disabled":disabled}))?;
            }
            api.phase("подтверждение состояния аренды");
            if !lease(api, &id)?.is_some_and(|r| yes(&r["disabled"]) == disabled) {
                return Err("RouterOS не подтвердил состояние DHCP");
            }
        }
        _ => return Err("Неизвестная операция DHCP"),
    }
    Ok(())
}

fn execute(api: &impl Rest, change: &Change, undo: bool) -> Checked<()> {
    match change {
        Change::Clients(delta) => capture::execute(api, delta, undo)?,
        Change::Captured(delta) => clients::execute(api, delta, undo)?,
        Change::Route {
            network,
            before,
            after,
        } => {
            let (before, after) = if undo {
                (*after, *before)
            } else {
                (*before, *after)
            };
            api.phase("сверка маршрута");
            let row = current_route(&select::rows(api, ROUTE, select::ROUTE_FIELDS, select::eq("dst-address",network))?, network)?;
            let current = row.as_ref().map(|(_, m)| *m);
            if current == after && undo {
                return Ok(());
            }
            if current != before {
                return Err("Маршрут изменился во время применения");
            }
            api.phase(match (&row, after) {
                (None, _) => "добавление",
                (_, None) => "удаление",
                _ => "изменение метрики",
            });
            match (row, after) {
                (None, Some(metric)) => {
                    api.send(
                        ROUTE,
                        "PUT",
                        &json!({"comment":ROUTE_TAG,"routing-table":"main","gateway":veth_ip(),
                    "distance":metric.to_string(),"dst-address":network}),
                    )?;
                }
                (Some((id, _)), None) => {
                    api.send(&format!("{ROUTE}/{id}"), "DELETE", &Value::Null)?;
                }
                (Some((id, _)), Some(metric)) => {
                    api.send(
                        &format!("{ROUTE}/{id}"),
                        "PATCH",
                        &json!({"distance":metric.to_string()}),
                    )?;
                }
                _ => return Err("Пустое изменение маршрута"),
            }
            api.phase("подтверждение маршрута");
            if current_route(&select::rows(api, ROUTE, select::ROUTE_FIELDS, select::eq("dst-address",network))?, network)?.map(|(_, m)| m) != after {
                return Err("RouterOS не подтвердил изменение маршрута");
            }
        }
        Change::Return { network, add } => {
            let add = *add != undo;
            api.phase("сверка правила");
            let row = current_return(&select::rows(api, RULE, select::RULE_FIELDS, select::eq("dst-address",network))?, network)?;
            if row.is_some() == add {
                if undo {
                    return Ok(());
                }
                return Err("Обратный путь изменился во время применения");
            }
            api.phase(if add { "добавление" } else { "удаление" });
            if let Some(id) = row {
                api.send(&format!("{RULE}/{id}"), "DELETE", &Value::Null)?;
            } else {
                api.send(RULE,"PUT",&json!({"src-address":format!("{}/32",veth_ip()),"dst-address":network,"action":"lookup-only-in-table","table":BYPASS,"comment":RETURN_TAG}))?;
            }
            api.phase("подтверждение правила");
            if current_return(&select::rows(api, RULE, select::RULE_FIELDS, select::eq("dst-address",network))?, network)?.is_some() != add {
                return Err("RouterOS не подтвердил обратный путь");
            }
        }
        Change::Lease { action, before, pinned } => {
            change_lease(api, action, before, undo, pinned.as_deref(), |_| Ok(()))?
        }
    }
    Ok(())
}


// Runs only when invited by name on the isolated ax³. Never publish a draft,
// never replace an existing RouterOS record, always unwind our two rows.
#[cfg(all(test,target_arch="aarch64"))]
#[test]
#[ignore = "temporary route on dedicated lab only"]
fn ax3_scenario_export_restore() -> Checked<()> {
    #[allow(deprecated)] // Same TLS backend as the production RouterOS client.
    let _=rustls::crypto::ring::default_provider().install_default();
    const DEST:&str="93.184.216.34/32";
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("route-on-ax3"));
    let api=Session::new()?;
    let before=crate::native::read(crate::native::ACTIVE)?;
    let cfg=crate::native::read("/etc/mihomo/native/run.json")?;
    let baseline=json!({});
    let export=with_scenario(&baseline,&json!([DEST]))?;
    let changes=plan(&api,&baseline,&export,&cfg)?;
    // The test may only publish the LAN generation for this single prefix.
    assert!(matches!(changes.as_slice(),[Change::Clients(_)]));
    let mut trial=Journal{from:0,to:1,started:0,changes};
    let result=(||->Checked<()>{
        for action in &trial.changes{
            trial.started+=1;
            execute(&api,action,false)?;
        }
        let changes=plan(&api,&export,&baseline,&cfg)?;
        if !matches!(changes.as_slice(),[Change::Clients(_)]) {return Err("Неверное число записей при снятии маршрута")}
        capture::verified(&api,&export)?;
        println!("RouterOS confirmed LAN-only generation for lab /32");
        Ok(())
    })();
    rollback(&api,&trial)?;
    assert!(current_route(&select::rows(&api,ROUTE,select::ROUTE_FIELDS,select::eq("dst-address",DEST))?,DEST)?.is_none());
    assert!(current_return(&select::rows(&api,RULE,select::RULE_FIELDS,select::eq("dst-address",DEST))?,DEST)?.is_none());
    assert!(crate::native::read(crate::native::ACTIVE)?==before);
    println!("RouterOS route and rule removed, active state unchanged");
    result
}

#[derive(Deserialize, Serialize)]
struct Journal {
    from: u64,
    to: u64,
    started: usize,
    changes: Vec<Change>,
}
impl Journal {
    fn apply_step(
        &mut self,
        api: &impl Rest,
        i: usize,
        save: impl Fn(&Self) -> Checked<()>,
    ) -> Checked<()> {
        let start = |journal: &mut Self| {
            let prev = journal.started;
            journal.started = i + 1;
            if let Err(e) = save(journal) {
                journal.started = prev;
                return Err(e);
            }
            Ok(())
        };
        if let Change::Lease { action, before, .. } = &self.changes[i] {
            // A stale lease fails before the first checkpoint. Keep it out of
            // the inverse journal, including when rolling back earlier rows.
            let (action, before) = (action.clone(), before.clone());
            return change_lease(api, &action, &before, false, None, |proof| {
                if let Change::Lease { pinned, .. } = &mut self.changes[i] {
                    *pinned = proof;
                }
                start(self)
            });
        }
        let previous = self.started;
        self.started = i + 1;
        let gate = transaction::FirstWrite {
            api,
            save: || save(self),
            started: std::cell::Cell::new(false),
        };
        let result = execute(&gate, &self.changes[i], false);
        if !gate.started.get() {
            self.started = previous;
        }
        result
    }
}
#[cfg(test)]
fn rollback(api: &impl Rest, journal: &Journal) -> Checked<()> {
    transaction::undo(api, journal).map_err(|_| transaction::FAILED)
}
fn clear() -> Checked<()> {
    transaction::sync_directory()?;
    let result=match std::fs::remove_file(JOURNAL) {
        Ok(()) => transaction::sync_directory(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("Невозможно закрыть журнал RouterOS"),
    };
    if result.is_ok(){recovery::cancel();}
    result
}
pub fn recover(state: &Value) -> Checked<()> {
    transaction::reset();
    if !Path::new(JOURNAL)
        .try_exists()
        .map_err(|_| "Недоступен журнал RouterOS")?
    {
        return Ok(());
    }
    transaction::recover(state, || Session::new().map(recovery::Authorized::new), &transaction::FileJournal)
}

pub(crate) struct Prepared {
    api: Session,
    changes: Vec<Change>,
}

// Plan and authorize while the previous routes and the previous core are
// still running. Each write will also verify its own live preconditions.
pub(crate) fn prepare(old: &Value, next: &mut Value, cfg: &Value, allow_capture: bool) -> Checked<Option<Prepared>> {
    recover(old)?;
    let before = &published(old)?;
    let mut input = proposed(&next["modules"]["network"], &next["view"])?;
    input["vpn_endpoints"] = next["vpn_endpoints"].clone();
    let verify = configured() && next["view"]["network"]["check_ipv4"].is_array();
    let mut added = Vec::new();
    let session = if verify {
        let api = Session::new()?;
        added = resolve_ingress(&api, before, &mut input, &next["view"])?;
        next["view"]["network"]["scenario_capture"] = (input["scenario_capture"] == true).into();
        Some(api)
    } else { None };
    let data = &input;
    // The live RouterOS table may have changed since the confirmation dialog.
    if !allow_capture && data["scenario_capture"] == true {
        return Err("Теперь требуется перехват всего LAN. Проверьте изменения и подтвердите повторно.");
    }
    store_scenario_routes(next, next["view"]["network"]["scenario_exports"].clone(), added)?;
    next["published_scenario_capture"] = (configured() && data["scenario_capture"] == true).into();
    next["published_vpn_endpoints"] = if configured() { data["vpn_endpoints"].clone() }
        else { old["published_vpn_endpoints"].clone() };
    if before["scenario_capture"] == true && !configured() {
        return Err("Для изменения перехвата LAN восстановите подключение к RouterOS");
    }
    if requests(data)?.is_empty()
        && clients::requests(data)?.is_empty()
        && !linked(data)
        && exports(before)? == exports(data)?
        && !(configured() && capture::needed(before, data))
    {
        return Ok(None);
    }
    let api = match session { Some(api) => api, None => Session::new()? };
    let changes = plan(&api, before, data, cfg)?;
    if !changes.is_empty() {
        api.check_write()?;
    }
    Ok(Some(Prepared{api,changes}))
}

pub(crate) fn commit(plan: Option<Prepared>, old:&Value, next:&mut Value,
    publish: impl FnOnce(&Value)->Checked<()>) -> Checked<()> {
    match plan {
        None => publish(next),
        Some(Prepared{api,changes}) => transact(api,old,next,changes,publish),
    }
}

pub(crate) fn needs_capture_restore(state: &Value) -> bool {
    state["published_scenario_routes"].as_array().is_some_and(|r| !r.is_empty())
        || exports(&state["modules"]["network"]).is_ok_and(|r| !r.is_empty())
        || ["vpn_endpoints", "published_vpn_endpoints"].into_iter().any(|k|
        state[k].as_array().is_some_and(|servers| !servers.is_empty()))
        || state["view"]["network"]["scenario_capture"] == true
        || state["view"]["network"]["check_ipv4"].is_array()
        || state["published_scenario_capture"] == true
        || state["modules"]["network"]["clients"].as_array().is_some_and(|rows| {
            rows.iter().any(|r| r["enabled"] == true && r["route"] != "RULES")
        })
}

// Reconcile only the committed LAN policy and missing Telegram pairs.
// Never replay DHCP actions, staged profiles or unrelated route edits.
pub(crate) fn restore_capture(old: &Value, publish: impl FnOnce(&Value) -> Checked<()>) -> Checked<()> {
    recover(old)?;
    let was = old["published_scenario_capture"] == true;
    let requested = old["view"]["network"]["scenario_capture"] == true;
    if !configured() || !needs_capture_restore(old) {
        return Ok(());
    }
    let before = published(old)?;
    let mut after = router_input(&old["modules"]["network"], &old["published_scenario_routes"], requested)?;
    after["vpn_endpoints"] = old["vpn_endpoints"].clone();
    let api = Session::new()?;
    let added = resolve_ingress(&api, &before, &mut after, &old["view"])?;
    let cfg = crate::native::read("/etc/mihomo/native/run.json")?;
    let retired = plan_routes(&api, &before, &after, &cfg)?;
    let want = after["scenario_capture"] == true;
    let delta = capture::restore(&api, &before, &after)?;
    if retired.is_empty() && delta.is_none() && added.is_empty() && was == want && requested == want {
        return Ok(());
    }
    let mut next = old.clone();
    let generation = old["generation"].as_u64().and_then(|n| n.checked_add(1))
        .ok_or("Недоступно поколение настроек RouterOS")?;
    next["generation"] = generation.into();
    for (_, pool) in next["channel_pools"].as_object_mut().into_iter().flatten() {
        pool["generation"] = generation.into();
    }
    next["published_scenario_capture"] = want.into();
    next["published_vpn_endpoints"] = after["vpn_endpoints"].clone();
    next["view"]["network"]["scenario_capture"] = want.into();
    store_scenario_routes(&mut next, old["published_scenario_routes"].clone(), added)?;
    let mut changes: Vec<_> = delta.into_iter().map(Change::Clients).collect();
    changes.extend(retired);
    if !changes.is_empty() { api.check_write()?; }
    transact(api, old, &mut next, changes, publish)
}

/// Reconcile the installed client ACL independently of the editor draft.
/// Only an explicit queued request reaches here, never a polling request.
pub(crate) fn sync_clients(old: &Value, persist: impl FnOnce(&Value) -> Checked<()>) -> Checked<Value> {
    if old["restore"].is_object() || !clients::requests(&old["staged"]["network"])?.is_empty() {
        return Err("Сначала завершите изменения списка RouterOS в черновике");
    }
    sync_lan(old, persist)
}

pub(crate) fn restore_lan(old: &Value, persist: impl FnOnce(&Value) -> Checked<()>) -> Checked<()> {
    if old["restore"]["finish_only"] != true || old["restore"]["routeros"]["managed"] != true {
        return Err("Нет незавершённого восстановления RouterOS");
    }
    let report = sync_lan(old, persist)?;
    if report["lan_sync"]["panel_conflicts"].as_array().is_some_and(|v| !v.is_empty()) {
        return Err("Конфликт доступа к панели. Проверьте порт 19091 в RouterOS");
    }
    Ok(())
}

fn sync_lan(old: &Value, persist: impl FnOnce(&Value) -> Checked<()>) -> Checked<Value> {
    recover(old)?;
    let api = Session::new()?;
    let (plan, report) = clients::lan_sync::prepare(&api,old)?;
    if !plan.is_empty() {
        api.check_write()?;
        let mut next = old.clone();
        let generation = old["generation"].as_u64().and_then(|n| n.checked_add(1))
            .ok_or("Недоступно поколение настроек RouterOS")?;
        next["generation"] = generation.into();
        for (_, pool) in next["channel_pools"].as_object_mut().into_iter().flatten() {
            pool["generation"] = generation.into();
        }
        next["view"]["revision"] = old["view"]["revision"].as_u64().ok_or("Нет ревизии конфигурации")?
            .saturating_add(1).into();
        let changes = plan.into_iter().map(Change::Captured).collect();
        transact(api,old,&mut next,changes,|v| {
            clients::lan_sync::verify(&Session::new()?, &report)?;
            persist(v)
        })?;
    }
    Ok(json!({"ok":true,"lan_sync":report}))
}

fn transact(
    api: impl Rest, old: &Value, next: &mut Value, changes: Vec<Change>,
    publish: impl FnOnce(&Value) -> Checked<()>,
) -> Checked<()> {
    let journal = Journal {
        from: old["generation"].as_u64().unwrap_or_default(),
        to: next["generation"]
            .as_u64()
            .ok_or("Нет поколения настроек")?,
        started: 0,
        changes,
    };
    if journal.from >= journal.to {
        return Err("Настройки уже изменились");
    }
    // Clear one-shot DHCP commands in the published generation only.
    if let Some(n) = next["modules"]
        .get_mut("network")
        .and_then(Value::as_object_mut)
    {
        n.remove("dhcp");
        n.remove("captured");
    }
    if next["view"]["network"].is_object() {
        next["view"]["network"]["dhcp"] = json!([]);
        next["view"]["network"]["captured"] = json!([]);
    }
    if journal.changes.is_empty() {
        return publish(next);
    }
    let recheck = if next["published_scenario_capture"] != true
        && next["view"]["network"]["check_ipv4"].is_array()
    {
        journal.changes.iter().rposition(|op| matches!(op, Change::Clients(_) | Change::Route {..} | Change::Return {..}))
    } else { None };
    let _applying = recovery::Applying::begin();
    transaction::apply(&api, journal, recheck, next, publish, &transaction::FileJournal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Demo {
        rows: RefCell<Value>,
    }
    impl Demo {
        fn new() -> Self {
            Self {
                rows: RefCell::new(
                    json!({(ROUTE):[{"routing-table":BYPASS,"dst-address":"0.0.0.0/0","active":"true"}],
                (RULE):[], "ip/address":[{"address":"192.168.1.1/24"},{"address":"11.2.3.4/24"},
                    {"address":crate::veth::current().bridge}],
                "interface/list/member":[{"list":"LAN","interface":"bridge"}], "routing/table":[],
                (ACL):[], "ip/firewall/filter":[], "ip/firewall/nat":[], "ip/firewall/mangle":[],
                (LEASE):[{".id":"*CA","status":"bound","dynamic":"true","host-name":"test","address":"10.0.0.35",
                    "active-address":"10.0.0.35","mac-address":"AA:BB:CC:DD:EE:FF","active-server":"server1","server":"server1",
                    "comment":"old","client-id":"lease-secret"}]}),
                ),
            }
        }
    }
    impl Rest for Demo {
        fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
            if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
            let mut rows = self.rows.borrow_mut();
            if method == "GET" {
                return Ok(rows[path].clone());
            }
            if method == "PUT" {
                let mut row = body.clone();
                let list = rows[path].as_array_mut().unwrap();
                let next=(0x100..).find(|n| !list.iter().any(|r| r[".id"]==format!("*{n:X}"))).unwrap();
                row[".id"] = format!("*{next:X}").into();
                if path == ROUTE { row["active"]=true.into(); }
                let index=row.as_object_mut().unwrap().remove("place-before").map(|id|
                    list.iter().position(|v|v[".id"]==id).unwrap()).unwrap_or(list.len());
                list.insert(index,row);
                return Ok(Value::Null);
            }
            if method == "POST" {
                assert_eq!(path, "ip/dhcp-server/lease/make-static");
                assert_eq!(body["numbers"], rows[LEASE][0][".id"]);
                rows[LEASE][0]["dynamic"] = "false".into();
                rows[LEASE][0][".id"] = "*AB".into();
                return Ok(Value::Null);
            }
            let (path, id) = path.rsplit_once('/').unwrap();
            let collection = rows[path].as_array_mut().unwrap();
            let pos = collection
                .iter()
                .position(|v| v[".id"] == id)
                .ok_or("Missing")?;
            match method {
                "PATCH" => {
                    for (k, v) in body.as_object().unwrap() {
                        collection[pos][k] = v.clone();
                    }
                }
                "DELETE" => {
                    collection.remove(pos);
                }
                _ => unreachable!(),
            }
            Ok(Value::Null)
        }
    }
    fn route(network: &str, metric: u16) -> Value {
        json!({"routes":[{"network":network,"enabled":true,"metric":metric,"export":true}]})
    }
    fn lease_request(api: &Demo, action: &str) -> Value {
        let r = lease_info(&api.rows.borrow()[LEASE][0]);
        json!({"dhcp":[{"id":r["id"],"address":r["address"],"mac":r["mac"],"action":action}]})
    }
    #[test]
    fn scenario_capture_is_derived_and_not_an_exported_wan_default() {
        let data = json!({"clients":[],"scenario_capture":true});
        let state = json!({"modules":{"network":data},"view":{"network":{"scenario_capture":true}}});
        let prev = published(&state).unwrap();
        let wanted = proposed(&data, &state["view"]).unwrap();
        assert!(prev["scenario_capture"].is_null());
        assert_eq!(wanted["scenario_capture"], true);
        assert!(exports(&wanted).unwrap().is_empty());
        assert!(capture::needed(&prev, &wanted));
        let active = json!({"published_scenario_capture":true});
        assert!(capture::needed(&published(&active).unwrap(), &prev));
        assert!(canonical_destination("0.0.0.0/0").is_err());
    }
    #[test]
    fn exported_service_uses_manual_route_guards_and_cleanup() {
        let api = Demo::new();
        let empty = json!({});
        let mut data = json!({"rules":[{"id":"test","name":"service","target":"SELECTOR",
            "condition":{"kind":"IP-CIDR","value":"9.9.9.9"},"enabled":true,"export":true}]});
        let cfg = json!({"proxies":[{"server":"9.9.9.9"}]});
        assert!(plan(&api, &empty, &data, &cfg).is_err());
        let add = plan(&api, &empty, &data, &empty).unwrap();
        assert!(matches!(add.as_slice(),[Change::Clients(_)]));
        for change in &add {
            execute(&api, change, false).unwrap();
        }
        assert_eq!(api.rows.borrow()[ROUTE][1]["distance"], "100");
        let before = data.clone();
        data["rules"][0]["enabled"] = false.into();
        let cleanup = plan(&api, &before, &data, &empty).unwrap();
        assert!(matches!(cleanup.as_slice(),[Change::Clients(_)]));
        for change in &cleanup {
            execute(&api, change, false).unwrap();
        }
        assert_eq!(api.rows.borrow()[ROUTE].as_array().unwrap().len(), 1);
    }

    #[test]
    fn telegram_coverage_requires_every_active_pair_and_never_takes_ownership() {
        let api = Demo::new();
        let v = json!({"network":{"scenario_capture":true, "check_ipv4":["91.108.4.0/22","91.108.8.0/21"]}});
        let probe = |before:Value, spec:Value| {
            let mut input = proposed(&spec,&v).unwrap();
            let prior = api.rows.borrow().clone();
            resolve_ingress(&api,&before,&mut input,&v).unwrap();
            assert_eq!(*api.rows.borrow(),prior);
            input["scenario_capture"] == true
        };
        assert!(probe(json!({}),json!({})));
        for net in ["91.108.4.0/22","91.108.8.0/21"] {
            api.rows.borrow_mut()[ROUTE].as_array_mut().unwrap().push(json!({
                "dst-address":net,"gateway":veth_ip(),"routing-table":"main","active":true,
                "comment":"manual, not owned by panel"
            }));
            assert!(probe(json!({}),json!({})));
            api.rows.borrow_mut()[RULE].as_array_mut().unwrap().push(json!({
                "src-address":format!("{}/32",veth_ip()),"dst-address":net,
                "action":"lookup-only-in-table","table":BYPASS
            }));
        }
        assert!(!probe(json!({}),json!({})));
        assert!(verify_selective_path(&api,&json!({"view":v})).is_ok());
        api.rows.borrow_mut()[ROUTE].as_array_mut().unwrap().push(json!({
            "dst-address":"91.108.5.0/24","gateway":"wan","routing-table":"main","active":true
        }));
        assert!(probe(json!({}),json!({})));
        api.rows.borrow_mut()[ROUTE].as_array_mut().unwrap().pop();
        api.rows.borrow_mut()[RULE][0]["routing-mark"] = "lab".into();
        assert!(probe(json!({}),json!({})));
        api.rows.borrow_mut()[RULE][0].as_object_mut().unwrap().remove("routing-mark");
        api.rows.borrow_mut()[ROUTE][2]["active"] = false.into();
        assert!(verify_selective_path(&api,&json!({"view":v})).is_err());
        assert!(probe(json!({}),json!({})));
        api.rows.borrow_mut()[ROUTE][2]["active"] = true.into();
        api.rows.borrow_mut()[RULE][0]["disabled"] = true.into();
        assert!(probe(json!({}),json!({})));
        api.rows.borrow_mut()[RULE][0]["disabled"] = false.into();
        let old = json!({"routes":[{"network":"91.108.8.0/21","enabled":true,"metric":100,"export":true}]});
        assert!(probe(old.clone(),json!({})));
        assert!(!probe(old.clone(),old));
        api.rows.borrow_mut()[ROUTE][0]["active"] = false.into();
        assert!(probe(json!({}),json!({})));
    }

    #[test]
    fn blocked_preset_plans_and_verifies_only_missing_telegram_pairs() {
        let api = Demo::new();
        let empty = json!({});
        let manual = "91.108.4.0/22";
        let missing = "95.161.64.0/20";
        let view = json!({"active":"b","scenarios":[{"id":"b","kind":"blocked"}],
            "network":{"scenario_capture":true, "check_ipv4":[manual,missing]}});
        api.rows.borrow_mut()[ROUTE].as_array_mut().unwrap().push(json!({
            "dst-address":manual,"gateway":veth_ip(),"routing-table":"main","active":true
        }));
        api.rows.borrow_mut()[RULE].as_array_mut().unwrap().push(json!({
            "src-address":veth_ip(),"dst-address":manual,"action":"lookup-only-in-table","table":BYPASS
        }));
        let original = api.rows.borrow().clone();
        let mut data = proposed(&empty, &view).unwrap();
        let added = resolve_ingress(&api, &empty, &mut data, &view).unwrap();
        assert_eq!(json!(added), json!([missing]));
        assert_ne!(data["scenario_capture"], true);
        let changes = plan(&api, &empty, &data, &empty).unwrap();
        assert!(matches!(changes.as_slice(),[Change::Clients(_)]));
        assert_eq!(*api.rows.borrow(), original);
        let mut state = json!({"modules":{"network":{}},"view":view});
        store_scenario_routes(&mut state, Value::Null, added).unwrap();
        assert!(verify_selective_path(&api, &state).is_err());
        for change in &changes { execute(&api, change, false).unwrap(); }
        api.rows.borrow_mut()[ROUTE][2]["active"] = false.into();
        assert!(verify_selective_path(&api, &state).is_err());
        api.rows.borrow_mut()[ROUTE][2]["active"] = true.into();
        verify_selective_path(&api, &state).unwrap();
        let installed = published(&state).unwrap();
        assert_eq!(installed, data);
        // Fresh compilation retains ownership. Restart must not create duplicates.
        let mut fresh = proposed(&empty, &view).unwrap();
        let retained = resolve_ingress(&api, &installed, &mut fresh, &view).unwrap();
        assert_eq!(json!(retained), json!([missing]));
        assert!(plan_routes(&api, &installed, &fresh, &empty).unwrap().is_empty());
        assert!(resolve_ingress(&api, &installed, &mut fresh, &view).unwrap().is_empty());
        for change in plan(&api, &installed, &empty, &empty).unwrap() {
            execute(&api, &change, false).unwrap();
        }
        assert_eq!(*api.rows.borrow(), original);
    }

    #[test]
    fn telegram_without_wan_copy_uses_only_lan_and_survives_failover() {
        let api = Demo::new();
        let base = json!({});
        let v = json!({"active":"b","scenarios":[{"id":"b","kind":"blocked"}],
            "network":{"scenario_capture":true, "check_ipv4":["91.108.4.0/22","95.161.64.0/20"]}});
        api.rows.borrow_mut()[ROUTE] = json!([
            {"dst-address":"0.0.0.0/0","routing-table":"main","gateway":"primary","active":true},
            {"dst-address":"0.0.0.0/0","routing-table":"main","gateway":"reserve","active":false}
        ]);
        let mut data = proposed(&base,&v).unwrap();
        let added = resolve_ingress(&api,&base,&mut data,&v).unwrap();
        assert_eq!(added.len(),2);
        assert_ne!(data["scenario_capture"],true);
        let mut state = json!({"modules":{"network":{}},"view":v});
        store_scenario_routes(&mut state,Value::Null,added).unwrap();
        let edits = plan(&api,&base,&data,&base).unwrap();
        assert!(matches!(edits.as_slice(),[Change::Clients(_)]));
        execute(&api,&edits[0],false).unwrap();
        verify_selective_path(&api,&state).unwrap();
        assert_eq!(api.rows.borrow()[RULE],json!([]));
        assert!(list(&api.rows.borrow()[ROUTE]).unwrap()[2..].iter().all(|r|
            capture::managed_prefix(r) && r["dst-address"]!="0.0.0.0/0"));
        api.rows.borrow_mut()[ROUTE][0]["active"]=false.into();
        api.rows.borrow_mut()[ROUTE][1]["active"]=true.into();
        verify_selective_path(&api,&state).unwrap();
        assert!(plan(&api,&data,&data,&base).unwrap().is_empty());
        api.rows.borrow_mut()["ip/firewall/mangle"].as_array_mut().unwrap().pop();
        assert!(verify_selective_path(&api,&state).is_err());
    }

    #[test]
    fn telegram_auto_export_respects_conflicts_explicit_routes_and_other_scenarios() {
        let api = Demo::new();
        let empty = json!({});
        let prefix = "91.108.8.0/21";
        let mut v = json!({"active":"a","scenarios":[{"id":"a","kind":"all"},{"id":"b","kind":"blocked"}],
            "network":{"scenario_capture":true,"check_ipv4":[prefix]}});
        let mut data = proposed(&empty, &v).unwrap();
        assert!(resolve_ingress(&api, &empty, &mut data, &v).unwrap().is_empty());
        assert_eq!(data["scenario_capture"], true);
        v["active"] = "b".into();
        let mut explicit = route(prefix, 42);
        assert!(resolve_ingress(&api, &empty, &mut explicit, &v).unwrap().is_empty());
        assert_eq!(exports(&explicit).unwrap()[prefix], 42);
        let mut guarded = empty.clone();
        resolve_ingress(&api, &empty, &mut guarded, &v).unwrap();
        assert!(plan_routes(&api, &empty, &guarded, &json!({"proxies":[{"server":"91.108.8.1"}]})).is_err());
        api.rows.borrow_mut()[ROUTE].as_array_mut().unwrap().push(json!({
            "dst-address":prefix,"gateway":veth_ip(),"routing-table":"main","active":true
        }));
        let original = api.rows.borrow().clone();
        assert!(resolve_ingress(&api, &empty, &mut data, &v).is_err());
        assert_eq!(*api.rows.borrow(), original);
        api.rows.borrow_mut()[ROUTE][1]["dst-address"] = "91.108.8.0/24".into();
        api.rows.borrow_mut()[ROUTE][1]["gateway"] = "wan".into();
        assert!(resolve_ingress(&api, &empty, &mut data, &v).is_err());
    }

    #[test]
    fn scenario_exports_share_protections_and_rollback_on_switch() {
        let api = Demo::new();
        let base = json!({});
        let cfg = json!({"proxies":[{"server":"9.9.9.9"}]});
        let nets = json!(["9.9.9.9/32"]);
        let selected = with_scenario(&base, &nets).unwrap();
        assert_eq!(base, json!({}));
        assert!(plan(&api, &base, &selected, &cfg).is_err());
        let local = with_scenario(&base, &json!(["10.1.1.1/32"])).unwrap();
        assert!(exports(&local).is_err());
        assert!(exports(&with_scenario(&route("9.9.9.9", 5), &nets).unwrap()).is_err());
        let before = api.rows.borrow().clone();
        let changes = plan(&api, &base, &selected, &base).unwrap();
        assert_eq!(*api.rows.borrow(), before);
        for change in &changes {
            execute(&api, change, false).unwrap();
        }
        let applied = api.rows.borrow().clone();
        assert_eq!(applied[ROUTE][1]["distance"], "100");
        let removed = with_scenario(&base, &Value::Null).unwrap();
        let revert = plan(&api, &selected, &removed, &base).unwrap();
        assert_eq!(revert.len(), 1);
        for change in &revert {
            execute(&api, change, false).unwrap();
        }
        assert_eq!(*api.rows.borrow(), before);
        let pending = Journal { from: 1, to: 2, changes: revert, started: 1 };
        rollback(&api, &pending).unwrap();
        assert_eq!(*api.rows.borrow(), applied);
    }

    #[test]
    fn manual_route_cannot_take_over_local_dns_or_vpn() {
        let api = Demo::new();
        for network in [
            "8.8.8.8",
            "1.1.1.0/24",
            "198.18.0.0/16",
            "10.0.0.0/8",
            "11.2.3.255/32",
            "14.1.0.0/16",
            "127.0.0.1",
            veth_ip(),
        ] {
            assert!(
                plan(
                    &api,
                    &json!({}),
                    &route(network, 100),
                    &json!({"proxies":[{"server":"14.1.2.3"}]})
                )
                .is_err(),
                "{network}"
            );
        }
        api.rows.borrow_mut()[ROUTE]
            .as_array_mut()
            .unwrap()
            .push(json!({"dst-address":"9.9.9.9/32","gateway":"11.1.2.3"}));
        assert!(plan(&api, &json!({}), &route("9.9.9.9", 10), &Value::Null).is_err());
    }
    #[test]
    fn scoped_metric_and_recovery_are_idempotent() {
        let api = Demo::new();
        let prev = api.rows.borrow().clone();
        let data = route("9.9.9.9", 10);
        let empty = json!({});
        let changes = plan(&api, &empty, &data, &Value::Null).unwrap();
        assert!(matches!(changes.as_slice(),[Change::Clients(_)]));
        for c in &changes {
            execute(&api, c, false).unwrap();
        }
        let updated = route("9.9.9.9", 20);
        let patch = plan(&api, &data, &updated, &Value::Null).unwrap();
        assert_eq!(patch.len(), 1);
        execute(&api, &patch[0], false).unwrap();
        assert_eq!(api.rows.borrow()[ROUTE][1]["distance"], "20");
        execute(&api, &patch[0], true).unwrap();
        let deletion = plan(&api, &data, &empty, &Value::Null).unwrap();
        assert!(matches!(deletion.as_slice(),[Change::Clients(_)]));
        assert_eq!(api.rows.borrow()[RULE],json!([]));
        let pending = Journal {
            from: 1,
            to: 2,
            changes,
            started: 1,
        };
        rollback(&api, &pending).unwrap();
        rollback(&api, &pending).unwrap();
        assert_eq!(*api.rows.borrow(), prev);
    }
    #[test]
    fn partial_change_does_not_remove_foreign_routes() {
        let api = Demo::new();
        // Recovery of a journal created before the LAN-scoped migration.
        let changes = vec![
            Change::Return {network:"9.9.9.9/32".into(), add:true},
            Change::Route {network:"9.9.9.9/32".into(), before:None, after:Some(10)}
        ];
        execute(&api, &changes[0], false).unwrap();
        api.rows.borrow_mut()[ROUTE]
            .as_array_mut()
            .unwrap()
            .push(json!({"dst-address":"9.9.9.9/32","gateway":"11.1.2.3"}));
        assert!(execute(&api, &changes[1], false).is_err());
        assert!(rollback(
            &api,
            &Journal {
                from: 2,
                to: 3,
                changes,
                started: 2
            }
        )
        .is_err());
        assert_eq!(api.rows.borrow()[ROUTE][1]["gateway"], "11.1.2.3");
        assert_eq!(api.rows.borrow()[RULE], json!([]));
    }
    #[test]
    fn migrate_global_pair_and_undo_without_touching_user_defaults() {
        let api = Demo::new();
        let data = route("9.9.9.9", 22);
        let net = "9.9.9.9/32";
        for old in [Change::Return {network:net.into(),add:true},
            Change::Route{network:net.into(),before:None,after:Some(22)}] {
            execute(&api,&old,false).unwrap();
        }
        let work = plan(&api,&data,&data,&Value::Null).unwrap();
        assert!(matches!(work.as_slice(),[Change::Clients(_),Change::Route{after:None,..},Change::Return{add:false,..}]));
        for op in &work {execute(&api,op,false).unwrap();}
        assert!(current_route(&api.get(ROUTE).unwrap(),net).unwrap().is_none());
        assert_eq!(api.rows.borrow()[RULE],json!([]));
        capture::verified(&api,&data).unwrap();
        assert!(plan(&api,&data,&data,&Value::Null).unwrap().is_empty());
        for op in work.iter().rev() {execute(&api,op,true).unwrap();}
        assert_eq!(current_route(&api.get(ROUTE).unwrap(),net).unwrap().unwrap().1,22);
        assert!(current_return(&api.get(RULE).unwrap(),net).unwrap().is_some());
        assert_eq!(api.rows.borrow()[ROUTE][0]["routing-table"],BYPASS);
    }

    #[test]
    fn changed_lease_fails_before_mutation() {
        let api = Demo::new();
        let requested = lease_request(&api, "pin");
        assert!(!lease_info(&api.rows.borrow()[LEASE][0])
            .to_string()
            .contains("lease-secret"));
        api.rows.borrow_mut()[LEASE][0]["active-address"] = "10.0.0.42".into();
        assert!(plan(&api, &Value::Null, &requested, &Value::Null).is_err());
        assert!(plan(
            &api,
            &Value::Null,
            &lease_request(&api, "unpin"),
            &Value::Null
        )
        .is_err());
    }
    #[test]
    fn concurrent_static_lease_is_never_deleted_on_pin_conflict() {
        for action in ["pin", "disable"] {
            let api = Demo::new();
            let request = lease_request(&api, action);
            let changes = plan(&api, &Value::Null, &request, &Value::Null).unwrap();
            let mut journal = Journal { from: 1, to: 2, started: 0, changes };
            {
                let mut db = api.rows.borrow_mut();
                let row = &mut db[LEASE][0];
                row["dynamic"] = "false".into();
                row[".id"] = "*AB".into();
                row["rate-limit"] = "5M/5M".into();
            }
            let external = api.rows.borrow()[LEASE].clone();
            let result = journal.apply_step(&api, 0, |_| panic!("no write was attempted"));
            assert_eq!(result, Err("Аренда DHCP уже изменилась"));
            assert_eq!(journal.started, 0);
            rollback(&api, &journal).unwrap();
            assert_eq!(api.rows.borrow()[LEASE], external);

            // An older binary could persist this step before its identity check.
            journal.started = 1;
            let old = serde_json::to_value(&journal).unwrap();
            assert!(old["changes"][0]["Lease"].get("pinned").is_none());
            assert!(rollback(&api, &Journal::deserialize(old).unwrap()).is_err());
            assert_eq!(api.rows.borrow()[LEASE], external);
        }
    }

    #[test]
    fn admin_edit_after_make_static_is_never_claimed_or_deleted() {
        struct PostPinEdit<'a>(&'a Demo, &'static str, Value);
        impl Rest for PostPinEdit<'_> {
            fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
                assert!(matches!(method, "GET" | "POST"), "unexpected {method}");
                let result = self.0.send(path, method, body)?;
                if method == "POST" && !select::is_print(path, method, body) {
                    self.0.rows.borrow_mut()[LEASE][0][self.1] = self.2.clone();
                }
                Ok(result)
            }
        }
        for action in ["pin", "disable"] {
            for (key, value) in [
                ("rate-limit", json!("5M/5M")),
                ("routes", json!(["10.1.0.0/16 10.0.0.1 1"])),
                ("address-list", json!("office")),
                ("dhcp-option", json!("custom")),
                ("dhcp-option-set", json!("custom-set")),
                ("block-access", json!("true")),
                ("disabled", json!(true)),
            ] {
                let router = Demo::new();
                let request = lease_request(&router, action);
                let changes = plan(&router, &Value::Null, &request, &Value::Null).unwrap();
                let api = PostPinEdit(&router, key, value.clone());
                let mut journal = Journal { from: 1, to: 2, started: 0, changes };
                let result = journal.apply_step(&api, 0, |_| Ok(()));
                assert_eq!(result, Err("Параметры DHCP изменились при закреплении"), "{key}");
                assert_eq!(journal.started, 1);
                let saved = serde_json::to_value(&journal).unwrap();
                assert_eq!(saved["changes"][0]["Lease"]["pinned"], "pending");
                assert!(rollback(&api, &Journal::deserialize(saved).unwrap()).is_err());
                assert_eq!(router.rows.borrow()[LEASE][0][key], value);
            }
        }
        assert!(same_pin_settings(&json!({".id":"*CA","dynamic":"true"}), &json!({
            ".id":"*AB", "dynamic":"false", "status":"waiting", "disabled":"false",
            "rate-limit":"", "dhcp-option":"", "routes":[], "address-list":""
        })));
    }

    #[test]
    fn pin_recovery_requires_confirmed_id_and_unchanged_lease_fields() {
        for action in ["pin", "disable"] {
            let api = Demo::new();
            let request = lease_request(&api, action);
            let changes = plan(&api, &Value::Null, &request, &Value::Null).unwrap();
            let mut journal = Journal { from: 1, to: 2, started: 0, changes };
            let states = RefCell::new(Vec::new());
            journal.apply_step(&api, 0, |j| {
                states.borrow_mut().push((serde_json::to_value(j).unwrap(), api.rows.borrow()[LEASE].clone()));
                Ok(())
            }).unwrap();
            let states = states.into_inner();
            assert_eq!(states.len(), 2);
            let pending = Journal::deserialize(&states[0].0).unwrap();
            let confirmed = Journal::deserialize(&states[1].0).unwrap();
            let marked = api.rows.borrow()[LEASE].clone();
            let original = &states[1].1;
            api.rows.borrow_mut()[LEASE] = original.clone();
            assert!(rollback(&api, &pending).is_err());
            assert_eq!(api.rows.borrow()[LEASE], *original);
            rollback(&api, &confirmed).unwrap();
            assert_eq!(api.rows.borrow()[LEASE], json!([]));
            for (field, value) in [(".id", "*FF"), ("rate-limit", "1M"), ("comment", "external")] {
                let mut external = marked.clone();
                external[0][field] = value.into();
                api.rows.borrow_mut()[LEASE] = external.clone();
                assert!(rollback(&api, &confirmed).is_err());
                assert_eq!(api.rows.borrow()[LEASE], external);
            }
            api.rows.borrow_mut()[LEASE] = marked;
            rollback(&api, &confirmed).unwrap();
            rollback(&api, &confirmed).unwrap();
            assert_eq!(api.rows.borrow()[LEASE], json!([]));
        }
    }

    #[test]
    fn operator_lease_settings_are_not_lost_on_unpin_or_replay() {
        let api = Demo::new();
        let pin = plan(&api, &Value::Null, &lease_request(&api, "pin"), &Value::Null).unwrap();
        execute(&api, &pin[0], false).unwrap();
        let changes = plan(&api, &Value::Null, &lease_request(&api, "unpin"), &Value::Null).unwrap();
        let mut journal = Journal { from: 1, to: 2, started: 0, changes };
        api.rows.borrow_mut()[LEASE][0]["rate-limit"] = "5M/5M".into();
        let edited = api.rows.borrow()[LEASE].clone();
        assert!(journal.apply_step(&api, 0, |_| panic!("no write")).is_err());
        assert_eq!(journal.started, 0);
        journal.started = 1;
        assert!(rollback(&api, &journal).is_err());
        assert_eq!(api.rows.borrow()[LEASE], edited);
    }

    #[test]
    fn dhcp_pin_with_new_id_patch_and_restore() {
        let api = Demo::new();
        let change = |op| {
            plan(&api, &Value::Null, &lease_request(&api, op), &Value::Null)
                .unwrap()
                .remove(0)
        };
        let pin = change("pin");
        execute(&api, &pin, false).unwrap();
        assert_eq!(
            api.rows.borrow()[LEASE][0]["comment"],
            "uvpn-main: dhcp-pin | old"
        );
        let disable = change("disable");
        execute(&api, &disable, false).unwrap();
        assert!(yes(&api.rows.borrow()[LEASE][0]["disabled"]));
        execute(&api, &disable, true).unwrap();
        assert!(!yes(&api.rows.borrow()[LEASE][0]["disabled"]));
        let unpin = change("unpin");
        execute(&api, &unpin, false).unwrap();
        assert_eq!(api.rows.borrow()[LEASE], json!([]));
        execute(&api, &unpin, true).unwrap();
        assert_eq!(
            api.rows.borrow()[LEASE][0]["comment"],
            "uvpn-main: dhcp-pin | old"
        );
    }

    #[test]
    fn owner_survives_id_change_and_rejects_recycled_ip() {
        let api = Demo::new();
        let before = lease_info(&api.rows.borrow()[LEASE][0]);
        let mut linked = json!({"clients":[{"address":"10.0.0.35","enabled":true,"dhcp_owner":before["owner"]}]});
        let commands = requests(&lease_request(&api, "pin")).unwrap();
        assert_eq!(s(&before, "owner").len(), 64);
        assert!(verify_owners(&linked, &api.rows.borrow()[LEASE], &[]).is_err());
        verify_owners(&linked, &api.rows.borrow()[LEASE], &commands).unwrap();
        let pin = plan(
            &api,
            &Value::Null,
            &lease_request(&api, "pin"),
            &Value::Null,
        )
        .unwrap()
        .remove(0);
        execute(&api, &pin, false).unwrap();
        let after = lease_info(&api.rows.borrow()[LEASE][0]);
        assert_ne!(before["id"], after["id"]);
        assert_eq!(before["owner"], after["owner"]);
        verify_owners(&linked, &api.rows.borrow()[LEASE], &[]).unwrap();
        for action in ["unpin", "disable"] {
            let ops = requests(&lease_request(&api, action)).unwrap();
            assert!(verify_owners(&linked, &api.rows.borrow()[LEASE], &ops).is_err())
        }
        linked["clients"][0]["enabled"] = false.into();
        verify_owners(
            &linked,
            &api.rows.borrow()[LEASE],
            &requests(&lease_request(&api, "disable")).unwrap(),
        )
        .unwrap();
        let disable = plan(
            &api,
            &Value::Null,
            &lease_request(&api, "disable"),
            &Value::Null,
        )
        .unwrap()
        .remove(0);
        api.rows.borrow_mut()[LEASE][0]["client-id"] = "new-owner".into();
        assert!(execute(&api, &disable, false).is_err());
        assert!(verify_owners(&linked, &api.rows.borrow()[LEASE], &[]).is_err());
        assert!(!yes(&api.rows.borrow()[LEASE][0]["disabled"]));
        assert!(execute(&api, &pin, true).is_err());
        assert_eq!(api.rows.borrow()[LEASE][0]["client-id"], "new-owner");
    }
    #[test]
    fn disable_pins_a_dynamic_lease_atomically() {
        let api = Demo::new();
        let op = plan(
            &api,
            &Value::Null,
            &lease_request(&api, "disable"),
            &Value::Null,
        )
        .unwrap()
        .remove(0);
        execute(&api, &op, false).unwrap();
        let row = lease_info(&api.rows.borrow()[LEASE][0]);
        assert_eq!(row["disabled"], true);
        assert_eq!(row["dynamic"], false);
        execute(&api, &op, true).unwrap();
        assert_eq!(api.rows.borrow()[LEASE], json!([]));
        assert!(requests(&json!({})).unwrap().is_empty());
        assert!(clients::requests(&json!({"dhcp":[]})).unwrap().is_empty())
    }
}

#[cfg(test)]
pub(crate) fn assert_backup_lab() -> Checked<()> {
    let identity = Session::new()?.get("system/identity")?;
    let row = identity.as_array().and_then(|a| a.first()).unwrap_or(&identity);
    assert_eq!(row["name"], "uvpnc-backup-lab");
    Ok(())
}
