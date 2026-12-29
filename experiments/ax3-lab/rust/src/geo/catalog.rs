//! Server-side GeoDAT, MRS and rule-set explorer. Never accept a path from a request.
use super::*;
use crate::native;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::BTreeSet;
use std::net::IpAddr;

const NO_SET: &str = "Набор не найден в выбранном источнике";
const MAX_UPLOAD: usize = 8 * 1024 * 1024;

fn valid_url(value: &str) -> bool {
    if value.len() > 2048 || value.trim() != value || value.contains(['\n', '\r', '\0']) {
        return false;
    }
    url::Url::parse(value).is_ok_and(|v| {
        v.scheme() == "https"
            && v.has_host()
            && v.username().is_empty()
            && v.password().is_none()
            && v.fragment().is_none()
    })
}
pub(super) fn urls(row: &Value) -> Checked<Vec<&str>> {
    let mut list = vec![s(&row["url"])];
    if let Some(mirrors) = row.get("mirrors") {
        let mirrors = mirrors
            .as_array()
            .filter(|v| v.len() <= 6)
            .ok_or("Укажите до 6 зеркал")?;
        for m in mirrors {
            if !list.contains(&s(m)) {
                list.push(s(m))
            }
        }
    }
    if list.iter().all(|v| valid_url(v)) {
        Ok(list)
    } else {
        Err("Укажите HTTPS-адрес источника без логина и пароля")
    }
}
pub(crate) fn registration(row: &Value) -> bool {
    row["registered"] == true
        && matches!(s(&row["kind"]), "domain" | "ipcidr")
        && matches!(row["category"].as_str(), Some("" | "*"))
        && urls(row).is_ok()
        && row.as_object().is_some_and(|o| {
            o.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "url" | "kind" | "mirrors" | "registered" | "category"
                )
            })
        })
}
// The same weekly index as panel 0.7.3. Search terms never leave this host.
// The downloaded SQLite file supplies names and counts only, never URLs.
mod meta {
    mod ram;
    use super::*;
    use rusqlite::{Connection, OpenFlags};
    use std::{fs, io::Read};

    const INDEX_URL: &str = "https://raw.githubusercontent.com/golddragon1986-cyber/universal-vpn-core/main/data/geodata-search.sqlite.gz";
    const BASE: &str = "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo";
    const INVALID: &str = "Не удалось прочитать индекс MetaCubeX";
    const WRITE: &str = "Не удалось сохранить индекс MetaCubeX. Проверьте свободное место";
    const LIMIT: u64 = 256 * 1024 * 1024;
    const ESTIMATE: u64 = 18_153_472;
    static LOCK: Mutex<()> = Mutex::new(());

    fn open(path: &Path) -> Checked<Connection> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| INVALID)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA cache_size=-1024;")
            .map_err(|_| INVALID)?;
        Ok(db)
    }

    struct Scratch<'a>(&'a Path);
    impl Drop for Scratch<'_> {
        fn drop(&mut self) { let _ = fs::remove_file(self.0); }
    }

    fn unpack(raw: &[u8], path: &Path, ram_only: bool) -> Checked<Connection> {
        // Single gzip member under 256 MiB. Never trust ISIZE to bound
        // decompression on its own or write past the checked allocation.
        let last = raw.last_chunk::<4>().ok_or(INVALID)?;
        let expected = u32::from_le_bytes(*last) as u64;
        if !(1..=LIMIT).contains(&expected) {
            return Err(INVALID);
        }
        if ram_only {
            ram::check(expected, 0)?;
        } else {
            crate::storage::Target::Data.check(expected)?;
        }
        let mut gz = flate2::read::GzDecoder::new(raw);
        let mut opts = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.write(true).create_new(true).open(path).map_err(|_| WRITE)?;
        let scratch = ram_only.then(|| Scratch(path));
        let size = std::io::copy(&mut (&mut gz).take(expected), &mut file).map_err(|_| WRITE)?;
        if size != expected || gz.read(&mut [0]).map_err(|_| INVALID)? != 0 {
            return Err(INVALID);
        }
        file.sync_all().map_err(|_| WRITE)?;
        drop(file);
        let db = open(path)?;
        if ram_only {
            drop(scratch);
            db.execute_batch("PRAGMA temp_store=MEMORY;").map_err(|_| INVALID)?;
        }
        let check: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
            .map_err(|_| INVALID)?;
        if check != "ok" {
            return Err(INVALID);
        }
        for sql in [
            "SELECT kind,name,count FROM categories LIMIT 1",
            "SELECT category,value,mode FROM domains LIMIT 1",
        ] {
            db.query_row(sql, [], |_| Ok(())).map_err(|_| INVALID)?;
        }
        Ok(db)
    }

    fn with_index<T>(args: &Value, force: bool, read: impl FnOnce(&Connection, bool) -> Checked<T>) -> Checked<T> {
        let route = s(&args["download_route"]);
        if !matches!(route, "" | "DIRECT" | "SELECTOR") {
            return Err("Неизвестный маршрут загрузки GeoDAT");
        }
        if args["index_storage"] == "ram" {
            return ram::query(route, force, read);
        }
        if !args["index_storage"].is_null() && args["index_storage"] != "disk" {
            return Err(INVALID);
        }
        let (db, stale) = index(route,force)?;
        read(&db,stale)
    }

    fn index(route: &str, force: bool) -> Checked<(Connection, bool)> {
        let _lock = LOCK.lock().map_err(|_| INVALID)?;
        let path = Path::new(CACHE).join("geodata-search.sqlite");
        let fresh = path.metadata().and_then(|m| m.modified()).ok()
            .and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < 7 * 86400);
        if fresh && !force {
            return Ok((open(&path)?, false));
        }
        fs::create_dir_all(CACHE).map_err(|_| WRITE)?;
        let tmp = path.with_extension("sqlite.part");
        let _ = fs::remove_file(&tmp);
        let update = (|| {
            let _writer = crate::storage::writer()?;
            // Until the gzip trailer arrives use the existing SQLite file
            // or the size of the index shipped with this release.
            let estimate = path.metadata().map(|m| m.len()).unwrap_or(ESTIMATE);
            crate::storage::Target::Data.check(estimate)?;
            let (raw, _) = fetch::geodata(INDEX_URL, MAX, route, true)?;
            unpack(&raw, &tmp, false)?;
            fs::rename(&tmp, &path).map_err(|_| WRITE)
        })();
        if let Err(e) = update {
            let _ = fs::remove_file(&tmp);
            if force || !path.is_file() || crate::storage::fatal(e) {
                return Err(e);
            }
            return Ok((open(&path)?, true));
        }
        Ok((open(&path)?, false))
    }

    fn valid(kind: &str, name: &str) -> bool {
        matches!(kind, "geosite" | "geoip")
            && (1..=128).contains(&name.len())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"._!@-".contains(&c))
            && !matches!(name, "." | "..")
    }
    fn terms(q: &str) -> Checked<(String,String)> {
        let raw = q.trim().to_lowercase();
        let err = "Введите название категории или домен до 253 символов";
        if raw.chars().count() > 253 || raw.chars().any(char::is_control) {
            return Err(err);
        }
        let host = if raw.starts_with("https://") || raw.starts_with("http://") {
            url::Url::parse(&raw).ok().and_then(|u| u.host_str().map(str::to_owned)).ok_or(err)?
        } else {
            raw
        };
        let name = host.strip_prefix("geosite:").or_else(|| host.strip_prefix("geoip:"))
            .unwrap_or(&host).trim();
        if name.is_empty() {
            return Err(err);
        }
        let domain = host.trim_start_matches("*.").trim_end_matches('.');
        let domain = match url::Host::parse(domain) {
            Ok(url::Host::Domain(v)) if v.len() <= 253 && v.contains('.') => v,
            _ => String::new(),
        };
        Ok((name.into(),domain))
    }

    // Prefer exact names, then partial names. For domains, try exact and suffix
    // rules first, then a literal substring. Both kinds share a category name.
    const SEARCH: &str = "
        WITH RECURSIVE suffix(s) AS (
          SELECT ?2 WHERE ?2 != ''
          UNION ALL SELECT substr(s,instr(s,'.')+1) FROM suffix WHERE instr(s,'.')>0
        ), names AS (
          SELECT DISTINCT lower(name) AS tag,
            CASE WHEN name=?1 COLLATE NOCASE THEN 0 ELSE 1 END AS rank
          FROM categories WHERE instr(lower(name),?1)>0
          ORDER BY rank, instr(lower(name),?1)=1 DESC, tag LIMIT 80
        ), selected AS (
          SELECT * FROM names WHERE rank=0 OR NOT EXISTS(SELECT 1 FROM names WHERE rank=0)
        ), direct AS (
          SELECT DISTINCT lower(category) AS tag FROM domains
          WHERE value COLLATE NOCASE IN (SELECT s FROM suffix)
            AND (mode='suffix' OR (mode='exact' AND value=?2 COLLATE NOCASE))
          ORDER BY tag LIMIT 80
        ), partial AS (
          SELECT DISTINCT lower(category) AS tag FROM domains
          WHERE NOT EXISTS(SELECT 1 FROM direct)
            AND (?2!='' OR NOT EXISTS(SELECT 1 FROM names WHERE rank=0))
            AND instr(lower(value),?1)>0
          ORDER BY tag LIMIT 80
        ), hits AS (
          SELECT * FROM selected UNION ALL SELECT tag,2 FROM direct UNION ALL SELECT tag,2 FROM partial
        )
        SELECT c.kind,c.name,c.count,min(rank) FROM hits
        JOIN categories c ON c.name=hits.tag COLLATE NOCASE
        GROUP BY c.kind,c.name COLLATE NOCASE
        ORDER BY min(rank),lower(c.name),c.kind LIMIT 100";

    fn find(db: &Connection, query: &(String,String)) -> Checked<Vec<Value>> {
        let mut stmt = db.prepare(SEARCH).map_err(|_| INVALID)?;
        let mut rows = stmt.query([&query.0,&query.1]).map_err(|_| INVALID)?;
        let mut results = Vec::new();
        while let Some(row) = rows.next().map_err(|_| INVALID)? {
            let kind: String = row.get(0).map_err(|_| INVALID)?;
            let name: String = row.get(1).map_err(|_| INVALID)?;
            let count: u64 = row.get(2).map_err(|_| INVALID)?;
            let rank: u8 = row.get(3).map_err(|_| INVALID)?;
            if !valid(&kind,&name) || count == 0 {
                continue;
            }
            let reason = match rank {
                0 => "Точное совпадение категории",
                1 => "Совпадение в названии категории",
                _ if kind == "geoip" => "IP-набор с тем же названием",
                _ => "Совпадение по домену",
            };
            results.push(json!({"kind":kind,"name":name,"count":count,"match":reason}));
        }
        Ok(results)
    }

    pub(super) fn search(args: &Value) -> Checked<Value> {
        let q = terms(s(&args["query"]))?;
        with_index(args, args["refresh"] == true, |db,stale| {
            Ok(json!({"results":find(db,&q)?,"stale":stale,"index":"MetaCubeX",
                "index_storage":if args["index_storage"]=="ram" {"ram"} else {"disk"}}))
        })
    }

    fn provider(db: &Connection, kind: &str, name: &str, route: &str) -> Checked<Value> {
        db.query_row("SELECT 1 FROM categories WHERE kind=?1 AND name=?2 AND count>0",
            [kind, name], |_| Ok(())).map_err(|_| NO_SET)?;
        let slug = name.replace('!', "%21").replace('@', "%40");
        Ok(json!({"kind":if kind=="geosite" {"domain"} else {"ipcidr"}, "category":"*",
            "url":format!("{BASE}/{kind}/{slug}.mrs"), "download_route":route}))
    }
    pub(super) fn source(args: &Value) -> Checked<Value> {
        let kind = s(&args["meta"]["kind"]);
        let name = s(&args["meta"]["name"]);
        if !valid(kind,name) || ["url","mirrors","source","text","upload","category","kind"]
            .iter().any(|k| args.get(*k).is_some()) {
            return Err("Проверьте категорию MetaCubeX");
        }
        let route = s(&args["download_route"]);
        with_index(args, false, |db,_| provider(db,kind,name,route))
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn local_search_pairs_and_validates_sources() {
            assert!(search(&json!({"query":"news","index_storage":"invalid"})).is_err());
            let db = Connection::open_in_memory().unwrap();
            db.execute_batch("
              CREATE TABLE categories(kind TEXT,name TEXT,count INTEGER);
              CREATE TABLE domains(category TEXT,value TEXT,mode TEXT);
              INSERT INTO categories VALUES
                ('geoip','news',4),('geosite','news',6),('geosite','news@!cn',1),
                ('geosite','other',1),('geosite','../unsafe',10);
              INSERT INTO domains VALUES
                ('news','example.net','suffix'),('other','example.net','exact');
            ").unwrap();
            let query = |q| find(&db,&terms(q).unwrap()).unwrap();
            let r = query("GeoSite:NEWS");
            assert_eq!(r.len(),2);
            assert_eq!(r[0]["kind"],"geoip");
            assert_eq!(r[1]["count"],6);
            assert_eq!(query("https://a.example.net/path?q=1").len(),2);
            assert_eq!(query("*.example.net.").len(),3);
            assert_eq!(query("EXAMP").len(),3);
            assert_eq!(query("new").len(),3);
            assert!(query("unsafe").is_empty());
            assert!(query("%").is_empty());
            assert!(terms("geoip:").is_err());
            assert!(terms(&"x".repeat(254)).is_err());
            assert!(provider(&db,"geosite","absent","").is_err());
            let item = provider(&db,"geosite","news@!cn","SELECTOR").unwrap();
            assert_eq!(item["url"],format!("{BASE}/geosite/news%40%21cn.mrs"));
            assert_eq!(item["kind"],"domain");
            assert_eq!(item["category"],"*");
            assert_eq!(item["download_route"],"SELECTOR");
            assert_eq!(provider(&db,"geoip","news","").unwrap()["kind"],"ipcidr");
            for bad in ["..","../x","a/b","a?b","a#b","a%2fb","http://host",""] {
                assert!(source(&json!({"meta":{"kind":"geosite","name":bad}})).is_err());
            }
            for field in ["url","mirrors","source","text","upload","category","kind"] {
                let mut args = json!({"meta":{"kind":"geoip","name":"news"}});
                args[field] = "https://example.org".into();
                assert!(source(&args).is_err());
            }
        }

        #[test]
        fn shipped_index_opens_read_only_without_network() {
            let file = std::env::temp_dir().join(format!("uvpnc-index-{}.sqlite",std::process::id()));
            let raw = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../data/geodata-search.sqlite.gz")).unwrap();
            crate::storage::with_free(24 * crate::storage::MIB, || {
                assert!(crate::storage::fatal(unpack(&raw,&file,false).unwrap_err()));
                assert!(!file.exists());
            });
            unpack(&raw,&file,false).unwrap();
            let db = open(&file).unwrap();
            assert!(db.execute("DELETE FROM categories", []).is_err());
            assert!(!find(&db,&terms("www.youtube.com").unwrap()).unwrap().is_empty());
            drop(db);
            fs::remove_file(file).unwrap();
        }
    }
}

fn source(data: &Value, args: &Value) -> Checked<Value> {
    if args.get("meta").is_some() {
        return meta::source(args);
    }
    let id = s(&args["source"]);
    if id.is_empty() {
        return Ok(args.clone());
    }
    let mut row = data.get(id).cloned().ok_or(NO_SET)?;
    if let Some(tag) = args.get("category") {
        row["category"] = tag.clone()
    }
    for field in ["download_route", "url", "mirrors"] {
        if let Some(value) = args.get(field) {
            row[field] = value.clone();
        }
    }
    Ok(row)
}
fn from_source<T>(row: &Value, saving: bool, mut read: impl FnMut(&[u8]) -> Checked<T>) -> Checked<T> {
    if let Some(file) = row["upload"].as_str() {
        if file.len() > MAX_UPLOAD.div_ceil(3) * 4 {
            return Err("Файл превышает 8 МиБ");
        }
        let bytes = STANDARD.decode(file).map_err(|_| FORMAT)?;
        if bytes.is_empty() || bytes.len() > MAX_UPLOAD {
            return Err(FORMAT);
        }
        return read(&bytes);
    }
    let mut error = FORMAT;
    for url in urls(row)? {
        match fetch::geodata(url, MAX, s(&row["download_route"]), saving).and_then(|(raw, _)| read(&raw)) {
            Ok(v) => return Ok(v),
            Err(e) if crate::storage::fatal(e) => return Err(e),
            Err(e) => error = e,
        }
    }
    Err(error)
}

fn network(text: &str) -> Option<(u128, u32, bool)> {
    let (a, b) = text
        .split_once('/')
        .map_or((text, None), |(a, b)| (a, Some(b)));
    let ip = a.parse::<IpAddr>().ok()?;
    let (addr, bits, v4) = match ip {
        IpAddr::V4(v) => (u32::from(v) as u128, 32u32, true),
        IpAddr::V6(v) => (u128::from(v), 128, false),
    };
    let prefix = match b {
        Some(v) => v.parse::<u32>().ok()?,
        None => bits,
    };
    (prefix <= bits).then(|| (addr, bits - prefix, v4))
}
fn contains(line: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let val = line
        .split_once(',')
        .map_or(line, |(_, v)| v)
        .split(',')
        .next()
        .unwrap_or_default()
        .trim();
    if let Some((a, p, family)) = network(q) {
        if let Some((b, r, f)) = network(val) {
            return family == f && (p.max(r) == 128 || a >> p.max(r) == b >> p.max(r));
        }
    }
    let norm = line.to_ascii_lowercase();
    if norm.contains(q) {
        return true;
    }
    if let Some(d) = norm
        .strip_prefix("+.")
        .or_else(|| norm.strip_prefix("domain-suffix,"))
    {
        return q.strip_suffix(d).is_some_and(|head| head.ends_with('.'));
    }
    if let Some(t) = norm.strip_prefix("domain-keyword,") {
        return q.contains(t);
    }
    if let Some((_, re)) = line
        .split_once(',')
        .filter(|_| norm.starts_with("domain-regex,"))
    {
        return re.len() <= 2048 && regex_lite::Regex::new(re).is_ok_and(|r| r.is_match(q));
    }
    false
}
struct Page {
    q: String,
    skip: usize,
    limit: usize,
    found: usize,
    total: usize,
    rows: Vec<String>,
}
impl Page {
    fn new(args: &Value) -> Checked<Self> {
        let q = s(&args["query"])
            .trim()
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if q.len() > 256 {
            return Err("Сократите запрос до 256 символов");
        }
        Ok(Self {
            q,
            skip: args["offset"].as_u64().unwrap_or(0).min(100_000_000) as usize,
            limit: args["limit"].as_u64().unwrap_or(100).clamp(1, 200) as usize,
            found: 0,
            total: 0,
            rows: vec![],
        })
    }
    fn add(&mut self, line: &str) {
        self.total += 1;
        if contains(line, &self.q) {
            if self.found >= self.skip && self.rows.len() < self.limit {
                self.rows.push(line.chars().take(4096).collect())
            }
            self.found += 1
        }
    }
    fn finish(self) -> Value {
        json!({"rows":self.rows,"count":self.found,"total":self.total,"offset":self.skip,"limit":self.limit})
    }
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn providers(cfg: &Value) -> impl Iterator<Item = (&String, &Value)> {
    cfg["rule-providers"].as_object().into_iter().flatten()
}
fn references(cfg: &Value, key: &str) -> Vec<String> {
    let mut result = BTreeSet::new();
    for (index, line) in list(&cfg["rules"]).iter().enumerate() {
        let mut words = s(line).split(',').map(|x| x.trim_matches(['(', ')', ' ']));
        while let Some(k) = words.next() {
            if k.eq_ignore_ascii_case("RULE-SET") && words.next() == Some(key) {
                result.insert(format!("Правило №{}", index + 1));
                break;
            }
        }
    }
    for field in ["nameserver-policy", "proxy-server-nameserver-policy"] {
        for name in cfg["dns"][field]
            .as_object()
            .into_iter()
            .flat_map(|x| x.keys())
        {
            if name
                .strip_prefix("rule-set:")
                .is_some_and(|x| x.split(',').any(|n| n.trim() == key))
            {
                result.insert(format!("DNS · {field}"));
            }
        }
    }
    for line in list(&cfg["dns"]["fake-ip-filter"]) {
        let mut parts = s(line).split(',');
        if parts.next() == Some("RULE-SET") && parts.next() == Some(key) {
            result.insert("DNS · FakeIP".to_owned());
        }
    }
    result.into_iter().collect()
}
fn local_file(path: &str) -> Checked<std::path::PathBuf> {
    let root = Path::new("/etc/mihomo")
        .canonicalize()
        .map_err(|_| NO_SET)?;
    let file = root.join(path).canonicalize().map_err(|_| NO_SET)?;
    if !file.starts_with(&root)
        || !matches!(
            file.extension().and_then(|v| v.to_str()),
            Some("mrs" | "txt" | "yaml" | "yml" | "list")
        )
    {
        return Err(NO_SET);
    }
    let meta = file.metadata().map_err(|_| NO_SET)?;
    if !meta.is_file() || meta.len() > MAX as u64 {
        return Err(NO_SET);
    }
    Ok(file)
}
fn scan_yaml(raw: &[u8], page: &mut Page) -> Checked<()> {
    let doc: Value = serde_yaml::from_slice(raw).map_err(|_| FORMAT)?;
    // The 0.7.3 generator emits "payload:" for an empty router-ip.yaml.
    match doc.get("payload") {
        Some(Value::Null) => Ok(()),
        Some(Value::Array(rows)) => {
            for item in rows {
                page.add(item.as_str().ok_or(FORMAT)?);
            }
            Ok(())
        }
        _ => Err(FORMAT),
    }
}
fn scan(row: &Value, page: &mut Page) -> Checked<()> {
    if row["type"] == "inline" {
        for value in list(&row["payload"]) {
            page.add(s(value))
        }
        return Ok(());
    }
    let file = local_file(s(&row["path"]))?;
    let raw = std::fs::read(&file).map_err(|_| NO_SET)?;
    if file.extension().is_some_and(|e| e == "mrs") || row["format"] == "mrs" {
        return visit_mrs(&raw, s(&row["behavior"]), |line| page.add(line));
    }
    if row["format"] == "yaml"
        || matches!(
            file.extension().and_then(|e| e.to_str()),
            Some("yaml" | "yml")
        )
    {
        scan_yaml(&raw, page)?;
    } else {
        for line in std::str::from_utf8(&raw)
            .map_err(|_| FORMAT)?
            .lines()
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.starts_with('#'))
        {
            page.add(line)
        }
    }
    Ok(())
}
fn active() -> Checked<Value> {
    native::read("/etc/mihomo/native/run.json")
}
fn provider(data: &Value, key: &str) -> Checked<Value> {
    if let Some(v) = data.get(key).filter(|v| v.get("path").is_some()) {
        return Ok(json!({"path":v["path"],"format":"mrs","type":"file","behavior":v["kind"]}));
    }
    active()?["rule-providers"].get(key).cloned().ok_or(NO_SET)
}
fn public_source(v: &Value) -> String {
    url::Url::parse(s(&v["url"]))
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default()
}
fn catalog(data: &Value, view: &Value) -> Checked<Value> {
    let cfg = active()?;
    let live = native::query("/providers/rules").ok();
    let mut rows = Vec::new();
    let mut keys = BTreeSet::new();
    for (key, row) in providers(&cfg) {
        // A hot reload may leave the retired automatic list in the boot snapshot.
        if key=="RU-BLOCKED" && data.get(key).is_none() &&
            !list(&view["network"]["providers"]).iter().any(|name|name==key) &&
            live.as_ref().and_then(|v|v["providers"].get(key)).is_none() {continue}
        keys.insert(key.as_str());
        let provider = live.as_ref().and_then(|q| q["providers"].get(key));
        let record = &data[key];
        let changed = record["path"].is_string() && record["path"] != row["path"];
        let path = local_file(s(if changed {
            &record["path"]
        } else {
            &row["path"]
        }))
        .ok();
        let size = path
            .as_ref()
            .and_then(|p| p.metadata().ok())
            .map(|m| m.len());
        let file = path
            .as_ref()
            .and_then(|v| v.file_name())
            .and_then(|s| s.to_str());
        let inline = row["type"] == "inline";
        let count = provider
            .and_then(|m| m["ruleCount"].as_u64())
            .or_else(|| inline.then(|| list(&row["payload"]).len() as u64));
        rows.push(json!({"key":key,"kind":row["behavior"],"format":if inline {"inline"}else{s(&row["format"])},"file":file,
             "bytes":size,"count":if changed { None } else { count },"bindings":references(&cfg,key),"live":provider.is_some(),"changed":changed,
             "available":inline||path.is_some(),"editable":record.is_object(),"category":record["category"],"local":record["inline"],
             "preset":record["preset"],"target":record["target"],"origin":public_source(record),"mirrors":list(&record["mirrors"]).len()}))
    }
    for (key, v) in data.as_object().into_iter().flatten() {
        if keys.contains(key.as_str()) {
            continue;
        }
        let path = local_file(s(&v["path"])).ok();
        let size = path
            .as_ref()
            .and_then(|p| p.metadata().ok())
            .map(|m| m.len());
        let file = path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        rows.push(json!({"key":key,"kind":v["kind"],"format":if v["registered"]==true && v["category"]!="*"{"dat"}else{"mrs"},"file":file,"bytes":size,
            "editable":true,"registered":v["registered"],"available":path.is_some(),"category":v["category"],"local":v["inline"],"target":v["target"],
            "preset":v["preset"],"origin":public_source(v),"mirrors":list(&v["mirrors"]).len()}))
    }
    Ok(
        json!({"rows":rows,"builtins":super::builtin_sources()?,"online":live.is_some(),"pending":view["pending"]}),
    )
}

fn dat_rows(mut data: &[u8], kind: &str, needle: &str, page: &mut Page) -> Checked<()> {
    if needle.is_empty() {
        return Err("Выберите категорию");
    }
    while !data.is_empty() {
        let (k, _, mut set) = field(&mut data)?;
        if k != 1 || !tag(set)?.eq_ignore_ascii_case(needle) {
            continue;
        }
        while !set.is_empty() {
            let (id, reverse, mut term) = field(&mut set)?;
            if id == 3 && reverse != 0 && kind == "ipcidr" {
                return Err("Инверсные диапазоны не поддерживаются");
            }
            if id != 2 {
                continue;
            }
            let (mut code, mut value) = (0, &[][..]);
            while !term.is_empty() {
                let (num, n, v) = field(&mut term)?;
                match (kind, num) {
                    ("domain", 1) | ("ipcidr", 2) => code = n,
                    ("domain", 2) | ("ipcidr", 1) => value = v,
                    _ => {}
                }
            }
            if kind == "ipcidr" {
                let ip = match value.len() {
                    4 if code <= 32 => {
                        IpAddr::V4(Ipv4Addr::from(<[u8; 4]>::try_from(value).unwrap()))
                    }
                    16 if code <= 128 => {
                        IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(value).unwrap()))
                    }
                    _ => return Err(FORMAT),
                };
                page.add(&format!("{ip}/{code}"))
            } else {
                let key = match code {
                    0 => "DOMAIN-KEYWORD",
                    1 => "DOMAIN-REGEX",
                    2 => "DOMAIN-SUFFIX",
                    3 => "DOMAIN",
                    _ => return Err(FORMAT),
                };
                let val = std::str::from_utf8(value).map_err(|_| FORMAT)?;
                if val.len() > 4096 || val.contains(['\n', '\r', '\0']) {
                    return Err(FORMAT);
                }
                page.add(&format!("{key},{val}"))
            }
        }
    }
    if page.total == 0 {
        return Err("Категория не найдена или пуста");
    }
    Ok(())
}
pub(super) fn run(data: &Value, action: &str, args: &Value, view: &Value) -> Checked<Value> {
    match action {
        "catalog" => catalog(data, view),
        "index_search" => meta::search(args),
        "browse" => {
            let mut page = Page::new(args)?;
            let row = provider(data, s(&args["key"]))?;
            scan(&row, &mut page)?;
            Ok(page.finish())
        }
        "preview" | "categories" => {
            let item = source(data, args)?;
            let kind = s(&item["kind"]);
            if !matches!(kind, "domain" | "ipcidr") {
                return Err(FORMAT);
            }
            let _guard = CONVERT
                .try_lock()
                .map_err(|_| "Идёт преобразование, повторите позже")?;
            from_source(&item, false, |raw| {
                if action == "categories" {
                    let bytes = decode(raw, kind, "")?;
                    let keys = std::str::from_utf8(&bytes)
                        .map_err(|_| FORMAT)?
                        .lines()
                        .collect::<BTreeSet<_>>();
                    return Ok(json!({"categories":keys,"bytes":raw.len()}));
                }
                let mut page = Page::new(args)?;
                let tag = s(&item["category"]);
                if tag == "*" {
                    mrs::visit_unlocked(raw, kind, |line| page.add(line))?
                } else {
                    dat_rows(raw, kind, tag, &mut page)?
                }
                Ok(page.finish())
            })
        }
        _ => Err("Нет такой операции GeoDAT"),
    }
}
pub(super) fn key_ok(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"-_".contains(&v))
        && !matches!(key, "__proto__" | "constructor" | "prototype")
}
fn allowed_target(name: &str) -> bool {
    matches!(name, "" | "SELECTOR" | "TRANSIT" | "DIRECT" | "REJECT")
}
pub(super) fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    let key = s(&args["key"]);
    let old = data.get(key).cloned().unwrap_or(Value::Null);
    if action == "delete" && old.is_object() {
        data.as_object_mut().ok_or(FORMAT)?.remove(key);
        return Ok(());
    }
    if !key_ok(key) || (old.is_null() && data.as_object().is_some_and(|o| o.len() >= 128)) {
        return Err("Укажите уникальное имя латиницей до 64 символов. Лимит 128 наборов");
    }
    if action == "target" && old["path"].is_string() {
        let target = s(&args["target"]);
        if !allowed_target(target) {
            return Err("Проверьте маршрут");
        }
        data[key]["target"] = target.into();
        return Ok(());
    }
    if action == "register"
        && (old.is_null() || old["registered"] == true)
        && definition(key).is_err()
    {
        if old.is_null() && list(&view["geodata"]).iter().any(|v| v["key"] == key) {
            return Err("Имя уже используется");
        }
        let row = json!({"url":args["url"],"mirrors":args.get("mirrors").cloned().unwrap_or(json!([])),
             "category":args["category"],"kind":args["kind"],"registered":true});
        if !registration(&row) {
            return Err("Проверьте тип файла, HTTPS-адрес источника и зеркала");
        }
        data[key] = row;
        return Ok(());
    }
    if action == "mirrors" && old["url"].is_string() && old["inline"] != true {
        let mut next = old;
        next["mirrors"] = args["mirrors"].clone();
        urls(&next)?;
        data[key] = next;
        return Ok(());
    }
    let mut item = match action {
        "replace_source" if old["path"].is_string() && old["inline"] != true
            && old["url"].as_str().is_some_and(|u| !u.is_empty()) => old.clone(),
        "builtin" if old.is_null() || old["preset"] == true => {
            let (url, kind, category) = definition(key)?;
            if old.is_null() {
                json!({"url":url,"kind":kind,"category":category,"target":"","preset":true})
            } else {
                old.clone()
            }
        }
        "refresh" if old["path"].is_string() && old["inline"] != true => old.clone(),
        "add" if old.is_null() && definition(key).is_err() => {
            let mut item = source(data, args)?;
            item["target"] = args["target"].clone();
            item
        }
        _ => return Err("Проверьте название источника"),
    };
    if matches!(action, "replace_source" | "builtin") {
        for field in ["download_route", "url", "mirrors"] {
            if let Some(value) = args.get(field) {
                item[field] = value.clone();
            }
        }
    }
    let kind = s(&item["kind"]);
    let target = s(&item["target"]);
    let category = s(&item["category"]);
    if !matches!(kind, "domain" | "ipcidr")
        || !allowed_target(target)
        || category.len() > 256
        || category.chars().any(|x| x.is_control())
    {
        return Err("Проверьте тип, категорию и маршрут");
    }
    let _guard = CONVERT
        .try_lock()
        .map_err(|_| "Идёт преобразование, повторите позже")?;
    let text = s(&item["text"]).trim();
    let local = !text.is_empty() || item["upload"].is_string();
    let path = if !text.is_empty() {
        if text.len() > MAX_UPLOAD {
            return Err("Список превышает 8 МиБ");
        }
        store(text.as_bytes(), kind, false)?
    } else {
        from_source(&item, true, |raw| {
            if category == "*" {
                store(raw, kind, true)
            } else {
                if category.is_empty() {
                    return Err("Выберите категорию GeoDAT");
                }
                let plain = decode(raw, kind, category)?;
                store(&plain, kind, false)
            }
        })?
    };
    data[key] = json!({"path":path,"kind":kind,"target":target,"category":category,
     "url":if local{""}else{s(&item["url"])},"mirrors":if local{json!([])}else{item.get("mirrors").cloned().unwrap_or(json!([]))},
     "inline":local,"preset":old["preset"]==true||action=="builtin","download_route":s(&item["download_route"])});
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routed_preview_preserves_the_saved_geo_source() {
        let saved = json!({"one":{"url":"https://example.org/data","category":"ru","kind":"domain"}});
        let row = source(&saved, &json!({"source":"one","download_route":"SELECTOR"})).unwrap();
        assert_eq!(row["category"], "ru");
        assert_eq!(row["download_route"], "SELECTOR");
        assert!(saved["one"].get("download_route").is_none());
        let mut data = saved.clone();
        assert!(edit(&mut data, "builtin", &json!({"key":"telegram-ip","url":"file:///tmp/x"}), &json!({})).is_err());
        assert_eq!(data, saved);
    }
    #[test]
    fn cidr_and_suffix_queries() {
        assert!(contains("10.0.0.0/8", "10.25.0.8"));
        assert!(contains("IP-CIDR,10.0.0.0/8,no-resolve", "10.25.0.8"));
        assert!(!contains("10.0.0.0/8", "11.0.0.1"));
        assert!(contains("::/0", "2001:db8::1"));
        assert!(contains("2001:db8::/32", "2001:db8::9/128"));
        assert!(contains("+.test.example", "sub.test.example"));
        assert!(!contains("+.test.example", "subtest.example"));
        assert!(contains("DOMAIN-KEYWORD,hello", "x.hello.test"));
    }
    #[test]
    fn empty_router_rules_match_empty_array_but_bad_yaml_is_not_a_rule_set() {
        let mut p = Page::new(&Value::Null).unwrap();
        scan_yaml(b"payload:\n", &mut p).unwrap();
        scan_yaml(b"payload: []\n", &mut p).unwrap();
        assert_eq!(p.total, 0);
        assert!(scan_yaml(b"not-a-provider: 12\n", &mut p).is_err());
        assert!(scan_yaml(b"payload: 15\n", &mut p).is_err());
        scan_yaml(
            b"payload:\n  - IP-CIDR,198.51.100.0/24,no-resolve\n",
            &mut p,
        )
        .unwrap();
        assert_eq!(p.total, 1);
    }
    #[test]
    fn pages_keep_counts_and_types() {
        let mut p = Page::new(&json!({"query":"example","offset":1,"limit":1})).unwrap();
        scan(&json!({"type":"inline","payload":["DOMAIN,x.org","DOMAIN,example.org","DOMAIN-SUFFIX,example.ru","DOMAIN-KEYWORD,example"]}),&mut p).unwrap();
        assert_eq!(
            p.finish(),
            json!({"rows":["DOMAIN-SUFFIX,example.ru"],"count":3,"total":4,"offset":1,"limit":1})
        );
        let mut p = Page::new(&Value::Null).unwrap();
        dat_rows(
            &[10, 14, 10, 2, 82, 85, 18, 8, 10, 4, 10, 0, 0, 0, 16, 8],
            "ipcidr",
            "ru",
            &mut p,
        )
        .unwrap();
        assert_eq!(p.rows, ["10.0.0.0/8"]);
    }
    #[test]
    fn registrations_are_not_provider_files() {
        let mut d = json!({});
        edit(&mut d,"register",&json!({"key":"Geo1","kind":"domain","url":"https://example.org/a.dat","category":"","mirrors":["https://mirror.example.org/a.dat"]}),&Value::Null).unwrap();
        assert!(registration(&d["Geo1"]));
        for (f, v) in [
            ("url", json!("ftp://example.com")),
            ("path", json!("/etc/passwd")),
            ("mirrors", json!(["bad"])),
            ("target", json!("DIRECT")),
            ("kind", json!("bad")),
        ] {
            let mut bad = d["Geo1"].clone();
            bad[f] = v;
            assert!(!registration(&bad))
        }
        let mut cfg = json!({"rule-providers":{}});
        super::super::apply(&d, &mut cfg, &mut json!({})).unwrap();
        assert_eq!(cfg["rule-providers"], json!({}))
    }
    #[test]
    fn references_are_exact() {
        let cfg = json!({"rules":["RULE-SET,other,DIRECT","NOT,((RULE-SET,other2)),DIRECT"],"dns":{"nameserver-policy":{"rule-set:other,foo":"8.8.8.8"},"fake-ip-filter":["RULE-SET,other,fake-ip"]}});
        assert_eq!(references(&cfg, "other").len(), 3);
        assert!(references(&cfg, "oth").is_empty());
        assert_eq!(references(&cfg, "other2"), ["Правило №2"]);
    }
}
