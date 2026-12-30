//! Reuse the normal inverse operations for inspection, retries and repair.
//! The browser never supplies a REST path, a replacement row or an undo list.
use super::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[cfg(test)]
mod tests;

const STALE: &str = "Состояние RouterOS изменилось. Повторите проверку";
const BLOCKED: &str = "Откат заблокирован. Проверьте конфликты и права RouterOS";
const DELAYS: [u64; 5] = [3, 10, 30, 60, 120];
type Key = [u8; 32];
static RUNNING: Mutex<Option<Key>> = Mutex::new(None);
static APPLYING: AtomicBool = AtomicBool::new(false);

pub(super) struct Applying;
impl Applying {
    // The global native CHANGE lock serializes all journal writers.
    pub(super) fn begin() -> Self {
        APPLYING.store(true, Ordering::Release);
        Self
    }
}
impl Drop for Applying {
    fn drop(&mut self) {
        APPLYING.store(false, Ordering::Release);
    }
}

pub(crate) fn actionable() -> bool {
    !APPLYING.load(Ordering::Acquire) && pending()
}

pub(crate) fn pending() -> bool {
    Path::new(JOURNAL).try_exists().unwrap_or(true)
}

pub(super) fn temporary(reason: &str, status: Option<u16>) -> bool {
    match status {
        Some(code) => matches!(code, 408 | 429 | 500 | 502..=504),
        None => matches!(
            reason,
            "Истекло время ожидания RouterOS"
                | "Нет соединения с RouterOS по HTTPS"
                | "RouterOS отказал в подключении по HTTPS"
        ),
    }
}

// A replay that merely confirms the baseline can complete with read access.
// Check the effective group once, before the first necessary mutation.
pub(super) struct Authorized<R> {
    inner: R,
    rights: OnceCell<Checked<()>>,
}
impl<R> Authorized<R> {
    pub(super) fn new(inner: R) -> Self {
        Self {
            inner,
            rights: OnceCell::new(),
        }
    }
}
impl<R: Rest> Rest for Authorized<R> {
    fn status_code(&self) -> Option<u16> {
        self.inner.status_code()
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if method != "GET" && !select::is_print(path, method, body) {
            (*self.rights.get_or_init(|| self.inner.check_write()))?;
        }
        self.inner.send(path, method, body)
    }
}

fn key(journal: &Journal) -> Checked<Key> {
    let bytes = serde_json::to_vec(journal).map_err(|_| STALE)?;
    Ok(Sha256::digest(bytes).into())
}

pub(crate) fn scheduled() -> bool {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub(super) fn cancel() {
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub(super) fn schedule(journal: &Journal) {
    let Ok(id) = key(journal) else { return };
    let mut slot = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if *slot == Some(id) {
        return;
    }
    *slot = Some(id);
    if std::thread::Builder::new()
        .name("router-recovery".into())
        .spawn(move || {
            for delay in DELAYS {
                std::thread::sleep(Duration::from_secs(delay));
                let Ok(_lock) = crate::native::CHANGE.lock() else {
                    break;
                };
                if *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) != Some(id) {
                    return;
                }
                if !pending() {
                    break;
                }
                if crate::upgrade::pending() || crate::veth::moving() || image_update::busy() {
                    continue;
                }
                let Ok(raw) = crate::native::read(JOURNAL) else {
                    break;
                };
                let Ok(current) = Journal::deserialize(raw) else {
                    break;
                };
                if key(&current) != Ok(id) {
                    break;
                }
                drop(current);
                let Ok(state) = crate::native::read(crate::native::ACTIVE) else {
                    break;
                };
                let log = crate::system::track(
                    true,
                    "/api/native/edit",
                    &json!({"module":"network","action":"router_retry"}),
                );
                let _command=log.as_ref().map(|(key,_)|crate::system::command::begin(*key));
                let result = recover(&state);
                if let Some(ticket) = log {
                    crate::system::finish(ticket, result.err());
                }
                if result.is_ok() || !transaction::retryable() {
                    break;
                }
            }
            let mut slot = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
            if *slot == Some(id) {
                *slot = None;
            }
        })
        .is_err()
    {
        *slot = None;
    }
}

// Stop at the first required write of each inverse step. This adapter cannot
// forward a mutation, even when a step would normally perform several writes.
struct Inspect<'a, R> {
    api: &'a R,
    cache: RefCell<BTreeMap<String, Value>>,
    intent: Cell<Option<Key>>,
}
impl<R: Rest> Rest for Inspect<'_, R> {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if method != "GET" && !select::is_print(path, method, body) {
            let bytes = serde_json::to_vec(&(method, path, body)).map_err(|_| STALE)?;
            self.intent.set(Some(Sha256::digest(bytes).into()));
            return Err("Только проверка");
        }
        // The same /print endpoint is used for different destinations,
        // projections and list names. A path-only cache conflates undo steps.
        let key = if method == "GET" { path.to_owned() } else { format!("{path}\0{body}") };
        if let Some(value) = self.cache.borrow().get(&key) {
            return Ok(value.clone());
        }
        let value = self.api.send(path,method,body)?;
        self.cache.borrow_mut().insert(key, value.clone());
        Ok(value)
    }
}

fn validate(state: &Value, journal: &Journal) -> Checked<bool> {
    if journal.started > journal.changes.len() || journal.from >= journal.to {
        return Err("Повреждён журнал RouterOS");
    }
    if state["generation"] == journal.to {
        return Ok(true);
    }
    if state["generation"] != journal.from {
        return Err("Не совпадает поколение журнала RouterOS");
    }
    Ok(false)
}

fn preview<R: Rest>(state: &Value, journal: &Journal, api: Option<&R>) -> Checked<Value> {
    let committed = validate(state, journal)?;
    let mut digest = Sha256::new();
    digest.update(key(journal)?);
    digest.update(state["view"]["revision"].to_string());
    digest.update([committed as u8]);
    let mut rows = Vec::new();
    let mut writes = 0usize;
    let mut blocked = false;
    if !committed && journal.started != 0 {
        let api = api.ok_or(BLOCKED)?;
        let check = Inspect {
            api,
            cache: RefCell::new(BTreeMap::new()),
            intent: Cell::new(None),
        };
        for i in (0..journal.started).rev() {
            let change = &journal.changes[i];
            let result = execute(&check, change, true);
            let (problem, fields) = if let Some(intent) = check.intent.take() {
                digest.update(intent);
                writes += 1;
                ("undo", json!([]))
            } else if let Err(e) = result {
                blocked = true;
                ("conflict", json!([e]))
            } else {
                ("restored", json!([]))
            };
            digest.update(problem.as_bytes());
            rows.push(json!({"path":transaction::operation(change),"key":format!("{}/{}",i+1,journal.changes.len()),
                "problem":problem,"fields":fields,"repairable":problem!="conflict"}));
        }
        // A step can involve many writes. Bind confirmation to all stable
        // fields of the inspected tables, not only to its first write.
        // Moving counters and lease timers cannot invalidate the preview.
        for (path, mut data) in check.cache.into_inner() {
            digest.update(path.as_bytes());
            for row in data.as_array_mut().into_iter().flatten() {
                if let Some(fields) = row.as_object_mut() {
                    for k in [
                        "bytes",
                        "packets",
                        "last-seen",
                        "last-logged",
                        "expires-after",
                        "uptime",
                        "timeout",
                        "creation-time",
                        "last-link-up-time",
                        "last-link-down-time",
                    ] {
                        fields.remove(k);
                    }
                }
            }
            digest.update(serde_json::to_vec(&data).map_err(|_| STALE)?);
        }
        if writes > 0 {
            if let Err(e) = api.check_write() {
                blocked = true;
                rows.push(json!({"path":"REST","key":"RouterOS","problem":"conflict","fields":[e],"repairable":false}));
            }
        }
    }
    Ok(
        json!({"ok":true,"recovery":true,"checked":if committed{0}else{journal.started},
        "changes":rows,"remaining":writes,"committed":committed,"can_restore":!blocked,
        "token":format!("undo-{:x}",digest.finalize())}),
    )
}

pub(crate) fn audit(state: &Value, token: Option<&str>) -> Checked<Value> {
    if crate::veth::moving() || crate::upgrade::pending() || image_update::busy() {
        return Err(STALE);
    }
    let raw = crate::native::read(JOURNAL)?;
    let journal = Journal::deserialize(&raw).map_err(|_| "Не удалось прочитать журнал RouterOS")?;
    let committed = validate(state, &journal)?;
    let api = if committed || journal.started == 0 {
        None
    } else {
        Some(Session::new()?)
    };
    let report = preview(state, &journal, api.as_ref())?;
    let Some(token) = token else {
        return Ok(report);
    };
    if report["token"] != token {
        return Err(STALE);
    }
    if report["can_restore"] != true {
        return Err(BLOCKED);
    }
    if committed || journal.started == 0 {
        super::clear()?;
    } else {
        // Every inverse operation reads live state again. Never use a preview
        // snapshot for a write, and never apply the user's unrelated draft.
        recover(state)?;
    }
    Ok(
        json!({"ok":true,"recovered":true,"restored":report["remaining"],"checked":report["checked"],
        "changes":[],"can_restore":false,"message":"Восстановление RouterOS завершено"}),
    )
}
