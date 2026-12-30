//! An offline upgrade can replace this process. Keep its event across the
//! restart, then resolve it against the supervisor's single result slot.
use super::*;
use crate::upgrade;
use std::fs::File;

pub(super) fn awaiting(row: &Value) -> bool {
    row["module"] == "upgrade" && row["state"] == "running" && row["supervisor"].is_object()
}

fn identity(meta: &std::fs::Metadata) -> Value {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        json!([meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()])
    }
    #[cfg(not(unix))]
    {
        json!([meta.modified().ok(), meta.len()])
    }
}

pub(crate) fn publish(
    log: &mut Option<Ticket>,
    request: &Value,
    send: impl FnOnce() -> Checked<()>,
) -> Checked<()> {
    let (key, _) = log.ok_or("Журнал операций недоступен")?;
    let mut q = EVENTS.lock().map_err(|_| "Журнал операций недоступен")?;
    // Commit the previous result before a new request can overwrite it.
    reconcile(&mut q);
    let index = q
        .iter()
        .position(|r| r["key"] == key && r["module"] == "upgrade")
        .ok_or("В журнале нет операции обновления")?;
    let row = &mut q[index];
    let before = match std::fs::metadata(upgrade::result_path()) {
        Ok(meta) => identity(&meta),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(_) => return Err("Не удалось проверить результат предыдущего обновления"),
    };
    let component = request["component"].as_str().unwrap_or("mihomo");
    row["component"] = component.into();
    row["message"] = format!("{component} · Ожидается подтверждение запуска").into();
    row["supervisor"] = json!({"before":before,"digest":request["digest"],
        "rollback":request["rollback"],"request":request["restart"]});
    command::step("Передача обновления супервизору");
    command::attach(row);
    // Keep the lock until the request is visible. On failure dispatch still
    // owns the ticket and will record the submission error.
    if let Err(error) = native::save(LOG, &json!(&*q)).and_then(|_| send()) {
        q[index].as_object_mut().unwrap().remove("supervisor");
        return Err(error);
    }
    *log = None;
    Ok(())
}

fn outcome(row: &Value, stamp: &Value, result: &Value) -> (&'static str, &'static str) {
    let job = &row["supervisor"];
    let missing = ("interrupted", "Супервизор не подтвердил результат операции");
    if stamp.is_null() || job["before"] == *stamp || result["component"] != row["component"] {
        return missing;
    }
    if job["request"].is_string() {
        if result["request"] != job["request"] {
            return missing;
        }
        return match s(&result["result"]) {
            "restarted" => ("done", "Ядро перезапущено"),
            "failed" => ("error", "Не удалось перезапустить ядро"),
            _ => missing,
        };
    }
    if !job["digest"].is_string()
        || result["digest"] != job["digest"]
        || result["rollback"] != job["rollback"]
    {
        return missing;
    }
    match s(&result["result"]) {
        "ready" if job["rollback"] == true => ("done", "Прежняя сборка восстановлена и проверена"),
        "ready" => ("done", "Сборка запущена и проверена"),
        "recovered" => ("error", "Ошибка запуска, выполнен автоматический откат"),
        "restore_failed" => ("error", crate::storage::low::RESTORE),
        "rejected" => ("error", "Проверка сборки не пройдена"),
        _ => missing,
    }
}

pub(super) fn reconcile(q: &mut VecDeque<Value>) {
    let Some(row) = q.iter_mut().find(|row| awaiting(row)) else {
        return;
    };
    if resolve(row, upgrade::pending(), &upgrade::result_path()) {
        trim(q);
        persist(q);
    }
}

fn resolve(row: &mut Value, pending: bool, path: &Path) -> bool {
    // A replacement panel starts serving before the supervisor finishes
    // its readiness checks and removes the transaction and request files.
    if pending {
        return false;
    }
    let report = File::open(path).ok().and_then(|file| {
        let meta = file.metadata().ok()?;
        if meta.len() > 4096 {
            return None;
        }
        let data = serde_json::from_reader::<_, Value>(file).ok()?;
        Some((identity(&meta), data))
    });
    let (stamp, result) = report.unwrap_or_default();
    let (state, message) = outcome(row, &stamp, &result);
    row["state"] = state.into();
    row["finished"]=now().into();
    row["message"] = format!("{} · {message}", s(&row["component"])).into();
    row.as_object_mut().unwrap().remove("supervisor");
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panel_restart_waits_for_supervisor_and_ignores_stale_success() {
        let dir =
            std::env::temp_dir().join(format!("uvpnc-supervised-{}-{}", std::process::id(), now()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("result");
        let body = json!({"component":"panel","rollback":false,"digest":"a","result":"ready"});
        std::fs::write(&path, body.to_string()).unwrap();
        let before = identity(&std::fs::metadata(&path).unwrap());
        let mut row = json!({"key":7,"module":"upgrade","state":"running","component":"panel",
            "supervisor":{"before":before,"digest":"a","rollback":false}});
        assert!(!resolve(&mut row, true, &path));
        assert!(awaiting(&row));
        let mut stale = row.clone();
        assert!(resolve(&mut stale, false, &path));
        assert_eq!(stale["state"], "interrupted");
        // On Linux the watchdog replaces the old result atomically.
        let replacement = dir.join("replacement");
        std::fs::write(&replacement, serde_json::to_string_pretty(&body).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert!(resolve(&mut row, false, &path));
        assert_eq!(row["key"], 7);
        assert_eq!(row["state"], "done");
        assert!(!awaiting(&row));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn only_a_new_matching_supervisor_result_can_complete_an_update() {
        let mut row = json!({"module":"upgrade","state":"running","component":"panel",
            "supervisor":{"before":2,"digest":"a","rollback":false}});
        assert!(awaiting(&row));
        let mut reply = json!({"component":"panel","digest":"a","rollback":false,"result":"ready"});
        assert_eq!(outcome(&row, &json!(2), &reply).0, "interrupted");
        assert_eq!(outcome(&row, &json!(3), &reply).0, "done");
        for (k, v) in [
            ("component", json!("mihomo")),
            ("digest", json!("b")),
            ("rollback", json!(true)),
            ("result", json!("restarted")),
        ] {
            let mut other = reply.clone();
            other[k] = v;
            assert_eq!(outcome(&row, &json!(3), &other).0, "interrupted");
        }
        for state in ["recovered", "rejected"] {
            reply["result"] = state.into();
            assert_eq!(outcome(&row, &json!(3), &reply).0, "error");
        }
        row["supervisor"]["rollback"] = true.into();
        reply["rollback"] = true.into();
        reply["result"] = "ready".into();
        assert_eq!(outcome(&row, &json!(3), &reply).0, "done");
        row["state"] = "done".into();
        assert!(!awaiting(&row));
    }
    #[test]
    fn restart_requires_a_matching_request_id() {
        let row = json!({"component":"mihomo","supervisor":{"request":"25"}});
        let mut reply = json!({"component":"mihomo","request":"24","result":"restarted"});
        assert_eq!(outcome(&row, &json!(1), &reply).0, "interrupted");
        reply["request"] = "25".into();
        assert_eq!(outcome(&row, &json!(1), &reply).0, "done");
        reply["result"] = "failed".into();
        assert_eq!(outcome(&row, &json!(1), &reply).0, "error");
    }
}
