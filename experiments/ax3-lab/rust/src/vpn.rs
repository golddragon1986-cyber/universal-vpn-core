//! Native VPN catalogue. Only the draft owns editable credentials. Public
//! status is built from an allow-list; a single editor may request its row.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
use url::Url;
pub(crate) mod endpoints;
#[path = "vpn/openvpn.rs"]
mod openvpn;
#[path = "vpn/parse.rs"]
mod parse;
#[path = "vpn/portable.rs"]
mod portable;
pub(crate) use portable::{backup, validate_backup};
#[path = "vpn/profiles.rs"]
mod profiles;
pub use profiles::{catalog, prepare};
pub(crate) use profiles::warp_dns_defaults;
pub(crate) use profiles::{default_geo_id, default_geo_source, geo_id};
#[path = "vpn/sidecar.rs"]
mod sidecar;
pub use sidecar::{check_client, clients, restart, stage};
pub(crate) use sidecar::replace_client;
#[path = "vpn/autobalance.rs"]
mod autobalance;
#[path = "vpn/provider.rs"]
mod provider;
#[path = "vpn/probe.rs"]
mod probe;
pub(crate) use probe::draft_batch;
#[path = "vpn/transfer.rs"]
pub(crate) mod transfer;
#[path = "vpn/channels.rs"]
pub(crate) mod channels;
#[path = "vpn/usage.rs"]
mod quota;
pub(crate) use quota::refresh_quota;
pub use quota::usage;
pub fn start() {
    sidecar::start();
    quota::start();
    autobalance::start()
}

type Checked<T> = Result<T, &'static str>;
const LIMIT: usize = 2 * 1024 * 1024;
const DB_ERROR: &str = "Не удалось загрузить исходный каталог VPN";
const PROFILE_ERR: &str =
    "Профиль связан с подготовленным сценарием. Используйте раздел «Сценарии».";
const NOT_FOUND: &str = "Соединение отсутствует в текущем черновике";
const SUB_MISSING: &str = "Подписка отсутствует в текущем черновике";
const PROVIDER: &str = "USER-MANAGED";
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn node_name(n: &Value) -> &str {
    s(&n["proxy"]["name"])
}
fn profile(n: &Value) -> bool {
    node_name(n).starts_with("profile-") || n["provider_profile"].is_object()
}
fn label(v: &str) -> Checked<&str> {
    let v = v.trim();
    if v.is_empty()
        || v.chars().count() > 160
        || v.chars().any(char::is_control)
        || v.contains("://")
    {
        return Err("Проверьте название");
    }
    Ok(v)
}
fn clean(v: &str) -> &str {
    label(v).unwrap_or("VPN")
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn fresh() -> Checked<String> {
    fs::read_to_string("/proc/sys/kernel/random/uuid")
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| t.len() == 36)
        .ok_or("Не удалось создать идентификатор")
}
fn read(path: &str) -> Checked<Value> {
    let bytes = fs::read(path).map_err(|_| DB_ERROR)?;
    serde_json::from_slice(&bytes).map_err(|_| DB_ERROR)
}
fn fallback(view: &Value, managed: &Value) -> Checked<Value> {
    let mut db = json!({"nodes":[],"subscriptions":{}});
    for sub in list(&view["subs"]) {
        let key = format!("local-{:x}", Sha256::digest(s(&sub["name"])));
        db["subscriptions"][key] = json!({"name":sub["name"],"profile":REQUEST_PROFILE,"usage":{"download":sub["used_bytes"],"total":sub["total_bytes"],"expire":sub["expire"]}});
    }
    for p in list(&managed["proxies"]) {
        let row = list(&view["nodes"])
            .iter()
            .find(|r| r["name"] == p["name"])
            .ok_or(DB_ERROR)?;
        let key = format!("local-{:x}", Sha256::digest(s(&row["subscription"])));
        let sid = db["subscriptions"].get(&key).map(|_| key);
        db["nodes"].as_array_mut().ok_or(DB_ERROR)?.push(json!({"proxy":p,"balance":row["enabled"],"subscription":sid,"source_label":row["label"]}));
    }
    Ok(db)
}
pub(crate) fn load(data: &Value, view: &Value) -> Checked<Value> {
    if data["nodes"].is_array() {
        return Ok(data.clone());
    }
    let path = "/etc/mihomo/native/vpn-source.json";
    let mut db = if std::path::Path::new(path).exists() {
        read(path)?
    } else {
        fallback(view, &read("/etc/mihomo/rules/user-proxies.yaml")?)?
    };
    if !db["nodes"].is_array() || !db["subscriptions"].is_object() {
        return Err(DB_ERROR);
    }
    // The scenario compiler owns the heavyweight original profiles. Keep
    // references to them, never copy provider routing JSON into each edit.
    for n in db["nodes"].as_array_mut().ok_or(DB_ERROR)? {
        if profile(n) {
            n["provider_profile"] = json!({})
        }
        n.as_object_mut().ok_or(DB_ERROR)?.retain(|k, _| {
            matches!(
                k.as_str(),
                "proxy"
                    | "balance"
                    | "subscription"
                    | "source_label"
                    | "provider_profile"
                    | "connection_provider"
                    | "connection_conflicts"
                    | "client"
                    | "stale"
            )
        });
    }
    for sub in db["subscriptions"]
        .as_object_mut()
        .ok_or(DB_ERROR)?
        .values_mut()
    {
        let fields = sub["happ_metadata"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
            .collect();
        provider::metadata(sub, &fields);
        if let Ok(title) = label(s(&sub["happ_metadata"]["profile-title"])) {
            sub["title"] = title.into()
        }
        let hours = &sub["happ_metadata"]["profile-update-interval"];
        if let Some(hours) = hours.as_u64().or_else(|| s(hours).parse().ok()) {
            sub["interval_hours"] = hours.into()
        }
        sub.as_object_mut().ok_or(DB_ERROR)?.retain(|k, _| {
            matches!(
                k.as_str(),
                "name"
                    | "profile"
                    | "url"
                    | "usage"
                    | "usage_interval"
                    | "updated"
                    | "geo_sources"
                    | "title"
                    | "interval_hours"
                    | "provider_info"
                    | "client"
                    | "automation"
                    | "balance_paused"
                    | "usage_updated"
            )
        });
    }
    db.as_object_mut()
        .ok_or(DB_ERROR)?
        .retain(|k, _| matches!(k.as_str(), "subscriptions" | "nodes" | "balance_overrides"));
    db["original"] = Value::Array(
        list(&db["nodes"])
            .iter()
            .map(|n| node_name(n).into())
            .collect(),
    );
    Ok(db)
}

fn validate_url(input: &str) -> Checked<&str> {
    let v = input.trim();
    if v.len() <= 4096
        && !v.chars().any(char::is_whitespace)
        && Url::parse(v).is_ok_and(|u| {
            u.scheme() == "https"
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
                && u.fragment().is_none()
        })
    {
        Ok(v)
    } else {
        Err("Укажите HTTPS-адрес подписки без фрагмента и логина")
    }
}
fn meta(sub: &mut Value, body: &str, mut headers: BTreeMap<String, String>) -> String {
    let text = parse::expand(body);
    if headers.get("profile-title").is_some_and(|v| v.trim().is_empty()) {
        headers.remove("profile-title");
    }
    if let Some(o) = sub.as_object_mut() {
        for k in ["happ", "provider_geo", "title", "interval_hours"] {
            o.remove(k);
        }
    }
    let mut clean = String::new();
    for line in text.lines() {
        if let Some(comment) = line.trim_start().strip_prefix('#') {
            if let Some((k, v)) = comment
                .trim()
                .split_once(|c: char| c == ':' || c.is_ascii_whitespace())
            {
                let key = k.trim().to_ascii_lowercase();
                if matches!(
                    key.as_str(),
                    "subscription-userinfo"
                        | "profile-update-interval"
                        | "profile-title"
                        | "announce"
                        | "profile-web-page-url"
                        | "announce-url"
                        | "support-url"
                        | "routing"
                        | "routing-enable"
                ) {
                    headers
                        .entry(key)
                        .or_insert_with(|| v.trim().trim_start_matches(':').trim().to_owned());
                }
            }
        } else if line.trim_start().starts_with("happ://routing/") {
            headers
                .entry("routing".to_owned())
                .or_insert_with(|| line.trim().to_owned());
        } else {
            clean.push_str(line);
            clean.push('\n');
        }
    }
    if !matches!(
        headers
            .get("routing-enable")
            .map(|x| x.trim().to_ascii_lowercase())
            .as_deref(),
        Some("0" | "false")
    ) {
        if let Some(link) = headers.get("routing").filter(|h| h.len() <= 65536) {
            if let Some(raw) = link
                .strip_prefix("happ://routing/onadd/")
                .or_else(|| link.strip_prefix("happ://routing/add/"))
            {
                if let Ok(doc) = parse::decode(
                    &raw.replace("%2B", "+")
                        .replace("%2F", "/")
                        .replace("%3D", "="),
                ) {
                    if let Ok(rules) = serde_json::from_str::<Value>(&doc) {
                        let mut sources = json!({});
                        for (attr, key) in [("Geoipurl", "ipcidr"), ("Geositeurl", "domain")] {
                            if let Ok(url) = validate_url(s(&rules[attr])) {
                                sources[key] = url.into()
                            }
                        }
                        sub["provider_geo"] = sources;
                        if rules.is_object() {
                            sub["happ"] = rules
                        }
                    }
                }
            }
        }
    }
    if let Some(raw) = headers.get("subscription-userinfo") {
        let mut usage = json!({});
        for part in raw.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                let k = k.trim();
                if matches!(k, "upload" | "download" | "total" | "expire") {
                    if let Ok(num) = v.trim().parse::<u64>() {
                        usage[k] = num.into()
                    }
                }
            }
        }
        if usage != json!({}) {
            sub["usage"] = usage;
            sub["usage_updated"] = now().into()
        }
    }
    provider::metadata(sub, &headers);
    if let Some(hours) = headers
        .get("profile-update-interval")
        .and_then(|v| v.parse::<u32>().ok())
    {
        sub["interval_hours"] = hours.into()
    }
    sub["updated"] = now().into();
    clean
}
const REQUEST_PROFILE:&str="happ-hwid";
const HWID_FILE:&str="/etc/mihomo/.subscription-hwid";
const HWID_ERROR:&str="Не удалось сохранить идентификатор установки";
const HAPP_AGENT:&str="Happ/4.1.1/Windows/2608211947607";

fn valid_hwid(id:&str)->Checked<&str>{
    if id.len()==36 && id.bytes().all(|b| b.is_ascii_hexdigit()||b==b'-') {
        Ok(id)
    } else {
        Err("Некорректный HWID")
    }
}

// Quota probes use a short-lived copy of the subscription database. Keep a
// single stable ID on the volume even if the very first HTTP request fails.
fn installation_hwid(path:&std::path::Path,generate:impl FnOnce()->Checked<String>)->Checked<String>{
    use std::io::Write;
    static LOCK:std::sync::Mutex<()>=std::sync::Mutex::new(());
    let _guard=LOCK.lock().map_err(|_|HWID_ERROR)?;
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len()<=128=>{
            let value=fs::read_to_string(path).map_err(|_|HWID_ERROR)?;
            return Ok(valid_hwid(value.trim())?.to_owned())
        }
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
        _=>return Err(HWID_ERROR),
    }
    let id=generate()?;
    valid_hwid(&id)?;
    let tmp=path.with_extension(format!("tmp-{}",std::process::id()));
    let mut options=fs::OpenOptions::new();
    #[cfg(unix)]{
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file=options.write(true).create_new(true).open(&tmp).map_err(|_|HWID_ERROR)?;
    let result=file.write_all(id.as_bytes()).and_then(|_|file.sync_all());
    drop(file);
    if result.and_then(|_|fs::rename(&tmp,path)).is_err(){
        let _=fs::remove_file(tmp);
        return Err(HWID_ERROR)
    }
    Ok(id)
}

fn subscription_headers(db:&mut Value)->Checked<[(&'static str,&str);2]>{
    if db["hwid"].is_null() {
        db["hwid"]=installation_hwid(std::path::Path::new(HWID_FILE),fresh)?.into();
    }
    Ok([("User-Agent",HAPP_AGENT),("X-Hwid",valid_hwid(s(&db["hwid"]))?)])
}

fn download(db: &mut Value, sid: &str, stats: bool) -> Checked<()> {
    let url = validate_url(s(&db["subscriptions"][sid]["url"]))?.to_owned();
    let headers=subscription_headers(db)?;
    let (body, headers) = if stats {
        crate::fetch::usage(&url, &headers, LIMIT)?
    } else {
        crate::fetch::get(&url, &headers, LIMIT)?
    };
    db["subscriptions"][sid]["profile"]=REQUEST_PROFILE.into();
    let raw = std::str::from_utf8(&body).map_err(|_| "Подписка должна быть в UTF-8")?;
    if stats {
        let mut sample = json!({});
        meta(&mut sample, raw, headers);
        if !sample["usage"].is_object() {
            return Err("Провайдер не передал данные о трафике или сроке действия");
        }
        for key in ["usage", "usage_updated"] {
            db["subscriptions"][sid][key] = sample[key].take()
        }
        return Ok(());
    }
    import_subscription(db, sid, raw, headers)
}

fn import_subscription(
    db: &mut Value,
    sid: &str,
    raw: &str,
    headers: BTreeMap<String, String>,
) -> Checked<()> {
    let clean = meta(&mut db["subscriptions"][sid], raw, headers);
    // Only a new, unnamed subscription enters here with a blank name.
    // Persist the resolved name so a later refresh cannot change it.
    if s(&db["subscriptions"][sid]["name"]).trim().is_empty() {
        let name = automatic_name(&db["subscriptions"], sid)?;
        db["subscriptions"][sid]["name"] = name.into();
    }
    let mut feed = parse::parse(&clean, "VPN")?;
    feed.happ = db["subscriptions"][sid]["happ"].take();
    ingest(db, sid, feed, false)
}
fn unique(label: &str, used: &mut BTreeSet<String>) -> String {
    let mut id = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            id.push(c)
        } else if !id.ends_with('-') {
            id.push('-')
        }
        if id.len() >= 48 {
            break;
        }
    }
    let root = id.trim_matches(['.', '-']);
    let base = format!("vpn-{}", if root.is_empty() { "node" } else { root });
    let mut key = base.clone();
    let mut i = 1;
    while !used.insert(key.clone()) {
        i += 1;
        key = format!("{base}-{i}")
    }
    key
}
fn source(n: &Value) -> &Value {
    if n["connection_provider"].is_object() {
        &n["connection_provider"]
    } else {
        &n["proxy"]
    }
}
// Three-way merge: update untouched provider fields, retain local edits, and
// report conflicting changes without returning the values to public status.
fn reconcile(base: &Value, local: &Value, new: &mut Value, conflict: &mut Vec<String>, path: &str) {
    if base == local || local == new {
        return;
    }
    if base == new {
        *new = local.clone();
        return;
    }
    if let (Some(b), Some(l), Some(v)) = (base.as_object(), local.as_object(), new.as_object_mut())
    {
        for k in b.keys().chain(l.keys()).collect::<BTreeSet<_>>() {
            let mut field = v.get(k).cloned().unwrap_or_default();
            let ptr = format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"));
            reconcile(&base[k], &local[k], &mut field, conflict, &ptr);
            if field.is_null() {
                v.remove(k);
            } else {
                v.insert(k.clone(), field);
            }
        }
    } else {
        *new = local.clone();
        conflict.push(path.to_owned())
    }
}
fn endpoints_of(proxy: &Value) -> &[Value] {
    if proxy["type"] == "wireguard" {
        if let Some(peers) = proxy["peers"].as_array() {
            return peers;
        }
    }
    std::slice::from_ref(proxy)
}
fn same_endpoint(x: &Value, y: &Value) -> bool {
    if x["type"] != y["type"] {
        return false;
    }
    match s(&x["type"]) {
        "tailscale" => return x["hostname"] == y["hostname"] && x["auth-key"] == y["auth-key"],
        "zerotier" => return x["network"] == y["network"],
        "easytier" => return x["network-name"] == y["network-name"] && x["peers"] == y["peers"],
        _ => {}
    }
    let (a, b) = (endpoints_of(x), endpoints_of(y));
    !a.is_empty() && a.len() == b.len() && a.iter().zip(b).all(|(left, right)| {
        left["port"] == right["port"] && left["ports"] == right["ports"]
            && left["port-range"] == right["port-range"] && left["transport"] == right["transport"]
            && s(&left["server"]).eq_ignore_ascii_case(s(&right["server"]))
    })
}

// Reserve strong matches across the entire feed before reusing a channel on
// weaker evidence. A new entry on the same relay must not take another entry's
// local overrides, selected state or rules simply because it appeared first.
fn match_feed(old: &[Value], incoming: &[Value]) -> Vec<Option<usize>> {
    let score = |node: &Value, p: &Value| -> u8 {
        let src = source(node);
        if src["type"] != p["type"] {
            return 0;
        }
        let label = node["provider_label"].as_str().unwrap_or_else(|| s(&node["source_label"]));
        let named = label == clean(s(&p["name"]));
        let exact = src.as_object().zip(p.as_object()).is_some_and(|(a, b)| {
            a.len() == b.len() && a.iter().all(|(k, v)| k == "name" || b.get(k) == Some(v))
        });
        if exact {
            if named { 5 } else { 4 }
        } else if same_endpoint(src, p) {
            if named { 3 } else { 1 }
        } else if named {
            2
        } else {
            0
        }
    };
    // At most 200 feed entries and 1024 saved nodes. Keep only a byte per pair.
    let ranks: Vec<Vec<u8>> = incoming.iter()
        .map(|p| old.iter().map(|n| score(n, p)).collect())
        .collect();
    let mut matched = vec![None; incoming.len()];
    let mut used = vec![false; old.len()];
    for rank in (1..=5).rev() {
        for (i, row) in ranks.iter().enumerate() {
            if matched[i].is_some() {
                continue;
            }
            let mut candidates = (0..old.len()).filter(|&j| !used[j] && row[j] == rank);
            let Some(j) = candidates.next() else { continue };
            // Ambiguous credential rotations are new entries. Keep live or edited
            // originals through the normal stale-node path instead of guessing.
            if rank < 4 && (candidates.next().is_some() || ranks.iter().enumerate()
                .any(|(k, other)| k != i && matched[k].is_none() && other[j] == rank)) {
                continue;
            }
            matched[i] = Some(j);
            used[j] = true;
        }
    }
    matched
}

fn checked_client(value: &Value) -> Checked<&str> {
    let Some(client) = value.as_str() else {
        return Err("Выберите клиент VPN");
    };
    if !matches!(client, "mihomo" | "sing-box" | "xray") {
        return Err("Выберите клиент VPN");
    }
    if client != "mihomo" && !list(&clients()).iter().any(|c| c == client) {
        return Err("Установите выбранный клиент на странице компонентов");
    }
    Ok(client)
}
fn ingest(db: &mut Value, sid: &str, feed: parse::Feed, enabled: bool) -> Checked<()> {
    let client = sidecar::engine(&db["subscriptions"][sid]).to_owned();
    ingest_with_client(db, sid, feed, enabled, &client)
}
fn ingest_with_client(
    db: &mut Value,
    sid: &str,
    feed: parse::Feed,
    enabled: bool,
    client: &str,
) -> Checked<()> {
    let mut fallback = 0;
    let mut kept = 0;
    let installed = client == "mihomo" || list(&clients()).iter().any(|c| c == client);
    let mut used: BTreeSet<_> = list(&db["original"])
        .iter()
        .map(|v| s(v).to_owned())
        .collect();
    let mut old = Vec::new();
    let mut nodes = Vec::new();
    let mut profiles = 0;
    for n in db["nodes"].as_array_mut().ok_or(DB_ERROR)?.drain(..) {
        used.insert(node_name(&n).to_owned());
        if sid.is_empty() || n["subscription"] != sid {
            nodes.push(n)
        } else if profile(&n) {
            nodes.push(n);
            profiles += 1
        } else {
            old.push(n)
        }
    }
    let sub = &db["subscriptions"][sid];
    let mut sources = sub["provider_geo"].clone();
    for key in ["ipcidr", "domain"] {
        if sub["geo_sources"][key].is_string() {
            sources[key] = sub["geo_sources"][key].clone()
        }
    }
    let (built, rejected) = profiles::ingest(&mut nodes, sid, &feed, &mut used, &sources)?;
    if feed.proxies.is_empty() && built == 0 {
        return Err("Не удалось перенести профили. Проверьте транспорт, правила, балансировщик и списки GeoDAT.");
    }
    let mut matched = 0;
    let mut added = 0;
    let matches = match_feed(&old, &feed.proxies);
    for (mut p, found) in feed.proxies.into_iter().zip(matches) {
        let label = clean(s(&p["name"])).to_owned();
        if let Some(idx) = found {
            let previous = old[idx].take();
            let mut n = previous.clone();
            p["name"] = n["proxy"]["name"].clone();
            if n["connection_provider"].is_object() {
                let mut effective = p.clone();
                let mut conflict = Vec::new();
                reconcile(source(&n), &n["proxy"], &mut effective, &mut conflict, "");
                n["connection_provider"] = p;
                let Ok(reconciled) = parse::check(effective) else {
                    let mut previous = previous;
                    previous["stale"] = true.into();
                    nodes.push(previous);
                    kept += 1;
                    continue;
                };
                n["proxy"] = reconciled;
                n["connection_conflicts"] = provider::merge_conflicts(
                    &n["connection_conflicts"],
                    source(&n),
                    &n["proxy"],
                    conflict,
                );
                n["conflict"] = (!list(&n["connection_conflicts"]).is_empty()).into();
            } else {
                n["proxy"] = p
            }
            if sidecar::compatible(&n, sidecar::engine(&n)).is_err() {
                let mut previous = previous;
                previous["stale"] = true.into();
                nodes.push(previous);
                kept += 1;
                continue;
            }
            if n["local_label"] != true {
                n["source_label"] = label.clone().into()
            }
            n["provider_label"] = label.into();
            n["stale"] = false.into();
            nodes.push(n);
            matched += 1;
        } else {
            p["name"] = unique(&label, &mut used).into();
            let mut row = json!({"proxy":p,"source_label":label,"balance":enabled});
            if !sid.is_empty() {
                row["subscription"] = sid.into()
            }
            if client != "mihomo" {
                if installed && sidecar::compatible(&row, client).is_ok() {
                    row["client"] = client.into()
                } else {
                    fallback += 1;
                }
            }
            nodes.push(row);
            added += 1;
        }
    }
    // A partial response must not delete live routes, local edits, or entries
    // a newer client may be able to handle on the next successful refresh.
    for mut n in old.into_iter().filter(|n| !n.is_null()) {
        if feed.skipped > 0
            || rejected > 0
            || n["balance"] == true
            || n["connection_provider"].is_object()
        {
            n["stale"] = true.into();
            nodes.push(n);
            kept += 1;
        }
    }
    db["nodes"] = nodes.into();
    db["report"] = json!({"added":added,"updated":matched,"fallback":fallback,"skipped":feed.skipped,"routed":rejected,"compiled":built,"kept":kept,"profiles":profiles});
    Ok(())
}

fn automatic_name(subs: &Value, id: &str) -> Checked<String> {
    // Never use a subscription URL, file path or credential as a display name.
    let base = label(s(&subs[id]["title"])).unwrap_or("Подписка");
    let names: BTreeSet<_> = subs
        .as_object()
        .ok_or(DB_ERROR)?
        .iter()
        .filter(|(key, _)| key.as_str() != id)
        .map(|(_, row)| s(&row["name"]).trim().to_lowercase())
        .collect();
    let mut name = base.to_owned();
    let mut number = 1;
    while names.contains(&name.to_lowercase()) {
        number += 1;
        let suffix = format!(" ({number})");
        name = base.chars().take(160 - suffix.len()).collect();
        name.push_str(&suffix);
    }
    Ok(name)
}

fn edit_sub(db: &mut Value, args: &Value) -> Checked<()> {
    let key = s(&args["subscription"]);
    let create = key.is_empty();
    let name = match &args["name"] {
        Value::Null if create => "",
        Value::String(value) if create && value.trim().is_empty() => "",
        value => label(s(value))?,
    };
    let id = if create { fresh()? } else { key.to_string() };
    let subs = db["subscriptions"].as_object_mut().ok_or(DB_ERROR)?;
    if !create && !subs.contains_key(&id) {
        return Err(SUB_MISSING);
    }
    if !name.is_empty()
        && subs
            .iter()
            .any(|(k, v)| k != &id && s(&v["name"]).to_lowercase() == name.to_lowercase())
    {
        return Err("Подписка с таким именем уже есть");
    }
    let url = if create || !s(&args["url"]).trim().is_empty() {
        let url = validate_url(s(&args["url"]))?;
        if subs
            .iter()
            .any(|(key, row)| key != &id && row["url"] == url)
        {
            return Err("Подписка с таким адресом уже есть");
        }
        Some(url)
    } else {
        None
    };
    let sub = subs.entry(id.clone()).or_insert_with(|| json!({}));
    if let Some(client) = args.get("client") {
        if client != &sub["client"] {
            sub["client"] = checked_client(client)?.into();
        }
    }
    if url.is_some_and(|value| sub["url"] != value) {
        for key in [
            "provider_geo",
            "title",
            "provider_info",
            "usage_updated",
            "interval_hours",
            "usage",
            "updated",
        ] {
            sub[key] = Value::Null;
        }
    }
    if let Some(url) = url {
        sub["url"] = url.into();
    }
    if let Some(geo) = args["geo_sources"].as_object() {
        let mut sources = sub["geo_sources"].as_object().cloned().unwrap_or_default();
        for k in ["ipcidr", "domain"] {
            // Absent means unchanged; an explicit empty string resets an override.
            if let Some(v) = geo.get(k) {
                let url = v.as_str().ok_or("Проверьте источник GeoDAT")?.trim();
                if url.is_empty() {
                    sources.remove(k);
                } else {
                    sources.insert(k.into(), validate_url(url)?.into());
                }
            }
        }
        sub["geo_sources"] = sources.into();
    }
    if create && args["usage_interval"].is_null() {
        sub["usage_interval"] = 5.into();
    }
    if !args["usage_interval"].is_null() {
        let minutes = args["usage_interval"]
            .as_u64()
            .filter(|v| *v <= 10080)
            .ok_or("Укажите интервал от 0 до 10080 минут")?;
        sub["usage_interval"] = minutes.into();
    }
    sub["name"] = name.into();
    sub["profile"] = REQUEST_PROFILE.into();
    if create || args["refresh"] == true {
        download(db, &id, false)?
    }
    Ok(())
}

fn change_selection(db: &mut Value, args: &Value, remove: bool) -> Checked<()> {
    let sid = s(&args["subscription"]);
    let by_sub = !sid.is_empty();
    if by_sub && !db["subscriptions"][sid].is_object() {
        return Err(SUB_MISSING);
    }
    let mut names: BTreeSet<_> = list(&args["names"]).iter().map(s).collect();
    if !by_sub && names.is_empty() {
        return Err("Выберите соединения");
    }
    let prev = if remove {
        false
    } else {
        args["enabled"]
            .as_bool()
            .ok_or("Укажите состояние соединений")?
    };
    if by_sub && !remove && db["subscriptions"][sid]["automation"]["enabled"] == true {
        db["subscriptions"][sid]["balance_paused"] = (!prev).into();
    }
    let mut selected = BTreeSet::new();
    for n in db["nodes"].as_array_mut().ok_or(DB_ERROR)? {
        if if by_sub {
            n["subscription"] != sid
        } else {
            !names.remove(node_name(n))
        } {
            continue;
        }
        if profile(n) {
            if by_sub && !remove {
                continue;
            }
            // A detached provider snapshot may be removed explicitly by ID.
            // A subscribed profile must be removed with its subscription.
            if !by_sub && (!remove || !s(&n["subscription"]).is_empty() || !n["dynamic"].is_object()) {
                return Err(PROFILE_ERR);
            }
        }
        selected.insert(node_name(n).to_owned());
        if !remove {
            n["balance"] = prev.into()
        }
    }
    if !names.is_empty() {
        return Err(NOT_FOUND);
    }
    if remove {
        db["nodes"]
            .as_array_mut()
            .ok_or(DB_ERROR)?
            .retain(|n| !selected.contains(node_name(n)));
        if by_sub {
            db["subscriptions"]
                .as_object_mut()
                .ok_or(DB_ERROR)?
                .remove(sid);
        }
    } else if selected.is_empty() {
        return Err(PROFILE_ERR);
    }
    for key in selected {
        if let Some(map) = db["balance_overrides"].as_object_mut() {
            map.remove(&key);
        }
    }
    Ok(())
}
pub(crate) fn assigned_channels(view: &Value) -> std::collections::BTreeSet<String> {
    let mut locked=std::collections::BTreeSet::new();
    for row in list(&view["network"]["clients"]).iter().filter(|r| r["enabled"]==true) {
        let route=s(&row["route"]);
        if let Ok((id,channel))=crate::personal::parse(route) {
            if let Some(name)=channel.and_then(|c|c.strip_prefix("CHANNEL-")) {locked.insert(name.to_owned());}
            for c in list(&view["personal"][id]["channels"]) {
                if let Some(name)=s(c).strip_prefix("CHANNEL-") {locked.insert(name.to_owned());}
            }
            if let Some(profile)=list(&view["scenarios"]).iter().find(|r|r["id"]==id&&r["builtin"]!=true&&s(&r["kind"]).is_empty()) {
                locked.insert(s(&profile["profile"]).to_owned());
            }
        } else if let Some(name)=route.strip_prefix("CHANNEL-"){locked.insert(name.to_owned());}
    }
    for n in list(&view["nodes"]).iter().filter(|n|n["assigned"]==true) {
        locked.insert(s(&n["name"]).to_owned());
    }
    locked.remove("");
    locked
}

#[test]
fn assigned_channel_cannot_be_detached_by_profile_or_bulk_actions(){
    let view=json!({"network":{"clients":[
        {"enabled":true,"route":"SCENARIO:1111111111111111:CHANNEL-profile-one"},
        {"enabled":true,"route":"CHANNEL-node-two"},
        {"enabled":false,"route":"CHANNEL-other"}]},
        "nodes":[{"name":"node-two","subscription_id":"s","profile":false}]});
    assert!(guard_disable(&view,"profile_channel",&json!({"enabled":false,"detach":true,"name":"profile-one"})).is_err());
    assert!(guard_disable(&view,"set_enabled",&json!({"enabled":false,"subscription":"s"})).is_err());
    assert!(guard_disable(&view,"set_enabled",&json!({"enabled":false,"names":["other","node-two"]})).is_err());
    assert!(guard_disable(&view,"set_enabled",&json!({"enabled":false,"names":["other"]})).is_ok());
    assert!(guard_disable(&view,"set_enabled",&json!({"enabled":true,"names":["node-two"]})).is_ok());
}

pub(crate) fn guard_disable(view:&Value,action:&str,args:&Value)->Checked<()> {
    if !matches!(action,"profile_channel"|"set_enabled") || args["enabled"]!=false{return Ok(())}
    let locked=assigned_channels(view);
    if locked.contains(s(&args["name"])) || list(&args["names"]).iter().any(|k|locked.contains(s(k))) ||
        args["subscription"].is_string() && list(&view["nodes"]).iter().any(|n|
            n["profile"]!=true && n["subscription_id"]==args["subscription"] && locked.contains(s(&n["name"]))) {
        return Err("Канал назначен клиенту. Сначала измените назначение в разделе «Клиенты»");
    }
    Ok(())
}

pub fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    guard_disable(view,action,args)?;
    let mut db = load(data, view)?;
    let name = s(&args["name"]);
    // Enabling a second channel does not import a new subscription list.
    if action != "profile_channel" {
        db["report"] = Value::Null;
    }
    match action {
        "subscription" => edit_sub(&mut db, args)?,
        "automation" => autobalance::edit(&mut db, args)?,
        "refresh" | "usage" => {
            let sid = s(&args["subscription"]);
            if !db["subscriptions"][sid].is_object() {
                return Err(SUB_MISSING);
            }
            download(&mut db, sid, action == "usage")?;
        }
        "import" if profiles::import_warp(&mut db, args)? => {}
        "import" => {
            let feed = parse::parse(
                s(&args["text"]),
                if name.trim().is_empty() {
                    "VPN"
                } else {
                    label(name)?
                },
            )?;
            let client = if args["client"].is_null() {
                "mihomo"
            } else {
                checked_client(&args["client"])?
            };
            ingest_with_client(&mut db, "", feed, args["enabled"] == true, client)?;
        }
        "profile_channel" => channels::toggle(&mut db, args, view)?,
        "assign_client" => sidecar::assign_client(&mut db, args)?,
        "set_enabled" | "delete" => change_selection(&mut db, args, action == "delete")?,
        "connection" | "reset" => {
            let row = db["nodes"]
                .as_array_mut()
                .ok_or(DB_ERROR)?
                .iter_mut()
                .find(|n| node_name(n) == name)
                .ok_or(NOT_FOUND)?;
            if profile(row) {
                profiles::edit_member(row, args, action == "reset")?
            } else if action == "reset" {
                let base = source(row).clone();
                row["proxy"] = base;
                row["connection_provider"] = Value::Null;
                row["conflict"] = false.into();
                row["connection_conflicts"] = json!([]);
                if row["provider_label"].is_string() {
                    row["source_label"] = row["provider_label"].clone()
                }
                row["local_label"] = false.into();
            } else {
                let mut proxy = args["proxy"].clone();
                if !proxy.is_object() || proxy["name"] != name {
                    return Err("Системное имя канала менять нельзя. Измените название в форме.");
                }
                proxy = parse::check(proxy)?;
                if row["subscription"].is_string() && !row["connection_provider"].is_object() {
                    row["connection_provider"] = row["proxy"].clone();
                    row["provider_label"] = row["source_label"].clone();
                }
                let title = label(s(&args["label"]))?;
                if row["source_label"] != title {
                    row["source_label"] = title.into();
                    row["local_label"] = true.into();
                }
                if let Some(client) = args["client"].as_str() {
                    if !matches!(client, "mihomo" | "sing-box" | "xray") {
                        return Err("Выберите клиент VPN");
                    }
                    row["client"] = client.into();
                }
                row["proxy"] = proxy;
                row["conflict"] = false.into();
                row["connection_conflicts"] = json!([]);
            }
        }
        _ => return Err("Неизвестное изменение VPN"),
    }
    sidecar::assign(&mut db)?;
    if list(&db["nodes"]).len() > 1024 || db.to_string().len() > 4 * LIMIT {
        return Err("Каталог VPN слишком большой");
    }
    *data = db;
    Ok(())
}
// Running a check or compiling a preview never modifies the subscription DB.
// Only legacy workspaces without a native catalogue need an owned copy here.
fn catalogue<'a>(data: &'a Value, view: &Value) -> Checked<std::borrow::Cow<'a, Value>> {
    if data["nodes"].is_array() {
        Ok(std::borrow::Cow::Borrowed(data))
    } else {
        load(data, view).map(std::borrow::Cow::Owned)
    }
}

pub(crate) fn probe_target(
    data: &Value,
    args: &Value,
    view: &Value,
) -> Checked<(String, Option<String>)> {
    let db = catalogue(data, view)?;
    if args["name"] == "DIRECT" && args["member"].is_null() {
        return Ok((crate::native::probe_path(view, "DIRECT")?, None));
    }
    probe::target(&db, args, view)
}

pub fn run(data: &Value, action: &str, args: &Value, view: &Value) -> Checked<Value> {
    let db = catalogue(data, view)?;
    let name = s(&args["name"]);
    match action {
        "compatibility" => sidecar::compatibility(&db, args),
        "connection" | "profile" => {
            let n = list(&db["nodes"])
                .iter()
                .find(|v| node_name(v) == name)
                .ok_or(NOT_FOUND)?;
            if action == "profile" {
                return profiles::detail(&db, n, &Value::Null);
            }
            if profile(n) {
                if !args["member"].is_string() {
                    return Err(PROFILE_ERR);
                }
                return profiles::detail(&db, n, &args["member"]);
            }
            Ok(
                json!({"ok":true,"proxy":n["proxy"],"provider_proxy":if n["subscription"].is_string(){source(n)}else{&Value::Null},
            "conflict_fields":list(&n["connection_conflicts"]),"conflict":n["conflict"]==true||!list(&n["connection_conflicts"]).is_empty(),"client":sidecar::engine(n),"clients":clients()}),
            )
        }
        "subscription_address" => {
            let sub = &db["subscriptions"][s(&args["subscription"])];
            if !sub.is_object() {
                return Err(SUB_MISSING);
            }
            let url = validate_url(s(&sub["url"]))?;
            Ok(json!({"ok":true,"url":url}))
        }
        "subscription" => {
            let sub = &db["subscriptions"][s(&args["subscription"])];
            if !sub.is_object() {
                return Err(SUB_MISSING);
            }
            Ok(provider::private_info(sub))
        }
        _ => Err("Неизвестная операция VPN"),
    }
}

// Download counters, provider links and import reports do not change
// the running configuration. Treat all other fields as significant.
pub(crate) fn observations_only(a: &Value, b: &Value) -> bool {
    fn same(a: &Value, b: &Value, ignore: &[&str]) -> bool {
        let (Some(left), Some(right)) = (a.as_object(), b.as_object()) else {
            return false;
        };
        left.iter().all(|(k, v)| ignore.contains(&k.as_str()) || right.get(k) == Some(v))
            && right.keys().all(|k| ignore.contains(&k.as_str()) || left.contains_key(k))
    }
    if !a["nodes"].is_array() || !same(a, b, &["report", "subscriptions"]) {
        return false;
    }
    match (a["subscriptions"].as_object(), b["subscriptions"].as_object()) {
        (Some(left), Some(right)) => left.len() == right.len() && left.iter().all(|(id, sub)| {
            right.get(id).is_some_and(|other| same(sub, other,
                &["usage", "updated", "usage_updated", "provider_info"]))
        }),
        _ => a["subscriptions"] == b["subscriptions"],
    }
}

pub(crate) fn render(db: &Value, view: &mut Value) -> Checked<()> {
    let mut nodes = Vec::new();
    let mut subs = Vec::new();
    let countries = provider::countries();
    let mut totals: BTreeMap<&str, (usize,usize,usize)> = BTreeMap::new();
    let mut sources = BTreeMap::new();
    let selected = list(&view["scenarios"]).iter().find(|r| r["id"] == view["active"]);
    for row in list(&view["scenarios"]) {
        if row["custom"] != true && row["builtin"] != true {
            sources.entry(s(&row["profile"])).or_insert(row);
        }
    }
    for n in list(&db["nodes"]) {
        let key = node_name(n);
        let sid = s(&n["subscription"]);
        let scenario = sources.get(key);
        let definition = if profile(n) && !n["dynamic"].is_object() {
            profiles::definition(n).ok()
        } else {
            None
        };
        let model = &definition.as_ref().unwrap_or(&n["dynamic"])["model"];
        let tags = list(&model["policy"]["candidate_tags"]);
        let first = tags
            .iter()
            .find_map(|tag| model["proxies"].get(s(tag)))
            .or_else(|| model["proxies"].as_object()?.values().next());
        let p = first.unwrap_or(&n["proxy"]);
        let protocol = provider::protocol(p);
        let independent = profile(n) && n["independent"] == true;
        let active_profile = profile(n) && view["active_profile"].as_str().map_or_else(
            || selected.is_some_and(|r| r["profile"] == key),
            |name| name == key,
        );
        let enabled = if profile(n) {
            active_profile || independent
        } else {
            n["balance"] == true
        };
        let count = totals.entry(sid).or_default();
        count.0 += 1;
        count.1 += usize::from(enabled);
        count.2 += usize::from(profile(n));
        let transport = provider::transport(p);
        let security = provider::security(p);
        let title = clean(n["source_label"].as_str().unwrap_or(key));
        nodes.push(json!({"name":key,"channel":format!("CHANNEL-{key}"),"label":title,"subscription_id":sid,
        "subscription":s(&db["subscriptions"][sid]["name"]),"country":provider::country(title,p,&countries),
        "scenario_id":scenario.and_then(|r|r["id"].as_str()),"is_balanced":tags.len()>1,"probe_supported":true,"independent":independent,"active_profile":active_profile,"protocol":protocol,"transport":transport,"security":security,
        "assigned":n["assigned"]==true,"personal_only":n["personal_only"]==true && !active_profile,
        "enabled":enabled,"client":sidecar::engine(n),"profile":profile(n),"dynamic":n["dynamic"].is_object(),"warp":n["dynamic"]["warp"]==true,"modified":n["connection_provider"].is_object()||n["member_edits"].as_object().is_some_and(|o|!o.is_empty()),
        "conflict":n["conflict"]==true||!list(&n["connection_conflicts"]).is_empty(),"stale":n["stale"]==true}));
    }
    for (id, sub) in db["subscriptions"].as_object().ok_or(DB_ERROR)? {
        let usage = &sub["usage"];
        let used = usage["upload"]
            .as_u64()
            .unwrap_or(0)
            .saturating_add(usage["download"].as_u64().unwrap_or(0));
        let (count, enabled, profiles) = totals.get(id.as_str()).copied().unwrap_or_default();
        subs.push(json!({"id":id,"name":clean(s(&sub["name"])),"count":count,"enabled":enabled,"profiles":profiles,
        "profile":REQUEST_PROFILE,"configured":!s(&sub["url"]).is_empty(),
        "client":sidecar::engine(sub),"automation":autobalance::settings(sub),"balance_paused":sub["balance_paused"]==true,
        "upload":usage["upload"].as_u64(),"download":usage["download"].as_u64(),
        "usage_updated":sub["usage_updated"].as_u64().or_else(||usage.is_object().then(||sub["updated"].as_u64()).flatten()),
        "used_bytes":if usage["upload"].is_u64()||usage["download"].is_u64(){Some(used)}else{None},"total_bytes":usage["total"].as_u64(),
        "expire":usage["expire"].as_u64(),"updated":sub["updated"].as_u64(),"usage_interval":sub["usage_interval"].as_u64().unwrap_or(0)}));
    }
    let profiles: BTreeMap<_,_> = nodes.iter().filter(|n| n["profile"] == true)
        .map(|n| (s(&n["name"]), n)).collect();
    for scenario in view["scenarios"].as_array_mut().into_iter().flatten() {
        if let Some(n) = profiles.get(s(&scenario["profile"])) {
            scenario["subscription_id"] = n["subscription_id"].clone();
            scenario["subscription"] = n["subscription"].clone()
        }
    }
    view["nodes"] = nodes.into();
    view["subs"] = subs.into();
    view["vpn"] = json!({"report":db["report"],"clients":clients()});
    Ok(())
}

fn filter(name: &str) -> String {
    let mut result = String::from("^");
    for c in name.chars() {
        if r"\.^$*+?()[]{}|".contains(c) {
            result.push('\\')
        }
        result.push(c)
    }
    result.push('$');
    result
}
pub fn apply(data: &Value, cfg: &mut Value, view: &mut Value) -> Checked<()> {
    let db = catalogue(data, view)?;
    render(&db, view)?;
    probe::configure(&db, cfg, view)?;
    if !data["nodes"].is_array() {
        return Ok(());
    }
    let mut old: BTreeSet<String> = list(&db["original"])
        .iter()
        .map(|k| format!("CHANNEL-{}", s(k)))
        .collect();
    old.extend(
        list(&view["nodes"])
            .iter()
            .map(|n| s(&n["channel"]).to_string()),
    );
    let nodes = list(&db["nodes"]);
    let mut payload = Vec::new();
    let mut enabled = Vec::new();
    let mut wanted = BTreeSet::new();
    let mut protected = BTreeSet::new();
    for n in nodes {
        let name = node_name(n);
        if name.is_empty() {
            return Err(DB_ERROR);
        }
        let key = format!("CHANNEL-{name}");
        payload.push(sidecar::payload(&db, n)?);
        if profile(n) {
            protected.insert(key);
            continue;
        }
        if n["balance"] == true {
            enabled.push(key.clone())
        }
        wanted.insert(key);
    }
    let removed: BTreeSet<_> = old
        .iter()
        .filter(|k| !wanted.contains(*k) && !protected.contains(*k))
        .map(String::as_str)
        .collect();
    if list(&cfg["rules"]).iter().any(|v| {
        s(v).split(',')
            .any(|piece| removed.contains(piece))
    }) {
        return Err("Удаляемое соединение используется в правилах маршрутизации");
    }
    let groups = cfg["proxy-groups"]
        .as_array_mut()
        .ok_or("Нет групп маршрутизации")?;
    groups.retain(|g| !removed.contains(s(&g["name"])));
    let mut added = wanted.clone();
    for group in groups.iter_mut() {
        let key = s(&group["name"]);
        added.remove(key);
        if matches!(key, "SELECTOR" | "LOADBALANCE") {
            let main = key == "SELECTOR";
            let routes = group["proxies"]
                .as_array_mut()
                .ok_or("Нет маршрутов группы")?;
            routes.retain(|v| !old.contains(s(v)) || protected.contains(s(v)));
            if main {
                routes.extend(wanted.iter().cloned().map(Value::from))
            } else {
                // REJECT is the empty-pool sentinel in a factory installation.
                // Never let it enter rotation with actual channels.
                routes.retain(|v| v != "REJECT");
                routes.extend(enabled.iter().cloned().map(Value::from));
                if routes.is_empty() {
                    routes.push("REJECT".into())
                }
            }
            if routes.is_empty() {
                return Err("Нет доступных каналов");
            }
        } else if list(&group["proxies"])
            .iter()
            .any(|v| removed.contains(s(v)))
        {
            return Err("Удаляемое соединение используется в балансировщике");
        }
    }
    for channel in added {
        let name = channel.trim_start_matches("CHANNEL-");
        groups.push(json!({"name":channel,"type":"select","use":[PROVIDER],"filter":filter(name)}));
    }
    // A provider with an inline payload is part of the one atomic /configs
    // transaction. No stale files to overwrite or restore on failed apply.
    if payload.is_empty() {
        if let Some(providers) = cfg["proxy-providers"].as_object_mut() {
            providers.remove(PROVIDER);
        }
        return Ok(());
    }
    let provider = &mut cfg["proxy-providers"][PROVIDER];
    if provider.is_null() {
        *provider = json!({"health-check":{"enable":false}})
    }
    if !provider.is_object() {
        return Err("Нет провайдера USER-MANAGED");
    }
    provider["type"] = "inline".into();
    provider.as_object_mut().ok_or(DB_ERROR)?.remove("path");
    provider["payload"] = payload.into();
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    const UUID: &str = "01234567-89ab-cdef-0123-456789abcdef";
    fn db() -> Value {
        json!({"subscriptions":{"s":{"url":"https://example.test/SECRET","name":"Demo","profile":"happ-hwid"}},"nodes":[
            {"proxy":{"name":"profile-1","type":"socks5","server":"127.0.0.1","port":18600},"subscription":"s","source_label":"Auto","provider_profile":{}},
            {"proxy":{"name":"node.1","type":"trojan","server":"example.test","password":"SECRET","port":443},"source_label":"Sample","subscription":"s","balance":false}
        ],"original":["profile-1","node.1"],"hwid":"SECRET"})
    }
    fn config() -> Value {
        json!({"rules":["MATCH,SELECTOR"],"proxy-providers":{"USER-MANAGED":{"type":"file","path":"./proxies.yml"}},"proxy-groups":[
            {"name":"SELECTOR","proxies":["CHANNEL-profile-1","DIRECT","CHANNEL-node.1"]},
            {"name":"LOADBALANCE","proxies":["CHANNEL-profile-1"]},
            {"name":"CHANNEL-profile-1","proxies":["profile-1"]},
            {"name":"CHANNEL-node.1","use":["USER-MANAGED"],"filter":"^node\\.1$"}
        ]})
    }
    #[test]
    fn projection_and_transaction() {
        let mut data = db();
        let mut cfg = config();
        let mut view = json!({"active":"p","scenarios":[{"profile":"profile-1","id":"p"}]});
        edit(
            &mut data,
            "set_enabled",
            &json!({"subscription":"s","enabled":true}),
            &view,
        )
        .unwrap();
        apply(&data, &mut cfg, &mut view).unwrap();
        assert_eq!(cfg["proxy-providers"][PROVIDER]["type"], "inline");
        assert!(cfg["proxy-providers"][PROVIDER]["path"].is_null());
        assert_eq!(cfg["proxy-groups"][0]["proxies"][0], "CHANNEL-profile-1");
        assert_eq!(
            cfg["proxy-groups"][1]["proxies"],
            json!(["CHANNEL-profile-1", "CHANNEL-node.1"])
        );
        assert_eq!(view["subs"][0]["enabled"], 2);
        assert!(view.to_string().find("SECRET").is_none());
        assert_eq!(
            run(&data, "connection", &json!({"name":"node.1"}), &view).unwrap()["proxy"]
                ["password"],
            "SECRET"
        );
        assert!(edit(&mut data, "delete", &json!({"names":["profile-1"]}), &view).is_err());
        edit(&mut data, "delete", &json!({"subscription":"s"}), &view).unwrap();
        apply(&data, &mut cfg, &mut view).unwrap();
        assert_eq!(view["subs"], json!([]));
        assert_eq!(view["nodes"], json!([]));
        assert_eq!(cfg["proxy-groups"][1]["proxies"], json!(["REJECT"]));
        assert!(!cfg.to_string().contains("CHANNEL-profile-1"));
    }
    #[test]
    fn importing_updates_all_groups() {
        let mut data = db();
        let mut cfg = config();
        let mut view = json!({});
        edit(&mut data,"import",&json!({"text":"ss://YWVzLTEyOC1nY206cGFzcw@example.test:444#new\nunknown://bad","enabled":true}),&view).unwrap();
        apply(&data, &mut cfg, &mut view).unwrap();
        assert_eq!(view["vpn"]["report"]["skipped"], 1);
        assert_eq!(cfg["proxy-groups"][4]["name"], "CHANNEL-vpn-new");
        assert_eq!(cfg["proxy-groups"][1]["proxies"][1], "CHANNEL-vpn-new");
        assert_eq!(
            cfg["proxy-providers"][PROVIDER]["payload"][2]["password"],
            "pass"
        );
    }
    #[test]
    fn inactive_references_cannot_be_removed() {
        let mut data = db();
        let mut cfg = config();
        cfg["rules"] = json!(["DOMAIN,example.test,CHANNEL-node.1"]);
        edit(
            &mut data,
            "delete",
            &json!({"names":["node.1"]}),
            &json!({}),
        )
        .unwrap();
        assert!(apply(&data, &mut cfg, &mut json!({})).is_err());
    }
    #[test]
    fn refresh_reserves_existing_channels_when_relay_is_shared() {
        let a = "trojan://PASS_A@relay.example.test:443?sni=italy.example.test#Italy";
        let b = "trojan://PASS_B@relay.example.test:443?sni=sweden.example.test#Sweden";
        let mut d = json!({"subscriptions":{"s":{"name":"S"}},"nodes":[]});
        ingest(&mut d, "s", parse::parse(a, "VPN").unwrap(), true).unwrap();
        let key = node_name(&d["nodes"][0]).to_owned();
        let mut proxy = d["nodes"][0]["proxy"].clone();
        proxy["sni"] = "local.example.test".into();
        edit(&mut d, "connection", &json!({"name":key,"label":"Local","proxy":proxy}), &json!({})).unwrap();
        for raw in [format!("{b}\n{a}"), format!("{a}\n{b}")] {
            ingest(&mut d, "s", parse::parse(&raw, "VPN").unwrap(), false).unwrap();
            let rows = list(&d["nodes"]);
            assert_eq!(rows.len(), 2);
            let original = rows.iter().find(|r| node_name(r) == key).unwrap();
            assert_eq!(original["proxy"]["password"], "PASS_A");
            assert_eq!(original["proxy"]["sni"], "local.example.test");
            assert_eq!(original["source_label"], "Local");
            assert_eq!(original["balance"], true);
            let added = rows.iter().find(|r| node_name(r) != key).unwrap();
            assert_eq!(added["proxy"]["password"], "PASS_B");
            assert_eq!(added["balance"], false);
        }
    }

    #[test]
    fn refresh_prefers_stable_labels_and_does_not_guess_ambiguous_rotations() {
        let proxy = |name: &str, password: &str| {
            json!({"name":name,"type":"trojan","server":"relay.test","port":443,"password":password})
        };
        let old = [json!({"proxy":proxy("x","old"),"source_label":"X"}),
                   json!({"proxy":proxy("y","old"),"source_label":"Y"})];
        assert_eq!(match_feed(&old, &[proxy("Y","old"),proxy("X","old")]), vec![Some(1), Some(0)]);
        assert_eq!(match_feed(&old, &[proxy("Y","new"),proxy("X","new")]), vec![Some(1), Some(0)]);
        assert_eq!(match_feed(&old, &[proxy("Z","new")]), vec![None]);
        assert_eq!(match_feed(&old[..1], &[proxy("Z","new"),proxy("W","new")]), vec![None,None]);
        assert_eq!(match_feed(&old[..1], &[proxy("Z","new")]), vec![Some(0)]);
    }

    #[test]
    fn refresh_keeps_profiles_and_merges_local_changes() {
        let mut d = db();
        let mut p = d["nodes"][1]["proxy"].clone();
        p["sni"] = "local.test".into();
        edit(
            &mut d,
            "connection",
            &json!({"name":"node.1","label":"Edited","proxy":p}),
            &json!({}),
        )
        .unwrap();
        let feed = parse::parse(
            "trojan://NEW@example.test:443?sni=provider.test#Sample\nbogus://bad",
            "any",
        )
        .unwrap();
        ingest(&mut d, "s", feed, false).unwrap();
        assert!(profile(&d["nodes"][0]));
        assert_eq!(d["nodes"][1]["proxy"]["password"], "NEW");
        assert_eq!(d["nodes"][1]["proxy"]["sni"], "local.test");
        assert_eq!(d["nodes"][1]["source_label"], "Edited");
        assert_eq!(d["nodes"][1]["conflict"], true);
        let details = run(&d, "connection", &json!({"name":"node.1"}), &Value::Null).unwrap();
        assert_eq!(details["conflict_fields"], json!(["/sni"]));
        assert_eq!(details["provider_proxy"]["sni"], "provider.test");
        edit(&mut d, "reset", &json!({"name":"node.1"}), &json!({})).unwrap();
        assert_eq!(d["nodes"][1]["proxy"]["sni"], "provider.test");
    }
    #[test]
    fn yaml_native_lists_and_unsafe_input() {
        let feed=parse::parse("proxies:\n  - {name: test, type: http, server: example.test, port: '80'}\n  - {name: unsafe, type: http, server: example.test, port: 80, ca-file: /etc/hosts}","any").unwrap();
        assert_eq!(feed.skipped, 1);
        assert_eq!(feed.proxies[0]["port"], 80);
        assert!(parse::parse(
            "proxies: [&a {name: p, type: http, server: foo, port: 80}, *a]",
            "any"
        )
        .is_err());
        assert!(parse::parse("ss://2022-blake3-aes-128-gcm:YmFk@example.test:443", "any").is_err());
        assert!(parse::parse("hysteria2://secret@example.test?obfs=salamander", "any").is_err());
    }
    #[test]
    fn testarm_links() {
        let mut links = vec![];
        for transport in ["tcp", "ws", "grpc", "xhttp", "httpupgrade"] {
            links.push(format!(
                "vless://{UUID}@example.test:443?security=tls&type={transport}#Test"
            ));
        }
        links.push(format!(
            "vless://{UUID}@example.test:443?security=reality&pbk=key&sid=1234&spx=%2Fstart"
        ));
        links.push(format!("vmess://{}",STANDARD.encode(json!({"ps":"VMess","add":"example.test","port":"443","id":UUID,"net":"ws","tls":"tls","path":"/ws"}).to_string())));
        links.push("trojan://secret@example.test:443?type=ws".into());
        links.push("hysteria2://secret@example.test?obfs=salamander&obfs-password=pass".into());
        links.push(format!(
            "tuic://{UUID}:pass@example.test:443?congestion_control=bbr"
        ));
        links.push(format!(
            "ss://2022-blake3-aes-128-gcm:{}@example.test:443",
            STANDARD.encode([1; 16])
        ));
        links.push(format!("vless://{UUID}@example.test:443?type=unsupported"));
        let feed = parse::parse(&STANDARD.encode(links.join("\n")), "VPN").unwrap();
        assert_eq!(feed.skipped, 1);
        assert_eq!(feed.proxies.len(), 11);
        assert_eq!(feed.proxies[4]["ws-opts"]["v2ray-http-upgrade"], true);
        assert_eq!(feed.proxies[5]["reality-opts"]["spider-x"], "/start");
    }
    #[test]
    fn awg_three_and_no_hooks() {
        let text=format!("[Interface]\nPrivateKey={}\nAddress=192.0.2.3/32\nJc=2\nH1=1-3\nRandomTrailers=true\n[Peer]\nPublicKey={}\nEndpoint=example.test:51820\nAllowedIPs=0.0.0.0/0",STANDARD.encode([1;32]),STANDARD.encode([2;32]));
        let p = &parse::parse(&format!("vpn://{}#AWG", STANDARD.encode(&text)), "VPN")
            .unwrap()
            .proxies[0];
        assert_eq!(p["amnezia-wg-option"]["version"], 3);
        assert_eq!(p["amnezia-wg-option"]["h1"], "1-3");
        assert!(parse::parse(&text.replace("Jc=2", "PostUp=true"), "VPN").is_err());
    }
    #[test]
    fn happ_usage_and_scenario_separation() {
        let x = json!({"protocol":"vless","settings":{"vnext":[{"address":"example.test","port":443,"users":[{"id":UUID}]}]},"streamSettings":{"security":"tls","network":"grpc","grpcSettings":{"serviceName":"svc"}}});
        let data =
            json!([{"remarks":"group","outbounds":[x,x]},{"remarks":"direct","outbounds":[x]}]);
        let mut sub = json!({});
        let body = meta(
            &mut sub,
            &format!(
                "#subscription-userinfo: upload=1; download=2; total=4; expire=50\n{}",
                data
            ),
            BTreeMap::new(),
        );
        assert_eq!(sub["usage"]["total"], 4);
        let feed = parse::parse(&body, "VPN").unwrap();
        assert_eq!(feed.proxies.len(), 1);
        assert_eq!(feed.routed, 1);
        assert_eq!(feed.proxies[0]["grpc-opts"]["grpc-service-name"], "svc");
    }
    #[test]
    fn private_compatibility_and_bulk_clients() {
        let mut data = db();
        let plain = run(&data, "compatibility", &json!({}), &Value::Null).unwrap();
        assert_eq!(list(&plain["rows"]).len(), 6);
        for text in ["SECRET", "example.test", "127.0.0.1", "port", "matched"] {
            assert!(!plain.to_string().contains(&format!("\"{text}\"")));
        }
        let ip = "192.0.2.15";
        let no_match = run(&data, "compatibility", &json!({"server":ip}), &Value::Null).unwrap();
        assert!(list(&no_match["rows"])
            .iter()
            .all(|r| r["matched"] == false && r.get("port").is_none()));
        data["nodes"][1]["proxy"]["server"] = ip.into();
        let matched = run(&data, "compatibility", &json!({"server":ip}), &Value::Null).unwrap();
        assert_eq!(
            list(&matched["rows"])
                .iter()
                .filter(|r| r["matched"] == true && r["port"] == 443)
                .count(),
            3
        );
        assert!(list(&matched["rows"])
            .iter()
            .filter(|r| r["name"] == "profile-1" && r["client"] != "mihomo")
            .all(|r| r["supported"] == false));
        assert!(!matched.to_string().contains(ip));
        assert!(run(
            &data,
            "compatibility",
            &json!({"server":"example.test"}),
            &Value::Null
        )
        .is_err());
        data["nodes"][1]["client"] = "xray".into();
        let before = data.clone();
        let mut args = json!({"names":["node.1","stale"],"client":"mihomo"});
        assert!(edit(&mut data, "assign_client", &args, &Value::Null).is_err());
        assert_eq!(before, data);
        args["names"][1] = "profile-1".into();
        edit(&mut data, "assign_client", &args, &Value::Null).unwrap();
        assert_eq!(data["report"]["assigned"], 1);
        assert_eq!(data["report"]["skipped"], 1);
        assert_eq!(data["nodes"][1]["client"], "mihomo");
        assert_eq!(data["nodes"][1]["proxy"], before["nodes"][1]["proxy"]);
    }
    #[test]
    fn duplicate_urls_and_profile_metadata_are_checked_on_edit() {
        let mut d = db();
        let other =
            json!({"name":"Other","profile":"standard","url":"https://example.test/SECRET"});
        d["subscriptions"]["other"] =
            json!({"name":"Other","profile":"standard","url":"https://example.test/OTHER"});
        let mut args = other.clone();
        args["subscription"] = "other".into();
        assert_eq!(
            edit_sub(&mut d, &args),
            Err("Подписка с таким адресом уже есть")
        );
        d["subscriptions"]["s"]["usage"] = json!({"total":500});
        d["subscriptions"]["s"]["provider_geo"] = json!({"domain":"old"});
        edit_sub(
            &mut d,
            &json!({"name":"Test","subscription":"s","url":"","profile":"happ"}),
        )
        .unwrap();
        assert_eq!(d["subscriptions"]["s"]["profile"],REQUEST_PROFILE);
        assert_eq!(d["subscriptions"]["s"]["usage"]["total"],500);
        assert_eq!(d["subscriptions"]["s"]["provider_geo"]["domain"],"old");
        let mut changed=d.clone();
        edit_sub(&mut changed,&json!({"subscription":"s","name":"Test","url":"https://example.test/NEW"})).unwrap();
        assert!(changed["subscriptions"]["s"]["usage"].is_null());
        assert!(changed["subscriptions"]["s"]["provider_geo"].is_null());
        assert_eq!(d["subscriptions"]["s"]["url"], other["url"]);
    }
    #[test]
    fn subscription_name_uses_provider_title_only_on_initial_import() {
        let mut d = db();
        let connection = "trojan://PASS@relay.example.test:443#First";
        d["subscriptions"]["new"] = json!({"name":"","url":"https://example.test/SECRET"});
        let title = format!("base64:{}", STANDARD.encode("Север 🌐"));
        let headers = BTreeMap::from([("profile-title".into(), title)]);
        let body = format!("#profile-title: Body title\n{connection}");
        import_subscription(&mut d, "new", &body, headers).unwrap();
        assert_eq!(d["subscriptions"]["new"]["name"], "Север 🌐");
        import_subscription(&mut d, "new", &body, BTreeMap::new()).unwrap();
        assert_eq!(d["subscriptions"]["new"]["title"], "Body title");
        assert_eq!(d["subscriptions"]["new"]["name"], "Север 🌐");

        d["subscriptions"]["new"]["name"] = "My choice".into();
        import_subscription(&mut d, "new", &body, BTreeMap::new()).unwrap();
        assert_eq!(d["subscriptions"]["new"]["name"], "My choice");
        let mut view = json!({"scenarios":[]});
        render(&d, &mut view).unwrap();
        assert!(!view.to_string().contains("SECRET"));
        assert!(list(&view["subs"]).iter().any(|r| r["name"] == "My choice"));
    }

    #[test]
    fn wizard_and_polls_share_the_same_identity() {
        let path = std::env::temp_dir().join(format!("uvpnc-hwid-test-{}",std::process::id()));
        let id = "86d959e9-5113-4595-974d-11e7e68103df";
        let initial = installation_hwid(&path, || Ok(id.into())).unwrap();
        assert_eq!(initial, id);
        assert_eq!(installation_hwid(&path, || panic!("duplicate HWID")).unwrap(), id);
        for profile in ["standard", "happ", "happ-hwid", ""] {
            let mut db=json!({"hwid":initial,"subscriptions":{"s":{"profile":profile}}});
            assert_eq!(subscription_headers(&mut db).unwrap(),[("User-Agent",HAPP_AGENT),("X-Hwid",id)]);
        }
        fs::write(&path,"invalid").unwrap();
        assert!(installation_hwid(&path,|| panic!("invalid HWID must not rotate")).is_err());
        fs::remove_file(path).unwrap();
    }
    #[test]
    fn subscription_names_are_unique_and_never_derived_from_private_urls() {
        let mut d = db();
        let sub = json!({"name":"", "url":"https://example.test/SECRET?token=TOKEN"});
        let connection = "trojan://PASS@relay.example.test:443#First";
        d["subscriptions"]["new"] = sub.clone();
        let body = STANDARD.encode(format!("#profile-title: DEMO\n{connection}"));
        let headers = BTreeMap::from([("profile-title".into(), String::new())]);
        import_subscription(&mut d, "new", &body, headers).unwrap();
        assert_eq!(d["subscriptions"]["new"]["name"], "DEMO (2)");
        for (i, title) in ["", "base64:!!!", "https://example.test/SECRET"].iter().enumerate() {
            let key = format!("s{i}");
            d["subscriptions"][&key] = sub.clone();
            let headers = BTreeMap::from([("profile-title".into(), title.to_string())]);
            import_subscription(&mut d, &key, connection, headers).unwrap();
            let expected = ["Подписка", "Подписка (2)", "Подписка (3)"];
            assert_eq!(d["subscriptions"][&key]["name"], expected[i]);
        }
        let long = "Я".repeat(160);
        d["subscriptions"]["s"]["name"] = long.clone().into();
        d["subscriptions"]["new"]["title"] = long.into();
        let name = automatic_name(&d["subscriptions"], "new").unwrap();
        assert_eq!(name.chars().count(), 160);
        assert!(name.ends_with(" (2)"));
        assert!(edit_sub(&mut d, &json!({"subscription":"s","name":" ","profile":"standard"})).is_err());
        assert_eq!(edit_sub(&mut d, &json!({"subscription":"s","name":"my choice","profile":"standard","usage_interval":0})), Ok(()));
        assert!(edit_sub(&mut d, &json!({"subscription":"new","name":"MY CHOICE","profile":"standard"})).is_err());
    }

    #[test]
    fn subscription_editor_keeps_saved_urls_private() {
        let mut d = db();
        let sub = &mut d["subscriptions"]["s"];
        sub["geo_sources"] = json!({"ipcidr":"https://example.test/SECRET-IP","domain":"https://example.test/SECRET-DOMAIN"});
        let view = run(&d, "subscription", &json!({"subscription":"s"}), &json!({})).unwrap();
        assert_eq!(view["configured"], true);
        assert_eq!(view["geo_configured"]["domain"], true);
        let address = run(&d, "subscription_address", &json!({"subscription":"s"}), &json!({})).unwrap();
        assert_eq!(address, json!({"ok":true,"url":"https://example.test/SECRET"}));
        assert!(run(&d, "subscription_address", &json!({"subscription":"other"}), &json!({})).is_err());
        assert!(!view.to_string().contains("SECRET"));
        let args = json!({"name":"New","subscription":"s","url":"","profile":"standard","usage_interval":5,"geo_sources":{"ipcidr":""}});
        edit_sub(&mut d, &args).unwrap();
        assert_eq!(
            d["subscriptions"]["s"]["url"],
            "https://example.test/SECRET"
        );
        assert_eq!(
            d["subscriptions"]["s"]["geo_sources"]["domain"],
            "https://example.test/SECRET-DOMAIN"
        );
        assert!(d["subscriptions"]["s"]["geo_sources"]["ipcidr"].is_null());
    }
    #[test]
    fn happ_provider_geo_is_private() {
        let mut db = db();
        let link = json!({"Geoipurl":"https://provider.test/SECRET-IP.dat","Geositeurl":"https://provider.test/SECRET-domains.dat"});
        let body = format!(
            "happ://routing/onadd/{}\nvmess://a",
            STANDARD.encode(link.to_string())
        );
        assert_eq!(
            meta(&mut db["subscriptions"]["s"], &body, BTreeMap::new()).trim(),
            "vmess://a"
        );
        assert_eq!(
            db["subscriptions"]["s"]["provider_geo"]["ipcidr"],
            link["Geoipurl"]
        );
        let mut view = json!({"scenarios":[]});
        render(&db, &mut view).unwrap();
        assert!(!view.to_string().contains("SECRET"));
    }
}
