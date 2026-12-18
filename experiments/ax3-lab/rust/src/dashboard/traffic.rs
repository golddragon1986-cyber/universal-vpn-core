//! One stream of aggregate Mihomo counters for all dashboard clients.
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read};
use std::sync::{Condvar, Mutex, Once};
use std::thread;
use std::time::{Duration, Instant};

const MAX_LINE: usize = 512;
const STALE: Duration = Duration::from_secs(3);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(8);

// Receipt time (Unix seconds), Mbit/s and total bytes, always download then upload.
type Point = (f64, [f64; 2], [u64; 2], Option<super::ProtocolTotals>);
#[derive(Default)]
struct Feed {
    cache: Mutex<Option<(Instant, Point)>>,
    ready: Condvar,
}
static FEED: Feed = Feed {
    cache: Mutex::new(None),
    ready: Condvar::new(),
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Traffic {
    down: u64,
    up: u64,
    down_total: u64,
    up_total: u64,
    protocols: Option<super::ProtocolTotals>,
}

impl Traffic {
    fn point(self, at: f64) -> Point {
        // Mihomo's statistic.Manager swaps the byte counters once per second.
        let mbps = |n: u64| n as f64 * 8.0 / 1_000_000.0;
        (
            at,
            [mbps(self.down), mbps(self.up)],
            [self.down_total, self.up_total],
            self.protocols,
        )
    }
}

fn frame(input: &mut impl BufRead, buf: &mut Vec<u8>) -> Option<Traffic> {
    buf.clear();
    let n = input
        .take((MAX_LINE + 1) as u64)
        .read_until(b'\n', buf)
        .ok()?;
    if n > MAX_LINE || buf.last() != Some(&b'\n') {
        return None;
    }
    serde_json::from_slice(buf).ok()
}

fn fresh(sample: Option<(Instant, Point)>, now: Instant) -> Option<Point> {
    let (received, point) = sample?;
    (now.saturating_duration_since(received) < STALE).then_some(point)
}

impl Feed {
    fn publish(&self, sample: Option<(Instant, Point)>) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = sample;
        self.ready.notify_all();
    }

    fn next(&self, previous: Option<f64>) -> Option<Point> {
        let guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        // A client's one-second tick can land just before and then just
        // after Mihomo's tick. Give the incoming sample a short grace period
        // so that it isn't skipped on alternate frames. Never wait at startup.
        let (sample, _) = self
            .ready
            .wait_timeout_while(guard, Duration::from_millis(220), |cached| {
                cached.is_some_and(|(_, p)| Some(p.0) == previous)
            })
            .unwrap_or_else(|e| e.into_inner());
        fresh(*sample, Instant::now())
    }
}

pub(crate) fn latest(previous: Option<f64>) -> Option<Point> {
    FEED.next(previous)
}

fn worker() {
    // Limit individual reads, not the lifetime of a healthy stream. Mihomo
    // flushes the response headers together with the first one-second tick.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .accept_encoding("identity")
        .max_response_header_size(4096)
        .input_buffer_size(4096)
        .output_buffer_size(1024)
        .timeout_connect(Some(Duration::from_secs(1)))
        .timeout_send_request(Some(Duration::from_secs(1)))
        .timeout_recv_response(Some(STALE))
        .timeout_per_read(Some(STALE))
        .build()
        .into();
    let url = format!("{}/traffic", super::CONTROL);
    let mut buf = Vec::with_capacity(MAX_LINE + 1);
    let mut retry = FIRST_RETRY;
    loop {
        if let Ok(mut response) = agent.get(url.as_str()).call() {
            if response.status().as_u16() == 200 {
                let mut stream = BufReader::with_capacity(512, response.body_mut().as_reader());
                while let Some(row) = frame(&mut stream, &mut buf) {
                    let sample = (Instant::now(), row.point(super::timestamp()));
                    FEED.publish(Some(sample));
                    retry = FIRST_RETRY;
                }
            }
        }
        FEED.publish(None);
        thread::sleep(retry);
        retry = (retry * 2).min(MAX_RETRY);
    }
}

pub(super) fn start() {
    static START: Once = Once::new();
    START.call_once(|| {
        if let Err(e) = thread::Builder::new()
            .name("mihomo-traffic".into())
            .stack_size(256 * 1024)
            .spawn(worker)
        {
            eprintln!("Mihomo traffic stream unavailable: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_ticks_keep_direction_precision_and_totals() {
        let bytes = b"{\"up\":1,\"down\":1250000,\"upTotal\":32,\"downTotal\":9007199254740993}\n\
                      {\"up\":0,\"down\":0,\"upTotal\":32,\"downTotal\":9007199254740993}\n";
        let mut input = BufReader::with_capacity(3, &bytes[..]);
        let mut buf = Vec::new();
        let totals = [9_007_199_254_740_993, 32];
        assert_eq!(
            frame(&mut input, &mut buf).unwrap().point(9.5),
            (9.5, [10.0, 0.000008], totals, None)
        );
        assert_eq!(
            frame(&mut input, &mut buf).unwrap().point(10.5),
            (10.5, [0.0, 0.0], totals, None)
        );
        assert!(frame(&mut input, &mut buf).is_none());
    }

    #[test]
    fn protocol_counters_share_one_sample_with_the_total() {
        let mut input = &b"{\"up\":5,\"down\":6,\"upTotal\":700,\"downTotal\":240,\"protocols\":{\"tcp_upload\":600,\"tcp_download\":100,\"udp_upload\":100,\"udp_download\":140}}\n"[..];
        let (_, _, totals, protocols) = frame(&mut input, &mut Vec::new()).unwrap().point(9.5);
        let p = protocols.unwrap();
        assert_eq!(totals, [p.tcp_download+p.udp_download, p.tcp_upload+p.udp_upload]);
    }

    #[test]
    fn rejects_invalid_incomplete_and_oversized_ticks() {
        let mut buf = Vec::new();
        for row in [
            "{\"up\":1,\"down\":0,\"upTotal\":2,\"downTotal\":3}",
            "{\"up\":1,\"down\":0,\"upTotal\":2}\n",
            "{\"up\":1,\"down\":-1,\"upTotal\":2,\"downTotal\":3}\n",
            "bad\n",
        ] {
            assert!(frame(&mut row.as_bytes(), &mut buf).is_none());
        }
        let bytes = [b' '; MAX_LINE * 2];
        assert!(frame(&mut &bytes[..], &mut buf).is_none());
        assert_eq!(buf.len(), MAX_LINE + 1);
    }

    #[test]
    fn early_viewers_receive_the_new_tick_together() {
        let feed = Feed::default();
        let sample = |ts| (Instant::now(), (ts, [1.0, 2.0], [3, 4], None));
        feed.publish(Some(sample(1.0)));
        assert_eq!(feed.next(None).unwrap().0, 1.0);
        std::thread::scope(|s| {
            let a = s.spawn(|| feed.next(Some(1.0)));
            let b = s.spawn(|| feed.next(Some(1.0)));
            std::thread::sleep(Duration::from_millis(15));
            feed.publish(Some(sample(2.0)));
            for reader in [a, b] {
                assert_eq!(reader.join().unwrap().unwrap().0, 2.0);
            }
        });
        feed.publish(None);
        assert!(feed.next(Some(2.0)).is_none());
    }

    #[test]
    fn repeated_reads_keep_original_time_and_expire_on_monotonic_clock() {
        let now = Instant::now();
        let point = (123.25, [1.0, 2.0], [100, 200], None);
        let sample = Some((now, point));
        assert_eq!(fresh(sample, now), Some(point));
        assert_eq!(fresh(sample, now + Duration::from_secs(1)), Some(point));
        assert_eq!(fresh(sample, now + STALE), None);
        assert_eq!(fresh(None, now), None);
    }
}
