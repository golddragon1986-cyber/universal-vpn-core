//! Portable RouterOS intent. The ordinary planner reconstructs managed
//! routing on the destination from the archived application modules.
//! Never archive REST credentials, scripts, live row IDs or learned scope.
use super::*;
use std::time::Instant;

const INVALID: &str = "Некорректные параметры RouterOS в резервной копии";
const NO_REST: &str = "Для восстановления правил настройте подключение к RouterOS";
const UNVERIFIED: &str =
    "Не удалось подтвердить восстановление аварийного режима. Проверьте Netwatch и резервный DNS";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Section {
    version: u8,
    managed: bool,
    #[serde(default)]
    incomplete: bool,
    guard: Option<Policy>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Policy {
    mode: String,
    locks: Vec<String>,
    dns: String,
}

impl Policy {
    fn normalize(&mut self) -> Checked<()> {
        let locks = guard::backup_policy(&self.mode, &self.locks, &self.dns)?;
        self.locks = if self.mode == "individual" { locks } else { vec![] };
        Ok(())
    }

    fn read(status: &Value) -> Checked<Self> {
        let mut policy: Self = Self::deserialize(&json!({
            "mode":status["mode"],"locks":status["locks"],"dns":status["dns"]
        })).map_err(|_| INVALID)?;
        policy.normalize()?;
        Ok(policy)
    }

    fn matches(&self, status: &Value) -> bool {
        status["state"] == "normal" && status["token"].is_string()
            && Self::read(status).is_ok_and(|p| &p == self)
    }
}

fn parse(data: &Value) -> Checked<Section> {
    let mut section = Section::deserialize(data).map_err(|_| INVALID)?;
    if section.version != 1 || data.get("guard").is_none()
        || (section.guard.is_some() && !data["guard"].is_object())
        || (!section.managed && (section.guard.is_some() || section.incomplete))
        || (section.incomplete && section.guard.is_some())
    {
        return Err(INVALID);
    }
    if let Some(policy) = &mut section.guard {
        policy.normalize()?;
    }
    Ok(section)
}

pub(crate) fn validate(data: &Value) -> Checked<()> {
    parse(data).map(drop)
}

// Keep backup available when RouterOS is unreachable or slow. The archive
// records that the guard is unknown, distinct from a confirmed absence.
struct Reader {
    api: Session,
    deadline: Instant,
}

impl Rest for Reader {
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if Instant::now() >= self.deadline
            || !(method == "GET" || select::is_print(path, method, body))
        {
            return Err(UNVERIFIED);
        }
        self.api.send(path, method, body)
    }
}

fn read_guard() -> Checked<Value> {
    let endpoint = RouterEndpoint::current()?;
    let reader = Reader {
        api: Session::from_credentials(credentials(&endpoint)?, endpoint, Duration::from_secs(2))?,
        deadline: Instant::now() + Duration::from_secs(3),
    };
    guard::backup_status(&reader)
}

fn archive(managed: bool, read: impl FnOnce() -> Checked<Value>) -> Value {
    let mut section = json!({"version":1,"managed":managed,"guard":null});
    if managed {
        match read().and_then(|row| match s(&row,"state") {
            "off" => Ok(Value::Null),
            "normal" | "emergency" => Ok(json!(Policy::read(&row)?)),
            _ => Err(UNVERIFIED),
        }) {
            Ok(policy) => section["guard"] = policy,
            Err(_) => section["incomplete"] = true.into(),
        }
    }
    section
}

pub(crate) fn export(_base: &Value) -> Checked<Value> {
    Ok(archive(configured(), read_guard))
}

pub(crate) fn preflight(data: &Value) -> Checked<()> {
    let section = parse(data)?;
    if !section.managed {
        return Ok(());
    }
    if !configured() {
        return Err(NO_REST);
    }
    let api = Session::new()?;
    api.check_write()?;
    if let Some(policy) = section.guard {
        let network = net_parts(&crate::veth::current().network, true)?;
        for lock in &policy.locks {
            if overlaps(network, net_parts(lock, true)?) {
                return Err("Защищённые адреса из копии пересекаются с сетью VETH этого роутера");
            }
        }
        guard::backup_target(&api, &policy.mode, &policy.dns)?;
        let status = guard::backup_status(&api)?;
        if status["state"] != "off" && !status["token"].is_string() {
            return Err(UNVERIFIED);
        }
        // The target may still be missing its container-to-router DNS
        // permissions. Probe the actual resolver after the base rule repair.
    } else {
        limits::owner(&api)?;
    }
    Ok(())
}

// Mirror the Netwatch generation calculation from guard.rsc. No table
// name from the source router is ever trusted on the destination.
fn scope(api: &impl Rest) -> Checked<String> {
    let marks = select::rows(api, select::MANGLE,
        "action,new-routing-mark,src-address-list,dst-address-list,disabled",
        select::tagged())?;
    let mut name = "none";
    let mut full = false;
    for row in list(&marks)? {
        let key = s(row, "new-routing-mark");
        if yes(&row["disabled"]) || row["action"] != "mark-routing"
            || !key.strip_prefix("uvpn-rc-").is_some_and(|id| id.len() == 12
                && id.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            continue;
        }
        if name != "none" && key != name {
            return Err(UNVERIFIED);
        }
        name = key;
        full |= row["src-address-list"] == crate::install_profile::lan() && s(row,"dst-address-list").is_empty();
    }
    Ok(format!("uvpn-guard/v1 scope {name}-{full}"))
}

fn reconcile(
    want: &Policy,
    current: &Value,
    write: impl FnOnce(bool, &Value) -> Checked<Value>,
) -> Checked<()> {
    if want.matches(current) {
        return Ok(());
    }
    let mut args = json!(want);
    args["confirm"] = true.into();
    let install = current["state"] == "off";
    if !install {
        if current["state"] != "normal" || !current["token"].is_string() {
            return Err(UNVERIFIED);
        }
        args["token"] = current["token"].clone();
    }
    // At most one write dispatch, even if the response goes missing.
    write(install, &args).map(drop)
}

// The scope is part of the edit token. Wait for the new client generation
// before dispatching an edit as well as after installing a fresh monitor.
fn settled(api: &impl Rest, expected: &str) -> Checked<Value> {
    for seconds in [0, 1, 2, 3, 5, 5] {
        if seconds != 0 {
            std::thread::sleep(Duration::from_secs(seconds));
        }
        let status = guard::restored_status(api, expected).map_err(|_| UNVERIFIED)?;
        if status["state"] == "off" || status["token"].is_string() {
            return Ok(status);
        }
    }
    Err(UNVERIFIED)
}

pub(crate) fn apply(data: &Value) -> Checked<()> {
    let Some(want) = parse(data)?.guard else {
        // Absent and unreadable guards both preserve destination protection.
        return Ok(());
    };
    let api = Session::new().map_err(|_| UNVERIFIED)?;
    let expected = scope(&api).map_err(|_| UNVERIFIED)?;
    let current = settled(&api, &expected)?;
    if want.matches(&current) {
        return guard::check_dns(&want.dns);
    }
    reconcile(&want, &current, |install, args| {
        if install { guard::install(args) } else { guard::update(args) }
    })?;
    if !want.matches(&settled(&api, &expected)?) {
        return Err(UNVERIFIED);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(mode: &str) -> Value {
        let locks = match mode {
            "closed" => json!(["0.0.0.0/0"]),
            "individual" => json!(["192.168.53.7", "192.168.53.64/26"]),
            _ => json!([]),
        };
        json!({"state":"normal","mode":mode,"locks":locks,"dns":"router",
            "token":"destination-token","id":"*77","script":"must not be copied",
            "volumes":3,"prefixes":8,"full":true})
    }

    #[test]
    fn disconnected_and_unreadable_sources_preserve_target() {
        let absent = archive(false, || panic!("no access expected"));
        assert_eq!(absent, json!({"version":1,"managed":false,"guard":null}));
        preflight(&absent).unwrap();
        apply(&absent).unwrap();
        let off = archive(true, || Ok(json!({"state":"off"})));
        assert_eq!(off, json!({"version":1,"managed":true,"guard":null}));
        apply(&off).unwrap();
        for result in [Err("sensitive"), Ok(json!({"state":"check"}))] {
            let incomplete = archive(true, || result);
            assert_eq!(incomplete, json!({"version":1,"managed":true,"guard":null,"incomplete":true}));
            apply(&incomplete).unwrap();
        }
    }

    #[test]
    fn round_trip_only_policy_and_dispatch_once_using_destination_token() {
        for mode in ["open", "closed", "individual"] {
            let mut source = status(mode);
            source["token"] = "source-token".into();
            source["state"] = "emergency".into();
            let saved = archive(true, || Ok(source));
            let guard = &saved["guard"];
            assert_eq!(guard.as_object().unwrap().len(), 3);
            assert_eq!(guard["mode"], mode);
            assert_eq!(guard["dns"], "router");
            let want = parse(&saved).unwrap().guard.unwrap();
            let same = status(mode);
            reconcile(&want, &same, |_, _| panic!("unnecessary change")).unwrap();
            let mut other = status(mode);
            other["dns"] = "8.8.8.8".into();
            let mut count = 0;
            reconcile(&want, &other, |install, args| {
                assert!(!install);
                assert_eq!(args["confirm"], true);
                assert_eq!(args["token"], "destination-token");
                assert_eq!(args["locks"], guard["locks"]);
                assert!(!args.to_string().contains("source-token"));
                count += 1;
                Ok(same)
            }).unwrap();
            assert_eq!(count, 1);
            let reply = reconcile(&want, &json!({"state":"off"}), |install, args| {
                assert!(install);
                assert_eq!(args["confirm"], true);
                assert!(args.get("token").is_none());
                assert_eq!(args["mode"], mode);
                Err("lost reply")
            });
            assert_eq!(reply, Err("lost reply"));
            for invalid in [json!({"state":"emergency"}),json!({"state":"check"}),json!({"state":"normal"})] {
                assert!(reconcile(&want, &invalid, |_, _| panic!("unsafe dispatch")).is_err());
            }
        }
    }

    #[test]
    fn reject_unknown_fields_inconsistent_flags_and_unsafe_values() {
        let clean = archive(true, || Ok(status("open")));
        assert!(validate(&json!({"version":1,"managed":false})).is_err());
        for (field, value) in [
            ("version",json!(2)), ("managed",json!(false)), ("incomplete",json!(true)),
            ("script",json!("anything")), ("guard",json!(["open",[],"router"])),
        ] {
            let mut bad = clean.clone();
            bad[field] = value;
            assert!(validate(&bad).is_err());
        }
        for (field, value) in [
            ("mode",json!("other")), ("mode",json!("individual")), ("locks",json!(["10.0.0.1"])),
            ("token",json!("donor")), ("script",json!("command")), ("dns",json!("127.0.0.1")),
            ("dns",json!(veth_ip())), ("dns",json!("198.18.1.1")), ("dns",json!("9.9.9.9;run")),
        ] {
            let mut bad = clean.clone();
            bad["guard"][field] = value;
            assert!(validate(&bad).is_err());
        }
        let mut valid = clean;
        valid["guard"]["dns"] = "9.9.9.9".into();
        validate(&valid).unwrap();
    }

    #[test]
    fn scope_follows_target_mark_and_rejects_mixed_generations() {
        struct Marks(Value);
        impl Rest for Marks {
            fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
                assert!(select::is_print(path,method,body));
                Ok(self.0.clone())
            }
        }
        let mut rows = Marks(json!([]));
        assert_eq!(scope(&rows).unwrap(), "uvpn-guard/v1 scope none-false");
        rows.0 = json!([{"action":"mark-routing","new-routing-mark":"uvpn-rc-123456abcdef",
            "src-address-list":"uvpn-main-lan"}]);
        assert_eq!(scope(&rows).unwrap(), "uvpn-guard/v1 scope uvpn-rc-123456abcdef-true");
        rows.0[0]["dst-address-list"] = "prefixes".into();
        rows.0.as_array_mut().unwrap().push(json!({"action":"mark-routing","new-routing-mark":"uvpn-rc-abcdef123456"}));
        assert!(scope(&rows).is_err());
        rows.0[1]["disabled"] = true.into();
        assert_eq!(scope(&rows).unwrap(), "uvpn-guard/v1 scope uvpn-rc-123456abcdef-false");
    }
}
