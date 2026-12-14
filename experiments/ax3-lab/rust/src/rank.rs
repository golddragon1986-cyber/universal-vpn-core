//! leastLoad ranking on a completed observation window. No outbound credentials needed.
use serde::Deserialize;
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::{self, Read};

#[derive(Deserialize)]
pub(crate) struct Probe {
    pub(crate) mode: String,
    pub(crate) sampling: usize,
    pub(crate) interval_seconds: f64,
}

#[derive(Deserialize)]
pub(crate) struct Policy {
    pub(crate) probe: Probe,
    pub(crate) candidate_tags: Vec<String>,
    pub(crate) observe_tags: HashSet<String>,
    expected: usize,
    fallback_tag: String,
    baselines_ms: Vec<f64>,
    max_rtt_ms: f64,
    tolerance: f64,
    cost_by_tag: HashMap<String, f64>,
}

type Sample = (f64, Option<f64>);
#[derive(Deserialize)]
pub(crate) struct Request {
    pub(crate) now: f64,
    pub(crate) policy: Policy,
    pub(crate) observations: HashMap<String, Vec<Sample>>,
}

type Score<'a> = (u64, u64, usize, Reverse<usize>, &'a str);
fn score<'a>(p: &Policy, tag: &'a str, samples: &[Sample], now: f64) -> Option<Score<'a>> {
    let (mean, deviation, failures, count) = if p.probe.mode == "burst" {
        let n = p.probe.sampling;
        let oldest = now - 2. * p.probe.interval_seconds * n as f64;
        let mut count = 0;
        let mut values = Vec::new();
        for &(time, delay) in &samples[samples.len().saturating_sub(n)..] {
            if time >= oldest && time <= now {
                count += 1;
                if let Some(ms) = delay {
                    values.push((ms * 1e6) as u64);
                }
            }
        }
        let failures = count - values.len();
        if values.is_empty() || (p.tolerance > 0. && failures as f64 / count as f64 > p.tolerance) {
            return None;
        }
        let mean =
            (values.iter().map(|&v| u128::from(v)).sum::<u128>() / values.len() as u128) as u64;
        let deviation = if values.len() == 1 {
            mean / 2
        } else {
            let sum = values.iter().try_fold(0u128, |acc, v| {
                acc.checked_add(u128::from(v.abs_diff(mean)).pow(2))
            })?;
            (sum as f64 / values.len() as f64).sqrt() as u64
        };
        (mean, deviation, failures, count)
    } else {
        let &(time, delay) = samples.last()?;
        if time > now {
            return None;
        }
        let ns = (delay? as u64).checked_mul(1_000_000)?;
        (ns, ns, 1, 1)
    };
    if p.max_rtt_ms != 0. && mean / 1_000_000 >= p.max_rtt_ms as u64 {
        return None;
    }
    let cost = p.cost_by_tag.get(tag).copied().unwrap_or(1.);
    Some((
        (deviation as f64 * cost.sqrt()) as u64,
        mean,
        failures,
        Reverse(count),
        tag,
    ))
}

pub(crate) fn rank(r: &Request) -> Vec<&str> {
    let p = &r.policy;
    let mut ranked: Vec<_> = p
        .candidate_tags
        .iter()
        .filter(|t| p.observe_tags.contains(*t))
        .filter_map(|t| score(p, t, r.observations.get(t)?, r.now))
        .collect();
    ranked.sort_unstable();
    let mut count = p.expected.max(1).min(ranked.len());
    if !ranked.is_empty() && !p.baselines_ms.is_empty() && p.expected <= ranked.len() {
        count = 0;
        for ms in &p.baselines_ms {
            count = count.max(ranked.partition_point(|s| s.0 < (ms * 1e6) as u64));
            if count >= p.expected.max(1) {
                break;
            }
        }
        count = count.max(p.expected);
    }
    if count == 0 && !p.fallback_tag.is_empty() {
        return vec![&p.fallback_tag];
    }
    ranked.into_iter().take(count).map(|s| s.4).collect()
}

pub fn run() -> Result<(), String> {
    let request: Request = serde_json::from_reader(io::stdin().lock().take(super::MAX_CONFIG))
        .map_err(|e| e.to_string())?;
    serde_json::to_writer(io::stdout().lock(), &rank(&request)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stability_errors_and_pool_expansion() {
        let mut r:Request=serde_json::from_value(serde_json::json!({
          "now":10, "observations":{"a":[[8,1],[9,39]],"b":[[8,60],[9,60]],"c":[[8,null],[9,1]]},
          "policy":{"probe":{"mode":"burst","sampling":2,"interval_seconds":1},
           "candidate_tags":["a","b","c"],"observe_tags":["a","b","c"],"expected":1,
           "fallback_tag":"reserve","baselines_ms":[],"max_rtt_ms":100,"tolerance":0.34,"cost_by_tag":{}}
        })).unwrap();
        assert_eq!(rank(&r), ["b"]);
        r.policy.baselines_ms = vec![20.];
        assert_eq!(rank(&r), ["b", "a"]);
        r.now = 20.;
        assert_eq!(rank(&r), ["reserve"]);
        r.policy.probe.mode = "regular".into();
        assert_eq!(rank(&r), ["c"]);
    }
}
