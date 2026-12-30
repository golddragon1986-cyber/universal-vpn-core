//! A backup contains policy, never a RouterOS command list. Repair the
//! destination's own installation, then let the ordinary transaction build
//! the new routing generation, including client and DHCP ownership checks.
use super::*;

const CONFLICT: &str = "В RouterOS остались конфликты. Откройте «Состояние ядра» и проверьте правила";
const PARTIAL: &str = "Настройки применены. Завершите восстановление RouterOS";

pub(super) fn summary(restore: &Value) -> Value {
    let section = &restore["routeros"];
    json!({
        "managed":section["managed"] == true,
        "finish_only":restore["finish_only"] == true,
        "incomplete":section["incomplete"] == true,
        "guard":section["guard"]["mode"],
        "dns":section["guard"]["dns"],
        "protected":section["guard"]["locks"].as_array().map_or(0, Vec::len)
    })
}

fn reconcile(mut audit: impl FnMut(Option<&str>) -> Checked<Value>) -> Checked<()> {
    let mut report = audit(None)?;
    if report["recovery"] == true {
        return Err(CONFLICT);
    }
    if report["can_restore"] == true {
        let token = report["token"].as_str().ok_or(CONFLICT)?;
        report = audit(Some(token))?;
    }
    if report["recovery"] == true || !report["changes"].as_array().is_some_and(Vec::is_empty) {
        return Err(CONFLICT);
    }
    Ok(())
}

fn rules(state: &Value) -> Checked<()> {
    crate::system::command::step("Сверка и восстановление правил RouterOS");
    reconcile(|token| {
        let mut report = crate::router::audit(state, token)?;
        // A newly installed rule can temporarily be invalid while RouterOS
        // activates it. Only repeat the read. Do not replay a repair.
        for delay in [250, 500, 1000, 1500] {
            if !report["changes"].as_array().is_some_and(|rows|
                rows.iter().any(|r| r["problem"] == "inactive")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(delay));
            report = crate::router::audit(state, None)?;
        }
        Ok(report)
    })
}

fn mark_final(state: &mut Value, section: &Value) {
    // Publish the remaining work with the same generation. Reapplying this
    // checkpoint cannot replay a DHCP edit, VPN import or core reload.
    state["restore"] = json!({"id":state["id"],"routeros":section,"finish_only":true});
    state["staged"] = json!({});
}

pub(super) fn apply(old: &Value, id: &str, allow_capture: bool) -> Checked<()> {
    if crate::router::recovery::pending() || crate::veth::moving()
        || crate::upgrade::pending() || crate::router::image_update::busy()
    {
        return Err("Дождитесь завершения активных задач");
    }
    let section = &old["restore"]["routeros"];
    crate::router::backup::preflight(section)?;
    if old["restore"]["finish_only"] != true {
        let mut next = build(plan_id(old, id), &as_candidate(old))?;
        // Never repair from imported row IDs. Derive the baseline using
        // the currently committed target, before replacing its generation.
        rules(old)?;
        mark_final(&mut next.state, section);
        commit_confirmed(next, old, allow_capture)?;
    }
    // Outside commit: the new ACTIVE file is already authoritative.
    // On any failure leave the checkpoint visible and retryable.
    let applied = read(ACTIVE)?;
    if applied["restore"]["finish_only"] != true || applied["restore"]["routeros"] != *section {
        return Err(PARTIAL);
    }
    crate::system::command::step("Проверка локальных сетей целевого роутера");
    crate::router::restore_lan(&applied, persist)?;
    let mut current = read(ACTIVE)?;
    rules(&current)?;
    crate::system::command::step("Восстановление аварийного режима RouterOS");
    crate::router::backup::apply(section)?;
    rules(&current)?;
    clear_draft(&mut current);
    current["view"]["revision"] = next_revision(&current["view"]);
    persist(&current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fresh_preview_repairs_the_destination() {
        let mut seen = Vec::new();
        reconcile(|token| {
            seen.push(token.map(str::to_owned));
            Ok(if token.is_none() {
                json!({"changes":[{"problem":"missing"}],"can_restore":true,"token":"fresh"})
            } else { json!({"changes":[]}) })
        }).unwrap();
        assert_eq!(seen, vec![None, Some("fresh".into())]);
        for bad in [json!({"recovery":true,"changes":[]}), json!({"changes":[{"problem":"conflict"}]}), json!({})] {
            assert!(reconcile(|token| {assert!(token.is_none()); Ok(bad.clone())}).is_err());
        }
    }

    #[test]
    fn retry_keeps_committed_modules_and_only_exposes_policy_summary() {
        let section = json!({"version":1,"managed":true,"guard":{"mode":"individual",
            "dns":"router","locks":["192.168.53.20"]}});
        let mut state = json!({"id":"active","modules":{"vpn":{"key":"private"}},
            "overrides":{"active":{"mode":"fake-ip"}},"view":{"revision":72}});
        let original = state.clone();
        mark_final(&mut state, &section);
        assert!(ensure_clean(&state).is_err());
        let next = as_candidate(&state);
        assert_eq!(next["modules"],original["modules"]);
        assert_eq!(next["overrides"],original["overrides"]);
        assert!(next["restore"].is_null());
        let display = summary(&state["restore"]);
        assert_eq!(display["protected"],1);
        assert!(!display.to_string().contains("192.168."));
        assert!(!display.to_string().contains("private"));
        clear_draft(&mut state);
        assert!(ensure_clean(&state).is_ok());
    }
}

// Only for a throwaway RouterOS VM. The host runner can remove the guard
// and one baseline rule between the archive and restore phases.
#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
#[test]
#[ignore = "isolated backup CHR only"]
fn clean_chr() -> Checked<()> {
    assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(), Ok("clean-restore"));
    let _ = rustls::crypto::ring::default_provider().install_default();
    crate::router::assert_backup_lab()?;
    const FILE: &str = "/dev/shm/uvpnc-transfer-fixture.json";
    let mut target=read(ACTIVE)?;
    assert_eq!(target["id"], "0000000000000000");
    let phase=std::env::var("UVPNC_RESTORE_PHASE").unwrap();
    if phase=="reset" {
        assert_eq!(target["modules"]["network"]["clients"][0]["address"], "192.168.53.11");
        clear_draft(&mut target);
        let mut clean = target.clone();
        clean["modules"] = json!({});
        commit(build("0000000000000000", &clean)?, &target)?;
        return Ok(());
    }
    if phase=="export" {
        ensure_clean(&target)?;
        let mut source=target.clone();
        source["modules"]["network"]["clients"]=json!([{
            "name":"Test","id":"test","address":"192.168.53.11","enabled":true,"route":"DIRECT"
        }]);
        let archive=crate::system::portable_roundtrip(&source)?;
        assert_eq!(archive["routeros"]["managed"], true);
        assert!(archive["routeros"]["guard"].is_object(), "expected installed monitor");
        save(FILE,&archive)?;
        println!("Portable payload verified, guard mode {}",archive["routeros"]["guard"]["mode"]);
        return Ok(());
    }
    assert!(matches!(phase.as_str(),"apply"|"retry"));
    let mut restored=read(FILE)?;
    if phase=="apply" {
        ensure_clean(&target)?;
        target["staged"]=restored["modules"].take();
        target["restore"]=restored.clone();
        prepare_preview(&mut target,"0000000000000000")?;
        println!("Clean target accepted preview");
        persist(&target)?;
    }
    let req=json!({"id":target["id"],"revision":target["view"]["revision"],"allow_capture":true});
    modify("/api/native/apply",req)?;
    let saved=read(ACTIVE)?;
    ensure_clean(&saved)?;
    assert!(saved["restore"].is_null());
    assert_eq!(saved["modules"]["network"]["clients"][0]["address"],"192.168.53.11");
    let report=crate::router::audit(&saved,None)?;
    assert_eq!(report["changes"],json!([]));
    let now=crate::router::backup::export(&saved)?;
    assert_eq!(now,restored["routeros"]);
    println!("Verified restored client, Netwatch and {} RouterOS records",report["checked"]);
    Ok(())
}
