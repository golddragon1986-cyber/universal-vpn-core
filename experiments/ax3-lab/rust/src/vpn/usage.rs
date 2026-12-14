//! Quota monitoring is read-only with regard to VPN configuration. Only the
//! applied DB is polled and no credential is part of the persisted samples.
use super::{download, load, now, s, validate_url, Checked};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use std::{fs, thread};

const ACTIVE: &str = "/etc/mihomo/native/active.json";
const CACHE: &str = "/etc/mihomo/native/usage.json";
const SAVE_INTERVAL: Duration = Duration::from_secs(15 * 60);
type Samples = BTreeMap<String, Value>;
#[derive(Default)]
struct Published {
    revision: u64,
    subs: Samples,
}
static CURRENT: Mutex<Option<Published>> = Mutex::new(None);
// Explicit task samples can belong to subscriptions without a periodic timer.
static ON_DEMAND: Mutex<Option<Published>> = Mutex::new(None);
pub(crate) fn refresh_quota(id: &str, revision: u64) -> Checked<()> {
    let changed = stamp().ok_or("Нет активной конфигурации")?;
    let mut db = {
        let state = crate::native::read(ACTIVE)?;
        if state["view"]["revision"] != revision {
            return Err("Конфигурация изменилась");
        }
        let db = load(&state["modules"]["vpn"], &state["view"])?;
        let sub = &db["subscriptions"][id];
        let mut mini = json!({"hwid":db["hwid"],"subscriptions":{}});
        mini["subscriptions"][id] = json!({"url":sub["url"],"profile":sub["profile"]});
        mini
    };
    download(&mut db, id, true)?;
    let row = sample(&db["subscriptions"][id]).ok_or("Нет данных о расходе трафика")?;
    let mut guard = ON_DEMAND.lock().unwrap_or_else(|e| e.into_inner());
    if stamp() != Some(changed) {
        return Err("Конфигурация изменилась во время проверки подписки");
    }
    if guard.as_ref().map(|p| p.revision) != Some(revision) {
        *guard = Some(Published {
            revision,
            subs: Samples::new(),
        });
    }
    if let Some(stats) = guard.as_mut() {
        stats.subs.insert(id.to_owned(), row);
    }
    Ok(())
}

fn overlay(view: &mut Value, stats: &Published) {
    if view["revision"].as_u64() != Some(stats.revision) || view["pending"] == true {
        return;
    }
    for sub in view["subs"].as_array_mut().into_iter().flatten() {
        let Some(row) = stats.subs.get(s(&sub["id"])) else {
            continue;
        };
        if row["updated"].as_u64().unwrap_or(0)
            < sub["usage_updated"]
                .as_u64()
                .or_else(|| sub["updated"].as_u64())
                .unwrap_or(0)
        {
            continue;
        }
        sub["usage_updated"] = row["updated"].clone();
        for key in ["upload", "download", "used_bytes", "total_bytes", "expire"] {
            sub[key] = row[key].clone()
        }
    }
}
pub fn usage(view: &mut Value) {
    if let Some(stats) = CURRENT.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        overlay(view, stats);
    }
    if let Some(stats) = ON_DEMAND.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        overlay(view, stats);
    }
}
fn sample(sub: &Value) -> Option<Value> {
    let u = &sub["usage"];
    let up = u["upload"].as_u64();
    let down = u["download"].as_u64();
    let total = u["total"].as_u64();
    let expiry = u["expire"].as_u64();
    let updated = sub["usage_updated"]
        .as_u64()
        .or_else(|| sub["updated"].as_u64())?;
    if [up, down, total, expiry].iter().all(Option::is_none) {
        return None;
    }
    let bytes = up.unwrap_or(0).saturating_add(down.unwrap_or(0));
    Some(
        json!({"updated":updated,"upload":up,"download":down,"used_bytes":if up.is_some()||down.is_some(){Some(bytes)}else{None},"total_bytes":total,"expire":expiry}),
    )
}
struct Source {
    sid: String,
    key: String,
    period: u64,
    since: u64,
    db: Value,
}
fn sources(state: &Value) -> Checked<Vec<Source>> {
    let v = &state["modules"]["vpn"];
    let db;
    let v = if v["subscriptions"].is_object() {
        v
    } else {
        db = load(v, &state["view"])?;
        &db
    };
    let mut tasks = Vec::new();
    for (sid, sub) in v["subscriptions"].as_object().into_iter().flatten() {
        let Some(minutes) = sub["usage_interval"]
            .as_u64()
            .filter(|n| (1..=10080).contains(n))
        else {
            continue;
        };
        let Ok(url) = validate_url(s(&sub["url"])) else {
            continue;
        };
        let mode = sub["profile"].as_str().unwrap_or("standard");
        if !matches!(mode, "standard" | "happ" | "happ-hwid") {
            continue;
        }
        // Never enrol a new device in a provider subscription in the background.
        if mode == "happ-hwid"
            && !v["hwid"].is_string()
            && !std::path::Path::new("/etc/mihomo/.subscription-hwid").is_file()
        {
            continue;
        }
        let mut mini = json!({"hwid":v["hwid"],"subscriptions":{}});
        mini["subscriptions"][sid] = json!({"url":url,"profile":mode});
        let key = format!("{:x}", Sha256::digest(format!("{sid}\n{url}\n{mode}")));
        tasks.push(Source {
            sid: sid.clone(),
            key,
            period: minutes * 60,
            since: sub["usage_updated"]
                .as_u64()
                .or_else(|| sub["updated"].as_u64())
                .unwrap_or(0),
            db: mini,
        })
    }
    Ok(tasks)
}
fn projection(revision: u64, tasks: &[Source], cache: &Samples) -> Published {
    let subs = tasks
        .iter()
        .filter_map(|task| {
            let raw = cache.get(&task.key)?;
            let stamp = raw["updated"].as_u64()?;
            if stamp <= task.since {
                return None;
            }
            Some((
                task.sid.clone(),
                json!({"updated":stamp,"upload":raw["upload"].as_u64(),"download":raw["download"].as_u64(),"used_bytes":raw["used_bytes"].as_u64(),
            "total_bytes":raw["total_bytes"].as_u64(),"expire":raw["expire"].as_u64()}),
            ))
        })
        .collect();
    Published { revision, subs }
}
fn stamp() -> Option<SystemTime> {
    fs::metadata(ACTIVE).ok()?.modified().ok()
}
fn worker() {
    let mut cache: Samples = crate::native::read(CACHE)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let mut revision = 0;
    let mut tasks = Vec::new();
    let mut last = None;
    let mut due = BTreeMap::<String, Instant>::new();
    let mut saved: Option<Instant> = None;
    let mut dirty = false;
    loop {
        let Some(changed) = stamp() else {
            thread::sleep(Duration::from_secs(10));
            continue;
        };
        if Some(changed) != last {
            let Ok(state) = crate::native::read(ACTIVE) else {
                thread::sleep(Duration::from_secs(10));
                continue;
            };
            let Ok(loaded) = sources(&state) else {
                thread::sleep(Duration::from_secs(10));
                continue;
            };
            revision = state["view"]["revision"].as_u64().unwrap_or(0);
            tasks = loaded;
            last = Some(changed);
            let mut upcoming = BTreeMap::new();
            for task in &tasks {
                let recorded = cache
                    .get(&task.key)
                    .and_then(|row| row["updated"].as_u64())
                    .unwrap_or(0);
                let elapsed = now().saturating_sub(recorded.max(task.since));
                let at = Instant::now() + Duration::from_secs(task.period.saturating_sub(elapsed));
                // Frequent reapplication of drafts must not cause a retry loop.
                let at = due.get(&task.key).copied().map_or(at, |prev| {
                    at.max(prev.min(Instant::now() + Duration::from_secs(task.period)))
                });
                upcoming.insert(task.key.clone(), at);
            }
            due = upcoming;
            let len = cache.len();
            cache.retain(|key, _| due.contains_key(key));
            dirty |= len != cache.len();
            *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(projection(revision, &tasks, &cache));
        }
        let next = tasks
            .iter_mut()
            .filter(|t| due[&t.key] <= Instant::now())
            .min_by_key(|t| due[&t.key]);
        if let Some(t) = next {
            let result = download(&mut t.db, &t.sid, true);
            due.insert(
                t.key.clone(),
                Instant::now() + Duration::from_secs(t.period),
            );
            if stamp() != last {
                continue;
            }
            if result.is_ok() {
                if let Some(row) = sample(&t.db["subscriptions"][&t.sid]) {
                    cache.insert(t.key.clone(), row);
                    dirty = true;
                    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(projection(revision, &tasks, &cache));
                }
            }
        }
        if dirty && saved.is_none_or(|last| last.elapsed() >= SAVE_INTERVAL) {
            saved = Some(Instant::now());
            dirty = crate::native::save(CACHE, &json!(cache)).is_err()
        }
        thread::sleep(Duration::from_secs(if tasks.is_empty() { 10 } else { 3 }));
    }
}
pub(super) fn start() {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        thread::spawn(worker);
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_applied_opt_in_jobs_can_poll() {
        let mut state = json!({"modules":{"vpn":{"subscriptions":{
            "off":{"usage_interval":0,"url":"https://example.test/secret"},
            "unset":{"url":"https://example.test/secret"},
            "yes":{"usage_interval":5,"url":"https://example.test/secret"},
            "large":{"usage_interval":10081,"url":"https://example.test/secret"},
            "bad":{"usage_interval":1,"url":"http://example.test/secret"}
        }}},"staged":{"vpn":{"subscriptions":{"draft":{"usage_interval":1,"url":"https://example.test/secret"}}}}});
        let tasks = sources(&state).unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].sid, "yes");
        assert_eq!(tasks[0].period, 300);
        let row=sample(&json!({"usage":{"upload":50,"download":78,"total":4096,"provider":"secret"},"updated":50})).unwrap();
        let cache = BTreeMap::from([(tasks[0].key.clone(), row)]);
        assert!(!json!(cache).to_string().contains("secret"));
        let projection0 = projection(5, &tasks, &cache);
        let mut view = json!({"revision":4,"subs":[{"id":"yes","updated":3}]});
        overlay(&mut view, &projection0);
        assert_eq!(view["subs"][0]["updated"], 3);
        view["revision"] = 5.into();
        view["pending"] = true.into();
        overlay(&mut view, &projection0);
        assert_eq!(view["subs"][0]["updated"], 3);
        view["pending"] = false.into();
        overlay(&mut view, &projection0);
        assert_eq!(view["subs"][0]["used_bytes"], 128);
        assert_eq!(view["subs"][0]["upload"], 50);
        assert_eq!(view["subs"][0]["download"], 78);
        assert_eq!(view["subs"][0]["updated"], 3);
        assert_eq!(view["subs"][0]["usage_updated"], 50);
        state["modules"]["vpn"]["subscriptions"]["yes"]["url"] =
            "https://example.test/other".into();
        assert!(projection(6, &sources(&state).unwrap(), &cache)
            .subs
            .is_empty())
    }
}
