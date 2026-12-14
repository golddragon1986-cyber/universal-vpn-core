//! Flatten panel profile snapshots without replaying their already-compiled rules.
//! Keep the main DNS, rules, providers and named channels. No database or file reads.
//! All validation errors are deliberately static: snapshots contain credentials.
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read, Write};

type Object = Map<String, Value>;
type Checked<T> = Result<T, &'static str>;
const POOL: &str = "PROFILE-POOL";
const MANAGED: &str = "USER-MANAGED";
const LOCAL: [&str; 3] = ["127.0.0.1", "::1", "localhost"];
const WILDCARDS: [&str; 3] = [
    "include-all",
    "include-all-proxies",
    "include-all-providers",
];

fn named(v: &Value) -> Checked<&str> {
    let n = v["name"].as_str().ok_or("Missing name")?;
    if matches!(
        n,
        "" | "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "GLOBAL" | "COMPATIBLE"
    ) {
        return Err("Reserved name");
    }
    Ok(n)
}

fn index(list: &[Value]) -> Checked<BTreeMap<&str, &Value>> {
    let mut names = BTreeMap::new();
    for item in list {
        if names.insert(named(item)?, item).is_some() {
            return Err("Duplicate name");
        }
    }
    Ok(names)
}

fn take_list(map: &mut Object, key: &str) -> Checked<Vec<Value>> {
    match map.remove(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(entries)) => Ok(entries),
        _ => Err("Expected list"),
    }
}

fn present(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => false,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    }
}

fn loopback(p: &Value) -> bool {
    p["type"] == "socks5" && p["server"].as_str().is_some_and(|s| LOCAL.contains(&s))
}

fn safe_dns(v: &Value, runtime: bool, local: &BTreeSet<u16>) -> bool {
    match v {
        Value::Object(o) => o.values().all(|e| safe_dns(e, runtime, local)),
        Value::Array(a) => a.iter().all(|e| safe_dns(e, runtime, local)),
        Value::String(s) => s.split("://127.0.0.1:").skip(1).all(|tail| {
            let p = tail
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|s| s.parse::<u16>().ok());
            match p {
                Some(10200..=10499) => runtime, // panel handles group DNS
                Some(port @ 11400..=11699) => runtime && !local.contains(&port),
                _ => true,
            }
        }),
        _ => true,
    }
}

// build-service-routes.py uses '^' + re.escape(channel) + '$'.
// Reject arbitrary expressions rather than evaluating them as a channel name.
fn literal(filter: &Value) -> Checked<String> {
    let s = filter
        .as_str()
        .and_then(|s| s.strip_prefix('^'))
        .and_then(|s| s.strip_suffix('$'))
        .ok_or("Expected anchored channel filter")?;
    let mut chars = s.chars();
    let mut name = String::new();
    while let Some(c) = chars.next() {
        let escaped = c == '\\';
        let ch = if escaped {
            chars.next().ok_or("Truncated escape")?
        } else {
            c
        };
        if escaped != "()[]{}?*+-|^$\\.&~# \t\n\r\u{b}\u{c}".contains(ch) {
            return Err("Expected literal channel filter");
        }
        name.push(ch);
    }
    if name.is_empty() {
        return Err("Empty filter");
    }
    Ok(name)
}

fn expand_managed(
    main: &mut Object,
    groups: &mut [Value],
    proxies: &mut Vec<Value>,
    providers: &mut Object,
    profiles: &Object,
    runtime: bool,
) -> Checked<()> {
    if !providers.contains_key(MANAGED) && !main.contains_key("managed") {
        return Ok(());
    }
    let managed = main.remove("managed").ok_or("Missing managed snapshot")?;
    let nodes = index(
        managed["proxies"]
            .as_array()
            .ok_or("Invalid managed snapshot")?,
    )?;
    // A provisional main.proxies link wins while a candidate generation
    // and its backing USER-MANAGED file are being updated separately.
    let mut seen = BTreeSet::new();
    if runtime {
        seen.extend(index(proxies)?.keys().map(|n| n.to_string()));
    }
    for group in groups {
        let Some(sources) = group["use"].as_array() else {
            continue;
        };
        if !sources.iter().any(|v| v == MANAGED) {
            continue;
        }
        if group["type"] != "select"
            || present(&group["proxies"])
            || sources.iter().any(|v| v != MANAGED && v != "SRV")
        {
            return Err("Unsupported managed group");
        }
        let channel = literal(&group["filter"])?;
        if !nodes.contains_key(channel.as_str()) && !(runtime && seen.contains(&channel)) {
            if !sources.iter().any(|v| v == "SRV") || !providers.contains_key("SRV") {
                return Err("Unknown channel");
            }
            if !runtime {
                group["use"] = json!(["SRV"]);
            }
            continue;
        };
        // Full panels still need USER-MANAGED for server checks and changes
        // to ordinary connections. Only the participating profile is lifted.
        if runtime && !profiles.contains_key(&channel) {
            continue;
        }
        let g = group.as_object_mut().ok_or("Invalid channel")?;
        g.remove("filter");
        g.remove("use");
        g.insert("proxies".into(), json!([channel]));
        if seen.insert(channel.clone()) {
            proxies.push((*nodes.get(channel.as_str()).ok_or("Missing channel")?).clone());
        }
    }
    if runtime {
        // A disabled or freshly added profile can be probed before the
        // main config has a CHANNEL filter for it.
        for name in profiles.keys().filter(|n| !seen.contains(*n)) {
            proxies.push((*nodes.get(name.as_str()).ok_or("Missing managed profile")?).clone());
        }
    } else {
        providers.remove(MANAGED);
    }
    Ok(())
}

struct Scope<'a> {
    name: &'a str,
    prefix: String,
}
impl<'a> Scope<'a> {
    fn new(name: &'a str) -> Self {
        let hash = format!("{:x}", Sha256::digest(name.as_bytes()));
        Self {
            name,
            prefix: format!("LAB-{}-", &hash[..16]),
        }
    }
    fn target(&self, s: &str) -> String {
        if s == POOL {
            self.name.to_string()
        } else {
            format!("{}{s}", self.prefix)
        }
    }
    fn proxy(&self, p: &mut Value) -> Checked<()> {
        p["name"] = self.target(named(p)?).into();
        if let Some(d) = p["dialer-proxy"]
            .as_str()
            .filter(|d| !d.is_empty() && *d != "DIRECT")
        {
            p["dialer-proxy"] = self.target(d).into();
        }
        Ok(())
    }
}

fn validate_chains(nodes: &BTreeMap<&str, &Value>) -> Checked<()> {
    let mut done = BTreeSet::new();
    for root in nodes.keys() {
        let mut path = BTreeSet::new();
        let mut name = *root;
        while !done.contains(name) {
            if !path.insert(name) {
                return Err("Circular dialer");
            }
            let dialer = &nodes.get(name).ok_or("Unknown dialer")?["dialer-proxy"];
            if dialer.is_null() {
                break;
            }
            name = dialer.as_str().ok_or("Invalid dialer")?;
            if name.is_empty() || name == "DIRECT" {
                break;
            }
        }
        done.extend(path);
    }
    Ok(())
}

fn explicit_fallback(proxy: &Value, name: &str) -> bool {
    let Some(tag) = name.strip_prefix("PROFILE-PICK-") else {
        return false;
    };
    tag.len() == 16
        && tag
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && proxy.as_object().is_some_and(|item| item.len() == 2)
        && (proxy["type"] == "reject" || proxy["type"] == "direct")
}

pub(crate) fn endpoint_spec(proxy: &Value) -> Checked<[u8; 32]> {
    let mut item = proxy.clone();
    item.as_object_mut()
        .ok_or("Invalid endpoint")?
        .remove("name");
    // JSON object order is immaterial for endpoint identity, unlike policy order.
    item.sort_all_objects();
    Ok(Sha256::digest(serde_json::to_vec(&item).map_err(|_| "Invalid endpoint")?).into())
}

fn scope_pool(
    scope: &Scope,
    profile: &Value,
    nodes: &BTreeMap<&str, &Value>,
    providers: &mut Object,
    runtime: bool,
) -> Checked<Value> {
    let groups = profile["proxy-groups"].as_array().ok_or("Missing group")?;
    if groups.len() != 1
        || named(&groups[0])? != POOL
        || (profile.get("mode").is_some() && profile["mode"] != "rule")
    {
        return Err("Expected one pool in rule mode");
    }
    let mut group = groups[0].clone();
    if !matches!(
        group["type"].as_str(),
        Some("load-balance" | "select" | "fallback" | "url-test")
    ) || (!group["empty-fallback"].is_null() && group["empty-fallback"] != "REJECT")
        || WILDCARDS
            .into_iter()
            .chain(["filter", "exclude-type", "exclude-filter", "dialer-proxy"])
            .any(|k| present(&group[k]))
    {
        return Err("Unsupported pool");
    }
    group["name"] = scope.name.into();
    if !present(&group["use"]) {
        if present(&profile["proxy-providers"])
            || profile.get("pool").is_some()
            || profile.get("managed_pool_file").is_some()
        {
            return Err("Unexpected provider");
        }
        let members = group["proxies"]
            .as_array_mut()
            .filter(|a| !a.is_empty())
            .ok_or("Empty group")?;
        for member in members {
            let name = member
                .as_str()
                .filter(|n| nodes.contains_key(n))
                .ok_or("Invalid group member")?;
            *member = scope.target(name).into();
        }
        return Ok(group);
    }

    let sources = &profile["proxy-providers"];
    let file = &sources["profile-pool"];
    if group["use"] != json!(["profile-pool"])
        || present(&group["proxies"])
        || present(&group["url"])
        || !sources.as_object().is_some_and(|o| o.len() == 1)
        || file["type"] != "file"
        || file.as_object().is_some_and(|o| {
            o.keys()
                .any(|k| !matches!(k.as_str(), "type" | "path" | "health-check"))
        })
        || present(&file["health-check"]["enable"])
    {
        return Err("Unsupported pool provider");
    }
    let provider = scope.target("profile-pool");
    if providers.contains_key(&provider) {
        return Err("Conflicting provider");
    }
    let mut selected = profile["pool"]["proxies"]
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or("Missing pool snapshot")?
        .clone();
    index(&selected)?;
    let allowed = nodes
        .values()
        .map(|p| endpoint_spec(p))
        .collect::<Checked<BTreeSet<_>>>()?;
    let path = profile.get("managed_pool_file");
    for proxy in &mut selected {
        let n = named(proxy)?;
        if nodes.get(n).is_some_and(|p| *p != proxy)
            || (!explicit_fallback(proxy, n) && !allowed.contains(&endpoint_spec(proxy)?))
        {
            return Err("Inconsistent selected proxy");
        }
        if path.is_none() {
            scope.proxy(proxy)?;
        } else if present(&proxy["dialer-proxy"]) && proxy["dialer-proxy"] != "DIRECT" {
            return Err("File pool requires an unscoped dialer");
        }
    }
    // A real panel updates the pool with PUT /providers/proxies/... after
    // writes to pool.json. Offline snapshots have no external dependencies.
    let source = if let Some(path) = path {
        let absolute = path.as_str().ok_or("Invalid pool path")?;
        if !runtime
            || !absolute.starts_with("/etc/mihomo/")
            || !absolute.ends_with("/pool.json")
            || absolute.contains(['\\', '\0'])
            || absolute
                .split('/')
                .skip(1)
                .any(|p| matches!(p, "" | "." | ".."))
        {
            return Err("Unsafe pool path");
        }
        let mut source = file.clone();
        source["path"] = absolute.into();
        source
    } else {
        json!({"type":"inline","health-check":{"enable":false},"payload":selected})
    };
    group["use"] = json!([provider]);
    group["empty-fallback"] = "REJECT".into();
    providers.insert(provider, source);
    Ok(group)
}

fn port(v: &Value) -> Checked<u16> {
    v["port"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p > 0)
        .ok_or("Invalid port")
}

fn bind_listeners(
    scope: &Scope,
    profile: &Value,
    nodes: &BTreeMap<&str, &Value>,
    proxy: &Value,
    ports: &mut BTreeMap<u16, String>,
    listeners: &mut Vec<Value>,
    runtime: bool,
) -> Checked<()> {
    let entries = profile["listeners"].as_array().ok_or("Missing listeners")?;
    let by_name = index(entries)?;
    let primary = by_name
        .get("profile-connection")
        .ok_or("Missing primary listener")?;
    if !loopback(proxy) || port(primary)? != port(proxy)? || primary["proxy"] != POOL {
        return Err("Profile and SOCKS link mismatch");
    }
    for entry in entries {
        let target = entry["proxy"].as_str().ok_or("Missing listener target")?;
        if entry["type"] != "socks"
            || !entry["listen"].as_str().is_some_and(|s| LOCAL.contains(&s))
            || (target != POOL && !nodes.contains_key(target))
            || ports.insert(port(entry)?, scope.target(target)).is_some()
        {
            return Err("Unsupported or ambiguous listener");
        }
        if runtime {
            // Profile health probes still address the local sockets. No routed
            // data goes through them after remapping the corresponding links.
            let mut item = entry.clone();
            item["name"] = scope.target(named(entry)?).into();
            item["proxy"] = scope.target(target).into();
            listeners.push(item);
        }
    }
    Ok(())
}

// Replace references to the original profile DNS socket with its upstreams.
// A nested policy or fallback is not equivalent to an upstream list.
fn map_resolver(value: &mut Value, key: &str, replacement: &[Value]) -> Checked<()> {
    match value {
        Value::Array(a) => {
            if a.iter().any(|v| v == key) {
                if replacement.is_empty() {
                    return Err("Complex profile resolver");
                }
                let mut next = Vec::new();
                for v in std::mem::take(a) {
                    if v == key {
                        next.extend_from_slice(replacement);
                    } else {
                        next.push(v);
                    }
                }
                *a = next;
            }
        }
        Value::String(s) if s == key => {
            *value = match replacement {
                [] => return Err("Complex profile resolver"),
                [one] => one.clone(),
                many => Value::Array(many.to_vec()),
            };
        }
        _ => {}
    }
    Ok(())
}

fn profile_dns(
    main: &mut Object,
    profile: &Value,
    scope: &Scope,
    nodes: &BTreeMap<&str, &Value>,
) -> Checked<()> {
    let Some(dns) = main.get_mut("dns").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let own = &profile["dns"];
    let Some(listen) = own["listen"]
        .as_str()
        .filter(|s| s.starts_with("127.0.0.1:"))
    else {
        return Ok(());
    };
    let mut replacement = Vec::new();
    if own["enable"] == true && !present(&own["nameserver-policy"]) && !present(&own["fallback"]) {
        let servers = &own["nameserver"];
        let list = servers
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(servers));
        for value in list {
            let Some(s) = value.as_str() else {
                replacement.clear();
                break;
            };
            let upstream = match s.split_once('#') {
                Some((addr, route)) if route == POOL || nodes.contains_key(route) => {
                    format!("{addr}#{}", scope.target(route))
                }
                Some((addr, "DIRECT")) => addr.into(),
                Some(_) => {
                    replacement.clear();
                    break;
                }
                None => s.into(),
            };
            replacement.push(Value::String(upstream));
        }
    }
    for scheme in ["udp", "tcp"] {
        let key = format!("{scheme}://{listen}");
        for field in [
            "nameserver",
            "direct-nameserver",
            "proxy-server-nameserver",
            "fallback",
            "default-nameserver",
        ] {
            if let Some(value) = dns.get_mut(field) {
                map_resolver(value, &key, &replacement)?;
            }
        }
        if let Some(policy) = dns
            .get_mut("nameserver-policy")
            .and_then(Value::as_object_mut)
        {
            for value in policy.values_mut() {
                map_resolver(value, &key, &replacement)?;
            }
        }
    }
    Ok(())
}

fn disjoint(a: &[Value], b: &[Value]) -> Checked<()> {
    let names = index(a)?;
    if index(b)?.keys().any(|k| names.contains_key(k)) {
        return Err("Group and outbound name conflict");
    }
    Ok(())
}

// Add the selectable transport of a second subscription. All names resolve in
// this core. Only the active scenario supplies rules, DNS and listeners.
pub(crate) fn add_channel(config: &mut Value, name: &str, profile: &Value) -> Checked<()> {
    let scope = Scope::new(name);
    let entries = profile["proxies"]
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or("Missing endpoints")?;
    let nodes = index(entries)?;
    if nodes.contains_key(POOL) || entries.iter().any(loopback) {
        return Err("Invalid profile endpoint");
    }
    validate_chains(&nodes)?;
    if config["proxy-providers"].is_null() {
        config["proxy-providers"] = json!({});
    }
    let providers = config["proxy-providers"]
        .as_object_mut()
        .ok_or("Invalid providers")?;
    let channel = format!("CHANNEL-{name}");
    if providers.contains_key(name) || providers.contains_key(&channel) {
        return Err("Provider and group name conflict");
    }
    let pool = scope_pool(&scope, profile, &nodes, providers, true)?;
    if config["proxies"].is_null() {
        config["proxies"] = json!([]);
    }
    let endpoints = config["proxies"]
        .as_array_mut()
        .ok_or("Invalid endpoints")?;
    endpoints.retain(|p| p["name"] != name || !loopback(p));
    for entry in entries {
        let mut endpoint = entry.clone();
        scope.proxy(&mut endpoint)?;
        endpoints.push(endpoint);
    }
    let groups = config["proxy-groups"]
        .as_array_mut()
        .ok_or("Invalid groups")?;
    groups.retain(|g| g["name"] != channel);
    let routes = groups
        .iter_mut()
        .find(|g| g["name"] == "SELECTOR")
        .and_then(|g| g["proxies"].as_array_mut())
        .ok_or("Missing selector")?;
    if !routes.iter().any(|v| v == &channel) {
        routes.push(channel.clone().into());
    }
    groups.push(pool);
    groups.push(json!({"name":channel,"type":"select","proxies":[name]}));
    disjoint(
        config["proxies"].as_array().unwrap(),
        config["proxy-groups"].as_array().unwrap(),
    )
}

fn compile(mut config: Value, profiles: Value) -> Checked<Value> {
    let main = config.as_object_mut().ok_or("Invalid main snapshot")?;
    let profiles = profiles.as_object().ok_or("Invalid profiles")?;
    let runtime = main.remove("panel_runtime").is_some_and(|v| v == true);
    if profiles.is_empty() {
        if runtime {
            main.remove("managed");
        }
        return Ok(config);
    }
    if main.get("mode").is_some_and(|m| m != "rule") {
        return Err("Expected rule mode");
    }
    let mut groups = take_list(main, "proxy-groups")?;
    if groups
        .iter()
        .any(|g| WILDCARDS.iter().any(|&k| present(&g[k])))
    {
        return Err("Wildcard group");
    }
    let mut proxies = take_list(main, "proxies")?;
    let mut providers = match main.remove("proxy-providers") {
        None => Object::new(),
        Some(Value::Object(o)) => o,
        _ => return Err("Invalid providers"),
    };
    expand_managed(
        main,
        &mut groups,
        &mut proxies,
        &mut providers,
        profiles,
        runtime,
    )?;
    disjoint(&proxies, &groups)?;
    let links = index(&proxies)?;
    let mut endpoints = Vec::new();
    let mut ports = BTreeMap::new();
    let mut dns_ports = BTreeSet::new();
    let mut listeners = if runtime {
        take_list(main, "listeners")?
    } else {
        Vec::new()
    };

    for (name, profile) in profiles {
        let proxy = links.get(name.as_str()).ok_or("Missing profile link")?;
        let scope = Scope::new(name);
        let entries = profile["proxies"]
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or("Missing endpoints")?;
        let nodes = index(entries)?;
        if nodes.contains_key(POOL) {
            return Err("Ambiguous pool");
        }
        validate_chains(&nodes)?;
        groups.push(scope_pool(
            &scope,
            profile,
            &nodes,
            &mut providers,
            runtime,
        )?);
        bind_listeners(
            &scope,
            profile,
            &nodes,
            proxy,
            &mut ports,
            &mut listeners,
            runtime,
        )?;
        if runtime {
            if let Some(address) = profile["dns"]["listen"].as_str() {
                let p = address
                    .strip_prefix("127.0.0.1:")
                    .and_then(|v| v.parse::<u16>().ok())
                    .ok_or("Unexpected DNS listener")?;
                if !dns_ports.insert(p) {
                    return Err("Shared DNS listener");
                }
            }
            profile_dns(main, profile, &scope, &nodes)?;
        }
        for item in entries {
            let mut item = item.clone();
            scope.proxy(&mut item)?;
            endpoints.push(item);
        }
    }

    if main
        .get("dns")
        .is_some_and(|d| !safe_dns(d, runtime, &dns_ports))
    {
        return Err("Unresolved profile DNS");
    }
    if runtime {
        index(&listeners)?;
        let mut used = BTreeSet::new();
        for listener in &listeners {
            if let Some(p) = listener["port"].as_u64() {
                if !used.insert(p) {
                    return Err("Conflicting listener port");
                }
            }
        }
        main.insert("listeners".into(), listeners.into());
    }
    let mut retained = Vec::new();
    for proxy in proxies {
        if loopback(&proxy) {
            let name = named(&proxy)?;
            if let Some(target) = ports.get(&port(&proxy)?) {
                let fields = proxy.as_object().ok_or("Invalid link")?;
                if proxy["udp"] == false
                    || fields
                        .keys()
                        .any(|k| !matches!(k.as_str(), "name" | "type" | "server" | "port" | "udp"))
                {
                    return Err("Unsupported SOCKS link");
                }
                if !profiles.contains_key(name) {
                    groups.push(json!({"name":name,"type":"select","proxies":[target]}));
                }
                continue;
            }
            // During a generation transition a priority alias may still use
            // an old, separately running profile. Preserve that live link.
            if !runtime && name.starts_with("PROFILE-PRIORITY-") {
                return Err("Unresolved priority link");
            }
        }
        retained.push(proxy);
    }
    if endpoints
        .iter()
        .any(|v| loopback(v) && port(v).is_ok_and(|p| ports.contains_key(&p)))
    {
        return Err("Recursive profile link");
    }
    retained.append(&mut endpoints);
    disjoint(&retained, &groups)?;
    if index(&groups)?.keys().any(|n| providers.contains_key(*n)) {
        return Err("Provider and group name conflict");
    }
    main.insert("proxies".into(), retained.into());
    main.insert("proxy-groups".into(), groups.into());
    main.insert("proxy-providers".into(), Value::Object(providers));
    Ok(config)
}

pub fn merge(main: Value, profiles: Value) -> Result<Value, String> {
    compile(main, profiles).map_err(String::from)
}

pub fn read_candidate() -> Result<Value, String> {
    const MAX_BYTES: u64 = 64 << 20;
    let mut buffer = Vec::new();
    io::stdin()
        .lock()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| "Cannot read merge input")?;
    if buffer.len() as u64 > MAX_BYTES {
        return Err("Merge input too large".into());
    }
    let mut input: Value = serde_json::from_slice(&buffer).map_err(|_| "Invalid merge input")?;
    drop(buffer);
    let input = input.as_object_mut().ok_or("Expected merge request")?;
    let profiles = input.remove("profiles").ok_or("Missing profiles")?;
    let names: Vec<_> = profiles
        .as_object()
        .ok_or("Expected profile map")?
        .keys()
        .cloned()
        .collect();
    let result = merge(input.remove("main").ok_or("Missing main")?, profiles)?;
    if !names.is_empty() {
        let groups = result["proxy-groups"]
            .as_array()
            .ok_or("Missing merged groups")?;
        if !names.iter().all(|n| {
            groups
                .iter()
                .any(|g| g["name"].as_str() == Some(n.as_str()))
        }) {
            return Err("Incomplete merged groups".into());
        }
    }
    Ok(result)
}

pub fn run() -> Result<(), String> {
    let result = read_candidate()?;
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &result).map_err(|_| "Cannot write config")?;
    out.write_all(b"\n")
        .and_then(|_| out.flush())
        .map_err(|_| "Cannot write config".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    const PROFILE: &str = "profile-a.1";
    const FILE: &str = "/etc/mihomo/profile-runtime/a/b/pool.json";

    fn snapshots() -> (Value, Value) {
        let main = json!({
            "mode":"rule",
            "proxy-providers":{"USER-MANAGED":{"type":"file","path":"./user.yaml"},"SRV":{"type":"file","path":"./srv.yaml"}},
            "managed":{"proxies":[
                {"name":PROFILE,"type":"socks5","server":"127.0.0.1","port":18600,"udp":true},
                {"name":"other","type":"http","server":"example.invalid","port":443}
            ]},
            "proxy-groups":[
                {"name":"CHANNEL-A","type":"select","use":["USER-MANAGED","SRV"],"filter":"^profile\\-a\\.1$"},
                {"name":"CHANNEL-B","type":"select","use":["USER-MANAGED","SRV"],"filter":"^other$"}
            ],
            "proxies":[{"name":"PROFILE-PRIORITY-X","type":"socks5","server":"127.0.0.1","port":11700}],
            "rules":["DOMAIN,a.invalid,CHANNEL-A","MATCH,PROFILE-PRIORITY-X"],
            "rule-providers":{"alpha":{"type":"file","path":"./alpha.mrs"}}
        });
        let profile = json!({
            "proxy-providers":{"profile-pool":{"type":"file","path":"./pool.json","health-check":{"enable":false}}},
            "proxy-groups":[{"name":"PROFILE-POOL","type":"load-balance","strategy":"round-robin","use":["profile-pool"]}],
            "proxies":[{"name":"one","type":"http","server":"a.invalid","port":443},{"name":"two","type":"http","server":"b.invalid","port":80}],
            "pool":{"proxies":[{"port":443,"server":"a.invalid","type":"http","name":"pick-a"}]},
            "listeners":[
                {"name":"profile-connection","proxy":"PROFILE-POOL","type":"socks","listen":"127.0.0.1","port":18600},
                {"name":"priority-profile-pool","proxy":"PROFILE-POOL","type":"socks","listen":"127.0.0.1","port":11700},
                {"name":"dns-group-one","proxy":"one","type":"socks","listen":"127.0.0.1","port":30555}
            ]
        });
        (main, json!({(PROFILE):profile}))
    }

    #[test]
    fn inline_snapshot_retains_routes_and_scopes_dialers() {
        let (main, mut profiles) = snapshots();
        profiles[PROFILE]["proxies"][0]["dialer-proxy"] = "two".into();
        profiles[PROFILE]["pool"]["proxies"][0]["dialer-proxy"] = "two".into();
        let result = merge(main.clone(), profiles).unwrap();
        let scope = Scope::new(PROFILE);
        let source = &result["proxy-providers"][scope.target("profile-pool")];
        assert_eq!(source["type"], "inline");
        assert_eq!(source["health-check"]["enable"], false);
        assert_eq!(source["payload"][0]["dialer-proxy"], scope.target("two"));
        assert_eq!(result["proxy-groups"][0]["proxies"], json!([PROFILE]));
        assert_eq!(result["proxy-groups"][3]["proxies"], json!([PROFILE]));
        assert_eq!(result["rules"], main["rules"]);
        assert_eq!(result["rule-providers"], main["rule-providers"]);
        assert!(result.get("listeners").is_none());
        assert!(result["proxy-providers"].get(MANAGED).is_none());
    }

    #[test]
    fn runtime_keeps_refreshable_files_and_local_health_checks() {
        let (mut main, mut profiles) = snapshots();
        main["panel_runtime"] = true.into();
        profiles[PROFILE]["managed_pool_file"] = FILE.into();
        let result = merge(main.clone(), profiles).unwrap();
        let scope = Scope::new(PROFILE);
        let source = &result["proxy-providers"][scope.target("profile-pool")];
        assert_eq!(source["type"], "file");
        assert_eq!(source["path"], FILE);
        assert_eq!(
            result["proxy-providers"][MANAGED],
            main["proxy-providers"][MANAGED]
        );
        assert_eq!(result["proxy-groups"][1], main["proxy-groups"][1]);
        assert_eq!(result["listeners"][0]["proxy"], PROFILE);
        assert_eq!(
            result["listeners"][2]["name"],
            scope.target("dns-group-one")
        );
        assert_eq!(result["listeners"][2]["proxy"], scope.target("one"));
        assert_eq!(result["listeners"][2]["port"], 30555);
        assert!(result.get("managed").is_none());
        assert!(result.get("panel_runtime").is_none());
    }

    #[test]
    fn runtime_resolves_t2_and_preserves_policy_order() {
        let (mut main, mut profiles) = snapshots();
        main["panel_runtime"] = true.into();
        let local = "udp://127.0.0.1:11400";
        let upstream = "https://1.1.1.1/dns-query";
        main["dns"] = json!({"nameserver":[local,"tcp://127.0.0.1:10200","udp://127.0.0.1:11401"],"nameserver-policy":{"z":[local],"a":local},"enhanced-mode":"fake-ip"});
        profiles[PROFILE]["dns"] =
            json!({"enable":true,"listen":"127.0.0.1:11400","nameserver":[upstream]});
        let result = merge(main.clone(), profiles.clone()).unwrap();
        let dns = &result["dns"];
        assert_eq!(
            dns["nameserver"],
            json!([upstream, "tcp://127.0.0.1:10200", "udp://127.0.0.1:11401"])
        );
        assert_eq!(dns["nameserver-policy"]["a"], upstream);
        assert_eq!(dns["nameserver-policy"]["z"], json!([upstream]));
        assert_eq!(
            dns["nameserver-policy"]
                .as_object()
                .unwrap()
                .keys()
                .next()
                .unwrap(),
            "z"
        );
        assert_eq!(dns["enhanced-mode"], "fake-ip");
        profiles[PROFILE]["dns"]["nameserver"] =
            json!(["tls://a.invalid#PROFILE-POOL", "tls://b.invalid#two"]);
        let result = merge(main.clone(), profiles.clone()).unwrap();
        assert_eq!(
            result["dns"]["nameserver-policy"]["a"],
            json!([
                format!("tls://a.invalid#{PROFILE}"),
                format!("tls://b.invalid#{}", Scope::new(PROFILE).target("two"))
            ])
        );
        profiles[PROFILE]["dns"]["fallback"] = json!(["1.1.1.1"]);
        assert!(merge(main, profiles).is_err());
    }

    #[test]
    fn transitional_profile_can_be_probed_without_channel_filter() {
        let (mut main, profiles) = snapshots();
        main["panel_runtime"] = true.into();
        main["proxy-groups"] = json!([]);
        main["proxies"][0]["port"] = 11701.into();
        let result = merge(main.clone(), profiles.clone()).unwrap();
        assert_eq!(result["proxies"][0], main["proxies"][0]);
        assert_eq!(result["proxy-groups"][0]["name"], PROFILE);
        let temporary = main["managed"]["proxies"][0].clone();
        main["managed"]["proxies"][0]["port"] = 18602.into();
        main["proxies"].as_array_mut().unwrap().push(temporary);
        assert_eq!(result, merge(main, profiles).unwrap());
    }

    #[test]
    fn invalid_inputs_fail_closed_without_exposing_credentials() {
        let (main, profiles) = snapshots();
        let mut bad = profiles.clone();
        bad[PROFILE]["pool"]["proxies"][0]["password"] = "secret".into();
        assert!(!merge(main.clone(), bad).unwrap_err().contains("secret"));
        let mut bad = profiles.clone();
        bad[PROFILE]["proxies"][1]["dialer-proxy"] = "two".into();
        assert!(merge(main.clone(), bad).is_err());
        let mut bad = profiles.clone();
        bad[PROFILE]["listeners"][0]["listen"] = "0.0.0.0".into();
        assert!(merge(main.clone(), bad).is_err());
        let mut bad = profiles.clone();
        bad[PROFILE]["managed_pool_file"] = "/etc/mihomo/../pool.json".into();
        let mut runtime = main.clone();
        runtime["panel_runtime"] = true.into();
        assert!(merge(runtime, bad).is_err());
        let mut wildcard = main;
        wildcard["proxy-groups"][0]["filter"] = "^.*$".into();
        assert!(merge(wildcard, profiles).is_err());
    }
}
