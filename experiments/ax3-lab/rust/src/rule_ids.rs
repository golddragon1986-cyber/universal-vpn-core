//! Stable logical rule identities. Only opaque IDs enter the core. The editor
//! catalogue stays in the panel, including disabled and expanded rules.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

type Checked<T> = Result<T, &'static str>;
const BAD: &str = "Идентификаторы правил не соответствуют сценарию";
const IDS: &str = "uvpnc-rule-ids";

// Original 0.93b strictly decodes scenario settings. Store new editor metadata
// alongside them in the same atomic active.json, so the rollback panel can boot.
const EDITOR_KEYS: &str = "uvpnc_editor_keys";
const SOURCES: [(&str, &str, bool); 2] = [
    ("overrides", "/overrides", false),
    ("library", "/modules/library/entries", true),
];

pub(crate) fn has_keys(state: &Value) -> bool {
    SOURCES.iter().any(|&(_, path, library)| {
        state
            .pointer(path)
            .and_then(Value::as_object)
            .is_some_and(|rows| {
                rows.values().any(|row| {
                    let settings = if library { &row["settings"] } else { row };
                    settings.get("rule_keys").is_some()
                })
            })
    })
}

pub(crate) fn pack_keys(mut state: Value) -> Value {
    let mut keys = json!({});
    for (group, path, library) in SOURCES {
        if let Some(rows) = state.pointer_mut(path).and_then(Value::as_object_mut) {
            for (id, row) in rows {
                let settings = if library {
                    row.get_mut("settings")
                } else {
                    Some(row)
                };
                if let Some(k) = settings
                    .and_then(Value::as_object_mut)
                    .and_then(|v| v.remove("rule_keys"))
                {
                    keys[group][id.as_str()] = k;
                }
            }
        }
    }
    state[EDITOR_KEYS] = keys;
    state
}

pub(crate) fn restore_keys(state: &mut Value) {
    let Some(keys) = state.as_object_mut().and_then(|s| s.remove(EDITOR_KEYS)) else {
        return;
    };
    for (group, path, library) in SOURCES {
        if let Some(rows) = state.pointer_mut(path).and_then(Value::as_object_mut) {
            for (id, row) in rows {
                let Some(k) = keys[group].get(id.as_str()) else {
                    continue;
                };
                let settings = if library {
                    row.get_mut("settings")
                } else {
                    Some(row)
                };
                if let Some(fields) = settings.and_then(Value::as_object_mut) {
                    fields.entry("rule_keys").or_insert_with(|| k.clone());
                }
            }
        }
    }
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub(crate) fn valid(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
fn key(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for part in parts {
        h.update((part.len() as u64).to_be_bytes());
        h.update(part.as_bytes());
    }
    format!("{:x}", h.finalize())[..32].to_owned()
}

fn label(expr: &str) -> String {
    let (kind, arg) = expr.split_once(',').unwrap_or((expr, ""));
    let name = match (kind, arg) {
        ("RULE-SET", "blocked-from-ru") => "Сайты, заблокированные в России",
        ("RULE-SET", "blocked-for-ru") => "Сайты, ограничивающие доступ из России",
        ("RULE-SET", "telegram-ip") => "Сети Telegram",
        ("RULE-SET", s) => s,
        ("MATCH", _) => "Маршрут по умолчанию",
        ("AND", _) => "Все условия",
        ("OR", _) => "Любое из условий",
        ("NOT", _) => "Исключение",
        _ => expr,
    };
    if name.contains("://") || name.contains('@') {
        return kind.to_owned();
    }
    name.chars().take(100).collect()
}

// Before the first edit, give old files and upstream rules a repeatable key.
// Equal predicates are distinct occurrences. Edits carry the key explicitly.
fn local(
    keys: &Value,
    part: &str,
    i: usize,
    seed: &str,
    seen: &mut BTreeMap<String, usize>,
) -> Checked<String> {
    if !keys.is_null() && !(part == "rows" && list(&keys["rows"]).is_empty()) {
        let id = text(&keys[part][i]);
        return valid(id).then(|| id.to_owned()).ok_or(BAD);
    }
    let count = seen.entry(key(&[part, seed])).or_default();
    *count += 1;
    Ok(key(&[part, seed, &count.to_string()]))
}

pub(crate) fn scenario(id: &str, cfg: &mut Value, view: &mut Value) -> Checked<()> {
    let settings = &view["settings"];
    let keys = &settings["rule_keys"];
    let extra = list(&settings["rules"]);
    let doc = &settings["legacy"]["document"];
    let lines = list(settings.get("routing").unwrap_or(&view["source_rules"]));
    let n = if doc.is_object() {
        list(&doc["rules"]).len()
    } else {
        lines.len().saturating_sub(1)
    };
    // DNS-only overrides must not pin the number or order of provider rules.
    let inherit = !doc.is_object()
        && !settings["routing"].is_array()
        && keys["rows"].as_array().is_some_and(Vec::is_empty);
    if !keys.is_null()
        && (keys.as_object().map(|x| x.len()) != Some(2)
            || (!inherit && keys["rows"].as_array().map(Vec::len) != Some(n))
            || keys["extra"].as_array().map(Vec::len) != Some(extra.len()))
    {
        return Err(BAD);
    }
    let mut book = json!({});
    let mut local_keys = json!({"rows":[],"extra":[]});
    let mut seen = BTreeMap::new();
    let mut unique = BTreeSet::new();
    let mut ids = Vec::new();
    let actual = cfg["rules"].as_array().ok_or(BAD)?;
    let prefix = crate::settings::protected_prefix(actual);
    for line in &actual[..prefix] {
        let expr = crate::scenario::pieces(text(line))?.0;
        let uid = key(&["system", expr]);
        book[&uid] = json!({"origin":"system","name":label(expr)});
        ids.push(Value::String(uid));
    }
    for (part, count) in [("extra", extra.len()), ("rows", n)] {
        for i in 0..count {
            let item = &doc["rules"][i];
            let (expr, width, seed) = if part == "extra" {
                let r = &extra[i];
                let expr = format!("{},{}", text(&r["type"]), text(&r["payload"]));
                (expr.clone(), 1, expr)
            } else if doc.is_object() {
                let (expr, width) = crate::legacy_scenario::identity_terms(doc, item)?;
                let seed = if let Some(token) = item["id"].as_str() {
                    format!("doc:{token}")
                } else {
                    expr.clone()
                };
                (expr, width, seed)
            } else {
                let (expr, _, nr) = crate::scenario::pieces(text(&lines[i]))?;
                (
                    expr.to_owned(),
                    1,
                    format!("{expr}{}", if nr { ",no-resolve" } else { "" }),
                )
            };
            let token = local(keys, part, i, &seed, &mut seen)?;
            if !unique.insert(token.clone()) {
                return Err(BAD);
            }
            let uid = key(&["scenario", id, &token]);
            let title = if part == "rows" {
                text(&item["name"])
            } else {
                ""
            };
            let name = if title.is_empty() {
                label(&expr)
            } else {
                title.chars().take(100).collect()
            };
            book[&uid] = json!({"origin":part,"scenario":id,"index":i,"name":name});
            local_keys[part].as_array_mut().unwrap().push(token.into());
            ids.extend(std::iter::repeat_n(Value::String(uid), width));
        }
    }
    if actual.last().is_some_and(|r| text(r).starts_with("MATCH,")) {
        let uid = key(&["fallback", id]);
        book[&uid] = json!({"origin":"default","scenario":id,"name":"Маршрут по умолчанию"});
        ids.push(uid.into());
    }
    if ids.len() != actual.len() {
        return Err(BAD);
    }
    view["rule_keys"] = local_keys;
    view["rule_book"] = book;
    cfg[IDS] = json!({"":ids});
    Ok(())
}

pub(crate) fn personal(
    cfg: &mut Value,
    view: &mut Value,
    child: &Value,
    local: &Value,
    table: &str,
) -> Checked<()> {
    let len = list(&cfg["sub-rules"][table]).len();
    let source = list(&child[IDS][""]);
    let start = source.len().checked_sub(len).ok_or(BAD)?;
    cfg[IDS][table] = json!(&source[start..]);
    if let Some(rows) = local["rule_book"].as_object() {
        for (uid, row) in rows {
            if row["origin"] != "system" {
                view["rule_book"][uid] = row.clone()
            }
        }
    }
    Ok(())
}

// The two rule generators insert extra entries. Wrapping a predicate in an
// exclusion or changing a target does not insert a slot.
pub(crate) fn insert(cfg: &mut Value, at: usize, ids: Vec<Value>) -> Checked<()> {
    if cfg.get(IDS).is_none() {
        return Ok(());
    }
    let slots = cfg[IDS][""].as_array_mut().ok_or(BAD)?;
    if at > slots.len() {
        return Err(BAD);
    }
    slots.splice(at..at, ids);
    Ok(())
}
pub(crate) fn generated(
    cfg: &mut Value,
    view: &mut Value,
    at: usize,
    lines: &[Value],
) -> Checked<()> {
    if cfg.get(IDS).is_none() || lines.is_empty() {
        return Ok(());
    }
    let mut ids = vec![];
    for line in lines {
        let expr = crate::scenario::pieces(text(line))?.0;
        let source = expr
            .strip_prefix("AND,((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),(")
            .and_then(|v| v.strip_suffix("))"))
            .unwrap_or(expr);
        let uid = key(&["generated", source]);
        let name = if source == "RULE-SET,RU-BLOCKED-LOCAL" {
            "Локальные дополнения".into()
        } else if source == "RULE-SET,RU-BLOCKED" {
            "Заблокированные домены".into()
        } else {
            label(expr)
        };
        view["rule_book"][&uid] = json!({"origin":"system","name":name});
        ids.push(uid.into());
    }
    insert(cfg, at, ids)
}
pub(crate) fn manual(row: &str) -> String {
    key(&["rule", row])
}

pub(crate) fn policy(
    cfg: &mut Value,
    view: &mut Value,
    net: &Value,
    clients: &[String],
) -> Checked<()> {
    if cfg.get(IDS).is_none() {
        return Ok(());
    }
    let mut links = BTreeMap::new();
    for (field, origin, sign) in [("rules", "rule", 1i64), ("routes", "route", -1)] {
        for (index, r) in list(&net[field]).iter().enumerate() {
            let row = text(&r["id"]);
            if row.is_empty() {
                return Err(BAD);
            }
            let uid = if origin == "rule" { manual(row) } else { key(&[origin, row]) };
            let name = if text(&r["name"]).is_empty() {
                text(&r["network"])
            } else {
                text(&r["name"])
            };
            view["rule_book"][&uid] =
                json!({"origin":origin,"editor":row,"name":name,"index":index});
            links.insert(sign * (index as i64 + 1), uid);
        }
    }
    let mut ids = vec![];
    for (index, owner) in list(&net["route_owners"]).iter().enumerate() {
        let n = owner.as_i64().ok_or(BAD)?;
        let uid = if n == 0 {
            let client = clients.get(index).ok_or(BAD)?;
            let uid = key(&["client", client]);
            view["rule_book"][&uid] =
                json!({"origin":"client","editor":client,"name":"Политика клиента"});
            uid
        } else {
            links.get(&n).ok_or(BAD)?.clone()
        };
        ids.push(uid.into());
    }
    insert(cfg, net["route_start"].as_u64().ok_or(BAD)? as usize, ids)
}
pub(crate) fn verify(cfg: &Value) -> Checked<()> {
    let tables = cfg[IDS].as_object().ok_or(BAD)?;
    for (table, slots) in tables {
        let rules = if table.is_empty() {
            &cfg["rules"]
        } else {
            &cfg["sub-rules"][table]
        };
        if slots.as_array().map(Vec::len) != rules.as_array().map(Vec::len) {
            return Err(BAD);
        }
    }
    Ok(())
}

// Portable editors can reorder rules outside the visual form. Preserve keys
// by document ID or by the exact unmodified condition, never by row number.
pub(crate) fn remap_document(
    settings: &Value,
    original: &Value,
    edited: &Value,
) -> Checked<Option<Value>> {
    let Some(keys) = settings.get("rule_keys") else {
        return Ok(None);
    };
    let keys = list(&keys["extra"])
        .iter()
        .chain(list(&keys["rows"]))
        .collect::<Vec<_>>();
    let old = list(&original["rules"]);
    if old.len() != keys.len() {
        return Err(BAD);
    }
    fn marker(r: &Value) -> String {
        if let Some(id) = r["id"].as_str() {
            return format!("id:{id}");
        }
        let mut condition = r.clone();
        if let Some(o) = condition.as_object_mut() {
            for name in ["name", "enabled", "target", "routeros_export", "dns_answer"] {
                o.remove(name);
            }
        }
        key(&["json", &condition.to_string()])
    }
    let mut existing = BTreeMap::<String, Vec<&Value>>::new();
    for (r, id) in old.iter().zip(keys).rev() {
        existing.entry(marker(r)).or_default().push(id);
    }
    let mut next = Vec::<Value>::new();
    for row in list(&edited["rules"]) {
        if let Some(k) = existing.get_mut(&marker(row)).and_then(Vec::pop) {
            next.push(k.clone());
        } else {
            use ring::rand::{SecureRandom, SystemRandom};
            let mut raw = [0u8; 16];
            SystemRandom::new().fill(&mut raw).map_err(|_| BAD)?;
            next.push(format!("{:032x}", u128::from_be_bytes(raw)).into());
        }
    }
    Ok(Some(json!({"extra":[],"rows":next})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rollback_can_decode_settings_after_rule_edits() {
        let keys = json!({"rows":["a".repeat(32)],"extra":[]});
        let settings = json!({"mode":"redir-host","upstreams":["1.1.1.1"],"rules":[],"fallback":"inherit","rule_keys":keys});
        let state = json!({"overrides":{"one":settings},"modules":{"library":{"entries":{"two":{"settings":settings},"three":{}}}}});
        assert!(has_keys(&state));
        let mut disk = pack_keys(state.clone());
        assert!(!has_keys(&disk));
        for s in [
            &disk["overrides"]["one"],
            &disk["modules"]["library"]["entries"]["two"]["settings"],
        ] {
            let mut cfg = json!({"dns":{"enhanced-mode":"redir-host","nameserver":["1.1.1.1"]},"rules":["MATCH,DIRECT"]});
            crate::settings::apply(&mut cfg, s, &json!([{"value":"DIRECT"}])).unwrap();
        }
        restore_keys(&mut disk);
        assert_eq!(disk, state);
    }
    fn basic(id: &str, settings: Value, rules: Value) -> (Value, Value) {
        let mut cfg = json!({"rules":rules});
        let mut view = json!({"settings":settings,"source_rules":rules});
        scenario(id, &mut cfg, &mut view).unwrap();
        (cfg, view)
    }
    #[test]
    fn automatic_source_refresh_is_not_bound_to_a_previous_row_count() {
        let (old, _) = basic(
            "s",
            json!({}),
            json!(["RULE-SET,service,DIRECT", "MATCH,DIRECT"]),
        );
        let (new, _) = basic(
            "s",
            json!({"rule_keys":{"rows":[],"extra":[]}}),
            json!([
                "DOMAIN,new.test,DIRECT",
                "RULE-SET,service,SELECTOR",
                "MATCH,SELECTOR"
            ]),
        );
        assert_eq!(old[IDS][""][0], new[IDS][""][1]);
        assert_eq!(old[IDS][""][1], new[IDS][""][2]);
    }
    #[test]
    fn stable_on_reorder_change_and_duplicate_with_new_key() {
        let rules = json!([
            "DOMAIN,old.test,REJECT",
            "DOMAIN,old.test,REJECT",
            "MATCH,DIRECT"
        ]);
        let (a, v) = basic("a", json!({}), rules.clone());
        let keys = &v["rule_keys"]["rows"];
        let ids = &a[IDS][""];
        assert_ne!(ids[0], ids[1]);
        assert_eq!(a, basic("a", json!({}), rules.clone()).0);
        let settings = json!({"rule_keys":{"rows":[keys[1],keys[0]],"extra":[]}});
        let (b, _) = basic(
            "a",
            settings.clone(),
            json!([
                "DOMAIN,changed.test,DIRECT",
                "DOMAIN,old.test,REJECT",
                "MATCH,SELECTOR"
            ]),
        );
        assert_eq!(b[IDS][""][0], ids[1]);
        assert_eq!(b[IDS][""][1], ids[0]);
        assert_eq!(b[IDS][""][2], ids[2]);
        let (other, _) = basic("b", settings, rules);
        assert_ne!(other[IDS][""][0], ids[1]);
        let mut invalid = v;
        invalid["settings"]["rule_keys"] = invalid["rule_keys"].clone();
        invalid["settings"]["rule_keys"]["rows"][1] = invalid["rule_keys"]["rows"][0].clone();
        assert_eq!(scenario("a", &mut a.clone(), &mut invalid), Err(BAD));
    }
    #[test]
    fn expanded_and_disabled_and_personal_tables() {
        let settings = json!({"legacy":{"document":{"profile":{},"rules":[
            {"id":"skipped","name":"Paused","enabled":false,"domains":["skip.test"]},
            {"id":"news","name":"News","domains":["one.test","two.test"]}
        ]}}});
        let (child, source) = basic(
            "first",
            settings,
            json!([
                "DOMAIN-SUFFIX,one.test,DIRECT",
                "DOMAIN-SUFFIX,two.test,DIRECT",
                "MATCH,DIRECT"
            ]),
        );
        let ids = &child[IDS][""];
        assert_eq!(ids[0], ids[1]);
        assert_eq!(source["rule_book"][text(&ids[0])]["index"], 1);
        assert_eq!(source["rule_book"].as_object().unwrap().len(), 3);
        let mut core = json!({"rules":["MATCH,DIRECT"],"sub-rules":{"group":child["rules"]}});
        let mut view = json!({});
        personal(&mut core, &mut view, &child, &source, "group").unwrap();
        assert_eq!(core[IDS]["group"], *ids);
        assert_eq!(view["rule_book"], source["rule_book"]);
    }
    #[test]
    fn shared_rules_retain_editor_identity_across_metrics_and_generated_guards() {
        let (mut cfg, mut v) = basic(
            "s",
            json!({}),
            json!(["RULE-SET,blocked-from-ru,SELECTOR", "MATCH,DIRECT"]),
        );
        let original = cfg[IDS][""][0].clone();
        let net = json!({"rules":[{"id":"a","name":"A"},{"id":"b","name":"B"}],"routes":[{"id":"rp","name":"route"}],"route_start":0,"route_owners":[0,-1,2,1]});
        policy(&mut cfg, &mut v, &net, &["device".into()]).unwrap();
        for (i, key) in ["device", "rp", "b", "a"].iter().enumerate() {
            let id = text(&cfg[IDS][""][i]);
            assert_eq!(v["rule_book"][id]["editor"], *key);
        }
        assert_eq!(cfg[IDS][""][4], original);
        let (mut next, mut view) = basic(
            "s",
            json!({}),
            json!(["RULE-SET,blocked-from-ru,SELECTOR", "MATCH,DIRECT"]),
        );
        policy(
            &mut next,
            &mut view,
            &json!({"rules":[{"id":"b","name":"Renamed"}],"route_start":0,"route_owners":[1]}),
            &[],
        )
        .unwrap();
        assert_eq!(next[IDS][""][0], cfg[IDS][""][2]);
        assert_eq!(next[IDS][""][1], original);
    }
    #[test]
    fn document_ids_follow_edits_and_copies() {
        let a = "1".repeat(32);
        let b = "2".repeat(32);
        let mapped = remap_document(
            &json!({"rule_keys":{"rows":[a,b],"extra":[]}}),
            &json!({"rules":[{"id":"a"},{"id":"b"}]}),
            &json!({"rules":[{"id":"b","name":"New"},{"id":"copy"},{"id":"a"}]}),
        )
        .unwrap()
        .unwrap();
        assert_eq!(mapped["rows"][0], b);
        assert_eq!(mapped["rows"][2], a);
        assert!(valid(text(&mapped["rows"][1])));
        assert_ne!(mapped["rows"][1], mapped["rows"][0]);
    }
}
