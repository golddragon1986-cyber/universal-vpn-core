//! Membership checks over the selected candidate, including unsaved edits.
//! The client supplies only the search term. No URL fetches or resolved paths
//! are returned, and no expanded ruleset is written to the data volume.
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::Read;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

type Checked<T> = Result<T, &'static str>;
const BAD_QUERY: &str = "Введите IP-адрес или домен без схемы и пути";
const ROOT: &str = "/etc/mihomo";
const MAX_FILE: u64 = 64 * 1024 * 1024;
const MAX_YAML: u64 = 4 * 1024 * 1024;
const MAX_CACHED: usize = 6 * 1024 * 1024;

#[derive(Debug)]
enum Query {
    Count,
    Ip(IpAddr),
    Domain(String),
}

impl Query {
    fn parse(raw: &str) -> Checked<Self> {
        let q = raw.trim();
        if q.is_empty() {
            return Ok(Self::Count);
        }
        if let Ok(ip) = q.parse() {
            return Ok(Self::Ip(ip));
        }
        if q.len() > 1024
            || q.chars()
                .any(|c| c.is_ascii() && !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-'))
        {
            return Err(BAD_QUERY);
        }
        let url::Host::Domain(name) = url::Host::parse(q).map_err(|_| BAD_QUERY)? else {
            return Err(BAD_QUERY);
        };
        let name = name.strip_suffix('.').unwrap_or(&name);
        if name.len() > 253
            || name.split('.').any(|label| {
                label.is_empty()
                    || label.len() > 63
                    || label.starts_with('-')
                    || label.ends_with('-')
                    || !label
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
        {
            return Err(BAD_QUERY);
        }
        Ok(Self::Domain(name.to_owned()))
    }

    fn matches(&self, behavior: &str, line: &str) -> Option<bool> {
        if matches!(self, Self::Count) {
            return Some(false);
        }
        match (self, behavior) {
            (Self::Domain(name), "domain") => Some(domain_entry(name, line)),
            (Self::Ip(ip), "ipcidr") => in_prefix(*ip, line),
            (_, "domain" | "ipcidr") => Some(false),
            (_, "classical") => {
                let (kind, raw) = line.split_once(',')?;
                let value = raw.trim();
                match (self, kind.trim()) {
                    (Self::Domain(name), "DOMAIN") => {
                        Some(name.eq_ignore_ascii_case(value.trim_end_matches('.')))
                    }
                    (Self::Domain(name), "DOMAIN-SUFFIX") => {
                        Some(suffix(name, value.trim_start_matches('.'), true))
                    }
                    (Self::Domain(name), "DOMAIN-KEYWORD") => {
                        Some(name.contains(&value.to_ascii_lowercase()))
                    }
                    (Self::Domain(name), "DOMAIN-REGEX") if value.len() <= 4096 => {
                        regex_lite::Regex::new(value).ok().map(|r| r.is_match(name))
                    }
                    (Self::Ip(ip), "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR") => {
                        in_prefix(*ip, value.strip_suffix(",no-resolve").unwrap_or(value))
                    }
                    (
                        Self::Ip(_),
                        "DOMAIN" | "DOMAIN-SUFFIX" | "DOMAIN-KEYWORD" | "DOMAIN-REGEX",
                    )
                    | (Self::Domain(_), "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR")
                    | (_, "NETWORK" | "PROTOCOL" | "DST-PORT" | "SRC-PORT") => Some(false),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

fn in_prefix(ip: IpAddr, value: &str) -> Option<bool> {
    let (addr, len) = value
        .trim()
        .split_once('/')
        .map_or((value.trim(), None), |(a, b)| (a, Some(b)));
    let network = addr.parse::<IpAddr>().ok()?;
    let bits = if network.is_ipv4() { 32 } else { 128 };
    let prefix = match len {
        Some(v) => v.parse::<u32>().ok().filter(|n| *n <= bits)?,
        None => bits,
    };
    let (a, b) = match (ip, network) {
        (IpAddr::V4(a), IpAddr::V4(b)) => (u32::from(a) as u128, u32::from(b) as u128),
        (IpAddr::V6(a), IpAddr::V6(b)) => (u128::from(a), u128::from(b)),
        _ => return Some(false),
    };
    Some(prefix == 0 || (a >> (bits - prefix)) == (b >> (bits - prefix)))
}

fn suffix(name: &str, value: &str, root: bool) -> bool {
    let v = value.trim_end_matches('.');
    if v.is_empty() || name.len() < v.len() {
        return false;
    }
    let offset = name.len() - v.len();
    (if offset == 0 {
        root
    } else {
        name.as_bytes()[offset - 1] == b'.'
    }) && name[offset..].eq_ignore_ascii_case(v)
}

fn domain_entry(name: &str, value: &str) -> bool {
    // MRS "+." covers the apex and descendants. A leading dot excludes the apex.
    let v = value.trim_end_matches('.');
    if let Some(base) = v.strip_prefix("+.") {
        return suffix(name, base, true);
    }
    if let Some(base) = v.strip_prefix('.') {
        return suffix(name, base, false);
    }
    if v.contains('*') {
        let mut labels = name.rsplit('.');
        return v.rsplit('.').all(|part| {
            labels
                .next()
                .is_some_and(|label| part == "*" || part.eq_ignore_ascii_case(label))
        }) && labels.next().is_none();
    }
    v.eq_ignore_ascii_case(name)
}

#[derive(Default, Debug, PartialEq)]
struct ResultSet {
    count: usize,
    matched: bool,
    incomplete: bool,
}
impl ResultSet {
    fn visit(&mut self, query: &Query, behavior: &str, value: &str) {
        let line = value.trim();
        if line.is_empty() || line.starts_with('#') {
            return;
        }
        self.count += 1;
        if !self.matched {
            if let Some(hit) = query.matches(behavior, line) {
                self.matched = hit
            } else {
                self.incomplete = true
            }
        }
    }
}

fn allowed(path: &str) -> bool {
    let valid_root = [
        "native/geo/",
        "rules/network-policy/",
        "rules/geodata-services/",
        "geodata/",
        "geoip-mrs/",
        "geosite-mrs/",
        "profile-runtime/geoip-mrs/",
        "profile-runtime/geosite-mrs/",
    ]
    .iter()
    .any(|root| path.starts_with(*root))
        || matches!(
            path,
            "rules/router-ip.yaml"
                | "rules/telegram-ip.yaml"
                | "rules/ru-blocked-domain.txt"
                | "rules/ru-blocked-mihomo.mrs"
                | "rules/ru-blocked-local.txt"
                | "rules/ru-blocked-excluded.txt"
        )
        || path.starts_with("rules/") && path.ends_with(".mrs");
    valid_root
        && path.len() <= 512
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
        })
        && matches!(
            path.rsplit_once('.'),
            Some((_, "mrs" | "yaml" | "yml" | "text" | "txt" | "list"))
        )
}

fn local(root: &Path, raw: &str) -> Option<PathBuf> {
    let relative = raw
        .strip_prefix("/etc/mihomo/")
        .or_else(|| raw.strip_prefix("./"))
        .unwrap_or(raw);
    if !allowed(relative) {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let full = root.join(relative).canonicalize().ok()?;
    let actual = full.strip_prefix(&root).ok()?.to_str()?.replace('\\', "/");
    allowed(&actual).then_some(full)
}

fn read_file(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let f = std::fs::File::open(path).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == meta.len()).then_some(bytes)
}

// Keep at most a few MiB of decoded rows. A large provider is streamed and
// only its count survives. Repeated UI requests cannot start parallel decoders.
struct Cached {
    path: PathBuf,
    modified: SystemTime,
    size: u64,
    behavior: String,
    records: Option<String>,
    count: usize,
}
impl Cached {
    fn bytes(&self) -> usize {
        self.records.as_ref().map_or(0, String::capacity)
    }
}
static CACHE: Mutex<VecDeque<Cached>> = Mutex::new(VecDeque::new());

fn scan_mrs(path: &Path, query: &Query, behavior: &str) -> Option<ResultSet> {
    let mut cache = CACHE.lock().ok()?;
    let meta = path.metadata().ok()?;
    let modified = meta.modified().ok()?;
    let size = meta.len();
    let mut result = ResultSet::default();
    let index = cache
        .iter()
        .position(|v| v.path == path && v.behavior == behavior);
    if let Some(i) = index {
        let entry = cache.remove(i)?;
        if entry.modified == modified && entry.size == size {
            if matches!(
                (query, behavior),
                (Query::Count, _) | (Query::Domain(_), "ipcidr") | (Query::Ip(_), "domain")
            ) {
                result.count = entry.count;
                cache.push_back(entry);
                return Some(result);
            }
            if let Some(lines) = &entry.records {
                for line in lines.lines() {
                    result.visit(query, behavior, line)
                }
                cache.push_back(entry);
                return Some(result);
            }
        }
    }
    let bytes = read_file(path, MAX_FILE)?;
    let mut records = Some(String::new());
    crate::geo::visit_mrs(&bytes, behavior, |line| {
        result.visit(query, behavior, line);
        if let Some(buf) = &mut records {
            if buf.len() + line.len() + 1 <= MAX_CACHED / 3 {
                buf.push_str(line);
                buf.push('\n')
            } else {
                records = None
            }
        }
    })
    .ok()?;
    let after = path.metadata().ok()?;
    if after.len() != size || after.modified().ok()? != modified {
        return None;
    }
    let entry = Cached {
        path: path.to_owned(),
        modified,
        size,
        behavior: behavior.into(),
        records,
        count: result.count,
    };
    while cache.len() >= 256
        || cache.iter().map(Cached::bytes).sum::<usize>() + entry.bytes() > MAX_CACHED
    {
        cache.pop_front()?;
    }
    cache.push_back(entry);
    Some(result)
}

fn visit_text(bytes: &[u8], yaml: bool, mut emit: impl FnMut(&str)) -> Option<()> {
    if yaml {
        let doc: Value = serde_yaml::from_slice(bytes).ok()?;
        match doc.get("payload")? {
            Value::Null => {}
            Value::Array(lines) => {
                for line in lines {
                    emit(line.as_str()?)
                }
            }
            _ => return None,
        }
    } else {
        for line in std::str::from_utf8(bytes).ok()?.lines() {
            emit(line)
        }
    }
    Some(())
}

fn scan_text(bytes: &[u8], query: &Query, kind: &str, yaml: bool) -> Option<ResultSet> {
    let mut result = ResultSet::default();
    visit_text(bytes,yaml,|line|result.visit(query,kind,line))?;
    Some(result)
}

// Enumerate only installed, path-checked providers from the compiled rule table.
// A domain refresh must never fetch data or follow a browser-provided path.
pub(crate) fn visit_domains(provider:&Value, emit:impl FnMut(&str))->Option<()> {
    let kind=provider["behavior"].as_str()?;
    if !matches!(kind,"domain"|"classical"){return None}
    visit_entries(provider,emit)
}

pub(crate) fn visit_entries(provider:&Value, mut emit:impl FnMut(&str))->Option<()> {
    let kind=provider["behavior"].as_str()?;
    if !matches!(kind,"domain"|"ipcidr"|"classical"){return None}
    match provider["type"].as_str()? {
        "inline"=>{
            for item in provider["payload"].as_array()? {emit(item.as_str()?)}
            Some(())
        }
        "file"=>{
            let file=local(Path::new(ROOT),provider["path"].as_str()?)?;
            let ext=file.extension()?.to_str()?;
            let format=provider["format"].as_str().unwrap_or(ext);
            match (format,ext) {
                ("mrs","mrs") if matches!(kind,"domain"|"ipcidr")=>{
                    let bytes=read_file(&file,MAX_FILE)?;
                    crate::geo::visit_mrs(&bytes,kind,emit).ok()
                }
                ("yaml"|"yml","yaml"|"yml")=>visit_text(&read_file(&file,MAX_YAML)?,true,emit),
                ("text"|"txt"|"list","txt"|"text"|"list")=>visit_text(&read_file(&file,MAX_YAML)?,false,emit),
                _=>None,
            }
        }
        _=>None
    }
}

fn scan(root: &Path, provider: &Value, query: &Query) -> Option<ResultSet> {
    let kind = provider["behavior"].as_str()?;
    if !matches!(kind, "domain" | "ipcidr" | "classical") {
        return None;
    }
    let mut result = ResultSet::default();
    match provider["type"].as_str()? {
        "inline" => {
            for line in provider["payload"].as_array()? {
                result.visit(query, kind, line.as_str()?)
            }
        }
        "file" => {
            let file = local(root, provider["path"].as_str()?)?;
            let meta = file.metadata().ok()?;
            if !meta.is_file() || meta.len() > MAX_FILE {
                return None;
            }
            let ext = file.extension()?.to_str()?;
            let fmt = provider["format"].as_str().unwrap_or(ext);
            let yaml = match fmt {
                "mrs" if ext == "mrs" => return scan_mrs(&file, query, kind),
                "yaml" | "yml" if matches!(ext, "yaml" | "yml") => true,
                "text" | "txt" | "list" if matches!(ext, "txt" | "text" | "list") => false,
                _ => return None,
            };
            let bytes = read_file(&file, if yaml { MAX_YAML } else { MAX_FILE })?;
            return scan_text(&bytes, query, kind, yaml);
        }
        _ => return None,
    }
    Some(result)
}

pub(crate) fn lookup(base: &Value, args: &Value) -> Checked<Value> {
    search(Path::new(ROOT), base, args)
}

pub(crate) fn guest_lookup(providers:&[(String,std::sync::Arc<Value>)],raw:&str,
    visible:impl Fn(&str,&str)->bool)->Checked<Value>{
    let query=Query::parse(raw)?;
    let mut matches=Vec::new();
    let mut unavailable=Vec::new();
    let mut counts=json!({});
    for (id,provider) in providers{
        let kind=provider["behavior"].as_str().unwrap_or_default();
        let mut result=ResultSet::default();
        let ok=visit_entries(provider,|line|{
            let line=line.trim();
            if visible(line,kind){result.visit(&query,kind,line)}
        });
        if ok.is_none(){unavailable.push(id);continue}
        counts[id]=result.count.into();
        if result.matched{matches.push(id)}else if result.incomplete{unavailable.push(id)}
    }
    Ok(json!({"ok":true,"matches":matches,"counts":counts,"unavailable":unavailable}))
}

fn search(root: &Path, cfg: &Value, args: &Value) -> Checked<Value> {
    let query = Query::parse(
        args.get("query")
            .map_or(Some(""), Value::as_str)
            .ok_or(BAD_QUERY)?,
    )?;
    let mut matches = Vec::new();
    let mut unavailable = Vec::new();
    let mut counts = json!({});
    for (id, provider) in cfg["rule-providers"].as_object().into_iter().flatten() {
        if id.is_empty()
            || id.len() > 256
            || id.chars().any(char::is_control)
            || matches!(id.as_str(), "__proto__" | "constructor" | "prototype")
        {
            continue;
        }
        if let Some(result) = scan(root, provider, &query) {
            counts[id] = result.count.into();
            if result.matched {
                matches.push(id)
            } else if result.incomplete {
                unavailable.push(id)
            }
        } else {
            unavailable.push(id)
        }
    }
    Ok(json!({"ok":true,"matches":matches,"counts":counts,"unavailable":unavailable}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn hit(query: &str, behavior: &str, line: &str) -> bool {
        Query::parse(query)
            .unwrap()
            .matches(behavior, line)
            .unwrap()
    }
    #[test]
    fn exact_suffix_and_idn_are_label_aware() {
        assert!(hit("WWW.Example.org.", "domain", "+.example.org"));
        assert!(hit("example.org", "domain", "+.example.org"));
        assert!(hit("test.example.org", "domain", ".example.org"));
        assert!(!hit("example.org", "domain", ".example.org"));
        assert!(!hit("notexample.org", "domain", "+.example.org"));
        assert!(!hit("a.example.org", "domain", "example.org"));
        assert!(hit("x.example.org", "domain", "*.example.org"));
        assert!(!hit("x.y.example.org", "domain", "*.example.org"));
        assert!(hit("ПРИМЕР.РФ", "domain", "xn--e1afmkfd.xn--p1ai"));
        for invalid in [
            "https://example.org",
            "a..b",
            "127.1",
            "300.0.0.1",
            "a/b",
            "a%2fb",
            "name:443",
            "*.example.org",
        ] {
            assert!(Query::parse(invalid).is_err(), "{invalid}");
        }
    }
    #[test]
    fn prefixes_include_edges_without_crossing_families() {
        assert!(hit("192.0.2.255", "ipcidr", "192.0.2.0/24"));
        assert!(hit("192.0.2.1", "ipcidr", "192.0.2.1"));
        assert!(!hit("192.0.3.0", "ipcidr", "192.0.2.0/24"));
        assert!(hit(
            "192.0.2.1",
            "classical",
            "IP-CIDR,192.0.2.0/24,no-resolve"
        ));
        assert!(hit("2001:db8::1", "ipcidr", "::/0"));
        assert!(!hit("2001:db8::1", "ipcidr", "0.0.0.0/0"));
        assert!(hit("2001:db8::1", "classical", "IP-CIDR6,2001:db8::/32"));
        assert_eq!(in_prefix("127.0.0.1".parse().unwrap(), "0.0.0.0/33"), None);
    }
    #[test]
    fn lookup_never_accepts_paths_from_request_or_leaks_source() {
        let cfg = json!({"rule-providers":{
            "sites":{"type":"inline","behavior":"classical","payload":["DOMAIN,exact.test","DOMAIN-SUFFIX,cdn.test","DOMAIN-KEYWORD,media","DOMAIN-REGEX,^node[0-9]+[.]test$"]},
            "local":{"type":"inline","behavior":"domain","payload":["+.cdn.test"]},
            "empty":{"type":"inline","behavior":"domain","payload":[]},
            "foreign":{"type":"http","behavior":"domain","url":"https://invalid.test"},
            "bad":{"type":"file","behavior":"domain","path":"../private.txt"},
            "broken":{"type":"inline","behavior":"classical","payload":["DOMAIN-REGEX,["]}
        }});
        let found = lookup(&cfg, &json!({"query":"x.cdn.test","path":"never-open.txt"})).unwrap();
        assert_eq!(found["matches"], json!(["sites", "local"]));
        assert_eq!(found["unavailable"], json!(["foreign", "bad", "broken"]));
        assert_eq!(found["counts"]["local"], 1);
        assert_eq!(found["counts"]["sites"], 4);
        assert_eq!(found["counts"]["empty"], 0);
        assert!(!found.to_string().contains(".txt") && !found.to_string().contains("https:"));
        for q in ["node12.test", "a.media.test", "exact.test"] {
            let result = lookup(&cfg, &json!({"query":q})).unwrap();
            assert_eq!(result["matches"], json!(["sites"]));
        }
        let counts = lookup(&cfg, &json!({})).unwrap();
        assert_eq!(counts["matches"], json!([]));
        assert_eq!(counts["counts"]["sites"], 4);
    }
    #[test]
    fn local_sets_only() {
        for name in [
            "native/geo/domain-abcd.mrs",
            "profile-runtime/geoip-mrs/v1-abc/example.mrs",
            "rules/geodata-services/geo.text",
            "rules/router-ip.yaml",
            "rules/telegram-ip.yaml",
        ] {
            assert!(allowed(name))
        }
        for name in [
            "../secret.txt",
            "rules/../private.txt",
            "/etc/passwd",
            "rules/.hidden.txt",
            "rules/users.json",
            "rules/user-proxies.yaml",
            "rules/users.txt",
            "profile-runtime/user/secret.txt",
            "rules/a\\b.mrs",
            "rules/http://invalid.mrs",
            "native/run.json",
        ] {
            assert!(!allowed(name))
        }
    }

    #[test]
    fn router_yaml_and_local_text_preserve_counts() {
        let search = Query::parse("192.0.2.35").unwrap();
        let data = b"payload:\n  - IP-CIDR,192.0.2.0/24,no-resolve\n  - IP-CIDR,192.0.3.0/24\n";
        let result = scan_text(data, &search, "classical", true).unwrap();
        assert_eq!(
            result,
            ResultSet {
                matched: true,
                count: 2,
                incomplete: false
            }
        );
        assert_eq!(
            scan_text(b"payload:\n", &search, "classical", true),
            Some(ResultSet::default())
        );
        assert!(scan_text(b"other: unrelated", &search, "classical", true).is_none());
        assert!(scan_text(b"payload: [false]", &search, "classical", true).is_none());
        let search = Query::parse("cdn.example.org").unwrap();
        let data = b" # generated\r\n +.example.org \r\n\r\nexact.test\n";
        let result = scan_text(data, &search, "domain", false).unwrap();
        assert_eq!(
            result,
            ResultSet {
                matched: true,
                count: 2,
                incomplete: false
            }
        );
        assert_eq!(scan_text(b"\xff", &search, "domain", false), None);
    }
}
