//! One-time installation for upgraded routers. Only this compiled-in
//! monitor can be sent to RouterOS. Parameters are canonical IPv4 data.
use super::*;

const PRESENT: &str = "Контроль уже установлен или есть конфликт. Нажмите «Проверить режим»";
const UNKNOWN: &str = "RouterOS не подтвердил установку. Сначала нажмите «Проверить режим»";
const NOT_READY: &str = "Для установки контроля дождитесь готовности панели, ядра и DNS контейнера";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Install {
    confirm: bool,
    mode: String,
    locks: Vec<String>,
    dns: String,
}

fn prepare(args: &Value) -> Checked<(Install, String)> {
    let request: Install = serde_json::from_value(args.clone())
        .map_err(|_| "Проверьте параметры аварийного режима")?;
    if !request.confirm {
        return Err("Подтвердите установку контроля в RouterOS");
    }
    let protected = policy::protections(&request.mode, &request.locks)?;
    let address = policy::resolver(&request.dns)?;
    let locks = if request.mode == "individual" {
        protected.into_iter().collect::<Vec<_>>().join(",")
    } else {
        String::new()
    };
    let dns = if request.dns == "router" { "router".into() } else { address.to_string() };
    // REST has no test privilege. Run the initial DNS and readiness probes
    // locally. Retain all ownership checks, rollback and the Netwatch body.
    // The pinned installer already has a separate manual policy-edit branch.
    let source = crate::install_profile::script(INSTALLER);
    let (header, rest) = source.split_once(":if ($ugDNS=\"router\") do={").ok_or(INVALID)?;
    let (_, activate) = rest.split_once(":local ugFail ").ok_or(INVALID)?;
    let activate = activate.trim_end().strip_suffix('}').ok_or(INVALID)?;
    let header = header
        .replacen(":local ugMode \"open\"", &format!(":local ugMode \"{}\"", request.mode), 1)
        .replacen(":local ugLocks \"\"", &format!(":local ugLocks \"{locks}\""), 1)
        .replacen(":local ugDNS \"router\"", &format!(":local ugDNS \"{dns}\""), 1);
    let script = format!("{header}:local ugFail {activate}");
    Ok((request, script))
}

pub(crate) fn install(args: &Value) -> Checked<Value> {
    install_with(&Session::new()?, args, |address| {
        let health = crate::migrate083::health();
        if health["ready"] != true || health["trial"] != false {
            return Err(NOT_READY);
        }
        let listener = crate::network::run(&json!({}), "dns", &json!({
            "server":"listener", "domain":"example.org", "type":"A"
        }), &Value::Null)?;
        if listener["status"] != 0 || !listener["answers"].as_array().is_some_and(|a| !a.is_empty()) {
            return Err(NOT_READY);
        }
        crate::network::guard_dns_test(address)
    })
}

pub(in crate::router) fn install_with(
    api: &impl Rest,
    args: &Value,
    probe: impl FnOnce(Ipv4Addr) -> Checked<()>,
) -> Checked<Value> {
    let (request, source) = prepare(args)?;
    api.check_write()?;
    if inspect(api)?["state"] != "off" {
        return Err(PRESENT);
    }
    policy::prerequisites(api, &request.mode)?;
    policy::check_resolver(api, &request.dns)?;
    probe(policy::resolver(&request.dns)?)?;
    // The installer repeats the namespace and VETH checks on the router.
    // Never replay execute after a timeout, even if the response was lost.
    let reply = api.send("execute", "POST", &json!({"script":source, "as-string":""}));
    let mut status = inspect(api).map_err(|_| UNKNOWN)?;
    let expected = format!("UvpnC guard installed, mode={}", request.mode);
    let confirmed = reply.as_ref().is_ok_and(|v| s(v, "ret").trim() == expected);
    // Fresh dstnat rules can briefly be invalid before RouterOS activates
    // them. Wait for a coherent read, never retry the write. The UI can
    // continue polling while Netwatch collects its first scope snapshot.
    for delay in [250, 500, 1000, 1500] {
        if status["state"] != "check" || !status["dns"].as_str().unwrap_or("").is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(delay));
        status = inspect(api).map_err(|_| UNKNOWN)?;
    }
    if status["state"] == "off" || !confirmed && !status["token"].is_string() {
        return Err(UNKNOWN);
    }
    let wanted = policy::protections(&request.mode, &request.locks)?;
    if status["mode"] != request.mode || status["dns"] != request.dns
        || status["locks"] != json!(wanted)
    {
        return Err(UNKNOWN);
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_validated_settings_reach_the_bundled_installer() {
        let mut req = json!({"confirm":true,"mode":"individual","dns":"9.9.9.9",
            "locks":["192.168.88.10/32","10.0.0.64/26"]});
        let (_, script) = prepare(&req).unwrap();
        assert!(script.contains(":local ugMode \"individual\""));
        assert!(script.contains(":local ugDNS \"9.9.9.9\""));
        assert!(script.contains(":local ugLocks \"10.0.0.64/26,192.168.88.10\""));
        assert!(script.contains(monitor_body()));
        assert!(!script.contains(":resolve") && !script.contains("ugPre "));
        assert_eq!(script.matches("/tool netwatch add").count(), 1);
        assert!(script.contains("Guard rule namespace in use"));
        assert!(script.contains("UvpnC guard installation failed"));
        for (field, value) in [
            ("confirm", json!(false)), ("script", json!("extra")), ("token", json!("extra")),
            ("mode", json!("other")), ("dns", json!("1.1.1.1\";:put 1")),
            ("locks", json!(["192.168.0.1\";:put 1"])),
        ] {
            let mut bad = req.clone();
            bad[field] = value;
            assert!(prepare(&bad).is_err());
        }
        req["mode"] = "open".into();
        assert!(prepare(&req).is_err());
    }
}
