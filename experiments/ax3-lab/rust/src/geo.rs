//! Import-local GeoDAT snapshots feed content-addressed MRS sets.
//! Mixed GeoSite categories in subscription profiles use inline classical rules.
//! A failed import cannot overwrite the rule set of the current generation.
mod catalog;
mod mrs;
use crate::fetch;
pub(crate) use catalog::registration;
pub(crate) use mrs::visit_mrs;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::Mutex;
type Checked<T> = Result<T, &'static str>;
const MAX: usize = 64 * 1024 * 1024;
const CACHE: &str = "/etc/mihomo/native/geo";
const FORMAT: &str = "Неверный формат GeoDAT";
static CONVERT: Mutex<()> = Mutex::new(());
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn take<'a>(input: &mut &'a [u8], len: usize) -> Checked<&'a [u8]> {
    if len > input.len() {
        return Err(FORMAT);
    }
    let (field, next) = input.split_at(len);
    *input = next;
    Ok(field)
}
fn number(input: &mut &[u8]) -> Checked<u64> {
    let mut n = 0;
    for b in 0..10 {
        let one = take(input, 1)?[0];
        if b == 9 && one > 1 {
            return Err(FORMAT);
        }
        n |= u64::from(one & 127) << (7 * b);
        if one < 128 {
            return Ok(n);
        }
    }
    Err(FORMAT)
}
fn field<'a>(input: &mut &'a [u8]) -> Checked<(u64, u64, &'a [u8])> {
    let n = number(input)?;
    if n >> 3 == 0 {
        return Err(FORMAT);
    }
    Ok(match n & 7 {
        0 => (n >> 3, number(input)?, &[]),
        2 => {
            let len = usize::try_from(number(input)?).map_err(|_| FORMAT)?;
            (n >> 3, 0, take(input, len)?)
        }
        1 | 5 => (n >> 3, 0, take(input, if n & 7 == 1 { 8 } else { 4 })?),
        _ => return Err(FORMAT),
    })
}
fn tag(mut raw: &[u8]) -> Checked<&str> {
    while !raw.is_empty() {
        let (k, _, b) = field(&mut raw)?;
        if k == 1 && b.len() <= 256 {
            return std::str::from_utf8(b).map_err(|_| FORMAT);
        }
    }
    Err(FORMAT)
}
fn decode(mut data: &[u8], kind: &str, needle: &str) -> Checked<Vec<u8>> {
    let mut list = Vec::new();
    while !data.is_empty() {
        let (k, _, mut set) = field(&mut data)?;
        if k != 1 {
            continue;
        }
        let key = tag(set)?;
        if needle.is_empty() {
            if list.len() > 512 * 1024 {
                return Err("Слишком много категорий");
            }
            list.extend_from_slice(key.as_bytes());
            list.push(10);
            continue;
        }
        if !key.eq_ignore_ascii_case(needle) {
            continue;
        }
        while !set.is_empty() {
            let (k, num, mut raw) = field(&mut set)?;
            if k == 3 && kind == "ipcidr" && num != 0 {
                return Err("Инверсные диапазоны не поддерживаются");
            }
            if k != 2 {
                continue;
            }
            let mut value = &[][..];
            let mut code = 0;
            while !raw.is_empty() {
                let (id, n, b) = field(&mut raw)?;
                match (kind, id) {
                    ("domain", 1) | ("ipcidr", 2) => code = n,
                    ("domain", 2) | ("ipcidr", 1) => value = b,
                    _ => (),
                }
            }
            if kind == "ipcidr" {
                let addr = match value.len() {
                    4 if code <= 32 => {
                        Ipv4Addr::from(<[u8; 4]>::try_from(value).unwrap()).to_string()
                    }
                    16 if code <= 128 => {
                        Ipv6Addr::from(<[u8; 16]>::try_from(value).unwrap()).to_string()
                    }
                    _ => return Err(FORMAT),
                };
                list.extend_from_slice(format!("{addr}/{code}").as_bytes());
            } else {
                if !matches!(code, 2 | 3) {
                    return Err(MIXED);
                }
                if value.len() > 254
                    || value.is_empty()
                    || !value
                        .iter()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
                {
                    return Err(FORMAT);
                }
                if code == 2 {
                    list.extend_from_slice(b"+.")
                }
                list.extend_from_slice(value);
            }
            list.push(10);
            if list.len() > MAX {
                return Err("Слишком большой набор");
            }
        }
    }
    if list.is_empty() {
        return Err("Категория не найдена или пуста");
    }
    Ok(list)
}
fn store(data: &[u8], kind: &str, mrs: bool) -> Checked<String> {
    if !matches!(kind, "domain" | "ipcidr") {
        return Err("Неизвестный тип категории");
    }
    if data.is_empty() || data.len() > MAX {
        return Err("Неверный формат MRS");
    }
    std::fs::create_dir_all(CACHE).map_err(|_| "Не создан каталог MRS")?;
    let dest = format!("{CACHE}/{kind}-{:x}.mrs", Sha256::digest(data));
    if Path::new(&dest).is_file() {
        return Ok(dest);
    }
    let _writer = crate::storage::writer()?;
    let stage = format!("{dest}.tmp");
    let fail = "Не удалось записать набор MRS";
    if mrs {
        mrs::visit_unlocked(data, kind, |_| {})?;
    }
    // The global conversion lock serializes publishers. A crashed writer can
    // leave a stale staging file, but must never expose an incomplete cache hit.
    let _ = std::fs::remove_file(&stage);
    let budget = crate::storage::Target::Data.check(if mrs { data.len() as u64 } else { 1 })?;
    let mut file = std::fs::File::create_new(&stage).map_err(|_| fail)?;
    let result = if mrs {
        file.write_all(data).map_err(|_| fail)
    } else {
        let mut out = LimitedOutput { file: &mut file, remaining: budget, exceeded: false };
        let result = mrs::write_mrs(data, kind, &mut out);
        if out.exceeded {
            Err(crate::storage::shortage(budget.saturating_add(1), budget))
        } else {
            result
        }
    };
    drop(file);
    if let Err(e) = result.and_then(|_| std::fs::rename(&stage, &dest).map_err(|_| fail)) {
        let _ = std::fs::remove_file(stage);
        return Err(e);
    }
    Ok(dest)
}
// Generated MRS length is not known until zstd finishes. Limit the writer
// itself rather than keeping a second copy of the encoded set in RAM.
struct LimitedOutput<W> {
    file: W,
    remaining: u64,
    exceeded: bool,
}
impl<W: Write> Write for LimitedOutput<W> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if data.len() as u64 > self.remaining {
            self.exceeded = true;
            return Err(std::io::ErrorKind::StorageFull.into());
        }
        let n = self.file.write(data)?;
        self.remaining -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}
pub(crate) fn import_mrs(data: &[u8], kind: &str) -> Checked<String> {
    let _guard = CONVERT.lock().map_err(|_| "Идёт преобразование")?;
    store(data, kind, true)
}
pub(crate) fn pack(data: &[u8], kind: &str) -> Checked<String> {
    let _guard = CONVERT.lock().map_err(|_| "Идёт преобразование")?;
    store(data, kind, false)
}
const MIXED: &str = "Категория содержит регулярные выражения или подстроки. Для неё требуется классический набор правил";
const MAX_INLINE: usize = 4096;

// Mixed GeoSite categories cannot be represented by a domain MRS. Keep
// category membership atomic so DNS, routing and NOT use the same matcher.
pub(crate) fn valid_inline_domains(provider: &Value) -> bool {
    if provider["type"] != "inline"
        || provider["behavior"] != "classical"
        || !provider.as_object().is_some_and(|obj| obj.len() == 3)
    {
        return false;
    }
    let Some(rows) = provider["payload"].as_array() else {
        return false;
    };
    if rows.is_empty() || rows.len() > MAX_INLINE {
        return false;
    }
    let mut total = 0;
    rows.iter().all(|row| {
        let line = s(row);
        total += line.len();
        if total > 1024 * 1024 || line.len() > 4096 || line.chars().any(char::is_control) {
            return false;
        }
        let Some((kind, value)) = line.split_once(',') else {
            return false;
        };
        if value.is_empty() || value.trim() != value {
            return false;
        }
        match kind {
            "DOMAIN-REGEX" => regex_lite::Regex::new(value).is_ok(),
            "DOMAIN-KEYWORD" => !value.contains(','),
            "DOMAIN" | "DOMAIN-SUFFIX" => {
                value.len() <= 254
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            }
            _ => false,
        }
    })
}
fn inline_domains(mut data: &[u8], category: &str) -> Checked<Value> {
    let mut rows = Vec::new();
    let mut size = 0;
    while !data.is_empty() {
        let (k, _, mut group) = field(&mut data)?;
        if k != 1 || !tag(group)?.eq_ignore_ascii_case(category) {
            continue;
        }
        while !group.is_empty() {
            let (id, _, mut term) = field(&mut group)?;
            if id != 2 {
                continue;
            }
            let (mut code, mut value) = (0, "");
            while !term.is_empty() {
                let (id, n, v) = field(&mut term)?;
                match id {
                    1 => code = n,
                    2 => value = std::str::from_utf8(v).map_err(|_| FORMAT)?,
                    _ => {}
                }
            }
            let kind = match code {
                0 => "DOMAIN-KEYWORD",
                1 => "DOMAIN-REGEX",
                2 => "DOMAIN-SUFFIX",
                3 => "DOMAIN",
                _ => return Err(FORMAT),
            };
            size += kind.len() + value.len() + 1;
            if rows.len() >= MAX_INLINE || size > 1024 * 1024 {
                return Err("Слишком большой смешанный набор GeoSite");
            }
            rows.push(format!("{kind},{value}"));
        }
    }
    let provider = json!({"type":"inline","behavior":"classical","payload":rows});
    if !valid_inline_domains(&provider) {
        return Err(FORMAT);
    }
    Ok(provider)
}
// An import can reference two default URLs per kind (or a provider override).
// Keep only the index in memory across conversions, including failure results.
#[derive(Default)]
pub(crate) struct ProfileDownloads(BTreeMap<String, Checked<Snapshot>>);
struct Snapshot {
    file: std::fs::File,
    groups: BTreeMap<String, Vec<std::ops::Range<usize>>>,
}
const TEMP_ERROR: &str = "Не удалось подготовить временный файл GeoDAT";
impl Snapshot {
    fn new(dir: &Path, bytes: Vec<u8>) -> Checked<Self> {
        use ring::rand::{SecureRandom, SystemRandom};
        if bytes.is_empty() || bytes.len() > MAX {
            return Err(FORMAT);
        }
        let mut groups = BTreeMap::<String, Vec<_>>::new();
        let mut input = bytes.as_slice();
        let mut count = 0;
        while !input.is_empty() {
            let start = bytes.len() - input.len();
            let (id, _, group) = field(&mut input)?;
            if id == 1 {
                count += 1;
                if count > 65_536 {
                    return Err("Слишком много категорий");
                }
                let key = tag(group)?.to_ascii_lowercase();
                groups
                    .entry(key)
                    .or_default()
                    .push(start..bytes.len() - input.len());
            }
        }
        let _writer = crate::storage::writer()?;
        crate::storage::Target::Data.check(bytes.len() as u64)?;
        let mut nonce = [0; 16];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| TEMP_ERROR)?;
        std::fs::create_dir_all(dir).map_err(|_| TEMP_ERROR)?;
        let path = dir.join(format!(".import-{:032x}", u128::from_ne_bytes(nonce)));
        let mut opts = std::fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|_| TEMP_ERROR)?;
        // Unlink before writing any provider data. Closing the descriptor releases
        // the disk space on success, failed imports and process termination.
        if std::fs::remove_file(&path).is_err() {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err(TEMP_ERROR);
        }
        file.write_all(&bytes).map_err(|_| TEMP_ERROR)?;
        Ok(Self { file, groups })
    }
    fn category(&mut self, key: &str) -> Checked<Vec<u8>> {
        let spans = self
            .groups
            .get(&key.to_ascii_lowercase())
            .ok_or("Категория не найдена или пуста")?;
        // Preserve repeated groups in source order, including their protobuf headers.
        let mut bytes = vec![0; spans.iter().map(|r| r.len()).sum::<usize>()];
        let mut cursor = 0;
        for span in spans {
            self.file
                .seek(SeekFrom::Start(span.start as u64))
                .map_err(|_| TEMP_ERROR)?;
            self.file
                .read_exact(&mut bytes[cursor..cursor + span.len()])
                .map_err(|_| TEMP_ERROR)?;
            cursor += span.len();
        }
        Ok(bytes)
    }
}
impl ProfileDownloads {
    fn category(
        &mut self,
        url: &str,
        key: &str,
        dir: &Path,
        get: impl FnOnce() -> Checked<Vec<u8>>,
    ) -> Checked<Vec<u8>> {
        if self.0.len() >= 4 && !self.0.contains_key(url) {
            return Err("Слишком много источников GeoDAT");
        }
        let snapshot = self
            .0
            .entry(url.to_owned())
            .or_insert_with(|| Snapshot::new(dir, get()?));
        snapshot.as_mut().map_err(|e| *e)?.category(key)
    }
}
pub(crate) fn profile_provider(
    downloads: &mut ProfileDownloads,
    url: &str,
    kind: &str,
    category: &str,
) -> Checked<Value> {
    let _guard = CONVERT.lock().map_err(|_| "Идёт преобразование")?;
    let bytes = downloads.category(url, category, Path::new(CACHE), || {
        fetch::geodata(url, MAX, "DIRECT", true).map(|(body, _)| body)
    })?;
    let data = match decode(&bytes, kind, category) {
        Err(MIXED) if kind == "domain" => return inline_domains(&bytes, category),
        result => result?,
    };
    drop(bytes);
    let path = store(&data, kind, false)?;
    Ok(json!({"type":"file","behavior":kind,"format":"mrs","path":path}))
}
fn definition(name: &str) -> Checked<(&'static str, &'static str, &'static str)> {
    Ok(match name{
 // From 0.7.3 SEED-STATE/default-state/geodata/sources.json.
 "blocked-from-ru"=>("https://github.com/legiz-ru/mihomo-rule-sets/raw/main/re-filter/domain-rule.mrs","domain","*"),
 "blocked-for-ru"=>("https://github.com/itdoginfo/allow-domains/releases/latest/download/geoblock_domain.mrs","domain","*"),
 "telegram-ip"=>("https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/mrs/telegram.mrs","ipcidr","*"),
 "ru-available-only-inside"=>("https://raw.githubusercontent.com/runetfreedom/russia-blocked-geosite/release/geosite-ru-only.dat","domain","ru-available-only-inside"),
 "geoip-ru"=>("https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/mrs/ru.mrs","ipcidr","*"),
 "ru-whitelist-domain"=>("https://raw.githubusercontent.com/hydraponique/roscomvpn-geosite/release/mihomo/whitelist.mrs","domain","*"),
 "ru-whitelist-ip"=>("https://raw.githubusercontent.com/runetfreedom/russia-blocked-geoip/release/mrs/ru-whitelist.mrs","ipcidr","*"),
 _=>return Err("Нет встроенного источника")
 })
}
pub(crate) fn builtin_sources() -> Checked<Vec<Value>> {
    let mut result = Vec::new();
    for (scenario, _) in crate::library::PRESETS {
        for &(key, _) in crate::library::preset_sets(scenario) {
            let (url, kind, category) = definition(key)?;
            result.push(json!({"key":key, "url":url, "kind":kind, "category":category, "scenario":scenario}));
        }
    }
    Ok(result)
}

fn download_sets(
    data: &mut Value,
    names: &[&str],
    args: Option<&Value>,
    view: &Value,
) -> Checked<()> {
    if names
        .iter()
        .any(|&name| data.get(name).is_some_and(|r| r["preset"] != true))
    {
        return Err("Одно из имён встроенных наборов занято пользовательским источником");
    }
    // Never publish a partial batch. catalog::edit keeps per-source mirrors and routes.
    let mut next = data.clone();
    for &name in names {
        let item = json!({"key":name});
        catalog::edit(&mut next, "builtin", args.unwrap_or(&item), view)?;
    }
    *data = next;
    Ok(())
}

pub fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    let key = s(&args["key"]);
    match action {
        "builtin" => {
            definition(key)?;
            download_sets(data, &[key], Some(args), view)
        }
        "preset" => {
            let names: Vec<_> = crate::library::preset_sets(key)
                .iter()
                .map(|p| p.0)
                .collect();
            if names.is_empty() {
                return Err("Проверьте сценарий");
            }
            download_sets(data, &names, None, view)
        }
        _ => catalog::edit(data, action, args, view),
    }
}

// Explicit selection only. Editing an inactive scenario and polling must remain offline.
pub(crate) fn ensure_scenario(
    modules: &mut Value,
    overrides: &Value,
    row: &Value,
    view: &Value,
) -> Checked<()> {
    let key = s(&row["id"]);
    let kind = s(&row["kind"]);
    let settings = overrides
        .get(key)
        .unwrap_or(&modules["library"]["entries"][key]["settings"]);
    let (omitted, _) = crate::legacy_scenario::preset_overrides(settings, kind)?;
    // Clones and user rules may reference a built-in outside its own preset.
    // Only the canonical catalogue can trigger a preset download.
    let mut names = Vec::new();
    for (preset, _) in crate::library::PRESETS {
        for &(name, behavior) in crate::library::preset_sets(preset) {
            if (preset != kind || omitted.contains(name))
                && settings["geo_refs"].get(name).is_none()
            {
                continue;
            }
            let entry = &modules["geo"][name];
            if entry["kind"] == behavior
                && entry["preset"] == true
                && std::fs::metadata(s(&entry["path"])).is_ok_and(|m| m.is_file() && m.len() > 4)
            {
                continue;
            }
            names.push(name);
        }
    }
    if !names.is_empty() {
        download_sets(&mut modules["geo"], &names, None, view)?;
    }
    Ok(())
}

pub fn apply(data: &Value, cfg: &mut Value, v: &mut Value) -> Checked<()> {
    let mut rows = vec![];
    let mut extra: Vec<Value> = vec![];
    for (key, row) in data.as_object().into_iter().flatten() {
        if row["registered"] == true {
            if !catalog::key_ok(key) || !registration(row) || definition(key).is_ok() {
                return Err("Некорректный источник GeoDAT");
            }
            continue;
        }
        let path = s(&row["path"]);
        if !path.starts_with(&format!("{CACHE}/"))
            || path.contains("..")
            || !path.ends_with(".mrs")
            || !Path::new(path).is_file()
        {
            return Err("Файл MRS недоступен");
        }
        if !row["preset"].as_bool().unwrap_or(false) && cfg["rule-providers"].get(key).is_some() {
            return Err("Набор с таким именем уже используется");
        }
        cfg["rule-providers"][key] =
            json!({"behavior":row["kind"],"format":"mrs","type":"file","path":path});
        if let Some(dest) = row["target"].as_str().filter(|s| !s.is_empty()) {
            extra.push(
                format!(
                    "RULE-SET,{key},{dest}{}",
                    if row["kind"] == "ipcidr" {
                        ",no-resolve"
                    } else {
                        ""
                    }
                )
                .into(),
            );
        }
    }
    for (name, row) in cfg["rule-providers"].as_object().into_iter().flatten() {
        let path = Path::new(s(&row["path"]));
        let bytes = if path.is_absolute() {
            std::fs::metadata(path)
        } else {
            std::fs::metadata(Path::new("/etc/mihomo").join(path))
        }
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len());
        rows.push(json!({"key":name,"kind":row["behavior"],"format":row["format"],"category":data[name]["category"],"target":data[name]["target"],"bytes":bytes,"editable":data.get(name).is_some(),"inline":data[name]["inline"]}));
    }
    v["geodata"] = rows.into();
    v["geo_rules"] = extra.into();
    Ok(())
}
#[test]
fn links_include_exact_shared_and_personal_rules_once(){
    let config=json!({"rule-providers":{"news":{},"news2":{}},
        "rules":["RULE-SET,news,DIRECT"],"sub-rules":{"pc":["AND,((RULE-SET,news2),(RULE-SET,news)),REJECT"],"net":["RULE-SET,news,REJECT"]},
        "uvpnc-scenarios":{"":"root","pc":"test","net":"test"},
        "uvpnc-rule-ids":{"":["one"],"pc":["two"],"net":["two"]}});
    let links=rule_links(&config);
    assert_eq!(links["news"].as_array().unwrap().len(),2);
    assert_eq!(links["news2"],json!([{"uid":"two","scenario":"test","index":1}]));
}

// Retain the logical rule and scenario identifiers, including personal tables.
// Never persist proxy names, provider URLs or the raw rule expression here.
pub(crate) fn rule_links(cfg: &Value) -> Value {
    let mut links = json!({});
    let mut seen = std::collections::BTreeSet::new();
    for (table, ids) in cfg["uvpnc-rule-ids"].as_object().into_iter().flatten() {
        let rules = if table.is_empty() { &cfg["rules"] } else { &cfg["sub-rules"][table] };
        for (i, row) in rules.as_array().into_iter().flatten().enumerate() {
            let uid = &ids[i];
            let mut words = s(row).split(',').map(|x| x.trim_matches(['(', ')', ' ']));
            while let Some(kind) = words.next() {
                if !kind.eq_ignore_ascii_case("RULE-SET") { continue; }
                let Some(key) = words.next() else { break };
                if cfg["rule-providers"].get(key).is_none() || !seen.insert((key,s(uid))) { continue; }
                if links.get(key).is_none() { links[key] = json!([]); }
                links[key].as_array_mut().unwrap().push(json!({
                    "uid":uid,"scenario":cfg["uvpnc-scenarios"][table],"index":i+1
                }));
            }
        }
    }
    links
}

pub fn route(cfg: &mut Value, v: &mut Value) -> Checked<()> {
    let list = cfg["rules"].as_array_mut().ok_or(FORMAT)?;
    let offset = crate::settings::protected_prefix(list);
    if let Some(rows) = v["geo_rules"].take().as_array() {
        list.splice(offset..offset, rows.iter().cloned());
        crate::rule_ids::generated(cfg, v, offset, rows)?;
    }
    Ok(())
}
pub fn run(data: &Value, action: &str, args: &Value, v: &Value) -> Checked<Value> {
    catalog::run(data, action, args, v)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generated_sets_stop_before_crossing_the_budget() {
        let mut out = LimitedOutput { file: Vec::new(), remaining: 3, exceeded: false };
        out.write_all(b"abc").unwrap();
        assert!(out.write_all(b"d").is_err());
        assert!(out.exceeded);
        assert_eq!(out.file, b"abc");
    }
    #[test]
    fn builtins_are_available_before_the_first_download() {
        let rows = builtin_sources().unwrap();
        assert_eq!(rows.len(), 7);
        let mut keys = std::collections::BTreeSet::new();
        for row in &rows {
            assert!(keys.insert(s(&row["key"])));
            assert!(s(&row["url"]).starts_with("https://"));
        }
        let mut db = json!({"telegram-ip":{"target":"DIRECT"}});
        assert!(edit(&mut db, "builtin", &json!({"key":"other"}), &Value::Null).is_err());
        assert!(edit(&mut db, "preset", &json!({"key":"blocked"}), &Value::Null).is_err());
        assert_eq!(db, json!({"telegram-ip":{"target":"DIRECT"}}));
    }
    #[test]
    fn mixed_domains_keep_all_four_types_and_validate_restores() {
        let mut group = vec![10, 1, b'A'];
        for (code, term) in [
            (0, "play"),
            (1, "^foo[0-9]{1,3}$"),
            (2, "foo.test"),
            (3, "a.test"),
        ] {
            group.extend([18, term.len() as u8 + 4, 8, code, 18, term.len() as u8]);
            group.extend(term.as_bytes());
        }
        let mut data = vec![10, group.len() as u8];
        data.extend(group);
        assert_eq!(decode(&data, "domain", "a"), Err(MIXED));
        let p = inline_domains(&data, "a").unwrap();
        assert_eq!(
            p["payload"],
            json!([
                "DOMAIN-KEYWORD,play",
                "DOMAIN-REGEX,^foo[0-9]{1,3}$",
                "DOMAIN-SUFFIX,foo.test",
                "DOMAIN,a.test"
            ])
        );
        for bad in [
            "DOMAIN,a.test,extra",
            "RULE-SET,other",
            "DOMAIN-REGEX,[",
            "DOMAIN,",
            "DOMAIN,host\nMATCH",
        ] {
            let mut invalid = p.clone();
            invalid["payload"][0] = bad.into();
            assert!(!valid_inline_domains(&invalid));
        }
        let mut extra = p.clone();
        extra["path"] = "unexpected".into();
        assert!(!valid_inline_domains(&extra));
    }
    #[test]
    fn one_snapshot_per_url_keeps_categories_separate() {
        let dir = std::env::temp_dir();
        let mut cache = ProfileDownloads::default();
        let mut raw = Vec::new();
        for (tag, code, name) in [(b'A', 2, b'a'), (b'B', 1, b'b'), (b'a', 3, b'c')] {
            raw.extend([10, 15, 10, 1, tag, 18, 10, 8, code, 18, 6, name]);
            raw.extend(b".test");
        }
        let a = cache.category("source", "a", &dir, || Ok(raw)).unwrap();
        assert_eq!(decode(&a, "domain", "A").unwrap(), b"+.a.test\nc.test\n");
        assert!(decode(&a, "domain", "b").is_err());
        let b = cache
            .category("source", "B", &dir, || panic!("duplicate fetch"))
            .unwrap();
        assert_eq!(decode(&b, "domain", "b").unwrap_err(), MIXED);
        assert_eq!(
            inline_domains(&b, "b").unwrap()["payload"],
            json!(["DOMAIN-REGEX,b.test"])
        );
        assert!(cache
            .category("source", "missing", &dir, || panic!("duplicate fetch"))
            .is_err());
        let ip = vec![10, 14, 10, 2, 82, 85, 18, 8, 10, 4, 10, 0, 0, 0, 16, 8];
        let ru = cache.category("ip", "ru", &dir, || Ok(ip)).unwrap();
        assert_eq!(decode(&ru, "ipcidr", "RU").unwrap(), b"10.0.0.0/8\n");
    }
    #[test]
    fn failed_geodat_downloads_and_invalid_groups_are_import_local() {
        let dir = std::env::temp_dir();
        let mut cache = ProfileDownloads::default();
        assert_eq!(
            cache
                .category("failed", "a", &dir, || Err("timeout"))
                .unwrap_err(),
            "timeout"
        );
        assert_eq!(
            cache
                .category("failed", "b", &dir, || panic!("duplicate fetch"))
                .unwrap_err(),
            "timeout"
        );
        assert_eq!(
            cache
                .category("bad", "b", &dir, || Ok(vec![10, 10, 1]))
                .unwrap_err(),
            FORMAT
        );
        assert_eq!(
            cache
                .category("bad", "a", &dir, || panic!("duplicate fetch"))
                .unwrap_err(),
            FORMAT
        );
        let mut next = ProfileDownloads::default();
        assert_eq!(
            next.category("failed", "a", &dir, || Err("new import"))
                .unwrap_err(),
            "new import"
        );
    }
    #[test]
    fn reads_ip() {
        let raw = [10, 14, 10, 2, 82, 85, 18, 8, 10, 4, 10, 0, 0, 0, 16, 8];
        assert_eq!(decode(&raw, "ipcidr", "ru").unwrap(), b"10.0.0.0/8\n");
        assert!(decode(&raw[..14], "ipcidr", "RU").is_err());
    }
    #[test]
    fn exact_and_suffix() {
        let mut raw = vec![10, 15, 10, 1, 65, 18, 10, 8, 2, 18, 6];
        raw.extend(b"a.test");
        assert_eq!(decode(&raw, "domain", "A").unwrap(), b"+.a.test\n");
        assert_eq!(decode(&raw, "domain", "").unwrap(), b"A\n");
        assert!(decode(&raw, "domain", "B").is_err());
        raw[8] = 3;
        assert_eq!(decode(&raw, "domain", "a").unwrap(), b"a.test\n");
        raw[8] = 1;
        assert!(decode(&raw, "domain", "a").is_err());
    }
}
