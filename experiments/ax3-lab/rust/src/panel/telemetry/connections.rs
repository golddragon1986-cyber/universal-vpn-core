//! Pull the connection table once per interval, away from SSE writers.
//! The last reader leaving also retires the worker and releases the snapshot.
use serde_json::Value;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_secs(15);
const GRACE: Duration = Duration::from_secs(4);
const MAX_TEXT: usize = 256 * 1024;
type Rows = Result<Value, &'static str>;

#[derive(Default)]
struct Cache {
    // Some only while a single worker owns this feed.
    requested: Option<Instant>,
    started: Option<Instant>,
    sample: Option<(Instant, Arc<Rows>)>,
}

impl Cache {
    fn due(&self, now: Instant, period: Duration) -> bool {
        self.started
            .is_none_or(|start| now.saturating_duration_since(start) >= period)
    }

    fn result(&self, after: Option<Instant>) -> Option<(Instant, Arc<Rows>)> {
        self.sample
            .as_ref()
            .filter(|(at, _)| Some(*at) > after)
            .cloned()
    }
}

struct Feed {
    cache: Mutex<Cache>,
    wake: Condvar,
    period: Duration,
    fetch: fn() -> Rows,
}

static LOGS: LazyLock<Feed> = LazyLock::new(|| Feed::new(PERIOD, fetch));
static MONITOR: LazyLock<Feed> =
    LazyLock::new(|| Feed::new(Duration::from_secs(2), crate::diagnostics::connections));

pub(super) fn latest(after: Option<Instant>) -> Option<(Instant, Rows)> {
    LOGS.latest(after)
}
pub(super) fn monitor(after: Option<Instant>) -> Option<(Instant, Rows)> {
    MONITOR.latest(after)
}

impl Feed {
    fn new(period: Duration, fetch: fn() -> Rows) -> Self {
        Self {
            cache: Mutex::default(),
            wake: Condvar::new(),
            period,
            fetch,
        }
    }

    fn cache(&self) -> MutexGuard<'_, Cache> {
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn latest(&'static self, after: Option<Instant>) -> Option<(Instant, Rows)> {
        let mut state = self.cache();
        let now = Instant::now();
        if state.requested.is_none() {
            // Keep the cooldown even across rapid tab changes.
            if !state.due(now, self.period) {
                return None;
            }
            if thread::Builder::new()
                .name("connection-list".into())
                .stack_size(512 * 1024)
                .spawn(move || self.worker())
                .is_err()
            {
                state.started = Some(now);
                return Some((now, Err("Не удалось запустить опрос соединений")));
            }
        } else if state.due(now, self.period) {
            self.wake.notify_one();
        }
        state.requested = Some(now);
        let (at, rows) = state.result(after)?;
        drop(state);
        Some((at, (*rows).clone()))
    }
}

fn fetch() -> Rows {
    // The existing reader limits the HTTP response to 4 MiB and projects
    // only 400 rows of eight scalar fields. Also bound retained text per copy.
    let mut data = crate::system::run("connections", &Value::Null, &Value::Null)?;
    let rows = data["rows"].take();
    let mut remaining = MAX_TEXT;
    for row in rows.as_array().into_iter().flatten() {
        for value in row.as_object().into_iter().flat_map(|r| r.values()) {
            if value.is_object() || value.is_array() {
                return Err("Некорректные данные соединения");
            }
            if let Some(text) = value.as_str() {
                remaining = remaining
                    .checked_sub(text.len())
                    .ok_or("Слишком большой список соединений")?;
            }
        }
    }
    Ok(rows)
}

impl Feed {
    fn worker(&self) {
        let mut state = self.cache();
        while let Some(requested) = state.requested {
            let left = GRACE.saturating_sub(requested.elapsed());
            if left.is_zero() {
                state.sample = None;
                state.requested = None;
                return;
            }
            // Only a new request at or after the deadline can trigger another read.
            if state.due(requested, self.period) {
                state.started = Some(Instant::now());
                drop(state);
                let rows = Arc::new((self.fetch)());
                state = self.cache();
                state.sample = Some((Instant::now(), rows));
            } else {
                (state, _) = self
                    .wake
                    .wait_timeout(state, left)
                    .unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewers_share_one_snapshot_and_reopening_respects_the_deadline() {
        let now = Instant::now();
        let initial = Cache::default();
        assert!(initial.due(now, PERIOD));
        assert!(initial.result(None).is_none());
        let state = Cache {
            started: Some(now),
            sample: Some((now, Arc::new(Ok(Value::Array(Vec::new()))))),
            ..Cache::default()
        };
        let (stamp, first) = state.result(None).unwrap();
        let (_, second) = state.result(None).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(state.result(Some(stamp)).is_none());
        assert!(!state.due(now + GRACE, PERIOD));
        assert!(state.due(now + PERIOD, PERIOD));
        assert!(state.due(now + Duration::from_secs(2), MONITOR.period));
    }
}
