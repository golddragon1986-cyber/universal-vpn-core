//! Configuration changes are exclusive. Adjacent read-only VPN latency
//! checks can run concurrently without overtaking any other job. Requests and private
//! receipts are bounded and RAM-only. The ordinary action ledger persists
//! labels, timing and safe errors, never request bodies, tokens or results.
use crate::{native, system};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

type Checked<T> = Result<T, &'static str>;
const MAX_PENDING: usize = 64;
const MAX_INPUT: usize = 16 * 1024 * 1024;
const MAX_RESULT: usize = 8 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(600);
const UNSUPPORTED: &str = "Эту операцию нельзя поставить в очередь";
const FULL: &str = "Очередь заполнена. Дождитесь завершения текущей операции";
const LOST: &str = "Результат недоступен. Проверьте журнал операций перед повтором";
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
thread_local! {static WORKER:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub fn in_worker() -> bool {
    WORKER.get()
}

enum Delivery<'a> {
    Receipt(&'a str),
    Direct(SyncSender<Value>),
}

struct Task {
    probe: bool,
    key: u64,
    nonce: String,
    fingerprint: [u8; 32],
    path: &'static str,
    body: Vec<u8>,
    reply: Option<SyncSender<Value>>,
}
struct Receipt {
    key: u64,
    nonce: String,
    fingerprint: [u8; 32],
    finished: Instant,
    output: Vec<u8>,
}
struct Active {
    probe: bool,
    key: u64,
    nonce: String,
    fingerprint: [u8; 32],
}
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Task>,
    running: Vec<Active>,
    receipts: VecDeque<Receipt>,
}
impl Queue {
    fn clean(&mut self) {
        let mut bytes = self.receipts.iter().map(|r| r.output.len()).sum::<usize>();
        while self.receipts.front().is_some_and(|r| {
            r.finished.elapsed() > TTL || self.receipts.len() > 160 || bytes > MAX_RESULT
        }) {
            if let Some(old) = self.receipts.pop_front() {
                bytes -= old.output.len();
            }
        }
    }
    fn find(&self, nonce: &str) -> Option<(u64, [u8; 32])> {
        self.waiting
            .iter()
            .find(|r| r.nonce == nonce)
            .map(|r| (r.key, r.fingerprint))
            .or_else(|| {
                self.running
                    .iter()
                    .find(|r| r.nonce == nonce)
                    .map(|r| (r.key, r.fingerprint))
            })
            .or_else(|| {
                self.receipts
                    .iter()
                    .find(|r| r.nonce == nonce)
                    .map(|r| (r.key, r.fingerprint))
            })
    }
    fn push(
        &mut self,
        path: &'static str,
        body: Vec<u8>,
        delivery: Delivery<'_>,
        create: impl FnOnce() -> Checked<u64>,
    ) -> Checked<u64> {
        self.clean();
        let fingerprint: [u8; 32] = Sha256::new()
            .chain_update(path)
            .chain_update(&body)
            .finalize()
            .into();
        if let Delivery::Receipt(nonce) = &delivery {
            if let Some((id, old)) = self.find(nonce) {
                if old != fingerprint {
                    return Err("Идентификатор уже использован для другой команды");
                }
                return Ok(id);
            }
        }
        let size = self.waiting.iter().map(|r| r.body.len()).sum::<usize>();
        if self.waiting.len() >= MAX_PENDING || size + body.len() > MAX_INPUT {
            return Err(FULL);
        }
        if self.waiting.iter().any(|r| r.fingerprint == fingerprint)
            || self.running.iter().any(|r| r.fingerprint == fingerprint)
        {
            return Err("Эта операция уже в очереди");
        }
        let key = create()?;
        // Direct requests have no client token. Keep their IDs outside the
        // public 32-hex namespace, including while they are still pending.
        let (nonce, reply) = match delivery {
            Delivery::Receipt(id) => (id.into(), None),
            Delivery::Direct(tx) => (format!("direct:{key}"), Some(tx)),
        };
        // Keep oversized requests on the serial path. Never fan out a
        // mutation just because its JSON happens to contain "probe".
        let probe = body.len() <= 16 * 1024
            && (path == "/api/native/probe"
                || (path == "/api/native/run"
                    && serde_json::from_slice::<Value>(&body)
                        .is_ok_and(|v| v["module"] == "vpn" && v["action"] == "probe")));
        self.waiting.push_back(Task {
            probe,
            key,
            body,
            nonce,
            reply,
            path,
            fingerprint,
        });
        Ok(key)
    }
    fn ready(&self) -> bool {
        self.waiting.front().is_some_and(|next| {
            self.running.is_empty()
                || (next.probe
                    && self.running.len() < native::PROBE_LIMIT
                    && self.running.iter().all(|job| job.probe))
        })
    }
    fn begin(&mut self) -> Option<Task> {
        if !self.ready() {
            return None;
        }
        let task = self.waiting.pop_front()?;
        self.running.push(Active {
            probe: task.probe,
            key: task.key,
            nonce: task.nonce.clone(),
            fingerprint: task.fingerprint,
        });
        Some(task)
    }
    fn done(&mut self, task: &Task, result: Value) {
        self.running.retain(|r| r.key != task.key);
        if let Some(reply) = &task.reply {
            // Each channel has one slot and receives exactly one result, even
            // on cancellation. Never block the queue or retain a second copy.
            let _ = reply.try_send(result);
            return;
        }
        let data = serde_json::to_vec(&result).unwrap_or_default();
        let output = if data.len() > MAX_RESULT {
            Vec::new()
        } else {
            data
        };
        self.receipts.push_back(Receipt {
            key: task.key,
            nonce: task.nonce.clone(),
            fingerprint: task.fingerprint,
            output,
            finished: Instant::now(),
        });
        self.clean();
    }
    fn cancel(&mut self, key: u64) -> Checked<()> {
        if self.running.iter().any(|r| r.key == key) {
            return Err("Панель уже выполняет операцию. Дождитесь результата");
        }
        let index = self
            .waiting
            .iter()
            .position(|r| r.key == key)
            .ok_or("Задача больше не ожидает запуска")?;
        let task = self.waiting.remove(index).ok_or("Нет операции")?;
        self.done(
            &task,
            json!({"ok":false,"message":"Операция отменена до запуска"}),
        );
        Ok(())
    }
    fn result(&mut self, nonce: &str) -> Checked<Value> {
        self.clean();
        if let Some(position) = self.waiting.iter().position(|r| r.nonce == nonce) {
            return Ok(json!({"ok":true,"state":"queued","position":position+1}));
        }
        if self.running.iter().any(|r| r.nonce == nonce) {
            return Ok(json!({"ok":true,"state":"running"}));
        }
        let r = self
            .receipts
            .iter()
            .find(|r| r.nonce == nonce)
            .ok_or(LOST)?;
        let value: Value = serde_json::from_slice(&r.output).map_err(|_| LOST)?;
        Ok(json!({"ok":true,"state":"finished","result":value}))
    }
}
fn state() -> &'static (Mutex<Queue>, Condvar) {
    static STATE: OnceLock<(Mutex<Queue>, Condvar)> = OnceLock::new();
    STATE.get_or_init(|| (Mutex::new(Queue::default()), Condvar::new()))
}
fn queue() -> MutexGuard<'static, Queue> {
    state().0.lock().unwrap_or_else(|e| e.into_inner())
}
pub(crate) fn busy() -> bool {
    let q = queue();
    !q.running.is_empty() || !q.waiting.is_empty()
}
fn worker() {
    WORKER.set(true);
    loop {
        let task = {
            let mut q = state()
                .1
                .wait_while(queue(), |q| !q.ready())
                .unwrap_or_else(|e| e.into_inner());
            let Some(task) = q.begin() else { continue };
            task
        };
        if task.probe {
            let task = Arc::new(task);
            let check = Arc::clone(&task);
            if thread::Builder::new()
                .name("vpn-probe".into())
                .spawn(move || {
                    WORKER.set(true);
                    execute(&check);
                })
                .is_err()
            {
                // Still deliver the receipt if the router cannot start another thread.
                execute(&task);
            }
        } else {
            execute(&task);
        }
    }
}
fn execute(task: &Task) {
    let start = Instant::now();
    system::stage(task.key, "running", None, None);
    let _command=(!task.probe).then(||system::command::begin(task.key));
    let (code, mut result) = native::dispatch(task.path, true, &task.body);
    let success = code.starts_with("200") && result["ok"] != false;
    // The native dispatcher returns static string errors. Do not copy
    // arbitrary values from successful module responses into the ledger.
    let error = if success {
        None
    } else {
        Some(
            result["error"]
                .as_str()
                .unwrap_or("Операция завершилась с ошибкой"),
        )
    };
    if success {
        if let Some(report) = result.get("lan_sync") {
            system::note_lan_sync(task.key, report);
        }
    }
    let draft_rejected = system::stage_result(
        task.key,
        if success { "done" } else { "error" },
        Some(start.elapsed()),
        error,
        success.then_some(&result),
    );
    if draft_rejected {
        // The caller must still receive the validation error in its editor.
        result["draft_rejected"] = true.into();
    }
    queue().done(task, result);
    state().1.notify_one();
}
fn start() -> Checked<()> {
    static START: OnceLock<bool> = OnceLock::new();
    if *START.get_or_init(|| {
        thread::Builder::new()
            .name("actions".into())
            .spawn(worker)
            .is_ok()
    }) {
        Ok(())
    } else {
        Err("Не удалось запустить очередь действий")
    }
}
fn target(path: &str, body: &Value) -> Checked<&'static str> {
    if !body.is_object() {
        return Err("Нужны параметры действия");
    }
    let module = s(&body["module"]);
    let action = s(&body["action"]);
    match path {
        "native/draft" => Ok("/api/native/draft"),
        "native/apply" => Ok("/api/native/apply"),
        "native/discard" => Ok("/api/native/discard"),
        "native/switch" => Ok("/api/native/switch"),
        "native/policy" => Ok("/api/native/policy"),
        "native/probe" => Ok("/api/native/probe"),
        "native/edit"
            if matches!(
                module,
                "vpn"
                    | "network"
                    | "geo"
                    | "automation"
                    | "library"
                    | "channel"
                    | "system"
                    | "scenario"
            ) =>
        {
            Ok("/api/native/edit")
        }
        "native/run"
            if matches!(
                (module, action),
                ("system", "versions" | "package")
                    | ("vpn", "probe")
                    | ("network", "flush")
                    | ("geo", "categories")
            ) =>
        {
            Ok("/api/native/run")
        }
        _ => Err(UNSUPPORTED),
    }
}
fn nonce(args: &Value) -> Checked<&str> {
    let raw = s(&args["nonce"]);
    if raw.len() == 32 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(raw)
    } else {
        Err("Некорректный идентификатор операции")
    }
}
fn enqueue(path: &'static str, body: &Value, delivery: Delivery<'_>) -> Checked<u64> {
    let bytes = serde_json::to_vec(body).map_err(|_| "Проверьте параметры")?;
    if bytes.len() > 12 * 1024 * 1024 {
        return Err(FULL);
    }
    start()?;
    let key = queue().push(path, bytes, delivery, || system::queued(path, body))?;
    state().1.notify_one();
    Ok(key)
}

// Direct HTTP clients expect the original edit result, not a polling token.
// The worker dispatches the same request once and must never wait on itself.
pub(crate) fn synchronous(path: &str, body: &Value) -> Checked<Value> {
    if in_worker() || !native::immediate_request(path, body) {
        return Err(UNSUPPORTED);
    }
    let path = target(path.strip_prefix("/api/").ok_or(UNSUPPORTED)?, body)?;
    let (tx, rx) = sync_channel(1);
    enqueue(path, body, Delivery::Direct(tx))?;
    rx.recv().map_err(|_| LOST)
}

pub fn run(action: &str, args: &Value) -> Checked<Value> {
    match action {
        "submit" => {
            let body = &args["body"];
            let path = target(s(&args["path"]), body)?;
            let key = enqueue(path, body, Delivery::Receipt(nonce(args)?))?;
            Ok(json!({"ok":true,"key":key}))
        }
        "result" => queue().result(nonce(args)?),
        "ack" => {
            let id = nonce(args)?;
            if let Some(r) = queue().receipts.iter_mut().find(|r| r.nonce == id) {
                r.output = Vec::new();
            }
            Ok(json!({"ok":true}))
        }
        "cancel" => {
            let key = args["key"].as_u64().ok_or("Выберите операцию")?;
            queue().cancel(key)?;
            state().1.notify_one();
            system::stage(key, "canceled", None, None);
            Ok(json!({"ok":true}))
        }
        "report" => system::command::report(args),
        "events" => Ok(system::events()),
        _ => Err("Нет такого действия очереди"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_nested_dispatch_or_private_reads() {
        assert!(target(
            "native/edit",
            &json!({"module":"scenario","action":"settings"})
        )
        .is_ok());
        assert!(target("native/run", &json!({"module":"queue","action":"submit"})).is_err());
        assert!(target("native/run", &json!({"module":"vpn","action":"connection"})).is_err());
        assert!(target("native/run", &json!({"module":"system","action":"backup"})).is_err());
        assert!(target(
            "native/edit",
            &json!({"module":"vpn","action":"set_enabled"})
        )
        .is_ok());
        assert!(nonce(&json!({"nonce":"../bad"})).is_err());
    }
    #[test]
    fn parallel_probes_preserve_receipts_and_never_pass_a_write() {
        let mut q = Queue::default();
        let path = "/api/native/run";
        let probe = |i| {
            serde_json::to_vec(&json!({"module":"vpn","action":"probe","args":{"name":i}})).unwrap()
        };
        for i in 1..=11 {
            q.push(path, probe(i), Delivery::Receipt(&i.to_string()), || Ok(i))
                .unwrap();
        }
        q.push(
            "/api/native/edit",
            probe(12),
            Delivery::Receipt("edit"),
            || Ok(12),
        )
        .unwrap();
        q.push(path, probe(13), Delivery::Receipt("last"), || Ok(13))
            .unwrap();
        let mut active = Vec::new();
        for i in 1..=10 {
            let t = q.begin().unwrap();
            assert_eq!(t.key, i);
            assert_eq!(q.result(&i.to_string()).unwrap()["state"], "running");
            active.push(t);
        }
        assert!(q.begin().is_none());
        assert!(q.cancel(7).is_err());
        assert_eq!(
            q.push(path, probe(7), Delivery::Receipt("7"), || panic!()),
            Ok(7)
        );
        assert!(q
            .push(path, probe(7), Delivery::Receipt("duplicate"), || panic!())
            .is_err());
        q.done(&active.remove(6), json!({"delay_ms":42}));
        assert_eq!(q.result("7").unwrap()["result"]["delay_ms"], 42);
        active.push(q.begin().unwrap());
        assert_eq!(active.last().unwrap().key, 11);
        while let Some(t) = active.pop() {
            assert!(q.begin().is_none());
            q.done(&t, json!({"ok":true}));
        }
        let edit = q.begin().unwrap();
        assert_eq!(edit.key, 12);
        assert!(!edit.probe);
        assert!(q.begin().is_none());
        q.done(&edit, json!({"ok":true}));
        assert_eq!(q.begin().unwrap().key, 13);
    }

    #[test]
    fn direct_replies_share_fifo_and_cancel_without_receipts() {
        let path = "/api/native/edit";
        let mut q = Queue::default();
        let (tx, rx) = sync_channel(1);
        let (cancel, canceled) = sync_channel(1);
        q.push(path, vec![1], Delivery::Direct(tx), || Ok(1))
            .unwrap();
        q.push(path, vec![2], Delivery::Direct(cancel), || Ok(2))
            .unwrap();
        let task = q.begin().unwrap();
        assert_eq!(task.key, 1);
        assert!(nonce(&json!({"nonce":task.nonce})).is_err());
        assert!(q
            .push(path, vec![1], Delivery::Receipt("duplicate"), || panic!())
            .is_err());
        q.cancel(2).unwrap();
        assert_eq!(canceled.try_recv().unwrap()["ok"], false);
        assert_eq!(q.running.len(), 1);
        let reply = json!({"ok":false,"error":"validation","draft_rejected":true});
        q.done(&task, reply.clone());
        assert_eq!(rx.try_recv().unwrap(), reply);
        assert!(q.receipts.is_empty());
        assert!(q.running.is_empty());
        assert!(q.waiting.is_empty());
    }
    #[test]
    fn direct_edits_wait_behind_panel_tasks_and_keep_private_results() {
        let mut q = Queue::default();
        let path = "/api/native/edit";
        let (tx, rx) = sync_channel(1);
        q.push(path, vec![1], Delivery::Receipt("panel"), || Ok(1))
            .unwrap();
        q.push(path, vec![2], Delivery::Direct(tx), || Ok(2))
            .unwrap();
        let first = q.begin().unwrap();
        assert_eq!(first.key, 1);
        q.done(&first, json!({"ok":true}));
        let second = q.begin().unwrap();
        let reply = json!({"ok":true,"applied":true,"pending":true});
        q.done(&second, reply.clone());
        assert_eq!(rx.try_recv().unwrap(), reply);
        assert_eq!(q.receipts.len(), 1);
        assert_eq!(q.result("panel").unwrap()["result"], json!({"ok":true}));
        assert_eq!(
            synchronous("/api/native/apply", &json!({})),
            Err(UNSUPPORTED)
        );
        assert_eq!(
            synchronous(path, &json!({"module":"network"})),
            Err(UNSUPPORTED)
        );
    }
    #[test]
    fn fifo_duplicate_receipts_and_cancellation() {
        let mut q = Queue::default();
        let body = b"private".to_vec();
        let path = "/api/native/apply";
        assert_eq!(
            q.push(path, body.clone(), Delivery::Receipt("token"), || Ok(1)),
            Ok(1)
        );
        assert_eq!(
            q.push(path, body.clone(), Delivery::Receipt("token"), || panic!(
                "duplicate"
            )),
            Ok(1)
        );
        assert!(q
            .push(path, body.clone(), Delivery::Receipt("second"), || Ok(2))
            .is_err());
        assert!(q
            .push(path, vec![2], Delivery::Receipt("token"), || Ok(2))
            .is_err());
        q.push(path, vec![2], Delivery::Receipt("second"), || Ok(2))
            .unwrap();
        q.push(path, vec![3], Delivery::Receipt("third"), || Ok(3))
            .unwrap();
        assert_eq!(q.result("third").unwrap()["position"], 3);
        let first = q.begin().unwrap();
        assert_eq!(first.key, 1);
        assert!(q.begin().is_none());
        assert!(q.cancel(1).is_err());
        q.cancel(2).unwrap();
        assert_eq!(q.result("token").unwrap()["state"], "running");
        assert_eq!(q.result("second").unwrap()["result"]["ok"], false);
        q.done(&first, json!({"ok":true,"message":"ok"}));
        assert!(!q.result("token").unwrap().to_string().contains("private"));
        assert!(q.result("other").is_err());
        assert_eq!(q.begin().unwrap().key, 3);
    }
    #[test]
    fn rejected_draft_receipt_preserves_editor_error() {
        let mut q = Queue::default();
        q.push(
            "/api/native/edit",
            vec![1],
            Delivery::Receipt("editor"),
            || Ok(1082),
        )
        .unwrap();
        let task = q.begin().unwrap();
        let rejection = json!({"ok":false,"message":"Проверьте правило","draft_rejected":true});
        q.done(&task, rejection.clone());
        assert_eq!(q.result("editor").unwrap()["result"], rejection);
        assert!(q.result("another").is_err());
    }
    #[test]
    fn reject_overflow_before_ledger_and_expire_old_results() {
        let mut q = Queue::default();
        for n in 0..MAX_PENDING {
            q.push(
                "/edit",
                vec![n as u8],
                Delivery::Receipt(&n.to_string()),
                || Ok(n as u64),
            )
            .unwrap();
        }
        assert_eq!(
            q.push("/edit", vec![255], Delivery::Receipt("x"), || panic!(
                "overflow"
            )),
            Err(FULL)
        );
        let active = q.begin().unwrap();
        q.done(&active, json!({"ok":true}));
        q.receipts[0].finished = Instant::now() - TTL;
        assert!(q.result("0").is_err());
    }
}
