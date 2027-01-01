//! Check the exact staged revision without asking the running controller to reload.
//! Only the authenticated HTTP handler supplies the peer. Neither the URL,
//! proxy endpoint nor a different client's address is a request parameter.
use super::{as_candidate, build, current_revision, plan_id, read, Checked, ACTIVE};
use crate::storage::MIB;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, sync::Mutex};

static PROBE: Mutex<()> = Mutex::new(());
const RAM: &str = "Недостаточно свободной ОЗУ для тестового Mihomo";
const START: &str = "Не удалось запустить изолированный Mihomo";
const FILE: &str = "Не удалось подготовить локальный набор правил для проверки";
const UNSUPPORTED: &str = "Для этого профиля нужна проверка после применения";
const HOST: &str = "speed.cloudflare.com";

pub(super) fn run(req: &Value, peer: Option<IpAddr>) -> Checked<Value> {
    let _only = PROBE
        .try_lock()
        .map_err(|_| "Проверка черновика уже выполняется")?;
    let probe = req["action"] == "setup_probe";
    let base = read(ACTIVE)?;
    let id = current_revision(&base, req)?;
    if req["action"] == "setup_connections" {
        return connections(req, base);
    }
    let plan = plan_id(&base, &id);
    let mut next = build(plan, &as_candidate(&base))?;
    let mut result = json!({"ok":true,"revision":base["view"]["revision"],
        "scenario":plan,"primary":next.view["preferred"],
        "rules":next.config["rules"].as_array().map(Vec::len),
        "sets":next.config["rule-providers"].as_object().map_or(0,|m|m.len())});
    if probe {
        let ip = match peer {
            Some(IpAddr::V4(ip)) => ip,
            Some(IpAddr::V6(ip)) => ip
                .to_ipv4_mapped()
                .ok_or("Для проверки нужен IPv4 устройства")?,
            None => return Err("Адрес устройства не определён"),
        };
        let policy = crate::network::run(
            &next.state["modules"]["network"],
            "lookup",
            &json!({"address":ip.to_string()}),
            &next.view,
        )?;
        let client = &policy["client"];
        result["peer"] = ip.to_string().into();
        result["policy"] = client["route"].as_str().unwrap_or("RULES").into();
        if let Some(key) = client["table"].as_str() {
            result["scenario"] = next.config["uvpnc-scenarios"][key].clone();
        }
        let start = Instant::now();
        crate::vpn::channels::snapshot_pools(&mut next.config, &next.state)?;
        result["path"] = probe_request(next.config, ip, client["table"].as_str())?;
        result["ms"] = json!(start.elapsed().as_millis());
        result["bytes"] = 1024.into();
    }
    current_revision(&read(ACTIVE)?, req)?;
    Ok(result)
}

// The test socket is local. Preserve rule order, logical nesting and rule IDs
// while giving its source the same membership in each network as the peer.
fn for_peer(rows: &mut Value, ip: Ipv4Addr) -> Checked<()> {
    for row in rows.as_array_mut().into_iter().flatten() {
        let text = row.as_str().ok_or(UNSUPPORTED)?;
        if text.contains("SRC-IP-SUFFIX,")
            || text.contains("SRC-GEOIP,")
            || text.contains(",src,")
            || text.ends_with(",src")
        {
            return Err(UNSUPPORTED);
        }
        if !text.contains("SRC-IP-CIDR,") {
            continue;
        }
        let mut tail = text;
        let mut rewritten = String::new();
        while let Some((before, rest)) = tail.split_once("SRC-IP-CIDR,") {
            let n = rest.find([',', ')']).ok_or(UNSUPPORTED)?;
            let yes = crate::network::source_contains(&rest[..n], ip.into());
            rewritten.push_str(before);
            rewritten.push_str(if yes {
                "SRC-IP-CIDR,127.0.0.1/32"
            } else {
                "SRC-IP-CIDR,192.0.2.1/32"
            });
            tail = &rest[n..];
        }
        rewritten.push_str(tail);
        *row = rewritten.into();
    }
    Ok(())
}

fn isolated(
    mut src: Value,
    peer: Ipv4Addr,
    table: Option<&str>,
    port: u16,
) -> Checked<Value> {
    // Allow-list data fields. Never inherit ingress ports, TUN, firewall,
    // UI, controller, cache or subscription updater settings.
    let mut cfg = json!({"mode":"rule","log-level":"silent","allow-lan":false,
        "geo-auto-update":false,"tun":{"enable":false},
        "profile":{"store-selected":false,"store-fake-ip":false},
        "listeners":[{"type":"socks","listen":"127.0.0.1","port":port,"udp":false,"name":"setup-check"}]});
    for k in [
        "dns",
        "hosts",
        "ipv6",
        "proxies",
        "proxy-groups",
        "proxy-providers",
        "rules",
        "sub-rules",
        "rule-providers",
        "unified-delay",
        "tcp-concurrent",
        "find-process-mode",
        "global-client-fingerprint",
    ] {
        if let Some(v) = src.get_mut(k) {
            cfg[k] = v.take();
        }
    }
    if let Some(name) = table {
        cfg["dns"] = src[crate::personal::DNS]
            .as_array()
            .into_iter()
            .flatten()
            .find(|r| r["name"] == name)
            .ok_or(UNSUPPORTED)?["dns"]
            .clone();
    }
    if let Some(d) = cfg["dns"].as_object_mut() {
        d.remove("listen");
    }
    if let Some(providers) = cfg["proxy-providers"].as_object_mut() {
        for provider in providers.values_mut() {
            if provider["type"] != "inline" {
                return Err("Проверка поддерживает только встроенные списки серверов");
            }
            provider["health-check"] = json!({"enable":false});
        }
    }
    // Native profiles expand into named groups. Their original loopback
    // placeholders must never reach live health listeners or sidecars.
    fn disable_local(rows: &mut Value) {
        for p in rows.as_array_mut().into_iter().flatten() {
            if p["server"]
                .as_str()
                .is_some_and(|s| s.starts_with("127.") || s == "localhost" || s == "::1")
                || p["system"] == true
                || p["system-interface"] == true
            {
                *p = json!({"name":p["name"],"type":"reject"});
            }
        }
    }
    disable_local(&mut cfg["proxies"]);
    if let Some(providers) = cfg["proxy-providers"].as_object_mut() {
        for provider in providers.values_mut() {
            disable_local(&mut provider["payload"]);
        }
    }
    if cfg["dns"].to_string().contains("://127.0.0.1:") {
        return Err("Проверка недоступна для локального ретранслятора DNS");
    }
    for g in cfg["proxy-groups"].as_array_mut().into_iter().flatten() {
        if let Some(map) = g.as_object_mut() {
            map.remove("url");
            map.remove("interval");
            map.insert("lazy".into(), true.into());
        }
    }
    for_peer(&mut cfg["rules"], peer)?;
    if let Some(tables) = cfg["sub-rules"].as_object_mut() {
        for rows in tables.values_mut() {
            for_peer(rows, peer)?;
        }
    }
    Ok(cfg)
}

struct Sandbox {
    dir: PathBuf,
    child: Option<Child>,
    token: String,
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn reserve() -> Checked<TcpListener> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| START)
}

fn stage_sets(cfg: &mut Value, home: &Path) -> Checked<()> {
    let Some(sets) = cfg["rule-providers"].as_object_mut() else {
        return Ok(());
    };
    let mut bytes = crate::storage::ram::shm()
        .ok_or(RAM)?
        .saturating_sub(4 * MIB)
        .min(24 * MIB);
    for (index, row) in sets.values_mut().enumerate() {
        if row["type"] == "inline" {
            continue;
        }
        if row["type"] != "file" {
            return Err(UNSUPPORTED);
        }
        let root = Path::new("/etc/mihomo");
        let path = root
            .join(row["path"].as_str().ok_or(FILE)?)
            .canonicalize()
            .map_err(|_| FILE)?;
        if !path.starts_with(root) {
            return Err(FILE);
        }
        let info = path.metadata().map_err(|_| FILE)?;
        if !info.is_file() || info.len() == 0 {
            return Err(FILE);
        }
        bytes = bytes.checked_sub(info.len()).ok_or(RAM)?;
        let name = format!("rules-{index}.dat");
        if fs::copy(path, home.join(&name)).map_err(|_| FILE)? != info.len() {
            return Err(FILE);
        }
        row["path"] = name.into();
    }
    Ok(())
}

fn sandbox() -> Checked<Sandbox> {
    let mem = fs::read_to_string("/proc/meminfo").map_err(|_| RAM)?;
    let available = crate::dashboard::bytes(&mem, "MemAvailable:").ok_or(RAM)?;
    if crate::storage::ram::headroom(available, &crate::panel::container_memory()) < 128 * MIB
        || crate::storage::ram::shm().unwrap_or(0) < 8 * MIB
    {
        return Err(RAM);
    }
    let mut random = [0u8; 24];
    use ring::rand::{SecureRandom, SystemRandom};
    SystemRandom::new().fill(&mut random).map_err(|_| START)?;
    let token: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let dir = Path::new("/dev/shm").join(format!("uvpnc-check-{}", &token[..12]));
    let builder = &mut fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).map_err(|_| RAM)?;
    Ok(Sandbox { dir, child: None, token })
}

pub(crate) fn temporary_child(cmd: &mut Command) {
    #[cfg(not(target_os = "linux"))]
    let _ = cmd;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // Don't leave a temporary core running if the panel exits mid-probe.
        unsafe {
            cmd.pre_exec(|| {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
}

struct Controller {
    agent: ureq::Agent,
    addr: std::net::SocketAddr,
    key: String,
}
impl Controller {
    fn query(&self, path: &str) -> Checked<Value> {
        let mut response = self.agent
            .get(format!("http://{}{path}", self.addr))
            .header("Authorization", format!("Bearer {}", self.key))
            .call()
            .map_err(|error| super::core_request_error(path,error))?;
        serde_json::from_reader(response.body_mut().with_config().limit(256*1024).reader())
            .map_err(|_| START)
    }
}

fn launch(sandbox: &mut Sandbox, mut cfg: Value, socks: Option<TcpListener>) -> Checked<Controller> {
    let api = reserve()?;
    let addr = api.local_addr().map_err(|_| START)?;
    let port = socks.as_ref().map(|s| s.local_addr()).transpose().map_err(|_| START)?;
    cfg["external-controller"] = addr.to_string().into();
    cfg["secret"] = sandbox.token.clone().into();
    let file = sandbox.dir.join("check.json");
    let bytes = serde_json::to_vec(&cfg).map_err(|_| START)?;
    drop(cfg);
    if bytes.len() as u64 + 2*MIB > crate::storage::ram::shm().unwrap_or(0) { return Err(RAM); }
    fs::write(&file,bytes).map_err(|_| RAM)?;
    let mut cmd = Command::new("/mihomo");
    cmd.env_clear()
        .env("GOMAXPROCS", "1")
        .env("GOMEMLIMIT", "64MiB")
        .arg("-d")
        .arg(&sandbox.dir)
        .arg("-f")
        .arg(&file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    temporary_child(&mut cmd);
    drop((api,socks));
    sandbox.child = Some(cmd.spawn().map_err(|_| START)?);
    let mut controller = Controller {
        addr, key:sandbox.token.clone(),
        agent: ureq::Agent::config_builder().proxy(None).max_redirects(0)
            .timeout_global(Some(Duration::from_secs(2))).build().into(),
    };
    let deadline = Instant::now()+Duration::from_secs(9);
    loop {
        if Instant::now() >= deadline || sandbox.child.as_mut().ok_or(START)?
            .try_wait().map_err(|_| START)?.is_some() { return Err(START); }
        if controller.query("/version").is_ok() && port.is_none_or(|addr|
            std::net::TcpStream::connect(addr).is_ok()) { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    fs::remove_file(file).map_err(|_| RAM)?;
    if port.is_none() { controller.agent = super::agent(); }
    Ok(controller)
}

// A VPN-step check must work before the operator chooses a scenario, DNS
// or a main route. Never inherit ingress, groups, rules or live sidecars.
fn connection_config(proxies: Vec<Value>) -> Value {
    json!({"mode":"rule","log-level":"silent","allow-lan":false,
        "geo-auto-update":false,"tun":{"enable":false},"find-process-mode":"off",
        "profile":{"store-selected":false,"store-fake-ip":false},
        "unified-delay":true,"proxies":proxies,"rules":["MATCH,REJECT"]})
}

const INVALID: &str = "Выберите от 1 до 10 соединений для проверки";
fn connections(req: &Value, base: Value) -> Checked<Value> {
    let args = &req["args"];
    let installation = crate::bootstrap::quick_setup();
    if args["installation"].as_str() != installation.as_deref() {
        return Err("Обновите страницу быстрой настройки");
    }
    let targets = args["targets"].as_array().filter(|v|(1..=super::PROBE_LIMIT).contains(&v.len())).ok_or(INVALID)?;
    let mut temp = sandbox()?;
    let mut batch = {
        // The VPN catalogue is a complete module, even in a draft. Avoid
        // cloning the full active state and rule sets for a ten-node check.
        let modules = if base["staged"].is_object() && base["restore"]["finish_only"] != true {
            &base["staged"]
        } else {
            &base["modules"]
        };
        crate::vpn::draft_batch(&modules["vpn"], &base["view"], targets, &temp.dir)?
    };
    drop(base);
    let controller = if batch.proxies.is_empty() {
        None
    } else {
        Some(launch(&mut temp, connection_config(std::mem::take(&mut batch.proxies)), None)?)
    };
    let replies = std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for path in &batch.paths {
            let client = controller.as_ref();
            workers.push(std::thread::Builder::new().name("wizard-delay".into()).spawn_scoped(scope, move || {
                let path = path.as_ref().map_err(|e| *e)?;
                let api = client.ok_or(START)?;
                let _permit = super::PROBES.acquire();
                super::probe_delay_with(path, |url| api.query(url))
            }).map_err(|_| START)?);
        }
        Ok::<_, &'static str>(workers.into_iter().map(|job| match job.join().unwrap_or(Err(START)) {
            Ok(reply) => reply,
            Err(error) => json!({"ok":false,"message":error}),
        }).collect::<Vec<_>>())
    })?;
    current_revision(&read(ACTIVE)?, req)?;
    if installation != crate::bootstrap::quick_setup() {
        return Err("Обновите страницу быстрой настройки");
    }
    Ok(json!({"ok":true,"revision":req["revision"],"results":replies}))
}

fn probe_request(src: Value, peer: Ipv4Addr, table: Option<&str>) -> Checked<Value> {
    let mut temp = sandbox()?;
    let socks = reserve()?;
    let port = socks.local_addr().map_err(|_| START)?.port();
    let mut cfg = isolated(src, peer, table, port)?;
    stage_sets(&mut cfg, &temp.dir)?;
    let controller = launch(&mut temp,cfg,Some(socks))?;
    // The local API may be up before the resolver has finished starting.
    // Retry transport establishment once, never change the selected route.
    let attempt = || {
        crate::speed::setup_https(port, HOST, || {
            let active = controller.query("/connections")?;
            let row = active["connections"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| {
                    r["metadata"]["host"] == HOST && r["metadata"]["inboundName"] == "setup-check"
                })
                .ok_or("Не удалось подтвердить маршрут тестового запроса")?;
            Ok(json!({"chains":row["chains"],"rule":row["rule"]}))
        })
    };
    let result = attempt();
    if matches!(result, Err(crate::speed::SETUP_CONNECT)) {
        std::thread::sleep(Duration::from_millis(450));
        return attempt();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wizard_checks_reject_unbounded_requests_and_live_listeners() {
        for targets in [vec![],vec![json!({"name":"n"});super::super::PROBE_LIMIT+1]] {
            let req = json!({"args":{"targets":targets,"installation":crate::bootstrap::quick_setup()}});
            assert_eq!(connections(&req,json!({})),Err(INVALID));
        }
        let cfg = connection_config(vec![json!({"name":"TEST-0-0","type":"reject"})]);
        assert_eq!(cfg["rules"],json!(["MATCH,REJECT"]));
        assert_eq!(cfg["tun"]["enable"],false);
        for key in ["external-controller","port","listeners","dns","proxy-groups","proxy-providers"] {
            assert!(cfg[key].is_null());
        }
    }

    #[cfg(target_arch="aarch64")]
    #[test]
    #[ignore="explicit probe on an installed gateway, no settings written"]
    fn ax3_wizard_connections() {
        assert_eq!(std::env::var("UVPNC_LAB_CHECK").as_deref(),Ok("wizard-connections"));
        let mut state=read(ACTIVE).unwrap();
        let before=state["view"]["revision"].clone();
        let mut targets:Vec<_>=state["view"]["nodes"].as_array().unwrap().iter()
            .filter(|n| n["enabled"]==true && n["stale"]!=true)
            .take(4).map(|n|json!({"name":n["name"]})).collect();
        assert!(!targets.is_empty());
        let count=targets.len();
        targets.push(json!({"name":"missing-only-in-this-test"}));
        // Simulate an empty active catalogue and a wizard draft entirely
        // in memory, using the lab router's own enabled connections.
        state["staged"]=state["modules"].take();
        state["modules"]=json!({"vpn":{"nodes":[]}});
        let req=json!({"id":state["id"],"revision":before,"args":{
            "targets":targets,"installation":crate::bootstrap::quick_setup()}});
        let out=connections(&req,state).unwrap();
        let results=out["results"].as_array().unwrap();
        assert_eq!(results.len(),count+1);
        assert_eq!(results[count]["ok"],false);
        let ok=results.iter().filter(|r|r["delay_ms"].as_u64().is_some_and(|ms|ms>0)).count();
        println!("Wizard targets={count} available={ok} missing target rejected, revision unchanged");
        assert!(ok>0);
    }

    #[test]
    fn only_draft_rules_and_local_listeners() {
        let src = json!({"external-controller":"0.0.0.0:9090","secret":"old","tun":{"enable":true},
            "mixed-port":80,"tproxy-port":12,"listeners":[{"type":"redir"}],
            "dns":{"listen":":53"},"uvpnc-client-dns":[{"name":"mine","dns":{"listen":":55","ipv6":false}}],
            "rules":["SUB-RULE,(SRC-IP-CIDR,10.0.0.35/32),mine","SRC-IP-CIDR,10.0.0.0/24,DIRECT","MATCH,SELECTOR"],
            "sub-rules":{"mine":["AND,((SRC-IP-CIDR,10.0.0.1/32),(NETWORK,TCP)),REJECT","MATCH,TEST"]}});
        let cfg = isolated(
            src,
            Ipv4Addr::new(10, 0, 0, 35),
            Some("mine"),
            3456,
        )
        .unwrap();
        assert!(cfg["external-controller"].is_null() && cfg["secret"].is_null());
        assert_eq!(cfg["tun"]["enable"], false);
        assert!(cfg["mixed-port"].is_null() && cfg["tproxy-port"].is_null());
        assert_eq!(cfg["listeners"].as_array().unwrap().len(), 1);
        assert_eq!(cfg["listeners"][0]["listen"], "127.0.0.1");
        assert_eq!(cfg["dns"], json!({"ipv6":false}));
        assert_eq!(cfg["rules"][0], "SUB-RULE,(SRC-IP-CIDR,127.0.0.1/32),mine");
        assert_eq!(cfg["rules"][1], "SRC-IP-CIDR,127.0.0.1/32,DIRECT");
        assert_eq!(
            cfg["sub-rules"]["mine"][0],
            "AND,((SRC-IP-CIDR,192.0.2.1/32),(NETWORK,TCP)),REJECT"
        );
    }

    #[cfg(target_arch = "aarch64")]
    #[test]
    #[ignore = "requires a test router and its installed data"]
    fn ax3_draft_https() {
        let peer = std::env::var("UVPNC_SETUP_TEST_IP")
            .unwrap()
            .parse()
            .unwrap();
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let state = read(ACTIVE).unwrap();
        let req =
            json!({"action":"setup_probe","id":state["id"],"revision":state["view"]["revision"]});
        let out = run(&req, Some(peer)).unwrap();
        assert_eq!(out["bytes"], 1024);
        println!(
            "HTTPS bytes={} ms={} hops={} rule={}",
            out["bytes"],
            out["ms"],
            out["path"]["chains"].as_array().unwrap().len(),
            out["path"]["rule"]
        );
        // Only change a copy. Prove that the source-specific path wins
        // over MATCH without publishing this rule or bypassing the LAN.
        let IpAddr::V4(ip) = peer else {
            panic!("IPv4 peer required")
        };
        let mut trial = state.clone();
        let mut modules = as_candidate(&trial)["modules"].take();
        let row = json!({"id":"wizard-test","name":"test","address":ip.to_string(),
                       "route":"BYPASS","list":"","enabled":true});
        crate::network::edit(
            &mut modules["network"],
            "replace",
            &json!({"kind":"clients","rows":[row]}),
            &super::super::presented(&trial),
        )
        .unwrap();
        trial["staged"] = modules;
        let id = state["id"].as_str().unwrap();
        super::super::prepare_preview(&mut trial, id).unwrap();
        let mut next = build(plan_id(&trial, id), &as_candidate(&trial)).unwrap();
        crate::vpn::channels::snapshot_pools(&mut next.config, &next.state).unwrap();
        let path = probe_request(next.config, ip, None).unwrap();
        assert_eq!(path["rule"], "SrcIPCIDR");
        assert_eq!(path["chains"], json!(["DIRECT"]));
        println!("Staged client SrcIPCIDR: HTTPS 200 DIRECT, 1024 bytes");
        assert_eq!(state, read(ACTIVE).unwrap());
    }
}
