//! First launch without Python, exported snapshots or a pre-existing volume.
//! The catalog is the commit marker. Do not repair or replace user data.
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

pub const BASE: &str = "0000000000000000";
const ROOT: &str = "/etc/mihomo/native";
const INIT: &str = "Не удалось создать начальный каталог панели";
const PARTIAL:&str="В каталоге native есть данные без catalog.json. Проверьте содержимое или восстановите резервную копию.";
type Checked<T> = Result<T, &'static str>;

pub(crate) fn baseline() -> Value {
    baseline_for(crate::veth::current())
}

fn baseline_for(veth: &crate::veth::Network) -> Value {
    // Policy routing for packets arriving via Ethernet is installed by
    // native::route. The panel and core must keep the original default route.
    let main = json!({
        "panel_runtime":true,"managed":{"proxies":[]},
        "mode":"rule","log-level":"warning","ipv6":false,"allow-lan":false,
        "unified-delay":true,"find-process-mode":"off","geo-auto-update":false,
        "external-controller":"127.0.0.1:9090","profile":{"store-selected":false,"store-fake-ip":false},
        "tun":{"enable":true,"stack":"system","auto-route":false,"auto-redirect":false,
            "auto-detect-interface":true,"inet4-address":["198.19.0.1/30"]},
        "dns":{"enable":true,"ipv6":false,"listen":"0.0.0.0:53","enhanced-mode":"redir-host",
            "fake-ip-range":"198.18.0.0/16","fake-ip-filter-mode":"rule",
            "fake-ip-filter":["DOMAIN-SUFFIX,lan,real-ip","DOMAIN-SUFFIX,local,real-ip","MATCH,fake-ip"],
            "default-nameserver":["1.1.1.1","8.8.8.8"],"proxy-server-nameserver":["1.1.1.1","8.8.8.8"],
            "nameserver":["https://1.1.1.1/dns-query","https://8.8.8.8/dns-query"],"nameserver-policy":{}},
        "proxies":[],"listeners":[],"proxy-providers":{},"rule-providers":{},
        "proxy-groups":[
            {"name":"SELECTOR","type":"select","proxies":["DIRECT","LOADBALANCE","TRANSIT","REJECT"]},
            {"name":"TRANSIT","type":"select","proxies":["DIRECT"]},
            {"name":"LOADBALANCE","type":"load-balance","strategy":"round-robin","url":"https://www.gstatic.com/generate_204",
                "interval":120,"timeout":5000,"lazy":true,"expected-status":204,"proxies":["REJECT"]}
        ],
        "rules":[
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",format!("IP-CIDR,{},DIRECT,no-resolve", veth.network),
            "OR,((IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,172.16.0.0/12,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve)),TRANSIT",
            "MATCH,SELECTOR"]
    });
    json!({"id":BASE,"profile":"","channel":"DIRECT","model":{},"local_zones":[],
        "service_veth":{"cidr":veth.cidr,"gateway":veth.gateway},
        "config":{},"main":main,"home":""})
}

// Snapshots on the volume are immutable inputs to the applied view and draft.
// Always resolve their original bindings, including after several address changes.
pub(crate) fn snapshot(id: &str) -> Checked<Value> {
    if id.len() != 16 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Неверный идентификатор");
    }
    let path = format!("{ROOT}/{id}.json");
    if id == BASE && !std::path::Path::new(&path).try_exists().map_err(|_| INIT)? {
        return Ok(baseline());
    }
    let mut image = crate::native::read(&path)?;
    rebind(&mut image, crate::veth::current())?;
    Ok(image)
}

fn rebind(image: &mut Value, net: &crate::veth::Network) -> Checked<()> {
    let binding = &image["service_veth"];
    let original;
    let src = if binding.is_null() {
        // All unmarked images predate editable veth settings.
        crate::veth::default_network()
    } else {
        original = crate::veth::Network::parse(
            binding["cidr"].as_str().unwrap_or_default(),
            binding["gateway"].as_str().unwrap_or_default(),
        )?;
        &original
    };
    if src.cidr == net.cidr && src.gateway == net.gateway {
        return Ok(());
    }
    // Restrict changes to the leading system guards. Even an identical
    // destination later in the provider's rules must keep its literal meaning.
    if let Some(rules) = image.pointer_mut("/main/rules").and_then(Value::as_array_mut) {
        for rule in rules {
            let Some(text) = rule.as_str() else { break };
            let raw = text.strip_suffix(",no-resolve").unwrap_or(text);
            let Some(cidr) = raw.strip_prefix("IP-CIDR,").and_then(|v| v.strip_suffix(",DIRECT")) else {
                break;
            };
            if matches!(cidr, "127.0.0.0/8" | "127.0.0.1/32") {
                continue;
            }
            let replacement = if cidr == src.network {
                net.network.clone()
            } else if cidr.strip_suffix("/32") == Some(src.ip.as_str()) {
                format!("{}/32", net.ip)
            } else if cidr.strip_suffix("/32") == Some(src.gateway.as_str()) {
                format!("{}/32", net.gateway)
            } else {
                break;
            };
            *rule = text.replacen(cidr, &replacement, 1).into();
        }
    }
    if src.gateway != net.gateway {
        let zones = image["local_zones"].clone();
        if let Some(policy) = image.pointer_mut("/main/dns/nameserver-policy").and_then(Value::as_object_mut) {
            for key in zones.as_array().into_iter().flatten().filter_map(Value::as_str) {
                let Some(target) = policy.get_mut(key) else { continue };
                let rows = match target {
                    Value::Array(values) => values.as_mut_slice(),
                    v => std::slice::from_mut(v),
                };
                for item in rows {
                    if let Value::String(server) = item {
                        if src.is_router_dns(server.split('#').next().unwrap_or_default()) {
                            *server = server.replacen(&src.gateway, &net.gateway, 1);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn initial_files() -> [(&'static str, Value); 3] {
    [
        (
            "vpn-source.json",
            json!({"nodes":[],"subscriptions":{},"balance_overrides":{}}),
        ),
        ("0000000000000000.json", baseline()),
        (
            "catalog.json",
            json!({"default":BASE,"nodes":[],"subs":[],"scenarios":[
                {"id":BASE,"name":"Настроить позже","profile":"","subscription":""}
            ]}),
        ),
    ]
}

// Created only while bootstrapping a new data volume, before catalog.json
// commits it. A missing marker on an existing installation always means done.
const SETUP: &str = ".quick-setup-pending";
const WRITE_SETUP: &str = "Не удалось сохранить состояние быстрой настройки";
const STALE_SETUP: &str = "Состояние быстрой настройки изменилось. Обновите страницу";

pub(crate) fn pending_at(root:&Path)->Option<String>{
    let path=root.join(SETUP);
    let meta=fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.len()>256 {return None}
    let data:Value=serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if data["version"]!=crate::native::PANEL_VERSION {return None}
    let id=data["installation"].as_str()?;
    (!id.is_empty() && id.len()<=40 && id.bytes().all(|b|b.is_ascii_digit())).then(||id.to_owned())
}

pub(crate) fn quick_setup()->Option<String>{
    pending_at(Path::new(ROOT))
}

fn dismiss_at(root:&Path,id:&str)->Checked<()>{
    if pending_at(root).as_deref()!=Some(id){return Err(STALE_SETUP)}
    fs::remove_file(root.join(SETUP)).map_err(|_|WRITE_SETUP)?;
    #[cfg(unix)]
    fs::File::open(root).and_then(|f| f.sync_all()).map_err(|_|WRITE_SETUP)?;
    Ok(())
}

pub(crate) fn dismiss_setup(id:&str)->Checked<()>{
    dismiss_at(Path::new(ROOT),id)
}

fn initialize(root: &Path) -> Checked<()> {
    if root.try_exists().map_err(|_| INIT)? {
        if !fs::symlink_metadata(root).map_err(|_| INIT)?.is_dir() {
            return Err(INIT);
        }
        if root.join("catalog.json").try_exists().map_err(|_| INIT)? {
            return Ok(());
        }
        if fs::read_dir(root).map_err(|_| INIT)?.next().is_some() {
            return Err(PARTIAL);
        }
    } else {
        fs::create_dir_all(root).map_err(|_| INIT)?;
    }
    let mut created = Vec::new();
    let result = (|| -> Checked<()> {
        let installation=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_err(|_|INIT)?.as_nanos().to_string();
        let mut files=Vec::from(initial_files());
        files.insert(files.len()-1,(SETUP,json!({"version":crate::native::PANEL_VERSION,"installation":installation})));
        for (name, data) in files {
            let path = root.join(name);
            let mut opts = OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            // create_new is atomic and refuses an existing file or symlink,
            // including one created after checking the empty directory.
            let mut file = opts
                .create_new(true)
                .write(true)
                .open(&path)
                .map_err(|_| INIT)?;
            created.push(path);
            let bytes = serde_json::to_vec(&data).map_err(|_| INIT)?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| INIT)?;
        }
        #[cfg(unix)]
        {
            let _ = fs::File::open(root).and_then(|f| f.sync_all());
        }
        Ok(())
    })();
    if result.is_err() {
        for file in created.iter().rev() {
            let _ = fs::remove_file(file);
        }
    }
    result
}
pub fn ensure() -> Checked<()> {
    initialize(Path::new(ROOT))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_moves_only_managed_network_and_zone_bindings() {
        let initial = crate::veth::Network::parse("10.200.12.78/27", "10.200.12.65").unwrap();
        let next = crate::veth::Network::parse("192.168.218.5/29", "192.168.218.6").unwrap();
        let mut template = baseline_for(&initial);
        assert_eq!(template["main"]["rules"][1], "IP-CIDR,10.200.12.64/27,DIRECT,no-resolve");
        template["main"]["rules"] = json!([
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve",
            "IP-CIDR,10.200.12.64/27,DIRECT,no-resolve",
            "IP-CIDR,10.200.12.65/32,DIRECT",
            "IP-CIDR,10.200.12.78/32,DIRECT,no-resolve",
            "DOMAIN,provider.example,DIRECT",
            "IP-CIDR,10.200.12.64/27,DIRECT,no-resolve",
            "IP-CIDR,10.200.12.78/32,REJECT",
            "MATCH,SELECTOR"
        ]);
        template["local_zones"] = json!(["router.lan", "+.office.lan", "special.lan"]);
        template["main"]["dns"]["nameserver-policy"] = json!({
            "router.lan":"10.200.12.65",
            "+.office.lan":["tcp://10.200.12.65:53#DIRECT","udp://10.200.12.65:53"],
            "special.lan":["udp://10.200.12.65:5353"],
            "provider.example":["udp://10.200.12.65:53"]
        });
        let mut rendered = template.clone();
        rebind(&mut rendered, &next).unwrap();
        let rows = rendered["main"]["rules"].as_array().unwrap();
        assert_eq!(rows[1], "IP-CIDR,192.168.218.0/29,DIRECT,no-resolve");
        assert_eq!(rows[2], "IP-CIDR,192.168.218.6/32,DIRECT");
        assert_eq!(rows[3], "IP-CIDR,192.168.218.5/32,DIRECT,no-resolve");
        assert_eq!(rows[4..], template["main"]["rules"].as_array().unwrap()[4..]);
        let zones = &rendered["main"]["dns"]["nameserver-policy"];
        assert_eq!(zones["router.lan"], "192.168.218.6");
        assert_eq!(zones["+.office.lan"], json!(["tcp://192.168.218.6:53#DIRECT","udp://192.168.218.6:53"]));
        assert_eq!(zones["special.lan"], json!(["udp://10.200.12.65:5353"]));
        assert_eq!(zones["provider.example"], json!(["udp://10.200.12.65:53"]));

        // A later restart still reads the original template from the volume.
        rebind(&mut template, crate::veth::current()).unwrap();
        assert_eq!(template["main"]["rules"][1], baseline()["main"]["rules"][1]);
    }

    #[test]
    fn unmarked_templates_use_the_historical_service_subnet() {
        let mut image = baseline_for(crate::veth::default_network());
        image.as_object_mut().unwrap().remove("service_veth");
        let target = crate::veth::Network::parse("10.24.12.8/24", "10.24.12.1").unwrap();
        rebind(&mut image, &target).unwrap();
        assert_eq!(image["main"]["rules"][1], "IP-CIDR,10.24.12.0/24,DIRECT,no-resolve");
    }

    #[test]
    fn first_boot_does_not_replace_existing_files() {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("uvpnc-init-{}-{t}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("vpn-source.json");
        fs::write(&source, b"private").unwrap();
        assert_eq!(initialize(&dir), Err(PARTIAL));
        assert_eq!(fs::read(&source).unwrap(), b"private");
        assert!(!dir.join("catalog.json").exists());
        assert_eq!(pending_at(&dir),None);
        fs::remove_file(&source).unwrap();
        initialize(&dir).unwrap();
        for (key, value) in initial_files() {
            let data: Value = serde_json::from_slice(&fs::read(dir.join(key)).unwrap()).unwrap();
            assert_eq!(data, value);
        }
        let id=pending_at(&dir).unwrap();
        initialize(&dir).unwrap();
        assert_eq!(pending_at(&dir).as_deref(),Some(id.as_str()));
        assert_eq!(dismiss_at(&dir,"wrong"),Err(STALE_SETUP));
        assert!(dir.join(SETUP).is_file());
        dismiss_at(&dir,&id).unwrap();
        initialize(&dir).unwrap();
        assert_eq!(pending_at(&dir),None);
        fs::write(&source, b"custom").unwrap();
        initialize(&dir).unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"custom");
        assert_eq!(pending_at(&dir),None);
        fs::write(dir.join(SETUP),br#"{"version":"older","installation":"1"}"#).unwrap();
        initialize(&dir).unwrap();
        assert_eq!(pending_at(&dir),None);
        fs::remove_file(dir.join(SETUP)).unwrap();
        for (key, _) in initial_files() {
            fs::remove_file(dir.join(key)).unwrap()
        }
        fs::remove_dir(&dir).unwrap();
    }
    #[test]
    fn ordinary_node_from_blank_then_return_to_base() {
        let [(_, mut db), (_, base), (_, view)] = initial_files();
        let make = || crate::merge::merge(base["main"].clone(), json!({})).unwrap();
        let mut cfg = make();
        crate::vpn::apply(&db, &mut cfg, &mut view.clone()).unwrap();
        assert!(cfg["proxy-providers"].get("USER-MANAGED").is_none());
        let args = json!({"text":"trojan://pass@vpn.example.test:443#First","enabled":true});
        crate::vpn::edit(&mut db, "import", &args, &view).unwrap();
        let node = db["nodes"][0]["proxy"]["name"].clone();
        let channel = format!("CHANNEL-{}", node.as_str().unwrap());
        for _ in 0..2 {
            let mut cfg = make();
            crate::vpn::apply(&db, &mut cfg, &mut view.clone()).unwrap();
            assert_eq!(
                cfg["proxy-providers"]["USER-MANAGED"]["payload"][0]["name"],
                node
            );
            assert_eq!(cfg["proxy-groups"][2]["proxies"], json!([channel]));
            assert!(cfg["proxy-groups"][0]["proxies"]
                .as_array()
                .unwrap()
                .contains(&json!(channel)));
        }
        crate::vpn::edit(&mut db, "delete", &json!({"names":[node]}), &view).unwrap();
        crate::vpn::apply(&db, &mut cfg, &mut view.clone()).unwrap();
        assert!(cfg["proxy-providers"].get("USER-MANAGED").is_none());
        assert_eq!(cfg["proxy-groups"][2]["proxies"], json!(["REJECT"]));
    }
}
