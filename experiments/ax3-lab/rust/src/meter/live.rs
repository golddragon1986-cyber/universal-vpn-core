//! Short-lived per-channel graph sampling, independent of the accounting cursor.
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_secs(2);
const GRACE: Duration = Duration::from_secs(4);
type Nodes = BTreeMap<String, [u64; 2]>;
type Point = (f64, Nodes);

struct Snapshot {
    received: Instant,
    session: String,
    nodes: Nodes,
}

impl Snapshot {
    fn rates(&self, before: &Self) -> Option<Nodes> {
        let dt = self.received.saturating_duration_since(before.received);
        if self.session != before.session || dt.is_zero() || dt >= GRACE {
            return None;
        }
        let seconds = dt.as_secs_f64();
        let mut row = Nodes::new();
        for (name, counts) in &self.nodes {
            if name.is_empty() || name.len() > 256 {
                continue;
            }
            let old = before.nodes.get(name).copied().unwrap_or_default();
            let bps =
                [0, 1].map(|i| (counts[i].saturating_sub(old[i]) as f64 * 8.0 / seconds) as u64);
            if bps != [0, 0] {
                row.insert(name.clone(), bps);
                if row.len() == 128 {
                    break;
                }
            }
        }
        Some(row)
    }
}

struct Watch {
    requested: Instant,
    previous: Option<Snapshot>,
    point: Option<Point>,
}

impl Watch {
    fn new(now: Instant) -> Self {
        Self {
            requested: now,
            previous: None,
            point: None,
        }
    }

    fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.requested) >= GRACE
    }

    fn renew(&mut self, now: Instant) -> Option<Point> {
        // A listener can arrive just before the old worker exits.
        if self.expired(now) {
            *self = Self::new(now);
            return None;
        }
        self.requested = now;
        let age = now.saturating_duration_since(self.previous.as_ref()?.received);
        if age >= GRACE {
            return None;
        }
        self.point.clone()
    }

    fn accept(&mut self, next: Option<Snapshot>, at: f64) {
        self.point = next
            .as_ref()
            .zip(self.previous.as_ref())
            .and_then(|(current, old)| current.rates(old))
            .map(|rates| (at, rates));
        self.previous = next;
    }
}

fn state() -> MutexGuard<'static, Option<Watch>> {
    static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
    WATCH.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn latest() -> Option<Point> {
    let mut slot = state();
    let now = Instant::now();
    if let Some(watch) = slot.as_mut() {
        return watch.renew(now);
    }
    // Spawn and retirement use the same lock, so viewers share one poller.
    thread::Builder::new()
        .name("channel-traffic".into())
        .stack_size(256 * 1024)
        .spawn(worker)
        .ok()?;
    *slot = Some(Watch::new(now));
    None
}

fn worker() {
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .input_buffer_size(8192)
        .output_buffer_size(1024)
        .timeout_global(Some(PERIOD))
        .build()
        .into();
    loop {
        let start = Instant::now();
        {
            let mut slot = state();
            if slot.as_ref().is_none_or(|watch| watch.expired(start)) {
                *slot = None;
                return;
            }
        }
        // No lock held during I/O. Drop all other dimensions immediately.
        let next = super::ledger(&agent).ok().flatten().and_then(|mut ledger| {
            Some(Snapshot {
                received: Instant::now(),
                session: ledger.session,
                nodes: ledger.totals.remove("nodes")?,
            })
        });
        if let Some(watch) = state().as_mut() {
            watch.accept(next, crate::dashboard::timestamp());
        }
        thread::sleep(PERIOD.saturating_sub(start.elapsed()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(received: Instant, session: &str, counts: [u64; 2]) -> Option<Snapshot> {
        Some(Snapshot {
            received,
            session: session.into(),
            nodes: Nodes::from([("test".into(), counts)]),
        })
    }

    #[test]
    fn rates_use_monotonic_deltas_and_rebase_on_restart_or_error() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        watch.accept(snapshot(now, "a", [100, 50]), 100.0);
        assert!(watch.renew(now).is_none());
        let tick = now + Duration::from_millis(2500);
        watch.accept(snapshot(tick, "a", [200, 55]), 102.5);
        let point = Some((102.5, Nodes::from([("test".into(), [320, 16])])));
        assert_eq!(watch.renew(tick), point);
        assert_eq!(watch.renew(tick + Duration::from_secs(1)), point);
        watch.accept(snapshot(tick + PERIOD, "b", [900, 200]), 104.5);
        assert!(watch.renew(tick + PERIOD).is_none());
        watch.accept(None, 106.5);
        assert!(watch.previous.is_none());
        watch.accept(snapshot(tick + PERIOD * 3, "b", [1200, 300]), 108.5);
        assert!(watch.point.is_none());
    }

    #[test]
    fn channel_rows_are_sparse_bounded_and_handle_new_nodes() {
        let start = Instant::now();
        let before = snapshot(start, "a", [100, 50]).unwrap();
        let mut after = snapshot(start + PERIOD, "a", [90, 50]).unwrap();
        assert_eq!(after.rates(&before), Some(Nodes::new()));
        for index in 0..130 {
            after.nodes.insert(format!("node-{index}"), [30, 5]);
        }
        let row = after.rates(&before).unwrap();
        assert_eq!(row.len(), 128);
        assert_eq!(row["node-0"], [120, 20]);
    }

    #[test]
    fn demand_expires_and_old_readings_do_not_reappear() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        watch.accept(snapshot(now, "a", [100, 50]), 10.0);
        watch.accept(snapshot(now + PERIOD, "a", [100, 50]), 12.0);
        assert_eq!(watch.point, Some((12.0, Nodes::new())));
        assert!(watch.expired(now + GRACE));
        assert!(watch.renew(now + GRACE).is_none());
        assert!(!watch.expired(now + GRACE));
        assert!(watch.previous.is_none());
    }
}
