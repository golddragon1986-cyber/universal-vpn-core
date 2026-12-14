//! A manual subscription strategy delegates the whole provider group to
//! Mihomo. Leave the user's ranking task and the last pool file untouched.
use super::*;

const BAD: &str = "Проверьте стратегию балансировки профиля";
const PROVIDER: &str = "provider";

pub(super) fn allowed(strategy: &str) -> bool {
    matches!(
        strategy,
        "url-test" | "round-robin" | "consistent-hashing" | "sticky-sessions" | "fallback"
    )
}

pub(super) fn set_group_type(group: &mut Value, strategy: &str) {
    if matches!(strategy, "fallback" | "url-test") {
        group["type"] = strategy.into();
    } else {
        group["type"] = "load-balance".into();
        group["strategy"] = strategy.into();
    }
}

pub(super) fn validate(data: &Value) -> Checked<()> {
    let Some(saved) = data.get("profile_strategies") else {
        return Ok(());
    };
    let entries = saved.as_object().ok_or(BAD)?;
    if entries.len() > 1024
        || entries.iter().any(|(id, mode)| {
            !key(id) || matches!(id.as_str(), HEALTH | PROFILE) || !allowed(text(mode))
        })
    {
        return Err(BAD);
    }
    Ok(())
}

pub(super) fn available(meta: &Value) -> bool {
    !text(&meta["group"]).is_empty() && iter(&meta["tags"]).count() > 1
}

pub(super) fn edit(data: &mut Value, args: &Value, view: &Value) -> Checked<()> {
    let id = name(&args["scenario"])?;
    let meta = tasks::profile_meta(view, id)?;
    let mode = text(&args["strategy"]);
    if !iter(&view["scenarios"]).any(|r| {
        r["id"] == id
            && r["custom"] != true
            && r["builtin"] != true
            && !text(&r["profile"]).is_empty()
    }) {
        return Err("Выберите исходный профиль подписки");
    }
    if mode == PROVIDER {
        if let Some(map) = data
            .get_mut("profile_strategies")
            .and_then(Value::as_object_mut)
        {
            map.remove(id);
        }
    } else {
        if !allowed(mode) || !available(meta) {
            return Err(BAD);
        }
        data["profile_strategies"][id] = mode.into();
    }
    validate(data)
}

/// The provider model is read afresh for every candidate. A temporary drop
/// to a single server suspends the override without deleting the preference.
pub fn configure_strategy(
    data: &Value,
    source: &str,
    model: &mut Value,
    config: &mut Value,
) -> Checked<bool> {
    let Some(saved) = data["profile_strategies"].get(source) else {
        return Ok(false);
    };
    let mode = text(saved);
    if !allowed(mode) {
        return Err(BAD);
    }
    let policy = &model["policy"];
    let tags = &policy["candidate_tags"];
    if text(&policy["balancer_tag"]).is_empty() || iter(tags).count() < 2 {
        return Ok(false);
    }
    let mut members = Vec::new();
    for tag in iter(tags) {
        let proxy = name(&model["proxies"][text(tag)]["name"])?;
        if members.contains(&proxy) {
            return Err(BAD);
        }
        members.push(proxy);
    }
    let probe = &policy["probe"];
    let url = text(&probe["url"]);
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Проверьте адрес проверки провайдера");
    }
    let interval = probe["interval_seconds"]
        .as_f64()
        .unwrap_or(120.)
        .round()
        .clamp(10., 86400.) as u64;
    let timeout = (probe["timeout_seconds"].as_f64().unwrap_or(5.) * 1000.)
        .round()
        .clamp(1., 60000.) as u64;
    let mut group = json!({"name":"PROFILE-POOL","proxies":members,
        "url":url,"interval":interval,"timeout":timeout,"lazy":false,"empty-fallback":"REJECT"});
    set_group_type(&mut group, mode);
    if iter(&config["proxy-groups"]).count() != 1
        || config["proxy-groups"][0]["name"] != "PROFILE-POOL"
        || config["proxy-groups"][0]["use"] != json!(["profile-pool"])
        || !config["proxy-providers"]
            .as_object()
            .is_some_and(|p| p.len() == 1 && p.contains_key("profile-pool"))
    {
        return Err("Не удалось определить исходную группу профиля");
    }
    // Merge scopes these names exactly as it scopes explicit rule/DNS targets.
    // The file-backed group is only used in provider mode.
    let cfg = config.as_object_mut().ok_or(BAD)?;
    cfg.remove("proxy-providers");
    cfg.remove("managed_pool_file");
    cfg.remove("pool");
    cfg.insert("proxy-groups".into(), json!([group]));
    model["balance_strategy"] = mode.into();
    Ok(true)
}
