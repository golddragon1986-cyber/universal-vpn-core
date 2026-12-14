//! Additive import of VPN entries from Python 0.7.3. Never restore files,
//! execute scripts, or trust a serialized runtime from another installation.
use super::{json, s, Checked, Engine, Value, STANDARD};
use regex_lite::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use url::Url;

pub(super) const FORMAT: &str = "mihomo-control-backup";
const BAD: &str = "Неверная структура копии Python 0.7.3";
const MISSING: &str = "В копии отсутствует обязательный или связанный файл";
const LARGE: &str = "Копия или итоговый каталог VPN превышает допустимый размер";
const DAMAGED: &str = "Нарушена целостность файлов в копии Python";
const MANAGED: &str = "rules/managed-proxies.json";
const REQUIRED: &[&str] = &[
    "default_config.yaml",
    "default_config_candidate.yaml",
    "srv.yaml",
    "template/default_config.yaml",
    "rules/telegram-ip.yaml",
    "rules/ru-blocked-mihomo.yaml",
    "rules/user-proxies.yaml",
];
const DOMAIN_FILES: &[&str] = &[
    "rules/ru-blocked-domain.txt",
    "rules/ru-blocked-mihomo.mrs",
    "rules/ru-blocked-local.txt",
    "rules/ru-blocked-excluded.txt",
];
const OPTIONAL: &[&str] = &[
    MANAGED,
    "rules/panel-managed-template.yaml",
    "rules/log-settings.json",
    "rules/resource-limits.json",
    "clients/sing-box.json",
    "clients/panel-xray.json",
    "rules/router-ip.yaml",
    "rules/transparent-tcp.json",
    "rules/local-domain-dns.json",
    "rules/dns-settings.json",
    "rules/scheduler-tasks.json",
    "rules/client-settings.json",
    "rules/vpn-traffic-totals.json",
    "rules/geodata/sources.json",
    "rules/geodata-search-route",
    "rules/route-targets.json",
];

// Keep validation in memory. Paths in the archive are keys only.
fn check_files(archive: &Value) -> Checked<usize> {
    let data = &archive["data"];
    if archive["format"] != FORMAT
        || archive["scope"] != "settings-and-databases"
        || archive["version"] != 2
        || !data["routing_settings"].is_object()
        || !data["services"]
            .as_array()
            .is_some_and(|v| v.iter().all(Value::is_object))
        || ["source", "added", "disabled", "deleted", "filters"]
            .iter()
            .any(|k| !data["domains"][*k].is_string())
    {
        return Err(BAD);
    }
    let db = &data["proxies"];
    let nodes = db["nodes"].as_array().ok_or(BAD)?;
    let subs = db
        .get("subscriptions")
        .map(|v| v.as_object().ok_or(BAD))
        .transpose()?;
    if nodes.len() > 1024 || subs.is_some_and(|m| m.len() > 1024) {
        return Err(LARGE);
    }
    let files = archive["config_files"].as_object().ok_or(BAD)?;
    // Python duplicates the private catalogue in data.proxies when it exists.
    // Require its hashed counterpart before accepting any credentials.
    if REQUIRED.iter().any(|k| !files.contains_key(*k))
        || (!nodes.is_empty() || subs.is_some_and(|m| !m.is_empty()))
            && !files.contains_key(MANAGED)
    {
        return Err(MISSING);
    }
    let extra = Regex::new(concat!(
        r"^(?:rules/profile-scenarios/[0-9a-f]{64}\.json|",
        r"rules/geodata/[0-9a-f]{32}-[0-9a-f]{16,64}\.(?:dat|mrs)|",
        r"rules/network-policy/(?:NET-[0-9a-f]{32}\.(?:text|mrs)|index\.json)|",
        r"rules/geodata-services/GEO-[0-9a-f]{32}-(?:(?:domain|ip)\.mrs|classical\.text)|",
        r"user_sh/[0-9]{2}-[a-zA-Z0-9_-]+\.sh)$"
    ))
    .map_err(|_| BAD)?;
    for (name, entry) in files {
        let path = name.as_str();
        if path == "user_sh/70-ru-blocked-panel.sh"
            || !(REQUIRED.contains(&path)
                || OPTIONAL.contains(&path)
                || DOMAIN_FILES.contains(&path)
                || extra.is_match(path))
            || !entry["mode"].as_u64().is_some_and(|mode| mode <= 0o7777)
        {
            return Err("Недопустимый файл или атрибут в копии Python");
        }
        let raw = STANDARD
            .decode(entry["base64"].as_str().ok_or(BAD)?)
            .map_err(|_| DAMAGED)?;
        let digest = format!("{:x}", Sha256::digest(&raw));
        if entry["sha256"] != digest
            || path
                .strip_prefix("rules/profile-scenarios/")
                .is_some_and(|file| file != format!("{digest}.json"))
        {
            return Err(DAMAGED);
        }
        match path {
            MANAGED => {
                let stored: Value = serde_json::from_slice(&raw).map_err(|_| BAD)?;
                if &stored != db {
                    return Err("Различаются два каталога VPN в копии Python");
                }
            }
            "rules/geodata/sources.json" => {
                let sources: Value = serde_json::from_slice(&raw).map_err(|_| BAD)?;
                for row in sources.as_object().ok_or(BAD)?.values() {
                    if !row.is_object() || (!row["file"].is_null() && !row["file"].is_string()) {
                        return Err(BAD);
                    }
                    let file = s(&row["file"]);
                    if s(&row["url"]).is_empty()
                        && !file.is_empty()
                        && (file == "sources.json"
                            || !files.contains_key(&format!("rules/geodata/{file}")))
                    {
                        return Err(MISSING);
                    }
                }
            }
            "default_config.yaml"
            | "default_config_candidate.yaml"
            | "rules/panel-managed-template.yaml" => {
                let config = std::str::from_utf8(&raw).map_err(|_| BAD)?;
                if DOMAIN_FILES
                    .iter()
                    .any(|k| config.contains(*k) && !files.contains_key(*k))
                {
                    return Err(MISSING);
                }
            }
            _ => {}
        }
    }
    let check_ref = |row: &Value, key: &str| -> Checked<()> {
        if !row.is_object() {
            return Err(BAD);
        }
        if let Some(v) = row.get(key) {
            if !files.contains_key(&format!("rules/profile-scenarios/{}", s(v))) {
                return Err(MISSING);
            }
        }
        Ok(())
    };
    let mut names = BTreeSet::new();
    for n in nodes {
        let name = s(&n["proxy"]["name"]);
        if name.is_empty() || !names.insert(name) {
            return Err("В копии есть пустые или повторяющиеся имена соединений");
        }
        check_ref(n, "provider_scenario_ref")?;
        if !n["subscription"].is_null()
            && !subs.is_some_and(|m| m.contains_key(s(&n["subscription"])))
        {
            return Err("В копии есть соединение без связанной подписки");
        }
    }
    for (_, sub) in subs.into_iter().flatten() {
        if !sub.is_object() {
            return Err(BAD);
        }
        if let Some(profiles) = sub.get("provider_profiles") {
            for p in profiles.as_array().ok_or(BAD)? {
                check_ref(p, "source_policy_ref")?;
            }
        }
    }
    Ok(files.len())
}

fn canonical_url(sub: &Value) -> Option<String> {
    let url = Url::parse(s(&sub["url"]).trim()).ok()?;
    Some(url.to_string())
}

fn key(v: &Value) -> String {
    s(v).trim().to_lowercase()
}

fn direct(node: &Value) -> Option<Value> {
    let p = &node["proxy"];
    let host = s(&p["server"])
        .trim_matches(['[', ']'])
        .trim_end_matches('.');
    if !matches!(s(&node["client"]), "" | "mihomo")
        || node["stale"] == true
        || !node["dynamic"].is_null()
        || !node["member_edits"].is_null()
        || node["connection_conflicts"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
        || host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
        || matches!(s(&p["type"]), "tailscale" | "zerotier" | "easytier")
    {
        return None;
    }
    let label = node["source_label"].as_str().unwrap_or(s(&p["name"]));
    if label.contains("://") || label.len() > 640 || label.chars().any(char::is_control) {
        return None;
    }
    let mut row = json!({"proxy":p,"balance":false,"source_label":label});
    if !node["connection_provider"].is_null() {
        row["connection_provider"] = node["connection_provider"].clone();
    }
    // Use the same protocol and reserved-name checks as portable restore.
    let mut one = json!({"nodes":[row],"subscriptions":{}});
    crate::vpn::validate_backup(&mut one).ok()?;
    Some(one["nodes"][0].take())
}

fn plan(args: &Value, base: &Value) -> Checked<(Value, Value)> {
    if base["staged"].is_object() || !base["view"]["draft"].is_null() {
        return Err("Сначала примените или отмените общий черновик");
    }
    let raw = args["archive"].as_str().ok_or(BAD)?;
    if raw.len() > 12 * 1024 * 1024 - 4096 {
        return Err(LARGE);
    }
    let archive: Value = serde_json::from_str(raw).map_err(|_| BAD)?;
    let count = check_files(&archive)?;
    let src = &archive["data"]["proxies"];
    let current_db = &base["modules"]["vpn"];
    // Only an absent or empty catalogue may fall back to the factory source.
    if !current_db.is_null()
        && !current_db["nodes"].is_array()
        && !current_db.as_object().is_some_and(|db| db.is_empty())
    {
        return Err("Не удалось проверить существующий каталог VPN");
    }
    let mut db = crate::vpn::load(current_db, &base["view"])?;
    let current = db["subscriptions"].as_object().ok_or(BAD)?;
    let mut names: BTreeSet<_> = current.values().map(|sub| key(&sub["name"])).collect();
    let mut urls: BTreeSet<_> = current.values().filter_map(canonical_url).collect();
    let mut added = BTreeSet::new();
    let mut conflicts = 0;
    let mut unsupported = 0;
    for (id, sub) in src["subscriptions"].as_object().into_iter().flatten() {
        let name = key(&sub["name"]);
        let Some(url) = canonical_url(sub) else {
            unsupported += 1;
            continue;
        };
        if db["subscriptions"].get(id).is_some() || names.contains(&name) || urls.contains(&url) {
            conflicts += 1;
            continue;
        }
        let profile = sub["profile"].as_str().unwrap_or("standard");
        let mut one = json!({"nodes":[],"subscriptions":{}});
        one["subscriptions"][id] = json!({"name":sub["name"],"url":sub["url"],
            "profile":profile,"usage_interval":0,"balance_paused":true});
        if id.len() != 32
            || !id
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            || !matches!(s(&sub["engine"]), "" | "mihomo")
            || !matches!(s(&sub["client"]), "" | "mihomo")
            || !s(&sub["url"]).starts_with("https://")
            || crate::vpn::validate_backup(&mut one).is_err()
        {
            unsupported += 1;
            continue;
        }
        db["subscriptions"][id] = one["subscriptions"][id].take();
        names.insert(name);
        urls.insert(url);
        added.insert(id.as_str());
    }
    let mut used: BTreeSet<_> = db["nodes"]
        .as_array()
        .ok_or(BAD)?
        .iter()
        .map(|n| key(&n["proxy"]["name"]))
        .collect();
    used.extend(db["original"].as_array().into_iter().flatten().map(key));
    used.extend(
        db["balance_overrides"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, _)| name.trim().to_lowercase()),
    );
    let mut profiles = 0;
    let mut imported = 0;
    for n in src["nodes"].as_array().ok_or(BAD)? {
        let name = key(&n["proxy"]["name"]);
        if name.starts_with("profile-")
            || [
                "provider_scenario_ref",
                "provider_profile",
                "provider_profile_key",
                "provider_scenario",
            ]
            .iter()
            .any(|k| n.get(*k).is_some())
        {
            profiles += 1;
            continue;
        }
        let sid = &n["subscription"];
        if used.contains(&name) || (!sid.is_null() && !added.contains(s(sid))) {
            conflicts += 1;
            continue;
        }
        let Some(mut row) = direct(n) else {
            unsupported += 1;
            continue;
        };
        if !sid.is_null() {
            row["subscription"] = sid.clone();
        }
        db["nodes"].as_array_mut().ok_or(BAD)?.push(row);
        used.insert(name);
        imported += 1;
    }
    if db["subscriptions"].as_object().ok_or(BAD)?.len() > 1024
        || db["nodes"].as_array().ok_or(BAD)?.len() > 1024
        || serde_json::to_vec(&db).map_err(|_| BAD)?.len() > 8 * 1024 * 1024
    {
        return Err(LARGE);
    }
    let mut summary = json!({"files":count,"nodes":imported,"subscriptions":added.len(),
        "conflicts":conflicts,"unsupported":unsupported,"profiles":profiles});
    // Bind consent to both the exact original bytes and the checked catalogue.
    let mut digest = Sha256::new();
    digest.update(raw.as_bytes());
    digest.update(base["view"]["revision"].to_string());
    digest.update(summary.to_string());
    summary["confirmation"] = format!("{:x}", digest.finalize()).into();
    Ok((summary, db))
}

pub(super) fn preview(args: &Value, base: &Value) -> Checked<Value> {
    plan(args, base).map(|(summary, _)| summary)
}

pub(super) fn restore(args: &Value, base: &Value) -> Checked<Value> {
    let (summary, db) = plan(args, base)?;
    if args["confirm_partial"] != true || args["confirmation"] != summary["confirmation"] {
        return Err("Повторите проверку состава и подтвердите частичный импорт");
    }
    if summary["nodes"] == 0 && summary["subscriptions"] == 0 {
        return Err("Нет новых совместимых записей для импорта");
    }
    let mut result = json!({"id":base["id"], "edits":base["edits"],
        "overrides":base["overrides"], "modules":base["modules"]});
    if !result["modules"].is_object() && !result["modules"].is_null() {
        return Err(BAD);
    }
    result["modules"]["vpn"] = db;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SID: &str = "0123456789abcdef0123456789abcdef";

    fn entry(raw: &[u8]) -> Value {
        json!({"base64":STANDARD.encode(raw),"sha256":format!("{:x}",Sha256::digest(raw)),"mode":384})
    }
    fn base() -> Value {
        json!({"id":"active","view":{"revision":7},"edits":{"a":"keep"},"overrides":{"b":"keep"},
            "modules":{"network":{"existing":true},"vpn":{"subscriptions":{"old":{"url":"https://old.invalid/secret","name":"Existing"}},
                "nodes":[{"proxy":{"name":"local","server":"local.test","type":"socks5","port":443},
                "balance":true,"subscription":"old","local_label":true,"source_label":"Manual",
                "connection_provider":{"name":"local","server":"original.test","type":"socks5","port":443}}],
                "balance_overrides":{"reserved":true}}}})
    }
    fn catalog() -> Value {
        let mut db = json!({"nodes":[
            {"proxy":{"name":"n1","type":"socks5","server":"vpn.test","port":1234,"password":"credential"},
                "balance":true,"subscription":SID},
            {"proxy":{"name":"local","type":"socks5","server":"other.test","port":443}},
            {"proxy":{"name":"reserved","type":"socks5","server":"other.test","port":443}},
            {"proxy":{"name":"profile-a"},"provider_profile":{}},
            {"proxy":{"name":"scripted","server":"vpn.test","port":1234,"type":"http","script":"anything"}},
            {"proxy":{"name":"loop","type":"socks5","server":"127.0.0.1","port":18601}},
            {"proxy":{"name":"external","type":"socks5","server":"vpn.test","port":1234},"client":"xray"}
        ],"subscriptions":{}});
        db["subscriptions"][SID] = json!({"name":"New","url":"https://example.invalid/private",
            "profile":"happ","engine":"mihomo","automation":{"enabled":true},"usage_interval":5});
        db
    }
    fn archive(db: Value) -> Value {
        let mut files = json!({});
        for key in REQUIRED {
            files[*key] = entry(b"configuration");
        }
        files[MANAGED] = entry(&serde_json::to_vec(&db).unwrap());
        files["user_sh/10-custom.sh"] = entry(b"never-execute");
        json!({"format":FORMAT,"version":2,"scope":"settings-and-databases","config_files":files,
            "data":{"domains":{"source":"","added":"","disabled":"","deleted":"","filters":""},
            "services":[],"proxies":db,"routing_settings":{}}})
    }
    fn args(copy: Value) -> Value {
        json!({"format":FORMAT,"archive":copy.to_string()})
    }
    #[test]
    fn disabled_additions_only_no_secrets_in_preview() {
        let active = base();
        let mut request = args(archive(catalog()));
        let mut dirty = active.clone();
        dirty["staged"] = json!({"vpn":{}});
        assert!(preview(&request, &dirty).is_err());
        dirty = active.clone();
        dirty["modules"]["vpn"]["nodes"] = Value::Null;
        assert!(preview(&request, &dirty).is_err());
        let details = super::super::run("legacy_preview", &request, &active).unwrap();
        assert_eq!(details["nodes"], 1);
        assert_eq!(details["subscriptions"], 1);
        assert_eq!(details["profiles"], 1);
        assert_eq!(details["unsupported"], 3);
        assert_eq!(details["conflicts"], 2);
        for private in [
            SID,
            "private",
            "credential",
            "https:",
            "never-execute",
            "vpn.test",
        ] {
            assert!(!details.to_string().contains(private));
        }
        assert!(super::super::restore(&request, &active).is_err());
        request["confirmation"] = details["confirmation"].clone();
        assert!(restore(&request, &active).is_err());
        request["confirm_partial"] = true.into();
        let mut changed_archive = request.clone();
        changed_archive["archive"] = format!("{} ", s(&request["archive"])).into();
        assert!(restore(&changed_archive, &active).is_err());
        let result = super::super::restore(&request, &active).unwrap();
        for field in ["edits", "id", "overrides"] {
            assert_eq!(result[field], active[field]);
        }
        let modules = &result["modules"];
        assert_eq!(modules["network"], active["modules"]["network"]);
        let db = &modules["vpn"];
        assert_eq!(db["nodes"][0], active["modules"]["vpn"]["nodes"][0]);
        assert_eq!(
            db["subscriptions"]["old"],
            active["modules"]["vpn"]["subscriptions"]["old"]
        );
        assert_eq!(
            db["balance_overrides"],
            active["modules"]["vpn"]["balance_overrides"]
        );
        assert_eq!(db["nodes"][1]["balance"], false);
        assert_eq!(db["nodes"][1]["subscription"], SID);
        assert_eq!(db["subscriptions"][SID]["balance_paused"], true);
        assert_eq!(db["subscriptions"][SID]["usage_interval"], 0);
        assert!(db["subscriptions"][SID]["automation"].is_null());
        assert!(!result.to_string().contains("never-execute"));
        let mut changed = base();
        changed["view"]["revision"] = 8.into();
        assert!(restore(&request, &changed).is_err());
        changed = active.clone();
        changed["modules"] = modules.clone();
        let second = preview(&request, &changed).unwrap();
        assert_eq!(second["nodes"], 0);
        assert_eq!(second["subscriptions"], 0);
        request["confirmation"] = second["confirmation"].clone();
        assert!(restore(&request, &changed).is_err());
    }
    #[test]
    fn colliding_and_incompatible_subscriptions_do_not_attach_nodes() {
        for (k, v) in [
            ("name", " existing "),
            ("url", "https://OLD.invalid:443/secret"),
            ("url", "http://example.invalid/private"),
            ("engine", "xray"),
        ] {
            let mut db = catalog();
            db["subscriptions"][SID][k] = v.into();
            let report = preview(&args(archive(db)), &base()).unwrap();
            assert_eq!(report["subscriptions"], 0);
            assert_eq!(report["nodes"], 0);
        }
    }
    #[test]
    fn verifies_files_and_references_before_import() {
        let ok = archive(catalog());
        for path in [
            "../etc/passwd",
            "user_sh/70-ru-blocked-panel.sh",
            "rules/untrusted.yaml",
        ] {
            let mut bad = ok.clone();
            bad["config_files"][path] = entry(b"data");
            assert!(check_files(&bad).is_err());
        }
        let mut bad = ok.clone();
        bad["version"] = 1.into();
        assert!(check_files(&bad).is_err());
        bad = ok.clone();
        bad["config_files"]
            .as_object_mut()
            .unwrap()
            .remove("srv.yaml");
        assert_eq!(check_files(&bad), Err(MISSING));
        for key in ["base64", "sha256"] {
            bad = ok.clone();
            bad["config_files"]["srv.yaml"][key] = "!".into();
            assert_eq!(check_files(&bad), Err(DAMAGED));
        }
        bad = ok.clone();
        bad["data"]["proxies"]["subscriptions"][SID]["url"] = "https://tampered.invalid/".into();
        assert!(check_files(&bad).is_err());
        bad = ok.clone();
        bad["config_files"]["default_config.yaml"] = entry(b"rules/ru-blocked-domain.txt");
        assert_eq!(check_files(&bad), Err(MISSING));
        bad = ok;
        bad["config_files"]["rules/geodata/sources.json"] =
            entry(br#"{"id":{"file":"missing.dat"}}"#);
        assert_eq!(check_files(&bad), Err(MISSING));
        let mut db = catalog();
        let reference = format!("{:x}.json", Sha256::digest(b"{}"));
        db["nodes"][3]["provider_scenario_ref"] = reference.clone().into();
        let mut copy = archive(db);
        assert_eq!(check_files(&copy), Err(MISSING));
        let path = format!("rules/profile-scenarios/{reference}");
        copy["config_files"][&path] = entry(b"wrong");
        assert_eq!(check_files(&copy), Err(DAMAGED));
        copy["config_files"][&path] = entry(b"{}");
        assert!(check_files(&copy).is_ok());
    }
}
