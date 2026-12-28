//! RU-BLOCKED. Downloads and filtered text are transient. Only immutable MRS
//! paths and user changes enter the draft. Search may reuse a compressed RAM copy.
use super::*;
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use regex_lite::Regex;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;

const URL: &str =
    "https://raw.githubusercontent.com/runetfreedom/russia-blocked-geosite/release/ru-blocked.txt";
const MAX: usize = 32 * 1024 * 1024;
const CACHE: &str = "/etc/mihomo/native/geo/domain-";
const ROOT: &str = "/etc/mihomo/rules";
const BASE: &str = "RU-BLOCKED";
const LOCAL: &str = "RU-BLOCKED-LOCAL";
const EXCLUDED: &str = "RU-BLOCKED-EXCLUDED";
static SEARCH: Mutex<Option<(String, Vec<u8>)>> = Mutex::new(None);
static OPERATION: Mutex<()> = Mutex::new(());

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Domains {
    adds: BTreeSet<String>,
    disabled: BTreeSet<String>,
    deleted: BTreeSet<String>,
    answers: BTreeMap<String, String>,
    filters: String,
    source: String,
    digest: String,
    total: usize,
    removed: usize,
    local: String,
    excluded: String,
    cleared: bool,
    override_local: bool,
    override_excluded: bool,
}

fn name(raw: &str) -> Checked<String> {
    let d = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if !d.contains('.') || d.contains('_') || !dns::domain(&d) {
        return Err("Проверьте доменное имя, используйте латиницу или Punycode");
    }
    Ok(d)
}
fn safe_path(path: &str) -> bool {
    path.is_empty()
        || path
            .strip_prefix(CACHE)
            .and_then(|s| s.strip_suffix(".mrs"))
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
}
fn answers(mode: &str) -> bool {
    matches!(mode, "FakeIP" | "RealIP" | "NODOMAIN")
}
impl Domains {
    fn validate(&self) -> Checked<()> {
        if self.adds.len() + self.disabled.len() + self.deleted.len() + self.answers.len() > 8192 {
            return Err("Слишком много локальных доменов");
        }
        for d in self
            .adds
            .iter()
            .chain(&self.disabled)
            .chain(&self.deleted)
            .chain(self.answers.keys())
        {
            if name(d)? != *d {
                return Err("Проверьте домены в черновике");
            }
        }
        if self.answers.values().any(|v| !answers(v))
            || self.removed > self.total
            || self.total > 2_000_000
            || ![&self.local, &self.source, &self.excluded]
                .iter()
                .all(|p| safe_path(p))
        {
            return Err("Повреждены настройки списка доменов");
        }
        if self.digest.len() > 64 || !self.digest.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("Проверьте версию источника");
        }
        patterns(&self.filters)?;
        Ok(())
    }
    fn legacy() -> Checked<Self> {
        let mut d = Self::default();
        for (file, items) in [
            ("add", &mut d.adds),
            ("remove", &mut d.disabled),
            ("delete", &mut d.deleted),
        ] {
            if let Some(raw) = legacy(&format!("local-{file}.txt"), 2 * 1024 * 1024)? {
                for item in raw
                    .lines()
                    .map(str::trim)
                    .filter(|v| !v.is_empty() && !v.starts_with('#'))
                {
                    items.insert(name(item)?);
                }
            }
        }
        d.filters = legacy("filters.txt", 8192)?
            .unwrap_or_default()
            .trim()
            .to_owned();
        if let Ok(raw) = crate::native::read("/etc/mihomo/rules/local-domain-dns.json") {
            d.answers = BTreeMap::deserialize(raw).map_err(|_| "Неверные локальные режимы DNS")?;
        }
        d.validate()?;
        Ok(d)
    }
}
fn legacy(suffix: &str, max: usize) -> Checked<Option<String>> {
    let path = format!("{ROOT}/ru-blocked-{suffix}");
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= max as u64 => std::fs::read_to_string(&path)
            .map(Some)
            .map_err(|_| "Не удалось прочитать старый список доменов"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err("Недоступен исходный список доменов"),
    }
}
fn glob(pattern: &str) -> Checked<String> {
    let mut out = "^".to_owned();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            '[' => {
                out.push('[');
                if chars.peek() == Some(&'!') {
                    chars.next();
                    out.push('^');
                }
                loop {
                    let Some(v) = chars.next() else {
                        return Err("Проверьте диапазон в маске домена");
                    };
                    if v == ']' {
                        out.push(v);
                        break;
                    }
                    if !v.is_ascii_alphanumeric() && !matches!(v, '-' | '.' | '_') {
                        return Err("Недопустимый диапазон в маске");
                    }
                    out.push(v);
                }
            }
            '.' => out.push_str("\\."),
            _ if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') => out.push(c),
            _ => return Err("Допустимы доменные маски или регулярные выражения с префиксом re:"),
        }
    }
    out.push('$');
    Ok(out)
}
fn patterns(expression: &str) -> Checked<Vec<Regex>> {
    if expression.chars().count() > 1500 {
        return Err("Длина фильтра до 1500 символов");
    }
    let mut result = vec![];
    for item in expression
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if item.chars().count() > 300 || result.len() >= 30 {
            return Err("До 30 фильтров по 300 символов");
        }
        let regex = if item.get(..3).is_some_and(|v| v.eq_ignore_ascii_case("re:")) {
            if item.len() == 3 {
                return Err("Пустое регулярное выражение");
            }
            item[3..].to_string()
        } else {
            glob(item)?
        };
        result.push(
            regex_lite::RegexBuilder::new(&regex)
                .size_limit(128 * 1024)
                .case_insensitive(true)
                .build()
                .map_err(|_| "Некорректное или слишком сложное выражение фильтра")?,
        );
    }
    Ok(result)
}
fn downloaded() -> Checked<String> {
    let bytes = crate::fetch::get(URL, &[], MAX)?.0;
    if bytes.len() < 10000 {
        return Err("Список доменов слишком мал. Прежняя версия сохранена");
    }
    String::from_utf8(bytes).map_err(|_| "Не удалось прочитать загруженный список")
}
fn cache(text: &str, digest: &str) {
    let mut compressed = GzEncoder::new(vec![], Compression::fast());
    if compressed.write_all(text.as_bytes()).is_ok() {
        if let Ok(bytes) = compressed.finish() {
            if bytes.len() <= 8 * 1024 * 1024 {
                *SEARCH.lock().unwrap_or_else(|e| e.into_inner()) = Some((digest.into(), bytes));
            }
        }
    }
}
fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}
fn source(data: &Domains, reload: bool) -> Checked<Option<String>> {
    if data.cleared {
        return Ok(None);
    }
    if !data.digest.is_empty() {
        {
            let memory = SEARCH.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((hash, bytes)) = memory.as_ref() {
                if hash == &data.digest {
                    let mut text = String::new();
                    GzDecoder::new(bytes.as_slice())
                        .take(MAX as u64)
                        .read_to_string(&mut text)
                        .map_err(|_| "Не удалось открыть список доменов")?;
                    return Ok(Some(text));
                }
            }
        }
        if let Some(raw) = legacy("source.txt", MAX)? {
            if digest(&raw) == data.digest {
                return Ok(Some(raw));
            }
        }
        if reload {
            let mut text = downloaded()?;
            text.make_ascii_lowercase();
            if digest(&text) != data.digest {
                return Err("Источник обновился. Загрузите новую версию списка в черновик");
            }
            cache(&text, &data.digest);
            return Ok(Some(text));
        }
        return Ok(None);
    }
    legacy("source.txt", MAX)
}
fn parse<'a>(input: &'a str, filters: &[Regex]) -> Checked<(Vec<&'a str>, usize)> {
    let mut domains = Vec::new();
    let mut filtered = 0;
    for line in input.lines() {
        let d = line
            .trim()
            .strip_prefix("domain:")
            .ok_or("Источник содержит строку без domain:")?
            .trim();
        if d.len() > 253
            || d.is_empty()
            || !d
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'-'))
            || !d.as_bytes()[0].is_ascii_alphanumeric()
            || !d.as_bytes()[d.len() - 1].is_ascii_alphanumeric()
        {
            return Err("В источнике есть некорректная запись домена");
        }
        if filters.iter().any(|re| re.is_match(d)) {
            filtered += 1;
        } else {
            domains.push(d);
        }
        if filtered + domains.len() > 2_000_000 {
            return Err("Слишком большой список доменов");
        }
    }
    domains.sort_unstable();
    domains.dedup();
    if filtered > 0 && domains.is_empty() {
        return Err("Фильтры исключили весь источник. Список не изменён");
    }
    Ok((domains, filtered))
}
fn pack<'a>(domains: impl Iterator<Item = &'a str>) -> Checked<String> {
    let mut text = Vec::new();
    for d in domains {
        text.extend_from_slice(b"+.");
        text.extend_from_slice(d.as_bytes());
        text.push(b'\n');
    }
    if text.is_empty() {
        Ok(String::new())
    } else {
        crate::geo::pack(&text, "domain")
    }
}
fn refresh(d: &mut Domains, mut raw: String, remote: bool) -> Checked<()> {
    raw.make_ascii_lowercase();
    let filters = patterns(&d.filters)?;
    let (active, removed) = parse(&raw, &filters)?;
    if remote && active.len() < 1000 {
        return Err("В источнике после фильтрации меньше 1000 доменов, прежний список сохранён");
    }
    d.total = active.len() + removed;
    d.removed = removed;
    d.digest = digest(&raw);
    d.cleared = false;
    cache(&raw, &d.digest);
    d.source = pack(active.into_iter())?;
    Ok(())
}

fn stored(data: &Value) -> Checked<Domains> {
    if data["domains"].is_null() {
        return Domains::legacy();
    }
    let d = Domains::deserialize(&data["domains"]).map_err(|_| "Неверные параметры доменов")?;
    d.validate()?;
    Ok(d)
}
pub(super) fn edit(data: &mut Value, op: &str, args: &Value) -> Checked<()> {
    let _guard = OPERATION
        .try_lock()
        .map_err(|_| "Дождитесь обработки списка доменов")?;
    let mut d = stored(data)?;
    let previous_add = d.adds.clone();
    let previous_excluded: BTreeSet<_> = d.deleted.union(&d.disabled).cloned().collect();
    match op {
        "refresh" => refresh(&mut d, downloaded()?, true)?,
        "filters" => {
            let value = args["filters"].as_str().ok_or("Укажите фильтры")?.trim();
            patterns(value)?;
            let raw = source(&d, true)?;
            d.filters = value.to_owned();
            let remote = !d.digest.is_empty() && d.total >= 1000;
            if let Some(raw) = raw {
                refresh(&mut d, raw, remote)?;
            }
        }
        "clear" => {
            d.source.clear();
            d.digest.clear();
            d.total = 0;
            d.removed = 0;
            d.cleared = true;
            *SEARCH.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        "dns" => {
            let mode = args["mode"].as_str().ok_or("Не задан способ ответа")?;
            let domain = name(args["domain"].as_str().unwrap_or(""))?;
            if mode == "inherit" {
                d.answers.remove(&domain);
            } else if answers(mode) {
                d.answers.insert(domain, mode.into());
            } else {
                return Err("Неверный режим DNS домена");
            }
        }
        "add" | "enable" | "disable" | "delete" => {
            let domains: BTreeSet<_> = args["domain"]
                .as_str()
                .unwrap_or("")
                .split(['\n', '\r', ';', ','])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(name)
                .collect::<Checked<_>>()?;
            if domains.is_empty() {
                return Err("Укажите хотя бы один домен");
            }
            let raw = source(&d, false)?;
            let src = match raw.as_deref() {
                Some(text) => parse(text, &patterns(&d.filters)?)?.0,
                None => vec![],
            };
            for domain in domains {
                let auto = src.binary_search(&domain.as_str()).is_ok();
                match op {
                    "add" | "enable" => {
                        d.deleted.remove(&domain);
                        d.disabled.remove(&domain);
                        if !auto {
                            d.adds.insert(domain);
                        }
                    }
                    "disable" => {
                        d.disabled.insert(domain);
                    }
                    _ => {
                        let was_local = d.adds.remove(&domain);
                        d.disabled.remove(&domain);
                        d.answers.remove(&domain);
                        if auto || !was_local && !d.cleared && raw.is_none() {
                            d.deleted.insert(domain);
                        } else {
                            d.deleted.remove(&domain);
                        }
                    }
                }
            }
        }
        "reset" => {
            if let Some(obj) = data.as_object_mut() {
                obj.remove("domains");
            }
            return Ok(());
        }
        _ => return Err("Нет такого действия с доменами"),
    }
    d.validate()?;
    if d.adds != previous_add {
        d.local = pack(d.adds.iter().map(String::as_str))?;
        d.override_local = true;
    }
    if d.disabled.union(&d.deleted).ne(previous_excluded.iter()) {
        d.excluded = pack(d.disabled.union(&d.deleted).map(String::as_str))?;
        d.override_excluded = true;
    }
    if data.is_null() {
        *data = json!({});
    }
    if !data.is_object() {
        return Err("Неверный черновик доменов");
    }
    data["domains"] = serde_json::to_value(d).map_err(|_| "Не удалось сохранить список доменов")?;
    Ok(())
}

fn collect_services<'a>(
    data: &'a Value,
    expr: &'a Value,
    names: &mut BTreeMap<&'a str, (&'a str, bool)>,
) {
    if matches!(expr["kind"].as_str(), Some("DOMAIN" | "DOMAIN-SUFFIX")) {
        if let Some(d) = expr["value"].as_str() {
            names
                .entry(d)
                .and_modify(|v| v.1 |= data["enabled"] == true)
                .or_insert((
                    data["name"].as_str().unwrap_or("Правило"),
                    data["enabled"] == true,
                ));
        }
    }
    for sub in expr["children"].as_array().into_iter().flatten() {
        collect_services(data, sub, names);
    }
}
fn query(data: &Value, d: &Domains, args: &Value, raw: Option<&str>) -> Checked<Value> {
    let filter = patterns(&d.filters)?;
    let (mut domains, filtered) = match raw {
        Some(text) => parse(text, &filter)?,
        _ => (vec![], d.removed),
    };
    let from_source = domains.len();
    let mut service = BTreeMap::new();
    for row in data["rules"].as_array().into_iter().flatten() {
        collect_services(row, &row["condition"], &mut service);
    }
    for v in d
        .adds
        .iter()
        .chain(&d.disabled)
        .chain(&d.deleted)
        .chain(d.answers.keys())
    {
        domains.push(v);
    }
    domains.extend(service.keys().copied());
    domains.sort_unstable();
    domains.dedup();
    let search = args["query"]
        .as_str()
        .unwrap_or("")
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let origin = args["origin"].as_str().unwrap_or("all");
    let status = args["status"].as_str().unwrap_or("all");
    if search.len() > 253 {
        return Err("Поисковый запрос слишком длинный");
    }
    let mut enabled = 0;
    let mut total = 0;
    let mut count = 0;
    let page = args["page"].as_u64().unwrap_or_default().min(100_000) as usize;
    let mut rows = vec![];
    for host in domains {
        let rule = service.get(host);
        let hidden = d.deleted.contains(host) && rule.is_none();
        let own = d.adds.contains(host);
        let on = rule.map_or_else(|| !d.disabled.contains(host) && !hidden, |item| item.1);
        let kind = if rule.is_some() {
            "service"
        } else if hidden {
            "deleted"
        } else if own {
            "local"
        } else {
            "source"
        };
        if !hidden {
            total += 1;
            enabled += usize::from(on);
        }
        if hidden && origin != "deleted"
            || origin != "all" && kind != origin
            || status == "enabled" && !on
            || status == "disabled" && on
        {
            continue;
        }
        if !search.is_empty()
            && !host.contains(&search)
            && !search.strip_suffix(host).is_some_and(|p| p.ends_with('.'))
        {
            continue;
        }
        if count >= page * 25 && rows.len() < 25 {
            rows.push(
                json!({"domain":host,"origin":kind,"service":rule.map(|r|r.0),"enabled":on,
                "mode":d.answers.get(host).map_or("inherit",String::as_str)}),
            );
        }
        count += 1;
    }
    Ok(
        json!({"ok":true,"total":total,"enabled":enabled,"found":count,"rows":rows,"page":page,
      "source":if raw.is_some(){from_source}else{d.total.saturating_sub(d.removed)},"filtered":filtered,
      "local":d.adds.len(),"disabled":d.disabled.len(),"deleted":d.deleted.len(),
      "filters":d.filters,"missing":raw.is_none(),"reindex":raw.is_none()&&!d.digest.is_empty(),"cleared":d.cleared}),
    )
}
pub(super) fn search(data: &Value, args: &Value) -> Checked<Value> {
    let _guard = OPERATION
        .try_lock()
        .map_err(|_| "Идёт обработка списка доменов")?;
    let d = stored(data)?;
    let mut raw = source(&d, args["reindex"] == true)?;
    if let Some(text) = &mut raw {
        text.make_ascii_lowercase();
    }
    query(data, &d, args, raw.as_deref())
}
fn provider(cfg: &mut Value, key: &str, path: &str) -> Checked<()> {
    if !cfg["rule-providers"].is_null() && !cfg["rule-providers"].is_object() {
        return Err("Неверный список наборов правил");
    }
    if path.is_empty() {
        if cfg["rule-providers"].get(key).is_some() {
            cfg["rule-providers"][key] = json!({"behavior":"domain","type":"inline","payload":[]});
        }
    } else {
        if !safe_path(path) || !Path::new(path).is_file() {
            return Err("Нет файла MRS. Обновите список доменов");
        }
        cfg["rule-providers"][key] =
            json!({"behavior":"domain","type":"file","format":"mrs","path":path});
    }
    Ok(())
}
fn references(text: &str, name: &str) -> bool {
    text.split([',', '(', ')']).any(|token| token == name)
}
fn wire_rules(cfg: &mut Value, d: &Domains, blocked: bool, view: &mut Value) -> Checked<()> {
    let source = cfg["rule-providers"].get(BASE).is_some() && !d.cleared;
    let local = !d.local.is_empty();
    let excluded = !d.excluded.is_empty();
    let rules = cfg["rules"]
        .as_array_mut()
        .ok_or("Отсутствуют правила маршрутизации")?;
    let mut has_source = false;
    let mut has_local = false;
    for rule in rules.iter_mut() {
        let text = rule.as_str().unwrap_or("");
        let original = references(text, BASE);
        let user = references(text, LOCAL);
        has_source |= original;
        has_local |= user;
        let preset =
            blocked && (references(text, "blocked-from-ru") || references(text, "blocked-for-ru"));
        if excluded && (original || user || preset) && !references(text, EXCLUDED) {
            let (expr, route) = text
                .rsplit_once(',')
                .ok_or("Некорректное правило RU-BLOCKED")?;
            *rule = format!("AND,((NOT,((RULE-SET,{EXCLUDED}))),({expr})),{route}").into();
        }
    }
    let at = rules
        .iter()
        .position(|v| {
            v.as_str()
                .is_some_and(|t| t.starts_with("MATCH,") || references(t, BASE))
        })
        .unwrap_or(rules.len());
    let mut extra = vec![];
    for (active, key) in [
        (local && !has_local, LOCAL),
        (
            blocked && source && !has_source && !d.source.is_empty(),
            BASE,
        ),
    ] {
        if active {
            let expression = if excluded {
                format!("AND,((NOT,((RULE-SET,{EXCLUDED}))),(RULE-SET,{key}))")
            } else {
                format!("RULE-SET,{key}")
            };
            extra.push(Value::from(format!("{expression},SELECTOR")));
        }
    }
    rules.splice(at..at, extra.iter().cloned());
    crate::rule_ids::generated(cfg, view, at, &extra)
}
fn wire_dns(cfg: &mut Value, d: &Domains, integrate: bool, blocked: bool) -> Checked<()> {
    let dns = &mut cfg["dns"];
    if !dns.is_object() {
        return Ok(());
    }
    let mut overrides = Vec::new();
    for (host, mode) in &d.answers {
        if mode == "NODOMAIN" {
            if !dns["nameserver-policy"].is_null() && !dns["nameserver-policy"].is_object() {
                return Err("Неверная DNS-политика");
            }
            dns["nameserver-policy"][format!("+.{host}")] = json!(["rcode://name_error"]);
        }
        let target = if mode == "FakeIP" {
            "fake-ip"
        } else {
            "real-ip"
        };
        overrides.push(format!("DOMAIN-SUFFIX,{host},{target}"));
    }
    let explicit = overrides.len();
    if !d.excluded.is_empty() {
        overrides.push(format!("RULE-SET,{EXCLUDED},real-ip"));
    }
    if dns["enhanced-mode"] != "fake-ip" {
        if !d.answers.values().any(|mode| mode == "FakeIP") {
            return Ok(());
        }
        dns["enhanced-mode"] = "fake-ip".into();
        if dns["fake-ip-range"].is_null() {
            dns["fake-ip-range"] = "198.18.0.0/16".into();
        }
        dns["fake-ip-filter-mode"] = "rule".into();
        dns["fake-ip-filter"] = json!(["MATCH,real-ip"]);
    }
    if dns["fake-ip-filter-mode"] != "rule" {
        if !overrides.is_empty() {
            return Err("Выберите режим DNS с правилами FakeIP");
        }
        return Ok(());
    }
    let filters = dns["fake-ip-filter"]
        .as_array_mut()
        .ok_or("Отсутствуют правила DNS")?;
    let mut normal = None;
    for rule in filters.iter().filter_map(Value::as_str) {
        if references(rule, BASE) {
            normal = rule.rsplit_once(',').map(|(_, mode)| mode);
            break;
        }
    }
    if !d.local.is_empty()
        && !filters
            .iter()
            .any(|r| r.as_str().is_some_and(|v| references(v, LOCAL)))
    {
        overrides.push(format!("RULE-SET,{LOCAL},{}", normal.unwrap_or("fake-ip")));
    }
    if integrate && !d.source.is_empty() && normal.is_none() {
        overrides.push(format!("RULE-SET,{BASE},fake-ip"));
    }
    // On the blocked preset, exclusions narrow the provider sets, not the
    // earlier explicit host rules. Keep per-domain DNS overrides first.
    if blocked && !d.excluded.is_empty() {
        let boundary = filters.iter().take_while(|item| {
            item.as_str().is_some_and(|s| s.starts_with("DOMAIN,") || s.starts_with("DOMAIN-SUFFIX,"))
        }).count();
        filters.splice(boundary..boundary, overrides.drain(explicit..).map(Value::from));
    }
    filters.splice(0..0, overrides.into_iter().map(Value::from));
    Ok(())
}

pub(super) fn apply(d: &Domains, cfg: &mut Value, blocked: bool, view: &mut Value) -> Checked<()> {
    d.validate()?;
    // A user may update the dataset while a subscription scenario is active.
    // Preparation alone must not change the routing of unrelated profiles.
    let integrate = blocked
        || cfg["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|rule| references(rule, BASE) || references(rule, LOCAL));
    if integrate && (!d.source.is_empty() || d.cleared) {
        provider(cfg, BASE, &d.source)?;
    }
    if d.override_local {
        provider(cfg, LOCAL, &d.local)?;
    }
    if d.override_excluded {
        provider(cfg, EXCLUDED, &d.excluded)?;
    }
    wire_rules(cfg, d, blocked, view)?;
    wire_dns(cfg, d, integrate, blocked)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_installation_and_search_on_local_only() {
        let mut d = Domains::default();
        let initial = query(&json!({}), &d, &json!({}), None).unwrap();
        assert_eq!(initial["total"], 0);
        assert_eq!(initial["missing"], true);
        d.adds.insert("example.org".into());
        let next = query(&json!({}), &d, &json!({"query":"cdn.example.org"}), None).unwrap();
        assert_eq!(next["rows"][0]["origin"], "local");
        assert_eq!(next["enabled"], 1);
    }
    #[test]
    fn reject_corrupt_or_overfiltered_source() {
        assert!(parse("foo.net\n", &[]).is_err());
        assert!(parse("domain:example.org\n", &patterns("*").unwrap()).is_err());
        assert!(patterns("re:(").is_err());
        assert!(patterns("re:").is_err());
        assert!(patterns(&"*.example.org;".repeat(31)).is_err());
        assert!(name("abc.def,REJECT").is_err());
        assert_eq!(name(" Test.NET. ").unwrap(), "test.net");
        assert!(!safe_path("/etc/mihomo/native/geo/domain-../private.mrs"));
    }
    #[test]
    fn filters_and_pagination() {
        let d = Domains {
            filters: "*.invalid;re:^a[0-9]+[.]net$;cdn[1-3]?.org".into(),
            ..Domains::default()
        };
        let mut raw = "domain:www.invalid\ndomain:a12.net\ndomain:cdn2x.org\n".to_string();
        for n in 10..42 {
            raw.push_str(&format!("domain:host{n}.org\n"));
        }
        let result = query(&json!({}), &d, &json!({"page":1}), Some(&raw)).unwrap();
        assert_eq!(result["total"], 32);
        assert_eq!(result["filtered"], 3);
        assert_eq!(result["rows"].as_array().unwrap().len(), 7);
    }
    #[test]
    fn merged_service_and_exclusion_states() {
        let data = json!({"rules":[{"name":"Video","condition":{"kind":"DOMAIN-SUFFIX","value":"example.net"},"enabled":true}]});
        let mut d = Domains::default();
        d.deleted.insert("deleted.org".into());
        d.disabled.insert("off.org".into());
        let raw = "domain:deleted.org\ndomain:example.net\ndomain:off.org\n";
        let result = query(&data, &d, &json!({}), Some(raw)).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["enabled"], 1);
        assert_eq!(result["rows"][0]["service"], "Video");
        assert_eq!(
            query(&data, &d, &json!({"origin":"deleted"}), Some(raw)).unwrap()["found"],
            1
        );
    }
    #[test]
    fn domain_override_does_not_replace_unrelated_provider() {
        let mut cfg = json!({"rule-providers":{"RU-BLOCKED-LOCAL":{"format":"text","path":"keep.txt"}},
            "rules":["RULE-SET,RU-BLOCKED-LOCAL,SELECTOR","MATCH,DIRECT"],"dns":{"enhanced-mode":"redir-host"}});
        let mut d = Domains::default();
        d.answers.insert("missing.org".into(), "NODOMAIN".into());
        d.answers.insert("fake.org".into(), "FakeIP".into());
        apply(&d, &mut cfg, false, &mut Value::Null).unwrap();
        assert_eq!(
            cfg["dns"]["nameserver-policy"]["+.missing.org"][0],
            "rcode://name_error"
        );
        assert_eq!(
            cfg["dns"]["fake-ip-filter"][0],
            "DOMAIN-SUFFIX,fake.org,fake-ip"
        );
        assert_eq!(
            cfg["dns"]["fake-ip-filter"]
                .as_array()
                .unwrap()
                .last()
                .unwrap(),
            "MATCH,real-ip"
        );
        assert_eq!(cfg["rule-providers"][LOCAL]["path"], "keep.txt");
    }
    #[test]
    fn blocked_exclusions_follow_explicit_hosts_but_precede_provider_sets() {
        let mut d = Domains { excluded:"test".into(), ..Domains::default() };
        d.answers.insert("real.example".into(),"RealIP".into());
        let mut cfg = json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule",
            "fake-ip-filter":["DOMAIN-SUFFIX,manual.example,fake-ip",
                "RULE-SET,blocked-from-ru,fake-ip","MATCH,real-ip"]}});
        let mut other = cfg.clone();
        wire_dns(&mut cfg, &d, true, true).unwrap();
        assert_eq!(cfg["dns"]["fake-ip-filter"],json!([
            "DOMAIN-SUFFIX,real.example,real-ip","DOMAIN-SUFFIX,manual.example,fake-ip",
            "RULE-SET,RU-BLOCKED-EXCLUDED,real-ip","RULE-SET,blocked-from-ru,fake-ip","MATCH,real-ip"
        ]));
        wire_dns(&mut other, &d, true, false).unwrap();
        assert_eq!(other["dns"]["fake-ip-filter"][1],"RULE-SET,RU-BLOCKED-EXCLUDED,real-ip");
    }
    #[test]
    fn exclusion_changes_the_predicate_but_not_its_identity() {
        let rules = json!(["RULE-SET,blocked-from-ru,SELECTOR","MATCH,DIRECT"]);
        let mut cfg = json!({"rules": rules});
        let mut view = json!({"source_rules":rules,"settings":{}});
        crate::rule_ids::scenario("s", &mut cfg, &mut view).unwrap();
        let ids = cfg["uvpnc-rule-ids"][""].clone();
        let domains = Domains {excluded:"test".into(),local:"local".into(),..Domains::default()};
        wire_rules(&mut cfg, &domains, true, &mut view).unwrap();
        assert!(cfg["rules"][0].as_str().unwrap().starts_with("AND,"));
        let result = &cfg["uvpnc-rule-ids"][""];
        assert_eq!(ids[0],result[0]);
        assert_eq!(ids[1],result[2]);
        assert_ne!(ids[0],result[1]);
        crate::rule_ids::verify(&cfg).unwrap();
    }
    #[test]
    fn local_rule_without_base_and_avoid_duplicate_exclusion() {
        let mut cfg = json!({"rules":["RULE-SET,other,DIRECT","MATCH,DIRECT"]});
        let d = Domains {
            local: "packed".into(),
            excluded: "packed".into(),
            ..Domains::default()
        };
        wire_rules(&mut cfg, &d, false, &mut Value::Null).unwrap();
        let once = cfg.clone();
        wire_rules(&mut cfg, &d, false, &mut Value::Null).unwrap();
        assert_eq!(cfg, once);
        assert_eq!(cfg["rules"][0], "RULE-SET,other,DIRECT");
        assert_eq!(
            cfg["rules"][1],
            "AND,((NOT,((RULE-SET,RU-BLOCKED-EXCLUDED))),(RULE-SET,RU-BLOCKED-LOCAL)),SELECTOR"
        );
    }
}
