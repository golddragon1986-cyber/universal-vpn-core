//! Task validation and the shared transition evaluator. The profile's pair
//! uses the same step definitions as user-created tasks.
use super::*;

pub(super) fn health() -> Value {
    json!({"name":"Проверка активных соединений VPN","enabled":true,"interval":120,"steps":[
      {"id":"check","template":"check","next":"","conditions":[],"inputs":{"address":TEST,"channels":[],
       "subscriptions":[],"routes":[],"all_connections":true,"connection_status":"active","timeout_seconds":5,"max_parallel":3,"retries":1}}]})
}

fn clean_url(s: &str) -> bool {
    if s.len() > 512
        || s.contains(['@', '?', '#', '\\', ','])
        || s.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Ok(url) = s.parse::<ureq::http::Uri>() else {
        return false;
    };
    if !matches!(url.scheme_str(), Some("http" | "https")) || url.port_u16() == Some(0) {
        return false;
    }
    let Some(host) = url.host() else { return false };
    let host = host.to_ascii_lowercase();
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [169, 254, ..]
                | [100, 64..=127, ..]
                | [172, 16..=31, ..]
                | [192, 168, ..]
                | [198, 18 | 19, ..]
        );
    }
    host.split('.')
        .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && host.rsplit_once('.').is_some_and(|(_, t)| {
            t.bytes().all(|b| b.is_ascii_alphabetic())
                && !matches!(t, "local" | "lan" | "localhost" | "internal" | "arpa")
        })
}

pub(super) fn meta(model: &Value) -> Value {
    let policy = &model["policy"];
    if !policy.is_object() || model["balance_strategy"].is_string() {
        return Value::Null;
    }
    let probe = &policy["probe"];
    let url = text(&probe["url"]);
    let address = if clean_url(url)
        && url
            .split_once("://")
            .and_then(|(_, host)| host.split_once('/'))
            .is_some_and(|(_, path)| matches!(path, "generate_204" | "generate204" | ""))
    {
        url
    } else {
        ""
    };
    let tags: Vec<_> = iter(&policy["candidate_tags"])
        .filter(|tag| model["proxies"].get(text(tag)).is_some())
        .collect();
    if tags.is_empty() {
        return Value::Null;
    }
    let base = policy
        .get("native_original_tags")
        .cloned()
        .unwrap_or_else(|| json!(tags));
    let names: Object = iter(&base)
        .filter_map(|t| {
            model["proxies"][text(t)]["name"]
                .as_str()
                .map(|n| (text(t).to_owned(), json!(n)))
        })
        .collect();
    json!({"names":names,"tags":base,"observed":tags,"group":policy["balancer_tag"],"address":address,
      "mode":probe["mode"],"strategy":policy["strategy"],"sampling":probe["sampling"].as_u64().unwrap_or(1).clamp(1,128),
      "interval":probe["interval_seconds"].as_f64().unwrap_or(120.).round().clamp(1.,86400.) as u64,
      "timeout_ms":(probe["timeout_seconds"].as_f64().unwrap_or(5.)*1000.).round().clamp(1.,60000.) as u64,
      "parallel":probe["parallel"].as_u64().unwrap_or(4),"expected":policy["expected"],"fallback":policy["fallback_tag"],
      "max_rtt_ms":policy["max_rtt_ms"],"tolerance":policy["tolerance"].as_f64().unwrap_or(0.)*100.,
      "costs":policy["cost_by_tag"],"baselines":policy["baselines_ms"]})
}
pub(super) fn standard(meta: &Value) -> Value {
    if !meta.is_object() {
        return Value::Null;
    }
    json!({"name":"Отбор серверов профиля","enabled":true,"interval":meta["interval"],"steps":[
        {"id":"probe","next":"rank","template":"profile_probe","conditions":[],"inputs":{
          "sources":["group:active"],"mode":meta["mode"],"address":meta["address"],"parallel":meta["parallel"],
          "sampling":meta["sampling"],"timeout_ms":meta["timeout_ms"]}},
        {"id":"rank","next":"","template":"profile_rank","conditions":[],"inputs":{"probe_step":"probe",
          "expected":meta["expected"],"fallback":meta["fallback"],"max_rtt_ms":meta["max_rtt_ms"],
          "tolerance":meta["tolerance"],"costs":meta["costs"],"baselines":meta["baselines"]}}
    ]})
}
fn valid(field: &Value, v: &Value) -> bool {
    let numeric = |n: f64| {
        n >= field["min"].as_f64().unwrap_or(0.) && n <= field["max"].as_f64().unwrap_or(4096.)
    };
    match text(&field["type"]) {
        "integer" => v.as_u64().is_some_and(|n| numeric(n as f64)),
        "number" => v.as_f64().is_some_and(numeric),
        "boolean" => v.is_boolean(),
        "choices" | "sources" => v
            .as_array()
            .is_some_and(|a| a.len() <= 1024 && a.iter().all(|v| name(v).is_ok())),
        "url" => clean_url(text(v)),
        "probe_url" => v == "" || clean_url(text(v)),
        "option" => field["options"].get(text(v)).is_some(),
        "delays" => v.as_array().is_some_and(|a| {
            a.len() <= 32
                && a.iter()
                    .all(|m| m.as_f64().is_some_and(|n| n > 0. && n <= 60000.))
        }),
        "weights" => {
            v.is_object()
                && pairs(v).all(|(k, f)| {
                    k.len() <= 256 && f.as_f64().is_some_and(|n| n > 0. && n <= 10000.)
                })
        }
        "fallback" | "profile" | "group" => v == "" || name(v).is_ok(),
        _ => name(v).is_ok(),
    }
}
fn validate_condition(c: &Value, outputs: &Value) -> Checked<()> {
    let field = name(&c["output"])?;
    let op = text(&c["op"]);
    let kind = if let Some(r) = c.get("reference") {
        if !key(text(&r["task"]))
            || name(&r["channel"]).is_err()
            || r.get("step").is_some_and(|v| !key(text(v)))
        {
            return Err("Укажите задачу и соединение для условия");
        }
        match field {
            "success" => "boolean",
            "time_ms" => "integer",
            _ => "",
        }
    } else {
        text(&outputs[field])
    };
    let eq = matches!(op, "eq" | "ne");
    let ok = match kind {
        "integer" => c["value"].is_i64() && (eq || matches!(op, "lt" | "le" | "gt" | "ge")),
        "boolean" => eq && c["value"].is_boolean(),
        "scenario" => eq && name(&c["value"]).is_ok(),
        _ => false,
    };
    if !ok {
        return Err("Проверьте тип значения и оператор условия");
    }
    Ok(())
}
pub(super) fn validate(task: &Value, profile: bool) -> Checked<()> {
    name(&task["name"])?;
    if let Some(scope) = task.get("owner_scope") {
        let owner = text(&task["owner_scenario"]);
        if scope != "personal" || profile || owner.len() != 16
            || !owner.bytes().all(|c| c.is_ascii_hexdigit()) || owner == crate::bootstrap::BASE
        {
            return Err("Выберите персональный сценарий для задачи");
        }
    }
    if !task["enabled"].is_boolean()
        || !task["interval"]
            .as_u64()
            .is_some_and(|n| (1..=31_536_000).contains(&n))
        || task
            .get("owner_scenario")
            .is_some_and(|v| v != "" && name(v).is_err())
    {
        return Err("Проверьте расписание задачи");
    }
    let steps = task["steps"]
        .as_array()
        .filter(|v| (1..=64).contains(&v.len()))
        .ok_or("Добавьте от 1 до 64 шагов")?;
    if profile
        && (steps.len() != 2
            || steps[0]["id"] != "probe"
            || steps[1]["id"] != "rank"
            || steps[0]["template"] != "profile_probe"
            || steps[1]["template"] != "profile_rank"
            || iter(&steps[1]["conditions"]).next().is_some())
    {
        return Err("Для отбора нужны шаги проверки и ранжирования");
    }
    let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut probes = BTreeSet::new();
    for step in steps {
        let id = text(&step["id"]);
        if !key(id) || graph.contains_key(id) {
            return Err("Повторяющийся или пустой идентификатор шага");
        }
        let kind = text(&step["template"]);
        let spec = schema().get(kind).ok_or("Выберите шаблон")?;
        let inputs = &step["inputs"];
        if !inputs.is_object() || pairs(inputs).any(|(k, _)| spec["inputs"].get(k).is_none()) {
            return Err("Неизвестный вход шага");
        }
        for (k, field) in pairs(&spec["inputs"]) {
            if kind == "profile_probe"
                && matches!(k.as_str(), "profile" | "group")
                && inputs.get(k).is_none()
            {
                continue;
            }
            if !valid(field, &inputs[k]) {
                return Err("Проверьте входные параметры шага");
            }
        }
        match kind {
            "check" if inputs["retries"].as_u64().unwrap_or(0) > 20 => {
                return Err("Допускается до 20 повторов")
            }
            "check"
                if inputs["all_connections"] != true
                    && ["channels", "subscriptions", "routes"]
                        .iter()
                        .all(|k| iter(&inputs[*k]).next().is_none()) =>
            {
                return Err("Выберите соединение, подписку или балансировщик")
            }
            "profile_probe" => {
                if iter(&inputs["sources"]).next().is_none() {
                    return Err("Укажите группу или сервер для проверки");
                }
                probes.insert(id);
            }
            "profile_rank" if !probes.contains(text(&inputs["probe_step"])) => {
                return Err("Выберите предшествующий шаг проверки серверов")
            }
            "subscription_switch"
                if inputs["source_subscription"] == inputs["target_subscription"] =>
            {
                return Err("Выберите разные подписки")
            }
            _ => {}
        }
        let conditions = step["conditions"]
            .as_array()
            .filter(|a| a.len() <= 64)
            .ok_or("Проверьте список условий")?;
        let mut edges = Vec::new();
        for c in conditions {
            validate_condition(c, &spec["outputs"])?;
        }
        for r in std::iter::once(step).chain(conditions) {
            let next = r["next"].as_str().ok_or("Некорректный переход")?;
            if !next.is_empty() {
                edges.push(next);
            }
        }
        graph.insert(id, edges);
    }
    if graph.values().flatten().any(|k| !graph.contains_key(k)) {
        return Err("Переход ведёт к отсутствующему шагу");
    }
    while !graph.is_empty() {
        let leaves: BTreeSet<_> = graph
            .iter()
            .filter(|(_, edges)| edges.is_empty())
            .map(|(&id, _)| id)
            .collect();
        if leaves.is_empty() {
            return Err("Переходы образуют цикл");
        }
        graph.retain(|id, edges| {
            edges.retain(|k| !leaves.contains(k));
            !leaves.contains(id)
        });
    }
    Ok(())
}

pub(super) fn transition<'a>(step: &'a Value, output: &Value, latest: &Value) -> &'a str {
    for c in iter(&step["conditions"]) {
        let key = text(&c["output"]);
        let mut value = &output[key];
        if let Some(r) = c.get("reference") {
            let trace = &latest[text(&r["task"])]["trace"];
            let ch = text(&r["channel"]);
            let source = text(&r["step"]);
            let mut rows = iter(trace).filter(|row| {
                (source.is_empty() || row["step"] == source)
                    && row["output"]["results"][ch].is_object()
            });
            let Some(row) = rows.next() else { continue };
            if source.is_empty() && rows.next().is_some() {
                continue;
            }
            value = &row["output"]["results"][ch][key];
        }
        let cmp = &c["value"];
        if value.is_null()
            || value.is_boolean() != cmp.is_boolean()
            || value.is_string() != cmp.is_string()
            || value.is_number() != cmp.is_number()
        {
            continue;
        }
        let hit = match text(&c["op"]) {
            "eq" => value == cmp,
            "ne" => value != cmp,
            op => {
                if let (Some(a), Some(b)) = (value.as_i64(), cmp.as_i64()) {
                    match op {
                        "lt" => a < b,
                        "gt" => a > b,
                        "le" => a <= b,
                        "ge" => a >= b,
                        _ => false,
                    }
                } else {
                    false
                }
            }
        };
        if hit {
            return text(&c["next"]);
        }
    }
    text(&step["next"])
}

pub(super) fn profile_meta<'a>(view: &'a Value, id: &str) -> Checked<&'a Value> {
    if !key(id) || !iter(&view["scenarios"]).any(|row| row["id"] == id) {
        return Err("Профиль отсутствует в текущем каталоге");
    }
    let m = &view["profiles_meta"][id];
    if m.is_object() {
        return Ok(m);
    }
    if view["active"] == id && view["pool_meta"].is_object() {
        return Ok(&view["pool_meta"]);
    }
    Err("У этого профиля нет управляемого пула")
}
pub(super) fn selection(task: &Value, meta: &Value) -> Checked<Vec<Value>> {
    validate(task, true)?;
    if task["interval"].as_u64().unwrap_or(0) > 86400 {
        return Err("Интервал отбора не должен превышать сутки");
    }
    let inputs = &task["steps"][0]["inputs"];
    if !text(&task["owner_scenario"]).is_empty()
        || !text(&inputs["profile"]).is_empty()
        || !text(&inputs["group"]).is_empty()
    {
        return Err("Источник проверки задаётся группой профиля или её серверами");
    }
    let a = &task["steps"][0]["inputs"];
    let b = &task["steps"][1]["inputs"];
    let mut selected = Vec::new();
    for raw in iter(&a["sources"]) {
        let key = text(raw);
        if key == "group:active" {
            for t in iter(&meta["tags"]) {
                if !selected.contains(t) {
                    selected.push(t.clone());
                }
            }
        } else if let Some(tag) = key
            .strip_prefix("server:")
            .filter(|tag| iter(&meta["tags"]).any(|v| v == *tag))
        {
            if !selected.contains(&json!(tag)) {
                selected.push(tag.into());
            }
        } else {
            return Err("Выбранный сервер не входит в профиль");
        }
    }
    if selected.is_empty()
        || b["expected"].as_u64().unwrap_or(0) > selected.len() as u64
        || b["fallback"] != "" && !selected.contains(&b["fallback"])
        || pairs(&b["costs"]).any(|(tag, _)| !selected.contains(&json!(tag)))
    {
        return Err("Проверьте размер пула, резерв и поправки");
    }
    Ok(selected)
}
// Clone by profile ID rather than provider group name. Different groups can
// have identical labels and tags. Never bind a copy to the source's servers.
fn clone_profile(data: &mut Value, args: &Value, view: &Value) -> Checked<()> {
    let source = name(&args["source"])?;
    let target = name(&args["scenario"])?;
    if source == target {
        return Err("Выберите другой профиль");
    }
    let from = profile_meta(view, source)?;
    let to = profile_meta(view, target)?;
    let mut task = data["profiles"]
        .get(source)
        .cloned()
        .unwrap_or_else(|| standard(from));
    validate(&task, true)?;
    let probe = &mut task["steps"][0]["inputs"];
    probe["sources"] = json!(["group:active"]);
    if probe["address"] == from["address"] {
        probe["address"] = to["address"].clone()
    }
    let rank = &mut task["steps"][1]["inputs"];
    let tags: BTreeSet<_> = iter(&to["tags"]).map(text).collect();
    if let Some(size) = rank["expected"].as_u64() {
        rank["expected"] = size.min(tags.len() as u64).into();
    }
    if rank["fallback"] != "" && !tags.contains(text(&rank["fallback"])) {
        rank["fallback"] = if tags.contains(text(&to["fallback"])) {
            to["fallback"].clone()
        } else {
            "".into()
        };
    }
    if let Some(costs) = rank["costs"].as_object_mut() {
        costs.retain(|tag, _| tags.contains(tag.as_str()))
    }
    selection(&task, to)?;
    data["profiles"][target] = task;
    Ok(())
}

pub(super) fn configure(task: &Value, model: &mut Value) -> Checked<()> {
    let meta = meta(model);
    if !meta.is_object() {
        return Err("У этого профиля нет управляемого пула");
    }
    let selected = selection(task, &meta)?;
    let a = &task["steps"][0]["inputs"];
    let b = &task["steps"][1]["inputs"];
    let p = &mut model["policy"];
    p["native_original_tags"] = meta["tags"].clone();
    p["native_enabled"] = task["enabled"].clone();
    p["native_probe_flow"] =
        json!({"next":task["steps"][0]["next"],"conditions":task["steps"][0]["conditions"]});
    p["candidate_tags"] = json!(selected);
    p["observe_tags"] = json!(selected);
    p["max_rtt_ms"] = b["max_rtt_ms"].clone();
    p["tolerance"] = (b["tolerance"].as_f64().unwrap_or(0.) / 100.).into();
    p["expected"] = b["expected"].clone();
    p["fallback_tag"] = b["fallback"].clone();
    p["baselines_ms"] = b["baselines"].clone();
    p["cost_by_tag"] = b["costs"].clone();
    let probe = &mut p["probe"];
    if a["address"] != "" {
        probe["url"] = a["address"].clone();
    }
    for key in ["mode", "sampling", "parallel"] {
        probe[key] = a[key].clone();
    }
    probe["timeout_seconds"] = (a["timeout_ms"].as_f64().unwrap_or(5000.) / 1000.).into();
    probe["interval_seconds"] = task["interval"].clone();
    Ok(())
}

pub(super) fn edit(data: &mut Value, action: &str, args: &Value, view: &Value) -> Checked<()> {
    let id = text(&args["key"]);
    match action {
        "clone_profile" => clone_profile(data, args, view)?,
        "save_task" => {
            let mut raw = args["task"].clone();
            let owner = text(&raw["owner_scenario"]);
            if raw.get("owner_scope").is_none() && !owner.is_empty()
                && view["personal"][owner].is_object()
            {
                raw["owner_scope"] = "personal".into();
            }
            validate(&raw, id == PROFILE)?;
            if raw["owner_scope"] == "personal" {
                if id == HEALTH || !iter(&view["scenarios"]).any(|r| r["id"] == raw["owner_scenario"]) {
                    return Err("Персональный сценарий задачи недоступен");
                }
                if iter(&raw["steps"]).any(|step| step["template"] == "subscription_state") {
                    return Err("Задача группы не может включать или отключать подписку для всех клиентов");
                }
            }
            if id == PROFILE {
                let owner = name(args.get("scenario").unwrap_or(&view["active"]))?;
                // Older callers did not supply catalog metadata for an active
                // task; configure() still validates it against the real model.
                if owner != view["active"]
                    || args.get("scenario").is_some()
                    || view.get("profiles_meta").is_some()
                    || view.get("pool_meta").is_some()
                {
                    selection(&raw, profile_meta(view, owner)?)?;
                }
                data["profiles"][owner] = raw;
            } else {
                let k = if id.is_empty() {
                    new_id("task", args)
                } else {
                    if data["tasks"].get(id).is_none() {
                        return Err("Задача не найдена");
                    }
                    id.to_owned()
                };
                if k == HEALTH {
                    if iter(&raw["steps"]).count() != 1 || raw["steps"][0]["template"] != "check" {
                        return Err("Проверка VPN содержит один шаг");
                    }
                    let check = &mut raw["steps"][0]["inputs"];
                    check["all_connections"] = true.into();
                    check["connection_status"] = "active".into();
                    for k in ["channels", "subscriptions", "routes"] {
                        check[k] = json!([]);
                    }
                }
                data["tasks"][k] = raw;
            }
        }
        "delete_task" if id == PROFILE => {
            let owner = name(args.get("scenario").unwrap_or(&view["active"]))?;
            if args.get("scenario").is_some() {
                profile_meta(view, owner)?;
            }
            data["profiles"]
                .as_object_mut()
                .and_then(|m| m.remove(owner));
        }
        "delete_task" if id != HEALTH => {
            if pairs(&data["tasks"])
                .chain(pairs(&data["profiles"]))
                .any(|(_, t)| {
                    iter(&t["steps"])
                        .any(|s| iter(&s["conditions"]).any(|c| c["reference"]["task"] == id))
                })
            {
                return Err("На переменные задачи ссылаются другие шаги");
            }
            data["tasks"]
                .as_object_mut()
                .and_then(|m| m.remove(id))
                .ok_or("Задача не найдена")?;
        }
        _ => return Err("Неизвестная операция задачи"),
    }
    if pairs(&data["tasks"]).count() > 128 {
        return Err("Допускается до 128 задач");
    }
    Ok(())
}

#[cfg(test)]
mod profile_editor {
    use super::*;

    #[test]
    fn saving_an_assigned_task_persists_group_scope_and_rejects_global_steps() {
        let owner = "6973dddd3ef9cb6a";
        let view = json!({"active":owner,"scenarios":[{"id":owner}],
            "personal":{(owner):{"channels":["DIRECT"]}}});
        let mut task = json!({"name":"Assigned","enabled":true,"interval":60,"owner_scenario":owner,
            "steps":[{"id":"read","template":"active_scenario","inputs":{},"conditions":[],"next":""}]});
        let mut data = json!({"tasks":{"owned":task}});
        let save = |d: &mut Value, t: &Value| edit(d,"save_task",&json!({"key":"owned","task":t}),&view);
        save(&mut data, &task).unwrap();
        assert_eq!(data["tasks"]["owned"]["owner_scope"], "personal");
        task["owner_scope"] = "personal".into();
        for invalid in ["", "other", "0000000000000000", "0123456789abcdef"] {
            task["owner_scenario"] = invalid.into();
            assert!(save(&mut data, &task).is_err());
        }
        task["owner_scenario"] = owner.into();
        task["steps"][0]["template"] = "subscription_state".into();
        task["steps"][0]["inputs"] = json!({"subscription":"s","enabled":true});
        assert!(save(&mut data, &task).is_err());
    }
    fn state() -> Value {
        let policy = json!({"mode":"burst","sampling":3,"parallel":4,"interval":60,
            "timeout_ms":4000,"group":"same","tags":["A","B"],"fallback":"A",
            "expected":2,"tolerance":34.,"max_rtt_ms":1000.,"costs":{"A":2.},
            "baselines":[100.],"address":"https://www.google.com/generate_204"});
        let mut other = policy.clone();
        other["tags"] = json!(["X"]);
        other["fallback"] = "X".into();
        other["costs"] = json!({});
        other["expected"] = 1.into();
        other["address"] = "".into();
        json!({"active":"p","scenarios":[{"id":"p","profile":"profile-1"},{"id":"q","profile":"profile-2"}],
            "profiles_meta":{"p":policy,"q":other},"pool_meta":policy})
    }
    #[test]
    fn inactive_task_targets_its_own_scope() {
        let mut v = state();
        let mut data = json!({});
        let mut task = standard(&v["profiles_meta"]["q"]);
        task["interval"] = 71.into();
        let args = json!({"key":PROFILE,"scenario":"q","task":task});
        super::super::edit(&mut data, "save_task", &args, &v).unwrap();
        assert_eq!(data["profiles"]["q"], task);
        assert!(data["profiles"]["p"].is_null());
        let before = data.clone();
        let invalid = |mut task: Value| {
            let mut args = args.clone();
            args["task"] = task.take();
            args
        };
        let mut bad = task.clone();
        bad["steps"][0]["inputs"]["sources"] = json!(["server:A"]);
        assert!(super::super::edit(&mut data, "save_task", &invalid(bad), &v).is_err());
        let mut bad = task.clone();
        bad["steps"][1]["inputs"]["expected"] = 2.into();
        assert!(super::super::edit(&mut data, "save_task", &invalid(bad), &v).is_err());
        let mut bad = task.clone();
        bad["steps"][1]["inputs"]["costs"] = json!({"B":1.});
        assert!(super::super::edit(&mut data, "save_task", &invalid(bad), &v).is_err());
        assert_eq!(data, before);
        assert!(super::super::run(&data, "run_task", &args, &v).is_err());
        let mut cfg = json!({"proxy-groups":[{"name":"SELECTOR","proxies":["DIRECT"]}]});
        super::super::apply(&data, &mut cfg, &mut v).unwrap();
        assert_eq!(v["automation"]["profile"]["interval"], 60);
        assert_eq!(v["automation"]["profiles"]["q"]["task"]["interval"], 71);
        assert_eq!(v["automation"]["profiles"]["q"]["modified"], true);
        super::super::edit(&mut data, "delete_task", &args, &v).unwrap();
        assert!(data["profiles"]["q"].is_null());
    }
    #[test]
    fn clone_rebinds_group_by_id() {
        let v = state();
        let mut data = json!({});
        let mut task = standard(&v["profiles_meta"]["p"]);
        task["steps"][0]["inputs"]["sources"] = json!(["server:A", "server:B"]);
        task["interval"] = 77.into();
        super::super::edit(
            &mut data,
            "save_task",
            &json!({"key":PROFILE,"scenario":"p","task":task}),
            &v,
        )
        .unwrap();
        super::super::edit(
            &mut data,
            "clone_profile",
            &json!({"source":"p","scenario":"q"}),
            &v,
        )
        .unwrap();
        assert_eq!(data["profiles"]["p"], task);
        let other = &data["profiles"]["q"];
        assert_eq!(other["interval"], 77);
        let probe = &other["steps"][0]["inputs"];
        let rank = &other["steps"][1]["inputs"];
        assert_eq!(probe["sources"], json!(["group:active"]));
        assert_eq!(probe["address"], "");
        assert_eq!(rank["costs"], json!({}));
        assert_eq!(rank["fallback"], "X");
        assert_eq!(rank["expected"], 1);
        for id in ["p", "gone"] {
            assert!(super::super::edit(
                &mut data,
                "clone_profile",
                &json!({"source":"p","scenario":id}),
                &v
            )
            .is_err());
        }
    }
}
