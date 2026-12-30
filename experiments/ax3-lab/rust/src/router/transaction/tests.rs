use super::*;

#[derive(Default)]
pub(in crate::router) struct Memory {
    pub(in crate::router) value: RefCell<Value>,
    writes: Cell<usize>,
    fail_write: Cell<usize>,
    fail_clear: Cell<bool>,
}

impl Store for Memory {
    fn read(&self) -> Checked<Value> {
        Ok(self.value.borrow().clone())
    }
    fn write(&self, value: &Value) -> Checked<()> {
        self.writes.set(self.writes.get() + 1);
        if self.writes.get() == self.fail_write.get() {
            return Err("Диск заполнен");
        }
        self.value.replace(value.clone());
        Ok(())
    }
    fn clear(&self) -> Checked<()> {
        if self.fail_clear.get() {
            return Err("Невозможно закрыть журнал RouterOS");
        }
        self.value.replace(Value::Null);
        Ok(())
    }
}

#[derive(Default)]
struct Routes {
    entries: RefCell<Vec<Value>>,
    fail_after: Cell<Option<usize>>,
    denied: Cell<bool>,
    calls: RefCell<Vec<String>>,
    http: Cell<Option<u16>>,
}

impl Rest for Routes {
    fn status_code(&self) -> Option<u16> {
        self.http.get()
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        if select::is_print(path, method, body) { return select::mock_print(self,path,body); }
        self.http.set(None);
        let mut rows = self.entries.borrow_mut();
        match method {
            "GET" => Ok(json!(*rows)),
            "PUT" => {
                if self.fail_after.get() == Some(rows.len()) {
                    return Err("Истекло время ожидания RouterOS");
                }
                let mut row = body.clone();
                row[".id"] = format!("*AB{}", rows.len()).into();
                rows.push(row);
                Ok(Value::Null)
            }
            "DELETE" => {
                self.calls.borrow_mut().push(path.into());
                if self.denied.get() {
                    self.http.set(Some(403));
                    return Err("Проверьте права пользователя RouterOS");
                }
                rows.retain(|v| !path.ends_with(v[".id"].as_str().unwrap()));
                Ok(Value::Null)
            }
            _ => panic!("unexpected REST method"),
        }
    }
}
impl Rest for &Routes {
    fn status_code(&self) -> Option<u16> {
        self.http.get()
    }
    fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
        Routes::send(*self, path, method, body)
    }
}
fn routes(n: usize) -> Journal {
    Journal {
        from: 11,
        to: 12,
        started: 0,
        changes: (1..=n)
            .map(|i| Change::Route {
                network: format!("192.0.2.{i}/32"),
                before: None,
                after: Some(1),
            })
            .collect(),
    }
}

#[test]
fn original_failure_survives_reconnect_and_repeated_rollback() {
    let store = Memory::default();
    let api = Routes::default();
    api.fail_after.set(Some(2));
    api.denied.set(true);
    let err = apply(
        &api,
        routes(3),
        None,
        &json!({}),
        |_| panic!("must not publish"),
        &store,
    )
    .unwrap_err();
    assert_eq!(err, FAILED);
    let text = message(err);
    assert!(
        text.contains("шаг 3/3") && text.contains("PUT ip/route") && text.contains("Истекло время"),
        "{text}"
    );
    assert!(
        text.contains("шаг 2/3")
            && text.contains("DELETE ip/route, HTTP 403")
            && text.contains("шаг 1/3"),
        "{text}"
    );
    assert!(!text.contains("192.0.2.") && !text.contains("*AB"));
    assert_eq!(
        api.calls.borrow().as_slice(),
        ["ip/route/*AB1", "ip/route/*AB0"]
    );
    assert_eq!(message(err), text);
    let initial = store.value.borrow()["diagnostic"]["initial"].clone();
    let state = json!({"generation":11});
    let error = recover(
        &state,
        || Err::<Routes, _>("Нет сертификата RouterOS"),
        &store,
    )
    .unwrap_err();
    let second = message(error);
    assert!(
        second.contains("Повторный откат")
            && second.contains("Нет сертификата")
            && second.contains("Истекло время")
    );
    assert_eq!(initial, store.value.borrow()["diagnostic"]["initial"]);
    let msg = local_restore_failed(error, "Ошибка перезагрузки ядра");
    assert!(
        message(msg).contains("Истекло время") && message(msg).contains("Ошибка перезагрузки ядра")
    );
    let err = recover(&state, || Ok(&api), &store).unwrap_err();
    assert!(message(err).contains("HTTP 403") && message(err).contains("Истекло время"));
    api.denied.set(false);
    recover(&state, || Ok(&api), &store).unwrap();
    assert!(store.value.borrow().is_null() && api.entries.borrow().is_empty());
    assert_eq!(message(FAILED), FAILED);
}

#[test]
fn operator_reaching_target_before_write_is_not_part_of_the_undo() {
    for i in [0, 1] {
        let store = Memory::default();
        let api = Routes::default();
        let network = format!("192.0.2.{}/32", i + 1);
        let manual = json!({".id":"*C","dst-address":network,"routing-table":"main",
            "gateway":veth_ip(),"comment":ROUTE_TAG,"distance":"1"});
        api.entries.borrow_mut().push(manual.clone());
        let error = apply(&api, routes(2), None, &json!({}), |_| panic!(), &store).unwrap_err();
        assert!(message(error).contains("Маршрут изменился"));
        assert_eq!(*api.entries.borrow(), vec![manual]);
        assert_eq!(store.writes.get(), i);
        assert_eq!(api.calls.borrow().len(), i);
        assert!(store.value.borrow().is_null());
    }
}

#[test]
fn operator_edit_during_publish_blocks_undo_and_replay_until_resolved() {
    let api = Routes::default();
    let store = Memory::default();
    let error = apply(&api, routes(1), None, &json!({}), |_| {
        api.entries.borrow_mut()[0]["distance"] = "33".into();
        Err("Публикация отменена")
    }, &store).unwrap_err();
    assert_eq!(error, FAILED);
    let state = json!({"generation":11});
    assert_eq!(recover(&state, || Ok(&api), &store), Err(FAILED));
    assert_eq!(api.entries.borrow()[0]["distance"], "33");
    assert!(api.calls.borrow().is_empty());
    assert_eq!(store.read().unwrap()["started"], 1);
    assert!(message(FAILED).contains("Публикация отменена"));
    api.entries.borrow_mut()[0]["distance"] = "1".into();
    recover(&state, || Ok(&api), &store).unwrap();
    assert!(store.value.borrow().is_null() && api.entries.borrow().is_empty());
}

#[test]
fn publication_and_checkpoint_failures_are_distinct() {
    let store = Memory::default();
    let api = Routes::default();
    store.fail_write.set(2);
    let error = apply(&api, routes(2), None, &json!({}), |_| Ok(()), &store).unwrap_err();
    let text = message(error);
    assert!(
        text.contains("запись журнала")
            && text.contains("Диск заполнен")
            && text.contains("Откат RouterOS выполнен"),
        "{text}"
    );
    assert!(api.entries.borrow().is_empty() && store.value.borrow().is_null());
    store.fail_clear.set(true);
    let error = apply(
        &api,
        routes(1),
        None,
        &json!({}),
        |_| Err("Ошибка сохранения"),
        &store,
    )
    .unwrap_err();
    let text = message(error);
    assert!(
        text.contains("сохранение конфигурации")
            && text.contains("Ошибка сохранения")
            && text.contains("Невозможно закрыть журнал"),
        "{text}"
    );
    assert!(api.entries.borrow().is_empty());
}

#[test]
fn old_pending_file_still_rolls_back_without_fabricated_initial_error() {
    let store = Memory::default();
    let mut old = routes(1);
    old.started = 1;
    store.write(&json!(old)).unwrap();
    let before = store.read().unwrap();
    store.fail_write.set(2);
    let error = recover(
        &json!({"generation":11}),
        || Err::<Routes, _>("Нет сертификата RouterOS"),
        &store,
    )
    .unwrap_err();
    let text = message(error);
    assert!(
        text.contains(NO_ORIGIN)
            && text.contains("Нет сертификата")
            && text.contains("Диск заполнен")
    );
    assert_eq!(store.read().unwrap(), before);
    recover(
        &json!({"generation":12}),
        || -> Checked<Routes> { panic!("already committed") },
        &store,
    )
    .unwrap();
    assert!(store.read().unwrap().is_null());
}

#[test]
fn no_cross_request_or_cross_thread_error_leaks() {
    report(FAILED, "first worker".into());
    std::thread::spawn(|| assert_eq!(message(FAILED), FAILED))
        .join()
        .unwrap();
    assert_eq!(message("another error"), "another error");
    reset();
    assert_eq!(message(FAILED), FAILED);
    assert_eq!(request("arbitrary/secret", "custom", None), "REST RouterOS");
    assert_eq!(
        request("ip/firewall/address-list/*FF", "PATCH", Some(500)),
        "PATCH ip/firewall/address-list, HTTP 500"
    );
}
