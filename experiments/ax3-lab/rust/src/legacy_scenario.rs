//! 0.7.3 scenario documents. Policies are always compiled against the selected
//! image, never against the target or GeoDAT references supplied by a caller.
use crate::scenario;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

type Checked<T> = Result<T, &'static str>;
const INVALID: &str = "Проверьте структуру JSON сценария 0.7.3";
const RULE: &str = "Проверьте поля и условия правила сценария";
const TOO_MANY: &str = "Допустимо не более 2047 условий маршрутизации";
const CHANGED: &str =
    "Для изменения исходных правил с дополнительными полями откройте «JSON 0.7.3»";
fn shape(v: &Value, required: &[&str], optional: &[&str]) -> Checked<()> {
    let obj = v.as_object().ok_or(INVALID)?;
    if required.iter().any(|k| !obj.contains_key(*k))
        || obj
            .keys()
            .any(|k| !required.contains(&k.as_str()) && !optional.contains(&k.as_str()))
    {
        return Err(INVALID);
    }
    Ok(())
}
fn text(v: &Value, max: usize) -> Checked<&str> {
    v.as_str()
        .filter(|s| {
            !s.trim().is_empty()
                && s.trim() == *s
                && s.chars().count() <= max
                && !s.chars().any(char::is_control)
        })
        .ok_or(INVALID)
}
fn target(v: &Value) -> Checked<&str> {
    let s = text(v, 512)?;
    if s.contains([',', '(', ')']) {
        return Err("Проверьте маршрут правила");
    }
    Ok(s)
}
fn flag(v: &Value) -> Checked<bool> {
    v.as_bool().ok_or(INVALID)
}
fn list(v: &Value) -> Checked<&[Value]> {
    v.as_array().map(Vec::as_slice).ok_or(INVALID)
}
fn optional<'a>(v: &'a Value, k: &str) -> Checked<&'a [Value]> {
    match v.get(k) {
        Some(a) => list(a),
        None => Ok(&[]),
    }
}
fn geo_default() -> Value {
    json!({"included":[],"excluded":[],"names":{},"sources":{},"route":null})
}
// Scenario-local aliases reference prepared sets, never arbitrary file paths or URLs.
fn geo_metadata(refs: &Value) -> Checked<Value> {
    let names = refs.as_object().ok_or(INVALID)?;
    if names.len() > 256 {
        return Err("В одном сценарии можно выбрать до 256 наборов");
    }
    let mut meta = geo_default();
    for (key, name) in names {
        if key.is_empty() || key.len() > 256 || key.chars().any(|c| c.is_control() || ",()/\\".contains(c)) {
            return Err("Проверьте название набора GeoDAT");
        }
        let title = name.as_str().ok_or(INVALID)?;
        if title.chars().count() > 100 || title.chars().any(char::is_control) {
            return Err("Проверьте подпись набора GeoDAT");
        }
        if !title.is_empty() {
            meta["names"][key] = name.clone();
        }
    }
    meta["included"] = json!(names.keys().collect::<Vec<_>>());
    Ok(meta)
}
fn geo_refs(meta: &Value) -> Checked<Value> {
    let mut refs = json!({});
    for key in list(&meta["included"])? {
        let key = text(key, 256)?;
        refs[key] = meta["names"].get(key).cloned().unwrap_or(json!(""));
    }
    let mut expected = geo_metadata(&refs)?;
    expected["included"] = meta["included"].clone();
    if expected != *meta || refs.as_object().unwrap().len()!=list(&meta["included"])?.len() {
        return Err("Укажите готовые наборы сценария. Маршрут загрузки и зеркала настраиваются в GeoDAT");
    }
    Ok(refs)
}
fn basic_dns(up: &Value) -> Value {
    if up.as_array().is_none_or(|a| a.is_empty()) {
        return json!([]);
    }
    json!([{"id":"default","name":"DNS","mode":"parallel","route":"DIRECT","zones":[],"addresses":up,"enabled":true,"fake_ip":null}])
}
fn render(tree: &Value, depth: u8, limit: &mut usize) -> Checked<String> {
    if depth > 12 || *limit == 0 {
        return Err("Допускается 12 уровней и 128 условий");
    }
    *limit -= 1;
    let kind = text(&tree["kind"], 30)?;
    if matches!(kind, "AND" | "OR" | "NOT") {
        shape(tree, &["kind", "children"], &[])?;
        let children = list(&tree["children"])?;
        if if kind == "NOT" {
            children.len() != 1
        } else {
            children.len() < 2
        } {
            return Err(RULE);
        }
        let mut clauses = Vec::new();
        for child in children {
            clauses.push(format!("({})", render(child, depth + 1, limit)?));
        }
        return Ok(format!("{kind},({})", clauses.join(",")));
    }
    shape(tree, &["kind", "value", "no_resolve"], &[])?;
    let payload = text(&tree["value"], 2048)?;
    if (payload.contains(',')
        && !matches!(
            kind,
            "DOMAIN-REGEX" | "PROCESS-NAME-REGEX" | "PROCESS-PATH-REGEX"
        ))
        || kind.contains(',')
    {
        return Err(RULE);
    }
    Ok(format!(
        "{kind},{payload}{}",
        if flag(&tree["no_resolve"])? {
            ",no-resolve"
        } else {
            ""
        }
    ))
}
fn expression(tree: &Value) -> Checked<String> {
    let raw = render(tree, 0, &mut 128)?;
    if scenario::parse(&raw)? != *tree {
        return Err(RULE);
    }
    Ok(raw)
}
fn line(expr: &str, t: &str) -> Checked<String> {
    if expr.len() > 32768
        || expr.starts_with("MATCH,")
        || expr == "MATCH"
        || expr.chars().any(char::is_control)
    {
        return Err(RULE);
    }
    if expr == "PROTOCOL,bittorrent" && !matches!(t, "DIRECT" | "TRANSIT") {
        return Err("Для BitTorrent выберите прямой выход или маршрут через роутер");
    }
    Ok(if let Some(e) = expr.strip_suffix(",no-resolve") {
        format!("{e},{t},no-resolve")
    } else {
        format!("{expr},{t}")
    })
}
fn manual(row: &Value, remaining: usize) -> Checked<Vec<String>> {
    shape(
        row,
        &["name"],
        &[
            "id",
            "conditions",
            "domains",
            "exact_domains",
            "keyword_domains",
            "regex_domains",
            "networks",
            "geo_sources",
            "enabled",
            "port_matches",
            "target",
            "dns_answer",
            "routeros_export",
        ],
    )?;
    text(&row["name"], 100)?;
    if let Some(mode) = row.get("dns_answer") {
        if !matches!(mode.as_str(), Some("auto" | "fake-ip" | "real-ip")) {
            return Err("Допустимые ответы DNS — auto, fake-ip и real-ip");
        }
        if mode != "auto" && (row["target"] == "PASS" || !optional(row, "port_matches")?.is_empty()) {
            return Err("Для PASS и правил с портами оставьте автоматический ответ DNS");
        }
    }
    let mut destinations = Vec::new();
    for (f, k) in [
        ("domains", "DOMAIN-SUFFIX"),
        ("exact_domains", "DOMAIN"),
        ("keyword_domains", "DOMAIN-KEYWORD"),
        ("regex_domains", "DOMAIN-REGEX"),
        ("networks", "IP-CIDR"),
    ] {
        for d in optional(row, f)? {
            let s = text(d, 1024)?;
            if k != "DOMAIN-REGEX" && s.contains(',') {
                return Err(RULE);
            }
            let value = if f == "networks" && !s.contains('/') {
                format!("{s}/{}", if s.contains(':') { 128 } else { 32 })
            } else {
                s.to_owned()
            };
            destinations.push(format!("{k},{value}"));
        }
    }
    for g in optional(row, "geo_sources")? {
        shape(g, &["id", "category"], &["file_based", "whole_file"])?;
        let key = text(&g["id"], 256)?;
        let cat = text(&g["category"], 253)?;
        if key.contains([',', '(', ')'])
            || cat.contains([',', '(', ')'])
            || g.get("whole_file").is_some_and(|v| v != (cat == "*"))
            || g.get("file_based").is_some_and(|v| !v.is_boolean())
        {
            return Err(RULE);
        }
        let id = key.strip_prefix("preset-source:").unwrap_or(key);
        let source=match (id,cat){
     ("meta:geosite"|"meta:geoip","*")=>return Err("Укажите категорию GeoDAT"),
     (_,"*")=>format!("RULE-SET,{id}"),
     ("ru-available-only-inside","ru-available-only-inside") if key.starts_with("preset-source:")=>format!("RULE-SET,{id}"),
     ("meta:geosite",_)=>format!("GEOSITE,{cat}"),
     ("meta:geoip",_)=>format!("GEOIP,{cat}"),
     _=>return Err("Для категории файла сначала подготовьте MRS в GeoDAT и укажите его как готовый набор"),
   };
        destinations.push(source)
    }
    let ports = optional(row, "port_matches")?;
    if !row["conditions"].is_null() {
        if !ports.is_empty() {
            return Err("Поместите условия портов внутрь дерева conditions");
        }
        destinations.push(expression(&row["conditions"])?);
    }
    if ports.is_empty() {
        if destinations.is_empty() {
            return Err("Добавьте хотя бы одно условие правила");
        }
        if destinations.len() > remaining {
            return Err(TOO_MANY);
        }
        return Ok(destinations);
    }
    if ports.len().saturating_mul(destinations.len().max(1)) > remaining {
        return Err(TOO_MANY);
    }
    let mut out = Vec::new();
    for p in ports {
        shape(p, &["protocol", "ports"], &[])?;
        let proto = text(&p["protocol"], 3)?;
        if !matches!(proto, "tcp" | "udp") {
            return Err("Укажите протокол tcp или udp");
        }
        let raw = text(&p["ports"], 256)?;
        if !raw
            .bytes()
            .all(|c| c.is_ascii_digit() || b"-,; ".contains(&c))
        {
            return Err("Укажите порты от 1 до 65535");
        }
        let spec = raw
            .split([',', ';', ' '])
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/");
        let port = format!("AND,((NETWORK,{proto}),(DST-PORT,{spec}))");
        if destinations.is_empty() {
            out.push(port)
        } else {
            for d in &destinations {
                out.push(format!("AND,(({port}),({d}))"));
            }
        }
    }
    Ok(out)
}

// The portable format records removed preset names, not array positions or
// user-visible titles. A custom copy may still reference the same provider.
fn preset_name(base: &str, rule: &Value) -> Option<&'static str> {
    let id = rule.get("id")?.as_str()?;
    let key = if let Some(preset) = id.strip_prefix("preset:") {
        preset.rsplit(':').next()?
    } else if id.starts_with("legacy:") {
        let key = rule.pointer("/geo_sources/0/id").and_then(Value::as_str)
            .or_else(|| rule["name"].as_str())?;
        key.strip_prefix("preset-source:").unwrap_or(key)
    } else {
        return None;
    };
    crate::library::preset_sets(base).iter()
        .find_map(|&(name, _)| (name == key).then_some(name))
}

fn removed_rules(profile: &Value) -> Checked<BTreeSet<String>> {
    let values = list(&profile["removed_rules"])?;
    if values.len() > 2047 {
        return Err(TOO_MANY);
    }
    let mut names = BTreeSet::new();
    for value in values {
        if !names.insert(text(value, 100)?.to_owned()) {
            return Err("Повторяется имя в removed_rules");
        }
    }
    Ok(names)
}

// The JSON editor may delete a row without updating removed_rules. As in 0.7.3,
// retain the preset identity even when the ordinary rule was renamed or moved.
fn record_removed(doc: &mut Value, original: &Value) -> Checked<()> {
    let mut names = removed_rules(&doc["profile"])?;
    let base = text(&doc["profile"]["base"], 32)?;
    let rows = list(&doc["rules"])?;
    let mut changed = false;
    for prior in list(&original["rules"])? {
        if let Some(name) = preset_name(base, prior) {
            if !rows.iter().any(|r| r["id"] == prior["id"] || preset_name(base, r) == Some(name)) {
                changed |= names.insert(name.to_owned());
            }
        }
    }
    if changed {
        doc["profile"]["removed_rules"] = json!(names);
    }
    Ok(())
}

// The source template is still displayed intact by the reset button. Only
// waive a provider dependency for a genuine deletion with no remaining use,
// including disabled, nested, and DNS rules. Never trust a client-supplied list.
pub(crate) fn preset_overrides(
    settings: &Value, base: &str,
) -> Checked<(BTreeSet<String>, BTreeSet<String>)> {
    let doc = &settings["legacy"]["document"];
    if doc["profile"]["base"] != base || crate::library::preset_sets(base).is_empty() {
        return Ok(Default::default());
    }
    let mut names = removed_rules(&doc["profile"])?;
    // A copy may still need the same file. It must not restore the deleted
    // preset's FakeIP answer, even when the copy is disabled.
    let mut skip_dns = names.clone();
    for rule in list(&doc["rules"])? {
        if let Some(name) = preset_name(base, rule) {
            if rule["enabled"] == false
                || rule.get("dns_answer").is_some_and(|mode| mode != "auto")
                || !optional(rule, "port_matches")?.is_empty()
                || !rule["conditions"].is_null()
            {
                skip_dns.insert(name.to_owned());
            }
        }
    }
    if names.is_empty() {
        return Ok((names, skip_dns));
    }
    let parsed = compile(doc, "DIRECT")?;
    for line in &parsed.all {
        for key in crate::scenario_geo::references(line.as_str().ok_or(RULE)?) {
            names.remove(key);
        }
    }
    for group in list(settings.get("dns_groups").unwrap_or(&parsed.groups))? {
        for zone in list(&group["zones"])? {
            for key in crate::scenario_geo::references(zone.as_str().ok_or(INVALID)?) {
                names.remove(key);
            }
        }
    }
    Ok((names, skip_dns))
}

/// Only positive destination terms have an independent meaning as routes.
/// Never flatten a conjunction, port, source or negated predicate.
#[derive(Default)]
pub(crate) struct ExportRule {
    pub addresses: Vec<String>,
    pub providers: Vec<String>,
}
impl ExportRule {
    fn add(&mut self, tree: &Value) -> Checked<()> {
        let v = tree["value"].as_str().unwrap_or("");
        match tree["kind"].as_str().ok_or(RULE)? {
            "OR" => {
                for child in list(&tree["children"])? {
                    self.add(child)?;
                }
            }
            "IP-CIDR" if !v.contains(':') => self.addresses.push(v.to_owned()),
            "RULE-SET" => self.providers.push(v.to_owned()),
            "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-WILDCARD" | "DOMAIN-REGEX" | "GEOSITE"
            | "IP-CIDR" | "IP-CIDR6" => (),
            _ => return Err("Для RouterOS нужны сети IPv4 без портов и дополнительных условий"),
        }
        Ok(())
    }
}

pub(crate) fn routeros_rules(settings: &Value) -> Checked<Vec<ExportRule>> {
    let doc = &settings["legacy"]["document"];
    if !doc["rules"].as_array().is_some_and(|rows| rows.iter().any(|r| r["enabled"] != false && r["routeros_export"] == true)) {
        return Ok(Vec::new());
    }
    // The fallback route is never part of a RouterOS export.
    Ok(compile(doc, "SELECTOR")?.exports)
}

struct Compiled {
    exports: Vec<ExportRule>,
    all: Vec<Value>,
    active: Vec<Value>,
    groups: Value,
    fake: Option<bool>,
    answers: Vec<Value>,
    disabled_answers: Vec<Value>,
}
// One editable service can emit several terminal rules, all with the same ID.
pub(crate) fn identity_terms(doc: &Value, rule: &Value) -> Checked<(String, usize)> {
    let expressions = if doc.get("profile").is_some() {
        manual(rule, 2047)?
    } else if rule.get("conditions").is_some() {
        vec![expression(&rule["conditions"])?]
    } else {
        vec![text(&rule["match"], 32768)?.to_owned()]
    };
    let width = if rule["enabled"] == false { 0 } else { expressions.len() };
    Ok((expressions.join("|"), width))
}

fn compile(doc: &Value, inherit: &str) -> Checked<Compiled> {
    let ordinary = doc.get("profile").is_some();
    let fallback;
    let groups;
    let fake;
    if ordinary {
        shape(doc, &["id", "profile", "revision", "rules"], &[])?;
        let p = &doc["profile"];
        shape(
            p,
            &[
                "base",
                "name",
                "dns",
                "fallback",
                "geodata",
                "removed_rules",
            ],
            &[],
        )?;
        if !matches!(
            p["base"].as_str(),
            Some("blocked" | "outside-ru" | "whitelist" | "all" | "custom")
        ) {
            return Err("Неизвестная основа сценария");
        }
        if !p["name"].is_null() {
            text(&p["name"], 100)?;
        }
        geo_refs(&p["geodata"])?;
        let removed = removed_rules(p)?;
        let base = text(&p["base"], 32)?;
        for rule in list(&doc["rules"])? {
            if preset_name(base, rule).is_some_and(|key| removed.contains(key)) {
                return Err("Правило одновременно находится в rules и removed_rules");
            }
        }
        fallback = if p["fallback"].is_null() {
            inherit
        } else {
            target(&p["fallback"])?
        };
        if p["dns"].is_null() {
            groups = json!([]);
            fake = None;
        } else {
            shape(&p["dns"], &["fake_ip", "groups"], &["ipv6"])?;
            if let Some(value) = p["dns"].get("ipv6") {
                flag(value)?;
            }
            fake = Some(flag(&p["dns"]["fake_ip"])?);
            groups = p["dns"]["groups"].clone();
        }
    } else {
        shape(
            doc,
            &[
                "id",
                "revision",
                "name",
                "fallback",
                "dns_groups",
                "fake_ip",
                "ipv6",
                "rules",
                "references",
            ],
            &[],
        )?;
        text(&doc["name"], 100)?;
        shape(&doc["references"], &["targets", "geodata"], &[])?;
        for v in list(&doc["references"]["targets"])?
            .iter()
            .chain(list(&doc["references"]["geodata"])?)
        {
            text(v, 512)?;
        }
        flag(&doc["ipv6"])?;
        fallback = target(&doc["fallback"])?;
        groups = doc["dns_groups"].clone();
        fake = Some(flag(&doc["fake_ip"])?)
    }
    text(&doc["id"], 512)?;
    text(&doc["revision"], 128)?;
    for g in list(&groups)? {
        shape(
            g,
            &[
                "id",
                "name",
                "mode",
                "addresses",
                "zones",
                "route",
                "enabled",
                "fake_ip",
            ],
            &[],
        )?;
    }
    let mut all = Vec::new();
    let mut active = Vec::new();
    let mut answers = Vec::new();
    let mut disabled_answers = Vec::new();
    let mut exports = Vec::new();
    let mut ids = BTreeSet::new();
    for rule in list(&doc["rules"])? {
        let enabled = if ordinary && rule.get("enabled").is_none() {
            true
        } else {
            flag(&rule["enabled"])?
        };
        let t = if ordinary && rule.get("target").is_none() {
            "SELECTOR"
        } else {
            target(&rule["target"])?
        };
        if let Some(id) = rule.get("id") {
            if !ids.insert(text(id, 160)?) {
                return Err("Повторяется идентификатор правила");
            }
        }
        if !ordinary {
            if let Some(name) = rule.get("name") {
                text(name, 100)?;
            }
        }
        let exprs = if ordinary {
            manual(rule, 2047 - all.len())?
        } else if rule.get("conditions").is_some() {
            shape(rule, &["target", "enabled", "conditions"], &["routeros_export", "name", "id"])?;
            vec![expression(&rule["conditions"])?]
        } else {
            shape(rule, &["target", "enabled", "match"], &["routeros_export", "name", "id"])?;
            vec![text(&rule["match"], 32768)?.to_string()]
        };
        if !rule["routeros_export"].is_null() && flag(&rule["routeros_export"])? {
            if matches!(t, "DIRECT" | "TRANSIT" | "PASS") {
                return Err("Через RouterOS экспортируют только VPN-маршруты и блокировки");
            }
            let mut export = ExportRule::default();
            for expr in &exprs {
                export.add(&scenario::parse(expr)?)?;
            }
            if export.addresses.is_empty() && export.providers.is_empty() {
                return Err("Для передачи в RouterOS добавьте сеть IPv4 или локальный набор сетей");
            }
            if enabled {
                exports.push(export);
            }
        }
        // A DNS answer may only be projected from unconditional destinations.
        // Keep port-qualified and compound conditions intact for the shared
        // validator. It rejects explicit answers where that is not possible.
        if ordinary && rule.get("dns_answer").is_some()
            && (rule["dns_answer"] != "auto"
                || (rule["conditions"].is_null() && optional(rule, "port_matches")?.is_empty()))
        {
            let mut tests = exprs.iter().map(|e| scenario::parse(e)).collect::<Checked<Vec<_>>>()?;
            let condition = if tests.len() == 1 {
                tests.pop().ok_or(RULE)?
            } else {
                json!({"kind":"OR","children":tests})
            };
            let answer = json!({"id":format!("scenario-{}", all.len()), "name":rule["name"],
                "enabled":true, "condition":condition, "target":t, "dns_answer":rule["dns_answer"]});
            if enabled {
                answers.push(answer);
            } else {
                disabled_answers.push(answer);
            }
        }
        for e in exprs {
            if all.len() >= 2047 {
                return Err(TOO_MANY);
            }
            let route = Value::String(line(&e, t)?);
            if enabled {
                active.push(route.clone())
            }
            all.push(route)
        }
    }
    let end = Value::String(format!("MATCH,{fallback}"));
    active.push(end.clone());
    all.push(end);
    Ok(Compiled {
        exports,
        all,
        active,
        groups,
        fake,
        answers,
        disabled_answers,
    })
}

fn final_target(rows: &[Value]) -> Checked<&str> {
    let s = rows
        .last()
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix("MATCH,"))
        .ok_or("Завершите список правил строкой MATCH")?;
    if s.is_empty() || s.contains(',') {
        return Err(RULE);
    }
    Ok(s)
}
fn exported_rule(raw: &Value, index: usize, ordinary: bool) -> Checked<Value> {
    let (expr, t, nr) = scenario::pieces(raw.as_str().ok_or(RULE)?)?;
    let test = if nr {
        format!("{expr},no-resolve")
    } else {
        expr.to_owned()
    };
    let tree = scenario::parse(&test);
    if ordinary {
        let mut rule = json!({"id":format!("legacy:{index}"),"name":format!("Правило {}",index+1),"target":t,"enabled":true,
       "domains":[],"exact_domains":[],"keyword_domains":[],"regex_domains":[],"networks":[],"geo_sources":[],"conditions":null,
       "port_matches":[],"dns_answer":"auto","routeros_export":null});
        if let Some(key) = expr.strip_prefix("RULE-SET,").filter(|_| !nr) {
            rule["geo_sources"] =
                json!([{"id":key,"category":"*","whole_file":true,"file_based":true}]);
        } else {
            rule["conditions"] = tree?
        }
        Ok(rule)
    } else {
        Ok(match tree {
            Ok(obj) if !expr.starts_with("RULE-SET,") => {
                json!({"conditions":obj,"target":t,"enabled":true})
            }
            _ => json!({"match":test,"target":t,"enabled":true}),
        })
    }
}

fn provider_alias(doc: &mut Value, item: &Value, export: bool) -> Checked<()> {
    let Some(profile) = item["profile"].as_str().filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    let route = format!("CHANNEL-{profile}");
    let (from, to) = if export {
        (route.as_str(), "PROFILE-POOL")
    } else {
        ("PROFILE-POOL", route.as_str())
    };
    fn update(value: &mut Value, from: &str, to: &str, export: bool) -> Checked<()> {
        if *value == from {
            *value = Value::String(to.to_owned())
        } else if !export && value.as_str().is_some_and(|s| s.starts_with("outbound:")) {
            return Err("Исходящий тег провайдера требует явного выбора доступного маршрута");
        }
        Ok(())
    }
    if let Some(t) = doc.get_mut("fallback") {
        update(t, from, to, export)?
    }
    for (k, name) in [("rules", "target"), ("dns_groups", "route")] {
        for r in doc
            .get_mut(k)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(t) = r.get_mut(name) {
                update(t, from, to, export)?
            }
        }
    }
    for t in doc
        .pointer_mut("/references/targets")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if *t == from {
            *t = to.into()
        }
    }
    Ok(())
}

pub(crate) fn exported(settings: &Value, preview: &Value, item: &Value) -> Checked<Value> {
    let base = item["kind"].as_str().unwrap_or_default();
    let ordinary = !base.is_empty();
    let rows = list(settings.get("routing").unwrap_or(&preview["source_rules"]))?;
    let fallback = if settings["fallback"] == "inherit" {
        final_target(rows)?
    } else {
        target(&settings["fallback"])?
    };
    let mut rules = Vec::new();
    for r in list(&settings["rules"])? {
        shape(r, &["type", "payload", "target"], &[])?;
        let t = target(&r["target"])?;
        let kind = text(&r["type"], 32)?;
        if !matches!(kind, "DOMAIN" | "DOMAIN-SUFFIX" | "IP-CIDR") {
            return Err(RULE);
        }
        let v = text(&r["payload"], 253)?;
        if v.contains(',') {
            return Err(RULE);
        }
        let raw = format!(
            "{kind},{v},{t}{}",
            if kind == "IP-CIDR" { ",no-resolve" } else { "" }
        );
        let mut row = exported_rule(&Value::String(raw), rules.len(), ordinary)?;
        if ordinary {
            row["id"] = Value::String(format!("extra:{}", rules.len()))
        }
        rules.push(row);
    }
    let mut groups = preview["dns_scope"].get("groups").filter(|g| g.is_array())
        .cloned().unwrap_or_else(|| basic_dns(&settings["upstreams"]));
    if let Some(rows) = groups.as_array_mut() {
        if settings["upstreams"].as_array().is_some_and(|v| !v.is_empty()) {
            if let Some(default) = rows.iter_mut().find(|r| r["zones"] == json!([])) {
                if default["addresses"] != settings["upstreams"] {
                    default["addresses"] = settings["upstreams"].clone();
                    default["route"] = "INHERIT".into();
                }
            } else {
                rows.extend(basic_dns(&settings["upstreams"]).as_array().into_iter().flatten().cloned());
            }
        }
    }
    if let Some(meta) = settings.get("legacy") {
        let prior = &meta["document"];
        if ordinary != prior.get("profile").is_some() {
            return Err(INVALID);
        }
        let compiled = compile(prior, final_target(list(&preview["source_rules"])?)?)?;
        if rows != compiled.active {
            return Err(CHANGED);
        }
        if compiled.groups != basic_dns(&meta["upstreams"]) && !settings["dns_groups"].is_array() {
            if settings["upstreams"] != meta["upstreams"] {
                return Err("Параметры групп DNS меняются в JSON");
            }
            groups = compiled.groups;
        }
        let old = list(&prior["rules"])?;
        if ordinary {
            let mut used: BTreeSet<_> = old
                .iter()
                .filter_map(|r| r["id"].as_str().map(str::to_owned))
                .collect();
            let mut n = 0;
            for r in &mut rules {
                while !used.insert(format!("extra:{n}")) {
                    n += 1;
                }
                r["id"] = format!("extra:{n}").into()
            }
        }
        rules.extend(old.iter().cloned());
    } else {
        for (i, r) in rows[..rows.len().checked_sub(1).ok_or(INVALID)?]
            .iter()
            .enumerate()
        {
            rules.push(exported_rule(r, i, ordinary)?)
        }
    }
    if let Some(custom) = settings.get("dns_groups") {
        groups = custom.clone();
    }
    let fake = match settings["mode"].as_str() {
        Some("fake-ip") => true,
        Some("redir-host") => false,
        _ => return Err(INVALID),
    };
    let name = &item["name"];
    let id = &item["id"];
    let mut doc = if ordinary {
        json!({"id":id,"profile":{"name":name,"fallback":fallback,"base":base,"dns":{"fake_ip":fake,"groups":groups},"geodata":geo_default(),"removed_rules":[]},"rules":rules})
    } else {
        let mut targets: BTreeSet<_> = list(&preview["targets"])?
            .iter()
            .filter_map(|v| v["value"].as_str())
            .collect();
        let mut geo = BTreeSet::new();
        for row in rows.iter().chain(list(&preview["source_rules"])?) {
            let (expr, t, _) = scenario::pieces(row.as_str().ok_or(RULE)?)?;
            targets.insert(t);
            if let Some(k) = expr.strip_prefix("RULE-SET,") {
                geo.insert(k);
            }
        }
        json!({"id":id,"name":name,"fallback":fallback,"ipv6":settings["ipv6"] == true,"fake_ip":fake,"dns_groups":groups,"rules":rules,
       "references":{"targets":targets,"geodata":geo}})
    };
    if ordinary {
        if settings["ipv6"] == true {
            doc["profile"]["dns"]["ipv6"] = true.into();
        }
        if let Some(profile) = settings.pointer("/legacy/document/profile") {
            doc["profile"]["removed_rules"] = profile["removed_rules"].clone();
        } else {
            let mut seen = BTreeSet::new();
            for rule in doc["rules"].as_array_mut().ok_or(INVALID)? {
                if let Some(name) = preset_name(base, rule) {
                    if seen.insert(name) {
                        rule["id"] = format!("preset:{name}").into();
                    }
                }
            }
        }
        if let Some(refs) = settings.get("geo_refs") {
            doc["profile"]["geodata"] = geo_metadata(refs)?;
        }
    } else {
        provider_alias(&mut doc, item, true)?;
    }
    doc["revision"] = format!("{:x}", Sha256::digest(doc.to_string())).into();
    Ok(doc)
}

/// An explicit import rebases a foreign document onto the destination. Names,
/// revision and references belong to the destination.
pub fn convert(args: &Value, preview: &Value, item: &Value) -> Checked<Value> {
    let settings = args.get("settings").unwrap_or(&preview["settings"]);
    let mut original = exported(settings, preview, item)?;
    // The 0.7.3 subscription format has no rule names or IDs. Keep this
    // editor metadata locally even when a target is changed via portable JSON.
    let mut local = Vec::new();
    if args["internal"] != true && original.get("profile").is_none() {
        for (i, rule) in original["rules"].as_array_mut().ok_or(INVALID)?.iter_mut().enumerate() {
            let obj = rule.as_object_mut().ok_or(INVALID)?;
            for key in ["name", "id"] {
                if let Some(value) = obj.remove(key) {
                    local.push((i, key, value));
                }
            }
        }
    }
    let Some(input) = args.get("document") else {
        // The form stores concrete targets. Only portable JSON uses the profile alias.
        if args["internal"] == true && original.get("profile").is_none() {
            provider_alias(&mut original, item, false)?;
        }
        return Ok(json!({"document":original}));
    };
    let mut doc = input.clone();
    let ordinary = original.get("profile").is_some();
    if !input.is_object() || ordinary != input.get("profile").is_some() {
        return Err("Выберите сценарий того же типа, обычный или из подписки");
    }
    if ordinary
        && (!input["profile"].is_object()
            || input["profile"]["base"] != original["profile"]["base"])
    {
        return Err("База сценария отличается. Откройте сценарий с подходящей основой");
    }
    if args["import"] == true {
        compile(input, final_target(list(&preview["source_rules"])?)?)?;
        for k in ["id", "revision", "references", "name"] {
            if let Some(v) = original.get(k) {
                doc[k] = v.clone()
            }
        }
        if ordinary {
            doc["profile"]["name"] = original["profile"]["name"].clone()
        }
    }
    if doc["revision"] != original["revision"]
        || doc["id"] != original["id"]
        || doc["references"] != original["references"]
    {
        return Err("ID, ревизия или справочник изменились. Для переноса используйте импорт");
    }
    if doc["name"] != original["name"] || doc["profile"]["name"] != original["profile"]["name"] {
        return Err(
            "Название меняется через список сценариев. Для профиля подписки создайте копию",
        );
    }
    if !ordinary {
        if args["import"] != true {
            for (i, key, value) in local {
                let old = &original["rules"][i];
                let Some(rule) = doc["rules"].get_mut(i) else { continue };
                if rule.get(key).is_none() && rule["conditions"] == old["conditions"]
                    && rule["match"] == old["match"] {
                    rule[key] = value;
                }
            }
        }
        provider_alias(&mut doc, item, false)?;
    } else if args["import"] != true {
        record_removed(&mut doc, &original)?;
    }
    let parsed = compile(&doc, final_target(list(&preview["source_rules"])?)?)?;
    if input == &original {
        return Ok(json!({"settings":settings}));
    }
    let ipv6 = if ordinary {
        doc["profile"]["dns"].get("ipv6").and_then(Value::as_bool).unwrap_or(false)
    } else {
        flag(&doc["ipv6"])?
    };
    let mut other = doc.clone();
    if ordinary {
        if let Some(dns) = other["profile"]["dns"].as_object_mut() {
            dns.remove("ipv6");
        }
        if let Some(dns) = original["profile"]["dns"].as_object_mut() {
            dns.remove("ipv6");
        }
    } else {
        provider_alias(&mut original, item, false)?;
        other["ipv6"] = original["ipv6"].clone();
    }
    // A DNS-only edit must not pin the entire provider rule list.
    if other == original {
        let mut updated = settings.clone();
        updated["ipv6"] = ipv6.into();
        return Ok(json!({"settings":updated}));
    }
    let mode = match parsed.fake {
        Some(true) => json!("fake-ip"),
        Some(false) => json!("redir-host"),
        None => settings["mode"].clone(),
    };
    let mut out = json!({"mode":mode,"upstreams":settings["upstreams"],"rules":[],"routing":parsed.active,"fallback":"inherit"});
    if let Some(keys) = crate::rule_ids::remap_document(settings, &original, &doc)? {
        out["rule_keys"] = keys;
    }
    if ipv6 || settings.get("ipv6").is_some() {
        out["ipv6"] = ipv6.into();
    }
    if ordinary {
        let refs = geo_refs(&doc["profile"]["geodata"])?;
        if refs != json!({}) {
            out["geo_refs"] = refs;
        }
    } else if let Some(refs) = settings.get("geo_refs") {
        out["geo_refs"] = refs.clone();
    }
    let dns_changed = if ordinary {
        input["profile"]["dns"]["groups"] != original["profile"]["dns"]["groups"]
    } else {
        input["dns_groups"] != original["dns_groups"]
    };
    if (dns_changed && preview["dns_scope"].is_object()) || settings["dns_groups"].is_array() {
        out["dns_groups"] = parsed.groups.clone();
    }
    if ordinary
        || settings.get("legacy").is_some()
        || doc["rules"].as_array().is_some_and(|rows| rows.iter().any(|r| r.get("conditions").is_some() || r.get("routeros_export").is_some()
            || r.get("name").is_some() || r.get("id").is_some()))
        || parsed.all != parsed.active
        || parsed.groups != basic_dns(&settings["upstreams"])
    {
        out["legacy"] = json!({"document":doc,"upstreams":settings["upstreams"]})
    }
    Ok(json!({"settings":out}))
}

/// Recheck saved metadata on every build, including restores. A disabled rule
/// must be valid too. Serial DNS listeners belong to the global network module.
pub fn apply(cfg: &mut Value, settings: &Value, choices: &Value) -> Checked<()> {
    let mut supplied = choices.clone();
    let options = supplied.as_array_mut().ok_or(INVALID)?;
    for item in cfg["proxy-groups"].as_array().into_iter().flatten() {
        if let Some(name) = item["name"].as_str().filter(|s| {
            matches!(*s, "TRANSIT" | "LOADBALANCE") || s.starts_with("CHANNEL-profile-")
        }) {
            if !options.iter().any(|a| a["value"] == name) {
                options.push(json!({"value":name}));
            }
        }
    }
    let choices = &supplied;
    let mut value = settings.clone();
    // Metadata belongs to the source editor, not to the Mihomo grammar.
    value.as_object_mut().ok_or(INVALID)?.remove("rule_keys");
    if let Some(refs) = value.as_object_mut().ok_or(INVALID)?.remove("geo_refs") {
        geo_metadata(&refs)?;
        for key in refs.as_object().ok_or(INVALID)?.keys() {
            if !cfg["rule-providers"][key].is_object() {
                return Err("Для сценария сначала подготовьте выбранный набор GeoDAT");
            }
        }
    }
    let meta = value.as_object_mut().ok_or(INVALID)?.remove("legacy");
    let explicit = value.as_object_mut().ok_or(INVALID)?.remove("dns_groups");
    let mut groups = None;
    let mut answers = Vec::new();
    if let Some(meta) = meta {
        shape(&meta, &["document", "upstreams"], &[])?;
        let source = scenario::body(cfg)?;
        let parsed = compile(&meta["document"], final_target(list(&source)?)?)?;
        if let Some(rows) = value.get("routing") {
            if list(rows)? != parsed.active {
                return Err(CHANGED);
            }
        }
        if parsed.active != parsed.all {
            let mut test = cfg.clone();
            scenario::apply(&mut test, &json!({"routing":parsed.all}), choices)?;
        }
        if !parsed.disabled_answers.is_empty() {
            crate::network::scenario_answers(parsed.disabled_answers, &mut cfg.clone())?;
        }
        answers = parsed.answers;
        value["routing"] = parsed.active.into();
        if explicit.is_none() && parsed.groups != basic_dns(&meta["upstreams"])
            && parsed.groups != crate::network::dns_scope(cfg, choices)["groups"] {
            if value["upstreams"] != meta["upstreams"] {
                return Err("Параметры групп DNS меняются в JSON");
            }
            if parsed.groups != json!([]) {
                groups = Some(parsed.groups)
            } else if meta["document"]["profile"]["dns"].is_object()
                || meta["document"]["dns_groups"].is_array()
            {
                return Err("Оставьте хотя бы одну группу DNS");
            }
        }
    }
    // Older scenarios can still have the short "extra rules" list. Keep
    // their answers ahead of the scenario body just like the routing rows.
    let mut extra_answers = Vec::new();
    for (i, row) in value["rules"].as_array_mut().into_iter().flatten().enumerate() {
        let Some(answer) = row.as_object_mut().and_then(|o| o.remove("dns_answer")) else { continue };
        if !matches!(row["type"].as_str(), Some("DOMAIN" | "DOMAIN-SUFFIX"))
            || !matches!(answer.as_str(), Some("fake-ip" | "real-ip" | "auto")) {
            return Err(RULE);
        }
        extra_answers.push(json!({"id":format!("extra-{i}"),"name":"extra","enabled":true,
            "condition":{"kind":row["type"],"value":row["payload"]},
            "target":row["target"],"dns_answer":answer}));
    }
    extra_answers.append(&mut answers);
    let plain = scenario::apply(cfg, &value, choices)?;
    crate::settings::apply(cfg, &plain, choices)?;
    if let Some(rows) = explicit {
        crate::network::remove_inherited(cfg, choices)?;
        groups = Some(rows);
    }
    if let Some(groups) = groups {
        crate::network::scenario_groups(&groups, cfg, choices)?;
    }
    crate::network::scenario_answers(extra_answers, cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Value, Value, Value) {
        let cfg = json!({"dns":{"enhanced-mode":"redir-host","nameserver":["1.1.1.1"]},"rules":["IP-CIDR,127.0.0.0/8,DIRECT,no-resolve","DOMAIN,original.net,DIRECT","IP-CIDR,9.9.9.0/24,REJECT,no-resolve","MATCH,SELECTOR"],"rule-providers":{"registered":{"behavior":"domain"}}});
        let view = json!({"source_rules":scenario::body(&cfg).unwrap(),"settings":crate::settings::defaults(&cfg).unwrap(),"targets":[{"value":"DIRECT"},{"value":"SELECTOR"},{"value":"REJECT"}]});
        let row = json!({"id":"0123456789abcdef","name":"Тестовый сценарий"});
        (cfg, view, row)
    }
    #[test]
    fn scenario_file_excludes_connection_data_and_rebinds_the_identity(){
        let (mut cfg,mut view,mut item)=fixture();
        item["kind"]="custom".into();
        view["nodes"]=json!([{"password":"must-not-export","private-key":"key-must-stay-local"}]);
        view["subs"]=json!([{"url":"https://example.test/secret-url"}]);
        let doc=exported(&view["settings"],&view,&item).unwrap();
        let text=doc.to_string();
        assert!(!text.contains("must-not-export")&&!text.contains("secret-url")&&!text.contains("key-must-stay-local"));
        let dest=json!({"id":"1111111111111111","name":"Imported","kind":"custom"});
        let mut input=json!({"document":doc,"import":true});
        input["document"]["profile"]["dns"]["fake_ip"]=true.into();
        let out=convert(&input,&view,&dest).unwrap();
        assert_eq!(out["settings"]["legacy"]["document"]["id"],dest["id"]);
        assert_eq!(out["settings"]["legacy"]["document"]["profile"]["name"],dest["name"]);
        apply(&mut cfg,&out["settings"],&view["targets"]).unwrap();
        assert_eq!(cfg["dns"]["enhanced-mode"],"fake-ip");
        input["document"]["proxies"]=json!([]);
        assert!(convert(&input,&view,&dest).is_err());
    }
    fn open(view: &Value, row: &Value) -> Value {
        convert(&json!({}), view, row).unwrap()["document"].clone()
    }
    fn import(doc: &Value, v: &Value, r: &Value, cfg: &mut Value) -> Checked<Value> {
        let out = convert(&json!({"document":doc}), v, r)?;
        apply(cfg, &out["settings"], &v["targets"])?;
        Ok(out["settings"].clone())
    }
    #[test]
    fn ipv6_roundtrip_is_independent_of_rules() {
        for ordinary in [false, true] {
            let (mut cfg, mut preview, mut item) = fixture();
            if ordinary {
                item["kind"] = "all".into();
            }
            let mut doc = open(&preview, &item);
            if ordinary {
                doc["profile"]["dns"]["ipv6"] = true.into();
            } else {
                doc["ipv6"] = true.into();
            }
            let data = import(&doc, &preview, &item, &mut cfg).unwrap();
            assert!(data.get("routing").is_none());
            assert_eq!(cfg["dns"]["ipv6"], true);
            assert_eq!(cfg["ipv6"], true);
            preview["settings"] = data;
            let doc = open(&preview, &item);
            assert_eq!(if ordinary { &doc["profile"]["dns"]["ipv6"] } else { &doc["ipv6"] }, true);
        }
    }

    #[test]
    fn removed_presets_follow_identity_and_never_waive_a_live_dependency() {
        let (mut original, mut preview, mut item) = fixture();
        item["kind"] = "blocked".into();
        for &(name, behavior) in crate::library::preset_sets("blocked") {
            original["rule-providers"][name] = json!({"behavior":behavior});
        }
        let library = json!({});
        let mut catalog = json!({"scenarios":[item]});
        let key = item["id"].as_str().unwrap();
        crate::library::apply(&library, key, &mut original, &mut catalog).unwrap();
        preview["source_rules"] = scenario::body(&original).unwrap();
        preview["settings"] = crate::settings::defaults(&original).unwrap();
        let mut doc = open(&preview, &item);
        assert_eq!(doc["rules"][0]["id"], "preset:blocked-from-ru");
        doc["profile"]["removed_rules"] = json!(["blocked-from-ru"]);
        assert!(convert(&json!({"document":doc}), &preview, &item).is_err());
        doc["profile"]["removed_rules"] = json!([]);
        doc["rules"].as_array_mut().unwrap().remove(0);
        let saved = import(&doc, &preview, &item, &mut original.clone()).unwrap();
        preview["settings"] = saved.clone();
        let mut back = open(&preview, &item);
        assert_eq!(back["profile"]["removed_rules"], json!(["blocked-from-ru"]));
        let mut cfg = original.clone();
        cfg["rule-providers"].as_object_mut().unwrap().remove("blocked-from-ru");
        crate::library::render(&library, key, &mut cfg, &mut catalog, false, Some(&saved)).unwrap();
        assert_eq!(scenario::body(&cfg).unwrap(), preview["source_rules"]);
        apply(&mut cfg, &saved, &preview["targets"]).unwrap();
        assert!(!cfg["rules"].to_string().contains("blocked-from-ru"));
        assert!(!cfg["dns"]["fake-ip-filter"].to_string().contains("blocked-from-ru"));
        assert!(cfg["dns"]["fake-ip-filter"].to_string().contains("blocked-for-ru"));
        assert!(crate::library::apply(&library, key, &mut cfg, &mut catalog).is_err());

        // A disabled, nested reference still requires the source on activation.
        back["rules"].as_array_mut().unwrap().push(json!({
            "name":"Дополнение","enabled":false,
            "conditions":scenario::parse("NOT,((RULE-SET,blocked-from-ru))").unwrap()
        }));
        let with_reference = convert(&json!({"document":back}), &preview, &item).unwrap();
        assert!(crate::library::render(&library, key, &mut cfg, &mut catalog, false,
            Some(&with_reference["settings"])).is_err());
        let mut complete = original.clone();
        crate::library::render(&library, key, &mut complete, &mut catalog, false,
            Some(&with_reference["settings"])).unwrap();
        apply(&mut complete, &with_reference["settings"], &preview["targets"]).unwrap();
        assert!(!complete["dns"]["fake-ip-filter"].to_string().contains("blocked-from-ru"));
        for invalid in [json!("bad"), json!([false]), json!([""]), json!(["a","a"])] {
            let mut bad = back.clone();
            bad["profile"]["removed_rules"] = invalid;
            assert!(convert(&json!({"document":bad}), &preview, &item).is_err());
        }
    }

    #[test]
    fn extra_domain_can_request_fake_ip_without_rewriting_existing_rows() {
        let (mut cfg, v, _) = fixture();
        let mut settings = v["settings"].clone();
        settings["mode"] = "fake-ip".into();
        settings["rules"] = json!([
            {"type":"DOMAIN-SUFFIX","payload":"new.example","target":"SELECTOR","dns_answer":"fake-ip"},
            {"type":"DOMAIN","payload":"old.example","target":"SELECTOR"}
        ]);
        apply(&mut cfg,&settings,&v["targets"]).unwrap();
        let filters = cfg["dns"]["fake-ip-filter"].as_array().unwrap();
        assert!(filters.iter().any(|f| f=="DOMAIN-SUFFIX,new.example,fake-ip"));
        assert!(!filters.iter().any(|f| f=="DOMAIN,old.example,fake-ip"));
        settings["rules"][0]["type"]="IP-CIDR".into();
        settings["rules"][0]["payload"]="1.1.1.1/32".into();
        assert!(apply(&mut cfg,&settings,&v["targets"]).is_err());
    }

    #[test]
    fn scenario_rule_answers_keep_dns_groups_local_guards_and_order() {
        let (mut cfg, mut preview, mut item) = fixture();
        item["kind"] = "custom".into();
        let mut doc = open(&preview, &item);
        doc["profile"]["dns"]["groups"].as_array_mut().unwrap().push(json!({
            "id":"zone","name":"Зона","enabled":true,"route":"DIRECT","mode":"parallel",
            "addresses":["9.9.9.9"],"zones":["full:zone.example"],"fake_ip":false
        }));
        doc["rules"] = json!([
            {"name":"Fake","domains":["one.example"],"dns_answer":"fake-ip"},
            {"name":"Real","conditions":scenario::parse("DOMAIN,two.example").unwrap(),"dns_answer":"real-ip"},
            {"name":"Отключено","enabled":false,"domains":["off.example"],"dns_answer":"fake-ip"},
            {"name":"Блокировка","target":"REJECT","domains":["blocked.example"],"dns_answer":"fake-ip"}
        ]);
        let original = cfg.clone();
        let saved = import(&doc, &preview, &item, &mut cfg).unwrap();
        assert_eq!(cfg["dns"]["enhanced-mode"], "fake-ip");
        let filters = cfg["dns"]["fake-ip-filter"].as_array().unwrap();
        assert_eq!(filters[0], "DOMAIN-SUFFIX,lan,real-ip");
        assert_eq!(filters[3], "DOMAIN-SUFFIX,one.example,fake-ip");
        assert_eq!(filters[4], "DOMAIN,two.example,real-ip");
        assert_eq!(filters[5], "DOMAIN-SUFFIX,blocked.example,real-ip");
        assert!(!filters.iter().any(|v| v.to_string().contains("off.example")));
        assert!(cfg["dns"]["nameserver-policy"]["zone.example"].is_array());
        assert_eq!(filters.last(), Some(&json!("MATCH,real-ip")));
        preview["settings"] = saved;
        let mut back = open(&preview, &item);
        assert_eq!(back["rules"], doc["rules"]);
        for disabled in [true, false] {
            back["rules"][0] = json!({"name":"IP","dns_answer":"fake-ip",
                "enabled":!disabled,"networks":["9.9.9.0/24"]});
            assert!(import(&back, &preview, &item, &mut original.clone()).is_err());
        }
        for bad in ["else", "fake-ip"] {
            back["rules"][0] = json!({"name":"Порты","domains":["site.example"],
                "dns_answer":bad,"port_matches":[{"protocol":"tcp","ports":"443"}]});
            assert!(convert(&json!({"document":back}), &preview, &item).is_err());
        }
    }

    #[test]
    fn scenario_aliases_are_local_and_require_prepared_sets() {
        let refs = json!({"telegram-ip":"Сети Telegram","blocked-for-ru":""});
        assert_eq!(geo_refs(&geo_metadata(&refs).unwrap()).unwrap(), refs);
        assert!(geo_metadata(&json!({"../secret":""})).is_err());
        assert!(geo_metadata(&json!({"missing":12})).is_err());
        assert!(apply(&mut json!({}), &json!({"geo_refs":refs}), &json!([])).is_err());
    }
    #[test]
    fn scenario_dns_is_independent_and_redacts_private_rows() {
        let (mut original, mut preview, mut item) = fixture();
        item["profile"] = json!("profile-choice");
        original["proxy-groups"] = json!([{"name":"CHANNEL-profile-choice"}]);
        original["dns"]["nameserver-policy"] = json!({
            "+.sample.org":["https://1.1.1.1/dns-query#CHANNEL-profile-choice"],
            "full.org":["https://1.1.1.1/dns-query#CHANNEL-profile-choice"],
            "+.office.org":[format!("udp://{}:53", crate::veth::current().gateway)],
            "hidden.org":["https://dns.google/secret?key=private"]
        });
        preview["dns_scope"] = crate::network::dns_scope(&original, &preview["targets"]);
        let safe = &preview["dns_scope"];
        assert_eq!(safe["retained"], 2);
        assert_eq!(safe["groups"].as_array().unwrap().len(), 2);
        assert!(!safe.to_string().contains("private"));
        assert!(!safe.to_string().contains(&crate::veth::current().gateway));
        let doc = open(&preview, &item);
        assert_eq!(doc["dns_groups"][0]["route"], "PROFILE-POOL");
        assert_eq!(doc["dns_groups"][0]["zones"], json!(["+.sample.org","full:full.org"]));
        let unchanged = import(&doc, &preview, &item, &mut original.clone()).unwrap();
        assert_eq!(unchanged, preview["settings"]);

        let mut updated = original.clone();
        let mut settings = preview["settings"].clone();
        settings["dns_groups"] = safe["groups"].clone();
        settings["dns_groups"][0]["zones"] = json!(["full:changed.org"]);
        settings["dns_groups"][1]["addresses"] = json!(["9.9.9.9"]);
        apply(&mut updated, &settings, &preview["targets"]).unwrap();
        let policy = &updated["dns"]["nameserver-policy"];
        assert!(policy.get("+.sample.org").is_none());
        assert_eq!(policy["changed.org"], json!(["https://1.1.1.1/dns-query#CHANNEL-profile-choice"]));
        assert_eq!(policy["+.office.org"], original["dns"]["nameserver-policy"]["+.office.org"]);
        assert_eq!(policy["hidden.org"], original["dns"]["nameserver-policy"]["hidden.org"]);
        assert_eq!(updated["dns"]["nameserver"], json!(["9.9.9.9"]));
        assert_eq!(updated["rules"], original["rules"]);

        preview["settings"] = settings;
        let mut doc = open(&preview, &item);
        assert_eq!(doc["dns_groups"][1]["addresses"], json!(["9.9.9.9"]));
        doc["dns_groups"][0]["enabled"] = false.into();
        let saved = import(&doc, &preview, &item, &mut original).unwrap();
        assert_eq!(saved["dns_groups"][0]["enabled"], false);
        assert!(original["dns"]["nameserver-policy"].get("+.sample.org").is_none());
    }
    #[test]
    fn provider_editor_keeps_transit_and_dns_flags_across_reorder_and_disable() {
        let (mut cfg, mut preview, mut item) = fixture();
        item["profile"] = "profile-choice".into();
        cfg["rules"] = json!([
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
            "PROTOCOL,bittorrent,TRANSIT",
            "AND,((NETWORK,udp),(DST-PORT,443)),REJECT",
            "RULE-SET,registered,CHANNEL-profile-choice,no-resolve",
            "MATCH,CHANNEL-profile-choice"
        ]);
        preview["source_rules"] = scenario::body(&cfg).unwrap();
        let original = cfg.clone();
        let mut doc = open(&preview, &item);
        assert_eq!(doc["fallback"], "PROFILE-POOL");
        assert_eq!(doc["rules"][0]["target"], "TRANSIT");
        assert_eq!(doc["rules"][2]["match"], "RULE-SET,registered,no-resolve");
        doc["rules"][1]["enabled"] = false.into();
        doc["rules"].as_array_mut().unwrap().swap(0, 2);
        let params = import(&doc, &preview, &item, &mut cfg).unwrap();
        assert_eq!(cfg["rules"], json!([
            original["rules"][0], original["rules"][3], original["rules"][1], original["rules"][4]
        ]));
        preview["settings"] = params;
        let mut reopened = open(&preview, &item);
        assert_eq!(reopened["rules"], doc["rules"]);
        reopened["rules"][1]["enabled"] = true.into();
        reopened["rules"][1]["conditions"] = scenario::parse(
            "OR,((IP-CIDR,192.0.2.0/24,no-resolve),(IP-CIDR,2001:db8::/32,no-resolve))"
        ).unwrap();
        let mut next = original;
        import(&reopened, &preview, &item, &mut next).unwrap();
        assert_eq!(next["rules"][2], "OR,((IP-CIDR,192.0.2.0/24,no-resolve),(IP-CIDR,2001:db8::/32,no-resolve)),REJECT");
        assert_eq!(next["rules"][4], "MATCH,CHANNEL-profile-choice");
    }

    #[test]
    fn cloned_subscription_rule_names_are_local_to_the_editor() {
        let (mut cfg, mut view, row) = fixture();
        let mut doc = open(&view, &row);
        let mut copy = doc["rules"][0].clone();
        copy["name"] = "Копия кино".into();
        copy["id"] = "clone-1".into();
        copy["enabled"] = false.into();
        doc["rules"].as_array_mut().unwrap().push(copy.clone());
        let next = import(&doc, &view, &row, &mut cfg).unwrap();
        view["settings"] = next;
        let mut plain = open(&view, &row);
        assert!(plain["rules"][2].get("name").is_none());
        assert!(plain["rules"][2].get("id").is_none());
        let rich = convert(&json!({"internal":true}), &view, &row).unwrap();
        assert_eq!(rich["document"]["rules"][2], copy);
        plain["rules"][2]["target"] = "REJECT".into();
        let saved = import(&plain, &view, &row, &mut cfg).unwrap();
        assert_eq!(saved["legacy"]["document"]["rules"][2]["name"], "Копия кино");
        assert_eq!(saved["legacy"]["document"]["rules"][2]["id"], "clone-1");
        doc["rules"][0]["id"] = "clone-1".into();
        assert!(compile(&doc, "SELECTOR").is_err());
    }

    #[test]
    fn subscription_roundtrip_includes_disabled_rules_dns_and_logical_tree() {
        let (mut cfg, mut v, r) = fixture();
        let mut doc = open(&v, &r);
        assert_eq!(doc["rules"][1]["conditions"]["no_resolve"], true);
        let initial = cfg.clone();
        assert_eq!(import(&doc, &v, &r, &mut cfg).unwrap(), v["settings"]);
        assert_eq!(cfg, initial);
        doc["rules"][0]["enabled"] = false.into();
        doc["rules"][1]["conditions"] =
            scenario::parse("AND,((NETWORK,tcp),(NOT,((DST-PORT,443))))").unwrap();
        doc["dns_groups"][0]["addresses"] = json!(["udp://9.9.9.9"]);
        doc["dns_groups"][0]["zones"] = json!(["full:example.net"]);
        doc["fake_ip"] = true.into();
        let saved = import(&doc, &v, &r, &mut cfg).unwrap();
        assert_eq!(
            cfg["dns"]["nameserver-policy"]["example.net"],
            json!(["udp://9.9.9.9:53#DIRECT"])
        );
        assert_eq!(cfg["dns"]["enhanced-mode"], "fake-ip");
        assert_eq!(
            cfg["rules"],
            json!([
                "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
                "AND,((NETWORK,tcp),(NOT,((DST-PORT,443)))),REJECT",
                "MATCH,SELECTOR"
            ])
        );
        v["settings"] = saved;
        let back = open(&v, &r);
        assert_eq!(doc["rules"], back["rules"]);
        assert_eq!(doc["dns_groups"], back["dns_groups"]);
    }
    #[test]
    fn scenario_exports_roundtrip_manual_and_subscription_rules() {
        for ordinary in [true, false] {
            let (mut cfg, mut preview, mut item) = fixture();
            if ordinary {
                item["kind"] = "custom".into();
            }
            let mut doc = open(&preview, &item);
            doc["rules"][1]["routeros_export"] = true.into();
            let saved = import(&doc, &preview, &item, &mut cfg).unwrap();
            let rules = routeros_rules(&saved).unwrap();
            assert_eq!(rules.len(), 1);
            assert_eq!(rules[0].addresses, ["9.9.9.0/24"]);
            assert_eq!(cfg["rules"][0], "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve");
            preview["settings"] = saved;
            let mut back = open(&preview, &item);
            assert_eq!(back["rules"][1]["routeros_export"], true);
            back["rules"][1]["enabled"] = false.into();
            let disabled = import(&back, &preview, &item, &mut cfg).unwrap();
            assert!(routeros_rules(&disabled).unwrap().is_empty());
        }
    }

    #[test]
    fn scenario_exports_never_broaden_qualified_conditions() {
        let (cfg, view, item) = fixture();
        let mut doc = open(&view, &item);
        for expr in [
            "AND,((IP-CIDR,9.9.9.9/32),(DST-PORT,443))",
            "NOT,((IP-CIDR,9.9.9.9/32))",
            "SRC-IP-CIDR,9.9.9.9/32",
            "IP-CIDR,2001:db8::1/128",
            "DOMAIN,example.org",
        ] {
            doc["rules"][1] = json!({"match":expr,"enabled":true,"target":"REJECT","routeros_export":true});
            assert!(import(&doc, &view, &item, &mut cfg.clone()).is_err());
        }
        for target in ["DIRECT", "TRANSIT", "PASS"] {
            doc["rules"][1] = json!({"match":"IP-CIDR,9.9.9.9/32","enabled":true,"target":target,"routeros_export":true});
            assert!(import(&doc, &view, &item, &mut cfg.clone()).is_err());
        }
    }

    #[test]
    fn manual_host_is_never_an_ipv6_subnet() {
        let r = json!({"name":"host","networks":["2001:db8::1","8.8.8.8"]});
        assert_eq!(manual(&r, 2).unwrap(), vec!["IP-CIDR,2001:db8::1/128", "IP-CIDR,8.8.8.8/32"]);
    }
    #[test]
    fn manual_conditions_ports_and_named_mrs() {
        let (mut cfg, mut v, mut row) = fixture();
        row["kind"] = "custom".into();
        let mut doc = open(&v, &row);
        doc["rules"] = json!([{"name":"TCP","domains":["example.com","sub.example.net"],"target":"DIRECT","port_matches":[{"protocol":"tcp","ports":"443,8443"}]},
      {"name":"MRS","geo_sources":[{"id":"registered","category":"*","whole_file":true}],"target":"REJECT"},
      {"name":"IP","networks":["8.8.8.8"],"target":"SELECTOR"}]);
        doc["profile"]["fallback"] = "DIRECT".into();
        let saved = import(&doc, &v, &row, &mut cfg).unwrap();
        assert_eq!(scenario::body(&cfg).unwrap(),json!(["AND,((AND,((NETWORK,tcp),(DST-PORT,443/8443))),(DOMAIN-SUFFIX,example.com)),DIRECT","AND,((AND,((NETWORK,tcp),(DST-PORT,443/8443))),(DOMAIN-SUFFIX,sub.example.net)),DIRECT","RULE-SET,registered,REJECT","IP-CIDR,8.8.8.8/32,SELECTOR","MATCH,DIRECT"]));
        v["settings"] = saved;
        let back = open(&v, &row);
        assert_eq!(doc["rules"], back["rules"]);
        v["settings"]["routing"][0] = "DOMAIN,lost.net,REJECT".into();
        assert_eq!(
            apply(&mut cfg, &v["settings"], &v["targets"]).unwrap_err(),
            CHANGED
        );
    }
    #[test]
    fn rejects_unsupported_disabled_foreign_and_malformed_conditions() {
        let (cfg, v, row) = fixture();
        let doc = open(&v, &row);
        for (path, bad) in [
            ("/ipv6", json!("true")),
            ("/revision", json!("old")),
            ("/id", json!("other")),
            ("/rules/0/conditions/kind", json!("SILENTLY-SKIP")),
            ("/rules/0/target", json!("OTHER")),
            ("/rules/1/conditions/value", json!("1.2.3.400/24")),
            ("/dns_groups/0/route", json!("UNKNOWN")),
            (
                "/dns_groups/0/addresses",
                json!(["https://host.test/path?secret=hidden"]),
            ),
            ("/dns_groups/0/addresses", json!([crate::veth::current().gateway])),
            ("/dns_groups/0/fake_ip", json!("no")),
            ("/dns_groups/0/enabled", json!(false)),
            ("/dns_groups", json!([])),
        ] {
            let mut changed = doc.clone();
            changed["rules"][0]["enabled"] = false.into();
            *changed.pointer_mut(path).unwrap() = bad;
            assert!(
                import(&changed, &v, &row, &mut cfg.clone()).is_err(),
                "accepted {path}"
            );
        }
        for bad in [
            json!({"match":"DOMAIN,bad.test","conditions":{},"target":"REJECT","enabled":true}),
            json!({"match":"MATCH","target":"DIRECT","enabled":false}),
            json!({"match":"DST-PORT,70000","target":"DIRECT","enabled":false}),
        ] {
            let mut changed = doc.clone();
            changed["rules"][0] = bad;
            assert!(import(&changed, &v, &row, &mut cfg.clone()).is_err())
        }
    }
    #[test]
    fn explicit_import_preserves_destination_identity() {
        let (mut cfg, v, mut row) = fixture();
        row["kind"] = "blocked".into();
        let mut doc = open(&v, &row);
        doc["profile"]["name"] = "Другая панель".into();
        doc["id"] = "blocked".into();
        doc["revision"] = "original".into();
        doc["rules"][0]["target"] = "REJECT".into();
        assert!(import(&doc, &v, &row, &mut cfg).is_err());
        let saved = convert(&json!({"import":true,"document":doc}), &v, &row).unwrap();
        apply(&mut cfg, &saved["settings"], &v["targets"]).unwrap();
        assert_eq!(saved["settings"]["legacy"]["document"]["id"], row["id"]);
        assert_eq!(
            saved["settings"]["legacy"]["document"]["profile"]["name"],
            row["name"]
        );
        assert_eq!(cfg["rules"][1], "DOMAIN,original.net,REJECT");
        for key in ["routeros_export", "dns_answer", "unknown"] {
            doc["rules"][0][key] = true.into();
            assert!(convert(&json!({"import":true,"document":doc}), &v, &row).is_err());
            doc["rules"][0].as_object_mut().unwrap().remove(key);
        }
    }

    #[test]
    fn profile_pool_binds_to_the_present_channel() {
        let (mut cfg, mut v, mut row) = fixture();
        row["profile"] = "profile-demo".into();
        cfg["proxy-groups"] = json!([{"name":"CHANNEL-profile-demo"}]);
        cfg["rules"][3] = "MATCH,CHANNEL-profile-demo".into();
        v["source_rules"] = scenario::body(&cfg).unwrap();
        let mut doc = open(&v, &row);
        assert_eq!(doc["fallback"], "PROFILE-POOL");
        let skeleton = convert(&json!({"internal":true}), &v, &row).unwrap();
        assert_eq!(skeleton["document"]["fallback"], "CHANNEL-profile-demo");
        doc["rules"][0]["target"] = "PROFILE-POOL".into();
        doc["dns_groups"][0]["route"] = "PROFILE-POOL".into();
        doc["rules"][1]["enabled"] = false.into();
        let saved = import(&doc, &v, &row, &mut cfg).unwrap();
        assert_eq!(
            cfg["dns"]["nameserver"],
            json!(["udp://1.1.1.1:53#CHANNEL-profile-demo"])
        );
        assert_eq!(cfg["rules"][1], "DOMAIN,original.net,CHANNEL-profile-demo");
        v["settings"] = saved;
        let mut next = open(&v, &row);
        assert_eq!(doc["rules"], next["rules"]);
        next["rules"][1]["enabled"] = true.into();
        let updated = import(&next, &v, &row, &mut cfg).unwrap();
        assert!(updated["legacy"].is_object());
        next["rules"][1]["target"] = "outbound:unmapped".into();
        assert!(import(&next, &v, &row, &mut cfg).is_err());
    }
}
