//! Control only the running panel container, never a stopped fallback.
use super::*;

const MIB: u64 = 1024 * 1024;
#[cfg(test)]
const VETH: &str = "uvpn-main-veth";
const PORT: &str =
    "interface/veth?name=uvpn-main-veth&.proplist=name,address,gateway,disabled";
const CONTAINERS: &str = "container?interface=uvpn-main-veth&.proplist=.id,name,interface,running,stopped,memory-high,memory-max,memory-current";
const NETWORK: &str = "Проверьте адрес и шлюз интерфейса VETH";
const OWNER: &str = "Не удалось однозначно определить работающий контейнер VPN";
const FORMAT: &str = "RouterOS не вернула корректные значения памяти контейнера";
const FRACTION: &str = "Текущий лимит не кратен МиБ. Измените его в RouterOS";
const INPUT: &str = "Укажите целые значения в МиБ. Ноль снимает ограничение";
const ORDER: &str = "Мягкий лимит не может превышать жёсткий";
const CONFIRM: &str = "Подтвердите изменение лимитов ОЗУ";
const STALE: &str = "Лимиты уже изменились. Откройте настройки заново";
const LOW: &str = "Жёсткий лимит ниже текущего потребления ОЗУ";
pub(super) const UNCONFIRMED: &str =
    "Нет подтверждения от RouterOS. Проверьте лимиты после восстановления связи";

#[derive(Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Limits {
    high: u64,
    max: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeRequest {
    before: Limits,
    high: u64,
    max: u64,
    #[serde(default)]
    confirm: bool,
}

fn bytes(v: &Value) -> Checked<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .ok_or(FORMAT)
}

fn limit(v: &Value) -> Checked<u64> {
    if v == "unlimited" {
        return Ok(0);
    }
    let n = bytes(v)?;
    if n % MIB != 0 {
        return Err(FRACTION);
    }
    Ok(n / MIB)
}

fn single(v: &Value, expected: &str) -> bool {
    v == expected || matches!(v.as_array().map(Vec::as_slice), Some([s]) if s == expected)
}

fn off(v: &Value) -> bool {
    v.is_null() || v == false || v == "false" || v == "no"
}

pub(super) fn owner(api: &impl Rest) -> Checked<(String, Value)> {
    let network = crate::veth::current();
    let ports = api.get(&crate::install_profile::script(PORT))?;
    let [port] = list(&ports)?.as_slice() else {
        return Err(NETWORK);
    };
    if port["name"] != crate::install_profile::current().veth || !off(&port["disabled"])
        || !single(&port["address"], &network.cidr) || port["gateway"] != network.gateway
    {
        return Err(NETWORK);
    }
    let rows = api.get(&crate::install_profile::script(CONTAINERS))?;
    let mut running = None;
    let mut ids = BTreeSet::new();
    for row in list(&rows)? {
        let id = rid(row)?;
        if !single(&row["interface"], &crate::install_profile::current().veth) || !ids.insert(id) {
            return Err(OWNER);
        }
        if yes(&row["stopped"]) && off(&row["running"]) {
            continue;
        }
        if running.is_some() || !yes(&row["running"]) || !off(&row["stopped"])
            || row["name"] != crate::install_profile::current().container
        {
            return Err(OWNER);
        }
        running = Some((id, row));
    }
    let (id, row) = running.ok_or(OWNER)?;
    Ok((id.into(),row.clone()))
}

fn read(api: &impl Rest) -> Checked<(String, Limits, u64)> {
    let (id,row)=owner(api)?;
    let values = Limits {
        high: limit(&row["memory-high"])?,
        max: limit(&row["memory-max"])?,
    };
    Ok((id, values, bytes(&row["memory-current"])?.div_ceil(MIB)))
}

// The supervisor remains PID 1 during a panel or Mihomo update. A new
// start time proves the old container is no longer serving the request.
pub(crate) fn started() -> Option<u64> {
    let stat=std::fs::read_to_string("/proc/1/stat").ok()?;
    stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

fn restart(api:&impl Rest, args:&Value, start:Option<u64>)->Checked<Value>{
    let before=start.ok_or("Не удалось определить время запуска контейнера")?;
    if *args!=json!({"confirm":true,"before":before}){
        return Err("Обновите страницу и подтвердите перезапуск контейнера")
    }
    api.check_write()?;
    let (id,_)=owner(api)?;
    // RouterOS owns the restart. Never stop and then attempt a separate
    // start from the container whose network has just disappeared.
    match api.send("container/restart","POST",&json!({"number":id})) {
        Ok(_)=>Ok(json!({"ok":true,"submitted":true})),
        Err(err) if matches!(api.status_code(),Some(400..=499))=>Err(err),
        Err(_)=>Ok(json!({"ok":true,"submitted":false,"unconfirmed":true})),
    }
}

pub(crate) fn restart_container(args:&Value)->Checked<Value>{
    // CHANGE serializes callers. The guard also covers repeated clicks
    // from another tab while RouterOS is still stopping this instance.
    static SENT: std::sync::Mutex<Option<std::time::Instant>>=std::sync::Mutex::new(None);
    let mut last=SENT.lock().unwrap_or_else(|e|e.into_inner());
    if last.is_some_and(|s|s.elapsed()<Duration::from_secs(120)) {
        return Err("Запрос перезапуска уже отправлен")
    }
    let response=restart(&Session::new()?,args,started())?;
    *last=Some(std::time::Instant::now());
    Ok(response)
}

fn run(api: &impl Rest, action: &str, args: &Value) -> Checked<Value> {
    match action {
        "memory-read" => {
            let (_, values, current) = read(api)?;
            return Ok(json!({"ok":true,"high":values.high,"max":values.max,"current":current}));
        }
        "memory-apply" => {}
        _ => return Err("Недоступная операция RouterOS"),
    }
    let req = ChangeRequest::deserialize(args).map_err(|_| INPUT)?;
    if !req.confirm {
        return Err(CONFIRM);
    }
    if req.max != 0 && req.high > req.max {
        return Err(ORDER);
    }
    let (id, old, current) = read(api)?;
    if old != req.before {
        return Err(STALE);
    }
    if req.max != old.max && req.max != 0 && req.max < current {
        return Err(LOW);
    }
    let mut patch = json!({});
    for (field, old, new) in [
        ("memory-high", old.high, req.high),
        ("memory-max", old.max, req.max),
    ] {
        if old != new {
            patch[field] = if new == 0 {
                "unlimited".into()
            } else {
                new.checked_mul(MIB).ok_or(INPUT)?.to_string().into()
            };
        }
    }
    if patch.as_object().unwrap().is_empty() {
        return Ok(json!({"ok":true,"submitted":false}));
    }
    // Disconnection is possible as soon as RouterOS receives this request.
    // Never replay it. The editor confirms effective limits on its next read.
    api.send(&format!("container/{id}"), "PATCH", &patch)?;
    Ok(json!({"ok":true,"submitted":true}))
}

pub(crate) fn action(action: &str, args: &Value) -> Checked<Value> {
    run(&Session::new()?, action, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Mock {
        port: Value,
        rows: Value,
        patches: RefCell<Vec<Value>>,
        failure: Option<&'static str>,
    }

    impl Mock {
        fn new() -> Self {
            let net = crate::veth::current();
            Self {
                port: json!([{"name":VETH,"address":net.cidr,"gateway":net.gateway,"disabled":"false"}]),
                rows: json!([
                    {".id":"*8","name":"uvpn-previous","interface":[VETH],"stopped":true,
                     "memory-high":167772160,"memory-max":209715200},
                    {".id":"*A","name":"universal-vpn-core","interface":VETH,"running":"true",
                     "memory-current":"124665857","memory-high":"0","memory-max":"unlimited"}
                ]),
                patches: RefCell::new(Vec::new()),
                failure: None,
            }
        }
    }

    impl Rest for Mock {
        fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
            match (method, path) {
                ("GET", PORT) => Ok(self.port.clone()),
                ("GET", CONTAINERS) => Ok(self.rows.clone()),
                ("POST", "container/restart") | ("PATCH", "container/*A") => {
                    self.patches.borrow_mut().push(body.clone());
                    self.failure.map_or(Ok(Value::Null), Err)
                }
                _ => panic!("unexpected {method} {path}"),
            }
        }
    }

    #[test]
    fn restart_is_confirmed_scoped_and_never_replayed_on_disconnect() {
        let mut api=Mock::new();
        let args=json!({"confirm":true,"before":20});
        for wrong in [json!({"confirm":false,"before":20}),json!({"confirm":true,"before":19}),
                      json!({"confirm":true,"before":20,"number":"*8"})] {
            assert!(restart(&api,&wrong,Some(20)).is_err());
        }
        assert!(restart(&api,&args,None).is_err());
        api.rows[1]["name"]="another".into();
        assert_eq!(restart(&api,&args,Some(20)),Err(OWNER));
        assert!(api.patches.borrow().is_empty());
        api.rows[1]["name"]="universal-vpn-core".into();
        api.failure=Some("connection reset");
        assert_eq!(restart(&api,&args,Some(20)).unwrap()["unconfirmed"],true);
        assert_eq!(*api.patches.borrow(),vec![json!({"number":"*A"})]);
    }

    fn change() -> Value {
        json!({"before":{"high":0,"max":0},"high":160,"max":200,"confirm":true})
    }

    #[test]
    fn safe_projection_and_one_patch_for_running_container() {
        assert_eq!(PORT.split_once(".proplist=").unwrap().1, "name,address,gateway,disabled");
        assert_eq!(CONTAINERS.split_once(".proplist=").unwrap().1,
            ".id,name,interface,running,stopped,memory-high,memory-max,memory-current");
        let mut api = Mock::new();
        api.rows[1]["private"] = "never return".into();
        assert_eq!(run(&api, "memory-read", &json!({})).unwrap(),
            json!({"ok":true,"high":0,"max":0,"current":119}));
        api.rows[1]["interface"] = json!([VETH]);
        api.rows[1]["memory-current"] = json!(124665857);
        assert_eq!(run(&api, "memory-apply", &change()).unwrap(),
            json!({"ok":true,"submitted":true}));
        assert_eq!(*api.patches.borrow(),
            vec![json!({"memory-high":"167772160","memory-max":"209715200"})]);
    }

    #[test]
    fn each_limit_can_be_removed_independently_and_noop_is_silent() {
        for field in ["high", "max"] {
            let mut api = Mock::new();
            api.rows[1]["memory-high"] = json!(160 * MIB);
            api.rows[1]["memory-max"] = json!(200 * MIB);
            let mut req = change();
            req["before"] = json!({"high":160,"max":200});
            assert_eq!(run(&api, "memory-apply", &req).unwrap()["submitted"], false);
            req[field] = 0.into();
            run(&api, "memory-apply", &req).unwrap();
            assert_eq!(*api.patches.borrow(),
                vec![json!({(format!("memory-{field}")):"unlimited"})]);
        }
    }

    #[test]
    fn ownership_must_be_unambiguous_and_network_must_match() {
        for (field, value) in [
            ("name", json!("foreign")), ("interface", json!([VETH,"other"])),
            ("interface", json!("other")), ("running", json!(false)),
            ("stopped", json!(true)), (".id", json!("*A/other")), (".id", json!("*8")),
        ] {
            let mut api = Mock::new();
            api.rows[1][field] = value;
            assert!(run(&api, "memory-apply", &change()).is_err());
            assert!(api.patches.borrow().is_empty());
        }
        let mut api = Mock::new();
        api.rows[0] = api.rows[1].clone();
        api.rows[0][".id"] = "*B".into();
        assert_eq!(run(&api, "memory-apply", &change()), Err(OWNER));
        api.rows = json!([]);
        assert_eq!(run(&api, "memory-apply", &change()), Err(OWNER));
        for field in ["name","address","gateway","disabled"] {
            let mut api = Mock::new();
            api.port[0][field] = "unexpected".into();
            assert_eq!(run(&api, "memory-apply", &change()), Err(NETWORK));
        }
    }

    #[test]
    fn refuse_stale_fractional_unsafe_and_malformed_limits() {
        let mut api = Mock::new();
        for (key, value, error) in [
            ("confirm", json!(false), CONFIRM), ("high", json!(201), ORDER),
            ("high", json!(-1), INPUT), ("max", json!(1.5), INPUT),
            ("max", json!(u64::MAX), INPUT), ("id", json!("*8"), INPUT),
            ("before", json!({"high":123,"max":0}), STALE),
        ] {
            let mut req = change();
            req[key] = value;
            assert_eq!(run(&api, "memory-apply", &req), Err(error));
        }
        let mut req = change();
        req["high"] = 0.into();
        req["max"] = 118.into();
        assert_eq!(run(&api, "memory-apply", &req), Err(LOW));
        api.rows[1]["memory-high"] = json!(MIB + 1);
        assert_eq!(run(&api, "memory-read", &json!({})), Err(FRACTION));
        assert_eq!(run(&api, "memory-apply", &req), Err(FRACTION));
        api.rows[1]["memory-high"] = Value::Null;
        assert_eq!(run(&api, "memory-apply", &req), Err(FORMAT));
        assert!(api.patches.borrow().is_empty());
    }

    #[test]
    fn a_lost_patch_acknowledgement_never_causes_a_retry() {
        for error in [UNCONFIRMED, "RouterOS отклонил запрос"] {
            let mut api = Mock::new();
            api.failure = Some(error);
            assert_eq!(run(&api, "memory-apply", &change()), Err(error));
            assert_eq!(api.patches.borrow().len(), 1);
        }
    }
}
