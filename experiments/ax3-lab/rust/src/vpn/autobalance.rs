//! Applied subscriptions only. Refreshes use the same revision-checked queue as
//! manual edits. Probe-based selection changes use native::publish_subscription.
use super::*;
use std::collections::VecDeque;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
const ACTIVE: &str = "/etc/mihomo/native/active.json";
const INVALID: &str = "Проверьте параметры автобалансировки подписки";
const BATCH: usize = 8;
const WINDOW: u64 = 300;
const RETRIES: u8 = 5;
const PERIOD: u64 = 30;

fn checked(values: &Value) -> Checked<Value> {
    let enabled = values["enabled"].as_bool().ok_or(INVALID)?;
    let mut result = json!({"enabled":enabled});
    for (field, min, max) in [
        ("refresh", 5, 10080),
        ("target", 1, 32),
        ("traffic_factor", 0, 1000),
    ] {
        let number = values[field]
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .ok_or(INVALID)?;
        if field == "traffic_factor" && number == 1 {
            return Err("Множитель трафика должен быть 0 или от 2 до 1000");
        }
        result[field] = number.into()
    }
    for key in ["excluded_countries", "excluded_nodes", "excluded_protocols"] {
        let mut unique = BTreeSet::new();
        if let Some(selected) = values.get(key) {
            for value in selected
                .as_array()
                .filter(|a| a.len() <= 1024)
                .ok_or(INVALID)?
            {
                let text = label(s(value))?;
                if key == "excluded_countries" && !provider::code(text) {
                    return Err(INVALID);
                }
                unique.insert(text);
            }
        }
        result[key] = json!(unique)
    }
    Ok(result)
}
pub(super) fn validate(sub: &Value) -> Checked<()> {
    if !sub["automation"].is_null() {
        checked(&sub["automation"])?;
    }
    Ok(())
}
pub(super) fn settings(sub: &Value) -> Value {
    checked(&sub["automation"]).unwrap_or_else(|_| {
        let hours = sub["interval_hours"]
            .as_u64()
            .filter(|n| (1..=168).contains(n))
            .unwrap_or(1);
        json!({"enabled":false,"refresh":hours*60,"target":3,"traffic_factor":0,
            "excluded_countries":[],"excluded_nodes":[],"excluded_protocols":[]})
    })
}
pub(super) fn edit(db: &mut Value, args: &Value) -> Checked<()> {
    let sid = s(&args["subscription"]);
    let sub = &db["subscriptions"][sid];
    if !sub.is_object() {
        return Err(SUB_MISSING);
    }
    let cfg = checked(args)?;
    if cfg["enabled"] == true {
        validate_url(s(&sub["url"]))?;
    }
    let own: Vec<_> = list(&db["nodes"])
        .iter()
        .filter(|n| n["subscription"] == sid)
        .collect();
    for field in ["excluded_nodes", "excluded_protocols"] {
        if list(&cfg[field]).iter().any(|v| {
            !list(&sub["automation"][field]).contains(v)
                && !own.iter().any(|n| {
                    if field == "excluded_nodes" {
                        v == node_name(n)
                    } else {
                        v == &provider::protocol(&n["proxy"])
                    }
                })
        }) {
            return Err("Проверьте список исключений подписки");
        }
    }
    db["subscriptions"][sid]["automation"] = cfg;
    db["subscriptions"][sid]["balance_paused"] = false.into();
    Ok(())
}

#[derive(Default)]
struct State {
    config: Value,
    retries: BTreeMap<String, u8>,
    identities: BTreeMap<String, [u8; 32]>,
    retired: BTreeSet<String>,
    cursor: usize,
    active_cursor: usize,
    last_check: Option<Instant>,
    history: VecDeque<(u64, BTreeMap<String, u64>)>,
    last_attempt: Option<u64>,
    next_refresh: u64,
}
impl State {
    fn traffic(&mut self, active: &[String], sample: &Value, at: u64) -> BTreeMap<String, u64> {
        if self
            .history
            .back()
            .is_some_and(|(start, _)| at.saturating_sub(*start) > 2 * PERIOD)
            || sample["online"] != true
        {
            self.history.clear();
            if sample["online"] != true {
                return BTreeMap::new();
            }
        }
        let totals = active
            .iter()
            .map(|name| {
                let row = &sample["nodes"][name];
                (
                    name.clone(),
                    row["upload"]
                        .as_u64()
                        .unwrap_or(0)
                        .saturating_add(row["download"].as_u64().unwrap_or(0)),
                )
            })
            .collect::<BTreeMap<_, _>>();
        self.history.push_back((at, totals.clone()));
        while self
            .history
            .get(1)
            .is_some_and(|(start, _)| at.saturating_sub(*start) >= WINDOW)
        {
            self.history.pop_front();
        }
        let Some((start, baseline)) = self.history.front() else {
            return BTreeMap::new();
        };
        if at.saturating_sub(*start) < WINDOW {
            return BTreeMap::new();
        }
        totals
            .into_iter()
            .filter_map(|(name, current)| {
                if !self
                    .history
                    .iter()
                    .all(|(_, rows)| rows.contains_key(&name))
                {
                    return None;
                }
                let delta = current.checked_sub(*baseline.get(&name)?)?;
                Some((name, delta))
            })
            .collect()
    }
    fn choose(
        &mut self,
        db: &Value,
        sid: &str,
        at: u64,
        sample: &Value,
        // Ok(None) is a measured failure. Err means no measurement was made.
        mut probe: impl FnMut(&str) -> Result<Option<u64>, ()>,
    ) -> BTreeMap<String, bool> {
        let cfg = settings(&db["subscriptions"][sid]);
        let target = cfg["target"].as_u64().unwrap_or(3) as usize;
        let factor = cfg["traffic_factor"].as_u64().unwrap_or(0);
        let mut changes = BTreeMap::new();
        let mut active = Vec::new();
        let mut inactive = Vec::new();
        let mut identities = BTreeMap::new();
        let cache = if !list(&cfg["excluded_countries"]).is_empty() {
            provider::countries()
        } else {
            Value::Null
        };
        for n in list(&db["nodes"])
            .iter()
            .filter(|n| n["subscription"] == sid && !profile(n))
        {
            let name = node_name(n);
            let p = &n["proxy"];
            let identity: [u8; 32] = Sha256::digest(p.to_string().as_bytes()).into();
            identities.insert(name.to_owned(), identity);
            if self.identities.get(name) != Some(&identity) {
                self.history.clear();
                self.retries.remove(name);
                self.retired.remove(name);
            }
            let enabled = db["balance_overrides"][name]
                .as_bool()
                .unwrap_or(n["balance"] == true);
            let excluded = list(&cfg["excluded_nodes"]).iter().any(|v| v == name)
                || list(&cfg["excluded_protocols"])
                    .iter()
                    .any(|v| v == &provider::protocol(p))
                || list(&cfg["excluded_countries"])
                    .iter()
                    .any(|v| v == &provider::country(s(&n["source_label"]), p, &cache));
            if excluded {
                if enabled {
                    changes.insert(name.to_owned(), false);
                }
            } else if enabled {
                active.push(name.to_owned())
            } else if n["stale"] != true && n["replacement_for"].is_null() {
                inactive.push(name.to_owned())
            }
        }
        self.identities = identities;
        self.retired.retain(|n| self.identities.contains_key(n));
        self.retries.retain(|n, _| active.contains(n));
        let mut passing = BTreeSet::new();
        let start = self.active_cursor % active.len().max(1);
        for (index, name) in active.iter().enumerate().cycle().skip(start).take(active.len()) {
            let Ok(delay) = probe(name) else {
                // Resume here. Unchecked nodes must neither lose a retry nor be
                // eliminated by the traffic or pool-size comparison below.
                self.active_cursor = index;
                return changes;
            };
            if delay.is_some() {
                passing.insert(name.clone());
                self.retries.remove(name);
            } else {
                let count = self.retries.entry(name.clone()).or_default();
                *count = count.saturating_add(1);
                if *count > RETRIES {
                    changes.insert(name.clone(), false);
                    self.retired.insert(name.clone());
                }
            }
        }
        self.active_cursor = 0;
        if factor > 1 {
            let traffic = self.traffic(&active, sample, at);
            let max = traffic
                .iter()
                .filter(|(k, _)| passing.contains(*k))
                .map(|(_, v)| *v)
                .max()
                .unwrap_or(0);
            for (name, bytes) in traffic {
                if max > 0 && bytes.saturating_mul(factor) <= max {
                    changes.insert(name.clone(), false);
                    self.retired.insert(name);
                }
            }
        }
        active.retain(|n| !changes.contains_key(n));
        active.sort_by_key(|name| !passing.contains(name));
        for name in active.iter().skip(target) {
            changes.insert(name.clone(), false);
        }
        let slots = target.saturating_sub(active.len());
        if slots > 0 && !inactive.is_empty() {
            inactive.sort_by_key(|name| self.retired.contains(name));
            let size = inactive.len();
            let start = self.cursor % size;
            let mut candidates = Vec::new();
            for name in inactive.iter().cycle().skip(start).take(BATCH.min(size)) {
                let Ok(delay) = probe(name) else { break };
                self.cursor = (self.cursor + 1) % size;
                if let Some(ms) = delay {
                    candidates.push((ms, name.clone()));
                }
            }
            candidates.sort();
            for (_, name) in candidates.into_iter().take(slots) {
                self.retired.remove(&name);
                changes.insert(name, true);
            }
        }
        changes
    }
}
fn apply_changes(db: &mut Value, changes: &BTreeMap<String, bool>) -> Checked<()> {
    for node in db["nodes"].as_array_mut().ok_or(DB_ERROR)? {
        if let Some(value) = changes.get(node_name(node)) {
            node["balance"] = (*value).into()
        }
    }
    if let Some(overrides) = db["balance_overrides"].as_object_mut() {
        overrides.retain(|n, _| !changes.contains_key(n));
    }
    Ok(())
}
fn refresh_job(state: &Value, sid: &str, uuid: &str) -> Value {
    json!({"path":"native/edit","nonce":uuid.replace('-',""),"body":{
        "id":state["id"],"revision":state["view"]["revision"],
        "module":"vpn","action":"refresh","args":{"subscription":sid}
    }})
}

#[derive(Default)]
struct Schedule {
    entries: BTreeMap<String, State>,
    probe_turn: bool,
}

// A queued refresh and a probe-based commit cannot share a revision. Give
// each kind of work every other pass while both are ready, without idling
// when only one kind is eligible.
fn schedule<'a>(
    state: &'a Value,
    schedule: &mut Schedule,
    at: u64,
    submit: impl FnOnce(&str) -> Checked<()>,
) -> Checked<Vec<&'a str>> {
    let db = &state["modules"]["vpn"];
    let staged = &state["staged"];
    if state["restore"].is_object() || staged.get("vpn").is_some_and(|vpn| vpn != db) {
        return Ok(Vec::new());
    }
    let draft = staged.is_object() || !state["view"]["draft"].is_null();
    let Some(subs) = db["subscriptions"].as_object() else {
        return Ok(Vec::new());
    };
    let states = &mut schedule.entries;
    states.retain(|k, _| {
        subs.get(k)
            .is_some_and(|v| v["automation"]["enabled"] == true)
    });
    let mut ready = Vec::new();
    let mut due = Vec::new();
    for (sid, sub) in subs {
        if sub["automation"]["enabled"] != true || validate(sub).is_err() {
            continue;
        }
        let entry = states.entry(sid.clone()).or_default();
        if entry.config != sub["automation"] {
            *entry = State {
                config: sub["automation"].clone(),
                ..Default::default()
            }
        }
        let cfg = &entry.config;
        let interval = cfg["refresh"].as_u64().ok_or(INVALID)? * 60;
        if at >= entry.next_refresh
            && at.saturating_sub(sub["updated"].as_u64().unwrap_or(0)) >= interval
        {
            due.push((entry.last_attempt, sid));
        }
        if draft
            || sub["balance_paused"] == true
            || !list(&db["nodes"])
                .iter()
                .any(|n| n["subscription"] == *sid && !profile(n))
        {
            continue;
        }
        ready.push((entry.last_check, sid.as_str()));
    }
    if !schedule.probe_turn || ready.is_empty() {
        if let Some((_, sid)) = due.into_iter().min_by_key(|(attempt, _)| *attempt) {
            let entry = states.get_mut(sid).ok_or(INVALID)?;
            entry.last_attempt = Some(at);
            // A rejected submission also yields to probes. Only accepted
            // jobs start the five-minute retry delay for this subscription.
            schedule.probe_turn = true;
            submit(sid)?;
            entry.next_refresh = at.saturating_add(300);
            return Ok(Vec::new());
        }
    }
    schedule.probe_turn = false;
    // Rotate checks even when one subscription consumes an entire pass.
    ready.sort_by_key(|(last, _)| *last);
    Ok(ready.into_iter().map(|(_, sid)| sid).collect())
}

fn tick(
    state: &Value,
    active: &mut Schedule,
    submit: impl FnOnce(&str) -> Checked<()>,
) -> Checked<()> {
    let db = &state["modules"]["vpn"];
    let at = now();
    let ready = schedule(state, active, at, submit)?;
    let began = Instant::now();
    for sid in ready {
        if began.elapsed().as_secs() >= PERIOD * 2 || crate::native::query("/version").is_err() {
            return Ok(());
        }
        let entry = active.entries.get_mut(sid).ok_or(INVALID)?;
        entry.last_check = Some(Instant::now());
        let mut expired = false;
        let sample = if entry.config["traffic_factor"].as_u64().unwrap_or(0) > 1 {
            crate::meter::snapshot()
        } else {
            Value::Null
        };
        let changes = entry.choose(db, sid, at, &sample, |name| {
            if began.elapsed().as_secs() >= PERIOD * 2 {
                expired = true;
                return Err(());
            }
            match crate::native::probe(name) {
                Ok(reply) => Ok(reply["delay_ms"].as_u64()),
                // A manual check has priority and must never count as a failed VPN.
                Err("Уже идёт проверка") => {
                    expired = true;
                    Err(())
                }
                Err(_) => Ok(None),
            }
        });
        if crate::native::query("/version").is_err() {
            entry.retries.clear();
            return Ok(());
        }
        if !changes.is_empty() {
            let mut next = db.clone();
            apply_changes(&mut next, &changes)?;
            next["report"] = Value::Null;
            return crate::native::publish_subscription(state, next);
        }
        if expired {
            break;
        }
    }
    Ok(())
}
fn worker() {
    let mut states = Schedule::default();
    let mut idle_stamp = None;
    loop {
        std::thread::sleep(Duration::from_secs(PERIOD));
        let stamp = fs::metadata(ACTIVE).ok().and_then(|v| v.modified().ok());
        if stamp.is_none() || stamp == idle_stamp || crate::queue::busy() || crate::upgrade::pending() {
            continue;
        }
        let Ok(current) = read(ACTIVE) else { continue };
        if !current["modules"]["vpn"]["subscriptions"]
            .as_object()
            .is_some_and(|o| o.values().any(|v| v["automation"]["enabled"] == true))
        {
            states = Schedule::default();
            idle_stamp = stamp;
            continue;
        }
        idle_stamp = None;
        let _ = tick(&current, &mut states, |sid| {
            let job = refresh_job(&current, sid, &super::fresh()?);
            crate::queue::run("submit", &job).map(|_| ())
        });
    }
}
pub(super) fn start() {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        std::thread::spawn(worker);
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    fn db() -> Value {
        json!({"subscriptions":{"s":{"name":"S","url":"https://example.test/secret","interval_hours":12}},
            "nodes":[{"subscription":"s","proxy":{"name":"a","type":"ss"},"balance":true},
            {"subscription":"s","proxy":{"name":"b","type":"ss"},"balance":false},
            {"subscription":"s","proxy":{"name":"c","type":"ss"},"balance":false},
            {"subscription":"s","proxy":{"name":"profile-1","type":"socks5"},"balance":true},
            {"subscription":"other","proxy":{"name":"foreign","type":"ss"}}]})
    }
    fn automated() -> Value {
        let mut data = db();
        let mut args = settings(&data["subscriptions"]["s"]);
        args["enabled"] = true.into();
        args["subscription"] = "s".into();
        edit(&mut data, &args).unwrap();
        json!({"id":"generation","view":{"revision":91},"modules":{"vpn":data}})
    }
    #[test]
    fn vpn_draft_defers_scheduled_refresh() {
        let mut state = automated();
        state["staged"] = json!({"vpn":db()});
        let mut active = Schedule::default();
        tick(&state, &mut active, |_| panic!("pending VPN changes")).unwrap();
        assert!(active.entries.is_empty());
    }
    #[test]
    fn unrelated_draft_allows_one_queued_refresh_without_credentials() {
        let mut state = automated();
        state["staged"] = json!({"vpn":state["modules"]["vpn"],"network":{"changed":true}});
        state["view"]["draft"] = "scenario".into();
        let mut active = Schedule::default();
        tick(&state, &mut active, |sid| {
            assert_eq!(
                refresh_job(&state, sid, "11111111-2222-3333-4444-555555555555"),
                json!({"path":"native/edit","nonce":"11111111222233334444555555555555",
                    "body":{"id":"generation","revision":91,"module":"vpn",
                        "action":"refresh","args":{"subscription":"s"}}})
            );
            Ok(())
        })
        .unwrap();
        assert!(active.entries["s"].next_refresh > now());
        tick(&state, &mut active, |_| panic!("duplicate refresh")).unwrap();
    }
    #[test]
    fn failed_submission_can_retry_next_tick() {
        let mut state = automated();
        // Without competing probes a full queue is retried immediately.
        state["modules"]["vpn"]["subscriptions"]["s"]["balance_paused"] = true.into();
        let mut active = Schedule::default();
        assert_eq!(tick(&state, &mut active, |_| Err("full")), Err("full"));
        assert_eq!(active.entries["s"].next_refresh, 0);
        tick(&state, &mut active, |_| Ok(())).unwrap();
        assert!(active.entries["s"].next_refresh > now());
    }
    #[test]
    fn settings_are_opt_in_and_checked() {
        let mut db = db();
        let mut args = settings(&db["subscriptions"]["s"]);
        assert_eq!(args["refresh"], 720);
        assert_eq!(args["enabled"], false);
        args["subscription"] = "s".into();
        args["enabled"] = true.into();
        args["traffic_factor"] = 1.into();
        assert!(edit(&mut db, &args).is_err());
        args["traffic_factor"] = 2.into();
        args["excluded_nodes"] = json!(["foreign"]);
        assert!(edit(&mut db, &args).is_err());
        args["excluded_nodes"] = json!(["a"]);
        edit(&mut db, &args).unwrap();
        assert_eq!(db["subscriptions"]["s"]["automation"]["enabled"], true)
    }
    #[test]
    fn excludes_profiles_retires_on_sixth_failure_and_picks_fastest() {
        let mut db = db();
        let mut cfg = settings(&db["subscriptions"]["s"]);
        cfg["enabled"] = true.into();
        cfg["target"] = 1.into();
        db["subscriptions"]["s"]["automation"] = cfg;
        let mut state = State::default();
        for n in 1..=6 {
            let changes = state.choose(&db, "s", n, &Value::Null, |key| Ok(match key {
                "a" => None,
                "b" => Some(120),
                "c" => Some(5),
                _ => panic!("unexpected probe"),
            }));
            if n <= 5 {
                assert!(changes.is_empty())
            } else {
                assert_eq!(
                    changes,
                    BTreeMap::from([("a".to_owned(), false), ("c".to_owned(), true)])
                );
                apply_changes(&mut db, &changes).unwrap();
                assert_eq!(db["nodes"][2]["balance"], true)
            }
        }
    }
    #[test]
    fn refresh_of_another_subscription_precedes_probes() {
        let mut state = automated();
        let subs = &mut state["modules"]["vpn"]["subscriptions"];
        subs["t"] = subs["s"].clone();
        subs["s"]["updated"] = now().into();
        let mut active = Schedule::default();
        tick(&state, &mut active, |sid| {
            assert_eq!(sid, "t");
            Ok(())
        }).unwrap();
        assert!(active.entries["t"].next_refresh > now());
        assert!(active.entries["s"].last_check.is_none());
    }

    #[test]
    fn overdue_refreshes_rotate_and_leave_time_for_healthy_nodes() {
        let mut state = automated();
        let subs = &mut state["modules"]["vpn"]["subscriptions"];
        let mut overdue = subs["s"].clone();
        overdue["automation"]["refresh"] = 5.into();
        // Keep the successful subscription current. Simulate eleven repeated
        // download failures by never advancing the other subscriptions' updated.
        let start = 10_000;
        subs["s"]["updated"] = start.into();
        for i in 0..11 {
            subs[format!("failed-{i}")] = overdue.clone();
        }
        let mut active = Schedule::default();
        let mut attempts = Vec::new();
        let mut probe_passes = 0;
        for pass in 0..44 {
            let ready = schedule(&state, &mut active, start + pass * PERIOD, |sid| {
                attempts.push(sid.to_owned());
                Ok(())
            }).unwrap();
            if pass % 2 == 0 {
                assert!(ready.is_empty());
            } else {
                assert_eq!(ready, ["s"]);
                probe_passes += 1;
            }
        }
        assert_eq!(probe_passes, 22);
        assert_eq!(attempts.len(), 22);
        assert_eq!(attempts[..11].iter().collect::<BTreeSet<_>>().len(), 11);
        assert_eq!(attempts[..11], attempts[11..]);
    }

    #[test]
    fn rejected_refreshes_cannot_starve_probes_or_other_subscriptions() {
        let mut state = automated();
        let subs = &mut state["modules"]["vpn"]["subscriptions"];
        subs["s"]["automation"]["refresh"] = 5.into();
        subs["t"] = subs["s"].clone();
        let mut active = Schedule::default();
        let mut submitted = Vec::new();
        for pass in 0..4 {
            let result = schedule(&state, &mut active, 10_000 + pass * PERIOD, |sid| {
                submitted.push(sid.to_owned());
                Err("full")
            });
            if pass % 2 == 0 {
                assert_eq!(result, Err("full"));
            } else {
                assert_eq!(result.unwrap(), ["s"]);
            }
        }
        assert_eq!(submitted, ["s", "t"]);
    }

    #[test]
    fn no_eligible_probes_does_not_delay_other_due_refreshes() {
        let mut state = automated();
        state["view"]["draft"] = "scenario".into();
        let subs = &mut state["modules"]["vpn"]["subscriptions"];
        subs["s"]["automation"]["refresh"] = 5.into();
        subs["t"] = subs["s"].clone();
        let mut active = Schedule::default();
        let mut submitted = Vec::new();
        for at in [10_000, 10_000 + PERIOD] {
            let ready = schedule(&state, &mut active, at, |sid| {
                submitted.push(sid.to_owned());
                Ok(())
            }).unwrap();
            assert!(ready.is_empty());
        }
        assert_eq!(submitted, ["s", "t"]);
    }

    #[test]
    fn timed_out_batches_resume_without_counting_skipped_probes() {
        let mut db = automated()["modules"]["vpn"].take();
        db["subscriptions"]["s"]["automation"]["target"] = 13.into();
        db["nodes"] = Value::Array((0..13).map(|id| json!({
            "subscription":"s","proxy":{"name":format!("n{id}"),"type":"ss"},"balance":true
        })).collect());
        let mut state = State::default();
        let mut attempts = BTreeMap::new();
        let mut retired = BTreeSet::new();
        for pass in 0..7 {
            let mut seconds = 0;
            let changes = state.choose(&db, "s", pass, &Value::Null, |name| {
                if seconds >= 60 {
                    return Err(());
                }
                seconds += 5;
                *attempts.entry(name.to_owned()).or_insert(0) += 1;
                Ok(None)
            });
            if pass == 0 {
                assert_eq!(state.retries.len(), 12);
                assert!(!state.retries.contains_key("n12"));
            }
            if pass == 1 {
                assert_eq!(state.retries["n12"], 1);
            }
            for (name, enabled) in changes {
                assert!(!enabled);
                assert!(attempts[&name] >= 6);
                retired.insert(name);
            }
        }
        assert_eq!(retired.len(), 13);
    }

    #[test]
    fn traffic_requires_complete_window() {
        let mut state = State::default();
        let nodes = ["a".to_owned()];
        for at in (0..=300).step_by(30) {
            let delta = state.traffic(
                &nodes,
                &json!({"online":true,"nodes":{"a":{"download":at}}}),
                at,
            );
            if at < 300 {
                assert!(delta.is_empty())
            } else {
                assert_eq!(delta["a"], 300)
            }
        }
        assert!(state
            .traffic(&nodes, &json!({"online":false}), 330)
            .is_empty())
    }
}
