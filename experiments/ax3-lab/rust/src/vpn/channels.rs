//! Independently selectable subscription transports inside the running core.
use super::*;

pub(super) fn toggle(db: &mut Value, args: &Value, view: &Value) -> Checked<()> {
    let key = s(&args["name"]);
    let enable = args["enabled"]
        .as_bool()
        .ok_or("Укажите состояние канала")?;
    let row = list(&view["nodes"])
        .iter()
        .find(|row| row["name"] == key && row["profile"] == true)
        .ok_or(NOT_FOUND)?;
    let detach = !enable && args["detach"] == true;
    if !enable && row["assigned"] == true {
        return Err(
            "Профиль используется персональным сценарием. Сначала измените назначения клиентов",
        );
    }
    if row["active_profile"] == true && !detach {
        return Err("Канал используется текущим сценарием");
    }
    if enable && row["stale"] == true {
        return Err("Профиль отсутствует в обновлённой подписке");
    }
    if !enable && !detach && view["preferred"] == format!("CHANNEL-{key}") {
        return Err("Сначала выберите другой основной маршрут");
    }
    set_independent(db, key, enable)
}

pub(crate) fn set_independent(db: &mut Value, key: &str, enable: bool) -> Checked<()> {
    let n = db["nodes"]
        .as_array_mut()
        .ok_or(DB_ERROR)?
        .iter_mut()
        .find(|n| profile(n) && node_name(n) == key)
        .ok_or(NOT_FOUND)?;
    if enable {
        n["independent"] = true.into();
    } else {
        n.as_object_mut().ok_or(DB_ERROR)?.remove("independent");
    }
    Ok(())
}

pub(crate) fn enabled(data: &Value, channel: &Value) -> bool {
    let Some(name) = channel.as_str().and_then(|v| v.strip_prefix("CHANNEL-")) else {
        return false;
    };
    list(&data["nodes"])
        .iter()
        .any(|n| profile(n) && node_name(n) == name && n["independent"] == true)
}

fn pool_file(id: &str, home: &str) -> Checked<String> {
    let Some(leaf) = home.strip_prefix(&format!("/etc/mihomo/profile-runtime/{id}/")) else {
        return Err(DB_ERROR);
    };
    if [id, leaf]
        .iter()
        .any(|v| v.len() != 16 || !v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(DB_ERROR);
    }
    Ok(format!("{home}/pool.json"))
}

pub(crate) fn configure(data: &Value, core: &mut Value, state: &mut Value) -> Checked<()> {
    for n in list(&data["nodes"])
        .iter()
        .filter(|n| n["independent"] == true && profile(n))
    {
        let name = node_name(n);
        if state["profile"] == name {
            continue;
        }
        let id = profiles::digest(name);
        let mut image = profiles::channel_image(n)?;
        profiles::overridden(&mut image, n)?;
        let home = s(&image["home"]).to_owned();
        let file = pool_file(&id, &home)?;
        if image["id"] != id
            || image["profile"] != name
            || image["config"]["managed_pool_file"] != file
        {
            return Err(DB_ERROR);
        }
        let mut model = image["model"].take();
        let mut transport = image["config"].take();
        crate::native::apply_policy_edits(&state["edits"], &id, &mut model)?;
        let auto = &state["modules"]["automation"];
        if !crate::automation::configure_strategy(auto, &id, &mut model, &mut transport)? {
            crate::automation::configure_pool(auto, &id, &mut model)?;
            transport["pool"] = if std::path::Path::new(&file).exists() {
                crate::native::read(&file)?
            } else {
                profiles::initial(&model)?
            };
        }
        crate::merge::add_channel(core, name, &transport)
            .map_err(|_| "Не удалось подключить дополнительный канал профиля")?;
        state["channel_pools"][&id] = json!({"id":id,"profile":name,"home":home,"model":model,
            "generation":state["generation"],"managed":transport.get("pool").is_some()});
    }
    Ok(())
}

// Give an isolated check a private snapshot of the same pool the
// transaction will seed. Never ask the temporary core to open live files.
pub(crate) fn snapshot_pools(core: &mut Value, state: &Value) -> Checked<()> {
    for provider in core["proxy-providers"]
        .as_object_mut()
        .into_iter()
        .flatten()
        .map(|(_, v)| v)
    {
        if provider["type"] != "file" {
            continue;
        }
        let path = provider["path"].as_str().ok_or(DB_ERROR)?;
        let info = std::iter::once(state)
            .chain(
                state["channel_pools"]
                    .as_object()
                    .into_iter()
                    .flatten()
                    .map(|(_, v)| v),
            )
            .find(|row| {
                row["home"].as_str().is_some_and(|home| {
                    let Some(tail) = home.strip_prefix("/etc/mihomo/profile-runtime/") else {
                        return false;
                    };
                    let Some((id, _)) = tail.split_once('/') else {
                        return false;
                    };
                    pool_file(id, home).is_ok_and(|file| file == path)
                })
            })
            .ok_or(DB_ERROR)?;
        let mut pool = if std::path::Path::new(path).exists() {
            crate::native::read(path)?
        } else {
            profiles::initial(&info["model"])?
        };
        if !pool["proxies"].is_array() {
            return Err(DB_ERROR);
        }
        *provider = json!({"type":"inline","payload":pool["proxies"].take()});
    }
    Ok(())
}

// The draft and inspection paths only compile in memory. Publish missing
// file providers for this generation immediately before the first reload.
pub(crate) fn seed(state: &Value) -> Checked<()> {
    for (id, info) in state["channel_pools"].as_object().into_iter().flatten() {
        if info["managed"] != true {
            continue;
        }
        let home = s(&info["home"]);
        let file = pool_file(id, home)?;
        if !std::path::Path::new(&file).exists() {
            let pool = profiles::initial(&info["model"])?;
            fs::create_dir_all(home).map_err(|_| "Не удалось создать каталог пула")?;
            crate::native::save(&file, &pool)?;
        }
    }
    Ok(())
}
