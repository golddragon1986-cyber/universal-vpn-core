//! Positive DNS cache for the optional Rust serial forwarders. The router and
//! Mihomo have their own caches. Keys include the pool instance and every
//! request byte except the transaction ID. Nothing is written to storage.
use super::{number, question, skip_name};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ENTRIES: usize = 512;
const BUDGET: usize = 512 * 1024;
const MAX_TTL: u32 = 60;
static CACHE: Mutex<Cache> = Mutex::new(Cache::new());

#[derive(Debug)]
struct Record {
    scope: usize,
    key: Box<[u8]>,
    answer: Box<[u8]>,
    ttls: Box<[usize]>,
    saved: Instant,
    valid: u32,
}

fn read_ttl(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

impl Record {
    fn parse(scope: usize, request: &[u8], answer: &[u8], now: Instant) -> Option<Self> {
        let end = question(request)?;
        if answer.len() > 4096
            || request.len() > 4096
            || answer.len() < end
            || request[2] & 0xf8 != 0
            || answer[2] & 0xfa != 0x80
            || answer[3] & 15 != 0
            || answer[..2] != request[..2]
            || answer[12..end] != request[12..end]
            || number(answer, 4)? != 1
        {
            return None;
        }
        let records = number(answer, 6)?;
        let count = records + number(answer, 8)? + number(answer, 10)?;
        if records == 0 || count > 256 {
            return None;
        }
        let mut offsets = vec![];
        let mut valid = MAX_TTL;
        let mut offset = end;
        for i in 0..count {
            let at = skip_name(answer, offset, true)?;
            let kind = number(answer, at)?;
            let len = number(answer, at + 8)?;
            let ttl = read_ttl(answer, at + 4)?;
            offset = at + 10 + len;
            if offset > answer.len() {
                return None;
            }
            // EDNS OPT uses its TTL field as flags, version and extended rcode.
            if kind == 41 {
                if i < records || ttl >> 24 != 0 {
                    return None;
                }
                continue;
            }
            if kind == 250 || kind == 1 && len != 4 || kind == 28 && len != 16 {
                return None;
            }
            if i < records {
                valid = valid.min(ttl)
            }
            offsets.push(at + 4);
        }
        if offset != answer.len() || valid == 0 {
            return None;
        }
        Some(Self {
            scope,
            key: request[2..].into(),
            answer: answer.into(),
            ttls: offsets.into_boxed_slice(),
            saved: now,
            valid,
        })
    }
    fn bytes(&self) -> usize {
        self.key.len()
            + self.answer.len()
            + std::mem::size_of_val(&*self.ttls)
            + std::mem::size_of::<Self>()
    }
    fn alive(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.saved) < Duration::from_secs(self.valid.into())
    }
    fn reply(&self, request: &[u8], now: Instant) -> Vec<u8> {
        let age = now.saturating_duration_since(self.saved).as_secs() as u32;
        let mut out = self.answer.to_vec();
        out[..2].copy_from_slice(&request[..2]);
        for &at in &self.ttls {
            let ttl = read_ttl(&self.answer, at)
                .unwrap_or_default()
                .saturating_sub(age);
            out[at..at + 4].copy_from_slice(&ttl.to_be_bytes());
        }
        out
    }
}

struct Cache {
    data: VecDeque<Record>,
    bytes: usize,
    epoch: u64,
    hits: u64,
    misses: u64,
}
impl Cache {
    const fn new() -> Self {
        Self {
            data: VecDeque::new(),
            bytes: 0,
            epoch: 0,
            hits: 0,
            misses: 0,
        }
    }
    fn clear(&mut self) {
        let epoch = self.epoch.wrapping_add(1);
        *self = Self {
            epoch,
            ..Self::new()
        };
    }
    fn get(&mut self, scope: usize, q: &[u8], now: Instant) -> Option<Vec<u8>> {
        let key = q.get(2..)?;
        if let Some(i) = self
            .data
            .iter()
            .rposition(|r| r.scope == scope && &*r.key == key)
        {
            let record = self.data.remove(i)?;
            if record.alive(now) {
                let out = record.reply(q, now);
                self.data.push_back(record);
                self.hits += 1;
                return Some(out);
            }
            self.bytes -= record.bytes();
        }
        self.misses += 1;
        None
    }
    fn put(&mut self, epoch: u64, record: Record) {
        if self.epoch != epoch {
            return;
        }
        if let Some(i) = self
            .data
            .iter()
            .position(|r| r.scope == record.scope && r.key == record.key)
        {
            if let Some(old) = self.data.remove(i) {
                self.bytes -= old.bytes()
            }
        }
        while self.data.len() >= ENTRIES || self.bytes + record.bytes() > BUDGET {
            let Some(v) = self.data.pop_front() else {
                return;
            };
            self.bytes -= v.bytes();
        }
        self.bytes += record.bytes();
        self.data.push_back(record)
    }
}

pub(super) fn clear() {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear()
}
pub(super) fn stats() -> Value {
    let now = Instant::now();
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    json!({"limit":ENTRIES,"entries":cache.data.iter().filter(|v|v.alive(now)).count(),
        "bytes":cache.bytes,"max_bytes":BUDGET,"max_ttl":MAX_TTL,
        "hits":cache.hits,"misses":cache.misses})
}

pub(super) fn through(
    scope: usize,
    request: &[u8],
    resolve: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let epoch = {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(out) = cache.get(scope, request, Instant::now()) {
            return Some(out);
        }
        cache.epoch
    };
    let answer = resolve()?;
    if let Some(record) = Record::parse(scope, request, &answer, Instant::now()) {
        CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .put(epoch, record);
    }
    Some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> (Vec<u8>, Vec<u8>) {
        let q = super::super::packet("alpha.example", "A");
        let mut answer = q.clone();
        answer[2] = 0x81;
        answer[7] = 1;
        answer[11] = 1;
        answer.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 90, 0, 4, 203, 0, 113, 2]);
        answer.extend([0, 0, 41, 4, 208, 0, 0, 128, 0, 0, 0]);
        (q, answer)
    }
    #[test]
    fn ids_ttls_scope_and_clear() {
        let now = Instant::now();
        let (mut q, answer) = pair();
        let mut cache = Cache::new();
        let item = || Record::parse(7, &q, &answer, now).unwrap();
        let stale = item();
        cache.put(0, item());
        q[1] ^= 1;
        assert!(cache.get(6, &q, now).is_none());
        let reply = cache.get(7, &q, now + Duration::from_secs(8)).unwrap();
        assert_eq!(reply[..2], q[..2]);
        assert_eq!(read_ttl(&reply, q.len() + 6), Some(82));
        assert_eq!(&reply[q.len() + 16..], &answer[q.len() + 16..]);
        assert!(cache.get(7, &q, now + Duration::from_secs(60)).is_none());
        cache.clear();
        cache.put(0, stale);
        assert!(cache.get(7, &q, now).is_none());
        assert_eq!(cache.bytes, 0)
    }
    #[test]
    fn no_partial_failed_or_truncated_records() {
        let (q, a) = pair();
        let parse = |r: &[u8]| Record::parse(1, &q, r, Instant::now());
        for len in 0..a.len() {
            assert!(parse(&a[..len]).is_none())
        }
        for (index, value) in [
            (0, 0),
            (2, 0x83),
            (3, 2),
            (3, 3),
            (7, 0),
            (q.len() + 9, 0),
            (q.len() + 11, 20),
        ] {
            let mut answer = a.clone();
            answer[index] = value;
            assert!(parse(&answer).is_none(), "{index}");
        }
    }
    #[test]
    fn bounded_and_lru() {
        let (q, a) = pair();
        let now = Instant::now();
        let mut cache = Cache::new();
        for i in 0..ENTRIES {
            cache.put(0, Record::parse(i, &q, &a, now).unwrap())
        }
        assert!(cache.get(0, &q, now).is_some());
        cache.put(0, Record::parse(ENTRIES, &q, &a, now).unwrap());
        assert!(cache.get(1, &q, now).is_none());
        assert!(cache.get(0, &q, now).is_some());
        assert!(cache.bytes <= BUDGET);
    }
}
