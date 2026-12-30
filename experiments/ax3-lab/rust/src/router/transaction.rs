//! Report the failing operation without copying REST bodies, object IDs,
//! addresses, DHCP comments or connection data into the action log.
use super::*;
use std::cell::{Cell, RefCell};

#[cfg(test)]
pub(super) mod tests;

pub(super) const FAILED: &str = "Не завершён откат RouterOS";
pub(crate) const PREFIX: &str = "Первичный сбой RouterOS · ";
const RESTORE_FAILED: &str = "Не удалось восстановить маршрут. Перезапустите контейнер";
const NO_ORIGIN: &str = "Причина первого сбоя в журнале не записана";

// Native operations return static errors. Both the HTTP response and the
// action log are formatted on the calling thread, sometimes in that order.
thread_local! {
    static REPORT: RefCell<Option<(&'static str, String)>> = const { RefCell::new(None) };
    static TRANSIENT: Cell<bool> = const { Cell::new(false) };
}

fn report(code: &'static str, message: String) -> &'static str {
    REPORT.set(Some((code, message)));
    code
}

pub(crate) fn reset() {
    REPORT.set(None);
    TRANSIENT.set(false);
}

pub(super) fn retryable() -> bool {
    TRANSIENT.get()
}

pub(crate) fn message(code: &str) -> std::borrow::Cow<'_, str> {
    REPORT.with_borrow(|slot| {
        if let Some((saved, text)) = slot {
            if *saved == code {
                return std::borrow::Cow::Owned(text.clone());
            }
        }
        crate::storage::message(code)
    })
}

pub(crate) fn local_restore_failed(initial: &'static str, local: &'static str) -> &'static str {
    let first = message(initial);
    report(
        RESTORE_FAILED,
        format!("{first}\nВосстановление конфигурации Mihomo не удалось — {local}"),
    )
}

pub(super) trait Store {
    fn read(&self) -> Checked<Value>;
    fn write(&self, value: &Value) -> Checked<()>;
    fn clear(&self) -> Checked<()>;
    fn retry(&self, _journal: &Journal) {}
    fn stop_retry(&self) {}
}

pub(super) struct FileJournal;
impl Store for FileJournal {
    fn stop_retry(&self) {
        super::recovery::cancel();
    }
    fn retry(&self, journal: &Journal) {
        super::recovery::schedule(journal);
    }
    fn read(&self) -> Checked<Value> {
        crate::native::read(JOURNAL)
    }
    fn write(&self, value: &Value) -> Checked<()> {
        crate::native::save_journal(JOURNAL, value)
    }
    fn clear(&self) -> Checked<()> {
        super::clear()
    }
}

// Flush the committed generation before removing the inverse journal, then
// persist the unlink as well. If the first flush fails, retain the journal.
pub(super) fn sync_directory() -> Checked<()> {
    #[cfg(unix)]
    std::fs::File::open(Path::new(JOURNAL).parent().unwrap())
        .and_then(|directory| directory.sync_all())
        .map_err(|_| "Не удалось синхронизировать каталог журнала RouterOS")?;
    Ok(())
}

// A failed precondition is not a partially applied step. Rolling it back
// could undo a concurrent administrator's work, including a matching edit.
pub(super) struct FirstWrite<'a, R, F> {
    pub api: &'a R,
    pub save: F,
    pub started: Cell<bool>,
}

impl<R: Rest, F: Fn() -> Checked<()>> Rest for FirstWrite<'_, R, F> {
    fn phase(&self, name: &'static str) {
        self.api.phase(name);
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if !self.started.get() && method != "GET" && !select::is_print(path, method, body) {
            (self.save)()?;
            self.started.set(true);
        }
        self.api.send(path, method, body)
    }
}

pub(super) fn operation(change: &Change) -> &'static str {
    match change {
        Change::Clients(_) => "правила перехвата LAN",
        Change::Captured(_) => "список клиентов",
        Change::Route { .. } => "маршрут IPv4",
        Change::Return { .. } => "правило обратного пути",
        Change::Lease { action, .. } => match action.as_str() {
            "pin" => "закрепление DHCP",
            "unpin" => "открепление DHCP",
            "enable" => "включение аренды DHCP",
            "disable" => "отключение аренды DHCP",
            _ => "аренда DHCP",
        },
    }
}

fn step(journal: &Journal, i: usize) -> String {
    format!(
        "шаг {}/{}, {}",
        i + 1,
        journal.changes.len(),
        operation(&journal.changes[i])
    )
}

// Resolve an endpoint to an allow-listed table. Never interpolate a path
// argument, including a RouterOS .id, into a message.
pub(super) fn request(path: &str, method: &str, status: Option<u16>) -> String {
    let verb = match method {
        "GET" | "POST" | "PATCH" | "PUT" | "DELETE" => method,
        _ => "REST",
    };
    let table = [
        "container/restart",
        "ip/dhcp-server/lease/make-static",
        LEASE,
        ROUTE,
        RULE,
        ACL,
        "ip/firewall/filter",
        "ip/firewall/mangle",
        "ip/firewall/nat",
        "routing/table",
        "ip/address",
        "ip/dns",
        "interface/list/member",
        "interface/list",
    ]
    .into_iter()
    .find(|t| path == *t || path.strip_prefix(t).is_some_and(|s| s.starts_with('/')))
    .unwrap_or("RouterOS");
    match status {
        Some(code) => format!("{verb} {table}, HTTP {code}"),
        None => format!("{verb} {table}"),
    }
}

struct Trace<'a, R> {
    api: &'a R,
    phase: Cell<&'static str>,
    failed: Cell<Option<String>>,
    temporary: Cell<bool>,
}
impl<'a, R: Rest> Trace<'a, R> {
    fn new(api: &'a R) -> Self {
        Self {
            api,
            phase: Cell::new(""),
            failed: Cell::new(None),
            temporary: Cell::new(false),
        }
    }
    fn describe(&self, mut stage: String, reason: &'static str) -> String {
        if !self.phase.get().is_empty() {
            stage.push_str(", ");
            stage.push_str(self.phase.get());
        }
        if let Some(call) = self.failed.take() {
            stage.push_str(&format!(" ({call})"));
        }
        format!("{stage} — {}", crate::storage::message(reason))
    }
}
impl<R: Rest> Rest for Trace<'_, R> {
    fn phase(&self, name: &'static str) {
        crate::system::command::step(name);
        self.phase.set(name);
        self.failed.set(None);
        self.temporary.set(false);
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        let response = self.api.send(path, method, body);
        self.temporary.set(
            response
                .as_ref()
                .is_err_and(|e| super::recovery::temporary(e, self.api.status_code())),
        );
        self.failed.set(
            response
                .is_err()
                .then(|| request(path, method, self.api.status_code())),
        );
        response
    }
}

// Continue the entire inverse sequence. Keep original step numbers, since
// reverse execution order and the journal's order are different.
pub(super) fn undo(api: &impl Rest, journal: &Journal) -> Result<(), String> {
    let mut failures = Vec::new();
    let mut count = 0;
    let mut temporary = true;
    for i in (0..journal.started).rev() {
        crate::system::command::record(||format!("Откат RouterOS · {}",step(journal,i)));
        let trace = Trace::new(api);
        if let Err(reason) = execute(&trace, &journal.changes[i], true) {
            temporary &= trace.temporary.get();
            count += 1;
            if failures.len() < 3 {
                failures.push(trace.describe(step(journal, i), reason));
            }
        }
    }
    if failures.is_empty() {
        return Ok(());
    }
    if count > failures.len() {
        failures.push(format!(
            "Ещё ошибок при откате — {}",
            count - failures.len()
        ));
    }
    TRANSIENT.set(temporary);
    Err(failures.join("\n"))
}

// Annotate only the last durable checkpoint. In particular a failed second
// DHCP checkpoint must not accidentally persist an unconfirmed pin.
fn annotate(store: &impl Store, journal: &Journal, initial: &str, rollback: &str) -> Checked<()> {
    let mut raw = store.read()?;
    if raw["from"] != journal.from || raw["to"] != journal.to || raw["started"] != journal.started {
        return Err("Журнал уже изменился");
    }
    let detail = json!({"initial":initial,"rollback":rollback});
    if raw["diagnostic"] != detail {
        raw["diagnostic"] = detail;
        store.write(&raw)?;
    }
    Ok(())
}

fn incomplete(
    store: &impl Store,
    journal: &Journal,
    initial: &str,
    inverse: &str,
    retry: bool,
) -> &'static str {
    let title = if retry {
        "Повторный откат RouterOS не завершён"
    } else {
        FAILED
    };
    let mut saved = match annotate(store, journal, initial, inverse) {
        Ok(()) => "Журнал сохранён".to_owned(),
        Err(e) => format!("Не удалось дополнить журнал — {e}"),
    };
    if retryable() {
        store.retry(journal);
        saved.push_str(". Временная ошибка связи, повторная проверка в фоне");
    } else {
        store.stop_retry();
    }
    report(
        FAILED,
        format!("{PREFIX}{initial}\n{title} · {inverse}\n{saved}"),
    )
}

pub(super) fn recover<R: Rest>(
    state: &Value,
    connect: impl FnOnce() -> Checked<R>,
    store: &impl Store,
) -> Checked<()> {
    reset();
    let mut raw = store.read()?;
    let diagnostic = raw.as_object_mut().and_then(|o| o.remove("diagnostic"));
    let journal = Journal::deserialize(raw).map_err(|_| "Не удалось прочитать журнал RouterOS")?;
    if journal.started > journal.changes.len() || journal.from >= journal.to {
        return Err("Повреждён журнал RouterOS");
    }
    if state["generation"] == journal.to {
        return store.clear();
    }
    if state["generation"] != journal.from {
        return Err("Не совпадает поколение журнала RouterOS");
    }
    if journal.started == 0 {
        return store.clear();
    }
    let initial = diagnostic
        .as_ref()
        .and_then(|d| d["initial"].as_str())
        .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control))
        .unwrap_or(NO_ORIGIN);
    let api = connect().map_err(|why| {
        incomplete(
            store,
            &journal,
            initial,
            &format!("подключение к RouterOS — {why}"),
            true,
        )
    })?;
    undo(&api, &journal).map_err(|failure| incomplete(store, &journal, initial, &failure, true))?;
    store.clear().map_err(|e| {
        report(
            FAILED,
            format!("{PREFIX}{initial}\nПовторный откат выполнен. {e}"),
        )
    })
}

pub(super) fn apply(
    api: &impl Rest,
    mut journal: Journal,
    recheck: Option<usize>,
    next: &Value,
    publish: impl FnOnce(&Value) -> Checked<()>,
    store: &impl Store,
) -> Checked<()> {
    reset();
    let trace = Trace::new(api);
    let mut stage = String::new();
    let result = (|| -> Checked<()> {
        for i in 0..journal.changes.len() {
            stage = step(&journal, i);
            crate::system::command::record(||format!("RouterOS · {stage}"));
            trace.phase("");
            journal.apply_step(&trace, i, |state| {
                crate::system::command::step("Запись журнала отката");
                let checkpoint = serde_json::to_value(state)
                    .map_err(|_| "Ошибка журнала RouterOS")
                    .and_then(|value| store.write(&value));
                if checkpoint.is_err() {
                    trace.phase("запись журнала");
                }
                checkpoint
            })?;
            if recheck == Some(i) {
                trace.phase("проверка маршрута LAN");
                verify_selective_path(&trace, next)?;
            }
        }
        let network = &next["modules"]["network"];
        if linked(network) {
            trace.phase("");
            stage = "проверка привязок DHCP".into();
            verify_owners(network, &affected_leases(&trace, network, &[])?, &[])?;
        }
        trace.phase("");
        stage = "сохранение конфигурации панели".into();
        publish(next)
    })();
    if let Err(error) = result {
        let initial = trace.describe(stage, error);
        if journal.started == 0 {
            return Err(report(
                error,
                format!("{PREFIX}{initial}\nИзменения RouterOS не начинались"),
            ));
        }
        if let Err(inverse) = undo(api, &journal) {
            return Err(incomplete(store, &journal, &initial, &inverse, false));
        }
        let mut detail = format!("{PREFIX}{initial}\nОткат RouterOS выполнен");
        if let Err(e) = store.clear() {
            // A retry can still find the old checkpoint after a cleanup error.
            let _ = annotate(store, &journal, &initial, e);
            detail.push_str(&format!(". {e}"));
        }
        return Err(report(error, detail));
    }
    // The committed generation is authoritative even when cleanup needs a retry.
    let _ = store.clear();
    Ok(())
}
