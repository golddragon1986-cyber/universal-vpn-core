//! One resource poller for all live viewers, independent of traffic accounting.
use super::{timestamp, Cpu, Device, ResourceSampler, Resources, PERIOD};
use crate::router::DashboardSession;
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

const LIVE: Duration = Duration::from_secs(2);
type Sample = (f64, Resources, Device, bool);

#[derive(Default)]
struct State {
    viewers: usize,
    latest: Option<Sample>,
}

impl State {
    fn remaining(&self, elapsed: Duration) -> Duration {
        let interval = if self.viewers == 0 {
            Duration::from_secs(PERIOD)
        } else {
            LIVE
        };
        interval.saturating_sub(elapsed)
    }
}

#[derive(Default)]
struct Feed {
    state: Mutex<State>,
    changed: Condvar,
}

struct Viewer<'a>(&'a Feed);

impl Drop for Viewer<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.viewers -= 1;
        if state.viewers == 0 {
            self.0.changed.notify_one();
        }
    }
}

impl Feed {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn subscribe(&self) -> Viewer<'_> {
        let mut state = self.lock();
        state.viewers += 1;
        if state.viewers == 1 {
            self.changed.notify_one();
        }
        Viewer(self)
    }

    // Recompute from the previous poll start on each wake. Reconnecting
    // viewers cannot force a burst of REST requests or postpone a due poll.
    fn wait(&self, started: Instant) {
        let mut state = self.lock();
        loop {
            let remaining = state.remaining(started.elapsed());
            if remaining.is_zero() {
                return;
            }
            (state, _) = self
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

static FEED: LazyLock<Feed> = LazyLock::new(Feed::default);

#[must_use = "keep the subscription for the lifetime of the live stream"]
pub(crate) fn subscribe() -> impl Drop {
    FEED.subscribe()
}

pub(super) fn latest() -> Option<(f64, Resources, Device, bool)> {
    FEED.lock().latest.clone()
}

fn collect() {
    let mut api = DashboardSession::default();
    let mut sampler = ResourceSampler::default();
    let mut last_cpu = Cpu::read();
    loop {
        let started = Instant::now();
        let router = crate::router::configured();
        if !router {
            api = DashboardSession::default();
        }
        let mut point = Resources::read(&mut last_cpu, router);
        let device = sampler.sample(started, router, &mut point, || api.resources().ok());
        FEED.lock().latest = Some((timestamp(), point, device, router));
        FEED.wait(started);
    }
}

pub(super) fn start() {
    if let Err(e) = thread::Builder::new()
        .name("resources".into())
        .stack_size(512 * 1024)
        .spawn(collect)
    {
        eprintln!("Resource sampler unavailable: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_and_last_viewer_change_the_deadline_without_restarting_it() {
        let feed = Feed::default();
        let age = Duration::from_secs(5);
        assert_eq!(feed.lock().remaining(age), Duration::from_secs(10));
        let first = feed.subscribe();
        assert_eq!(feed.lock().remaining(age), Duration::ZERO);
        let second = feed.subscribe();
        drop(first);
        assert_eq!(feed.lock().remaining(Duration::ZERO), Duration::from_secs(2));
        drop(second);
        assert_eq!(feed.lock().remaining(age), Duration::from_secs(10));

        let _reconnected = feed.subscribe();
        assert_eq!(feed.lock().remaining(Duration::from_secs(1)), Duration::from_secs(1));
    }
}
