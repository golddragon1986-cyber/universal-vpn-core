//! Per-command execution journal. Capture only trusted step labels, numeric
//! counters and allow-listed REST operations. Never retain bodies or receipts.
use super::*;
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use std::cell::RefCell;
use std::io::{Read, Write};

const MAX_TEXT: usize = 512 * 1024;
const MAX_ENCODED: usize = 48 * 1024;
const MISSING: &str = "Отчёт больше не доступен в очереди";
const BAD: &str = "Не удалось прочитать журнал команды";
struct Trace {
    key: u64,
    start: Instant,
    text: String,
    limited: bool,
}
thread_local! {
    static CURRENT:RefCell<Option<Trace>>=const {RefCell::new(None)};
}
pub(crate) struct Scope(Option<Trace>);
impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.replace(self.0.take());
    }
}

pub(crate) fn begin(key: u64) -> Scope {
    let scope = Scope(CURRENT.replace(Some(Trace {
        key,
        start: Instant::now(),
        text: String::new(),
        limited: false,
    })));
    step("Начало выполнения команды");
    scope
}

pub(crate) fn record(message: impl FnOnce() -> String) {
    CURRENT.with_borrow_mut(|current| {
        let Some(t) = current else { return };
        if t.limited {
            return;
        }
        let line = format!("+{} мс   {}\n", t.start.elapsed().as_millis(), message());
        if t.text.len() + line.len() > MAX_TEXT - 128 {
            t.limited = true;
            t.text
                .push_str("Достигнут предел размера журнала команды.\n");
        } else {
            t.text.push_str(&line);
        }
    })
}
pub(crate) fn step(label: &'static str) {
    if !label.is_empty() {
        record(|| label.to_owned());
    }
}

fn encode(lines: &str) -> Option<String> {
    let mut data = DeflateEncoder::new(Vec::new(), Compression::fast());
    data.write_all(lines.as_bytes()).ok()?;
    let encoded = STANDARD.encode(data.finish().ok()?);
    (encoded.len() <= MAX_ENCODED).then_some(encoded)
}

// Store with the existing atomic events snapshot. Never write the flash
// once per REST request, or include expanded logs in the live SSE stream.
pub(super) fn attach(row: &mut Value) {
    CURRENT.with_borrow(|current| {
        let Some(t) = current.as_ref().filter(|t| row["key"] == t.key) else {
            return;
        };
        if let Some(data) = encode(&t.text) {
            row["execution"] = data.into();
        } else {
            row["execution_limited"] = true.into();
        }
    });
}

fn decode(data: &str) -> Checked<String> {
    if data.len() > MAX_ENCODED {
        return Err(BAD);
    }
    let packed = STANDARD.decode(data).map_err(|_| BAD)?;
    let mut text = String::new();
    DeflateDecoder::new(packed.as_slice())
        .take((MAX_TEXT + 1) as u64)
        .read_to_string(&mut text)
        .map_err(|_| BAD)?;
    if text.len() > MAX_TEXT {
        return Err(BAD);
    }
    Ok(text)
}

pub(super) fn brief(row: &Value) -> Value {
    let mut out = json!({});
    for (name, value) in row.as_object().into_iter().flatten() {
        if !matches!(name.as_str(), "execution" | "supervisor") {
            out[name] = value.clone()
        }
    }
    out
}

pub(crate) fn report(args: &Value) -> Checked<Value> {
    let key = args["key"].as_u64().ok_or(MISSING)?;
    let row = {
        let q = EVENTS.lock().map_err(|_| BAD)?;
        q.iter()
            .find(|r| r["key"] == key && visible(r))
            .cloned()
            .ok_or(MISSING)?
    };
    let log = row["execution"].as_str().map(decode).transpose()?;
    Ok(json!({"ok":true,"entry":brief(&row),"log":log}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logs_are_isolated_bounded_and_excluded_from_streams() {
        let _outer = begin(111);
        step("Загрузка");
        let mut row = json!({"key":111,"supervisor":{"digest":"sensitive"}});
        {
            let _inner = begin(222);
            step("nested");
            attach(&mut row);
            assert!(row.get("execution").is_none());
        }
        let background = std::thread::spawn(|| {
            let _scope = begin(333);
            step("other worker");
        });
        background.join().unwrap();
        step("Проверка");
        attach(&mut row);
        let text = decode(s(&row["execution"])).unwrap();
        assert!(text.contains("Загрузка") && text.contains("Проверка"));
        assert!(!text.contains("nested") && !text.contains("other worker"));
        assert_eq!(brief(&row), json!({"key":111}));
        assert!(decode("!").is_err());
        assert!(decode(&encode(&"a".repeat(MAX_TEXT + 1)).unwrap()).is_err());
    }
}
