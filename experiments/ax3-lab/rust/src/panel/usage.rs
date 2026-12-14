//! Native response for the subscription table's periodic usage refresh.
//! Only provider counters and IDs are retained, never endpoints, keys or tokens.
use super::{json, Deserialize, IgnoredAny, Value, MAX_META};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Counters {
    upload: Option<u64>,
    download: Option<u64>,
    total: Option<u64>,
    expire: Option<u64>,
}

#[derive(Deserialize)]
struct Subscription {
    usage: Option<Counters>,
}

#[derive(Deserialize)]
struct Database {
    // Match proxy_manager.read's nodes-array validation without decoding connection records.
    #[serde(rename = "nodes")]
    _nodes: Vec<IgnoredAny>,
    #[serde(default)]
    subscriptions: BTreeMap<String, Subscription>,
}

#[derive(PartialEq)]
struct Version {
    modified: SystemTime,
    length: u64,
    #[cfg(unix)]
    inode: u64,
}

fn counters(path: &Path) -> Option<Arc<Database>> {
    // proxy_manager.put writes a new file via atomic replacement. Stat the same
    // open descriptor as the JSON reader, so a concurrent replace cannot mix versions.
    static CACHE: Mutex<Option<(Version, Arc<Database>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().ok()?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Some(Arc::new(Database {
                _nodes: vec![],
                subscriptions: BTreeMap::new(),
            }))
        }
        Err(_) => return None,
    };
    let meta = file.metadata().ok()?;
    if meta.len() > MAX_META || !meta.is_file() {
        return None;
    }
    let version = Version {
        modified: meta.modified().ok()?,
        length: meta.len(),
        #[cfg(unix)]
        inode: std::os::unix::fs::MetadataExt::ino(&meta),
    };
    if let Some((id, data)) = &*cache {
        if *id == version {
            return Some(data.clone());
        }
    }
    let db: Database = serde_json::from_reader(BufReader::new(file.take(MAX_META + 1))).ok()?;
    let db = Arc::new(db);
    *cache = Some((version, db.clone()));
    Some(db)
}

#[derive(Clone, Copy)]
enum Language {
    Ru,
    En,
}

impl Language {
    fn parse(cookie: &[u8]) -> Option<Self> {
        // Leave complex cookies to the existing SimpleCookie implementation.
        let mut language = Self::En;
        for pair in std::str::from_utf8(cookie).ok()?.split(';') {
            let pair = pair.trim();
            if pair.is_empty() {
                continue;
            }
            let (key, value) = pair.split_once('=')?;
            if !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_=+/".contains(&b))
            {
                return None;
            }
            if key == "ui_language" {
                language = match value {
                    "ru" => Self::Ru,
                    "en" => Self::En,
                    _ => return None,
                };
            }
        }
        Some(language)
    }

    fn label(self, ru: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Ru => ru,
            Self::En => en,
        }
    }

    fn bytes(self, value: u64) -> String {
        let units = match self {
            Self::Ru => ["Б", "КиБ", "МиБ", "ГиБ", "ТиБ", "ПиБ"],
            Self::En => ["B", "KiB", "MiB", "GiB", "TiB", "PiB"],
        };
        let mut amount = value as f64;
        let mut index = 0;
        while amount >= 1024.0 && index < units.len() - 1 {
            amount /= 1024.0;
            index += 1;
        }
        let number = if index == 0 {
            value.to_string()
        } else {
            format!("{amount:.1}").trim_end_matches(".0").to_string()
        };
        format!("{number} {}", units[index])
    }

    fn html(self, usage: Option<&Counters>) -> Option<String> {
        let start = r#"<span class="vpn-subscription-usage" data-vpn-usage"#;
        let unknown = self.label(
            "Лимит и срок: провайдер не сообщил",
            "Quota and expiry: not provided",
        );
        let Some(usage) = usage else {
            return Some(format!("{start}>{unknown}</span>"));
        };
        let mut details = vec![];
        let mut summary = vec![];
        if let (Some(upload), Some(download)) = (usage.upload, usage.download) {
            let used = upload.checked_add(download)?;
            let mut first = format!(
                "{} {}",
                self.label("Использовано", "Used"),
                self.bytes(used)
            );
            match usage.total {
                Some(0) => {
                    let suffix = self.label("без лимита", "unlimited");
                    first.push_str(&format!(" · {suffix}"));
                    details.push(first);
                    summary.push(format!("{} · {suffix}", self.bytes(used)));
                }
                Some(total) => {
                    let remaining = format!(
                        "{} {}",
                        self.label("Осталось", "Remaining"),
                        self.bytes(total.saturating_sub(used))
                    );
                    let quota = self.bytes(total);
                    details.push(format!("{first} / {quota}"));
                    summary.push(format!("{remaining} / {quota}"));
                    details.push(remaining);
                }
                None => {
                    details.push(first.clone());
                    summary.push(first);
                }
            }
            details.push(format!(
                "↓ {} / ↑ {}",
                self.bytes(download),
                self.bytes(upload)
            ));
        } else if let Some(total) = usage.total {
            let limit = if total == 0 {
                self.label("Без лимита трафика", "Unlimited traffic")
                    .to_string()
            } else {
                format!("{} {}", self.label("Лимит", "Quota"), self.bytes(total))
            };
            details.push(limit.clone());
            summary.push(limit);
        }
        match usage.expire {
            None => (),
            Some(0) => {
                let text = self.label("Без срока действия", "No expiry");
                details.push(text.into());
                summary.push(text.into());
            }
            Some(expiry) => {
                let (day, time) = moscow(expiry)?;
                let text = format!("{} {day}", self.label("Срок до", "Expires"));
                details.push(format!("{text} {time} MSK"));
                summary.push(text);
            }
        }
        if details.is_empty() {
            details.push(unknown.into());
            summary.push(unknown.into());
        }
        // Only fixed translations, formatted numbers and calendar values enter this HTML.
        Some(format!(
            "{start} title=\"{}\">{}</span>",
            details.join(" · "),
            summary.join(" · ")
        ))
    }
}

// For older dates (variable zone offset) and dates beyond the supported range,
// defer to Python's ZoneInfo to keep local timestamps identical.
fn moscow(expiry: u64) -> Option<(String, String)> {
    if !(1_420_070_400..4_102_434_000).contains(&expiry) {
        return None;
    }
    let local = expiry + 3 * 3600;
    let mut days = local / 86400;
    let mut year = 1970;
    loop {
        let n = if year % 4 == 0 { 366 } else { 365 };
        if days < n {
            break;
        }
        days -= n;
        year += 1;
    }
    let feb = if year % 4 == 0 { 29 } else { 28 };
    for (i, n) in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
        .into_iter()
        .enumerate()
    {
        if days < n {
            return Some((
                format!("{:02}.{:02}.{year}", days + 1, i + 1),
                format!("{:02}:{:02}", local / 3600 % 24, local / 60 % 60),
            ));
        }
        days -= n;
    }
    None
}

fn snapshot(db: &Database, language: Language) -> Option<Value> {
    let mut result = serde_json::Map::new();
    for (id, sub) in &db.subscriptions {
        result.insert(
            id.clone(),
            Value::String(language.html(sub.usage.as_ref())?),
        );
    }
    Some(json!({"subscriptions": result}))
}

pub(super) fn response(rules: &Path, cookie: &[u8]) -> Option<Value> {
    let language = Language::parse(cookie)?;
    let db = counters(&rules.join("managed-proxies.json"))?;
    snapshot(&db, language)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_usage_skips_secrets_and_formats_limits() {
        let db:Database=serde_json::from_value(json!({"nodes":[{"key":"private"}],"subscriptions":{
            "one":{"url":"secret","usage":{"upload":128,"download":1024,"total":1024,"expire":0}},
            "two":{"name":"secret","usage":{"upload":128,"download":1024,"total":0}},
            "three":{}
        }})).unwrap();
        let data = snapshot(&db, Language::parse(b"x=1; ui_language=ru").unwrap()).unwrap();
        assert_eq!(
            data["subscriptions"]["one"],
            r#"<span class="vpn-subscription-usage" data-vpn-usage title="Использовано 1.1 КиБ / 1 КиБ · Осталось 0 Б · ↓ 1 КиБ / ↑ 128 Б · Без срока действия">Осталось 0 Б / 1 КиБ · Без срока действия</span>"#
        );
        let english = snapshot(&db, Language::parse(b"").unwrap())
            .unwrap()
            .to_string();
        assert!(english.contains("1.1 KiB · unlimited"));
        assert!(english.contains("Quota and expiry: not provided"));
        assert!(!english.contains("secret") && !english.contains("private"));
    }

    #[test]
    fn moscow_expiry_and_compatibility() {
        assert_eq!(
            moscow(1709154000),
            Some(("29.02.2024".into(), "00:00".into()))
        );
        assert_eq!(
            moscow(1735678800),
            Some(("01.01.2025".into(), "00:00".into()))
        );
        let old = Counters {
            expire: Some(1),
            ..Default::default()
        };
        assert!(Language::En.html(Some(&old)).is_none());
        assert!(Language::parse(b"ui_language=\"ru\"").is_none());
    }
}
