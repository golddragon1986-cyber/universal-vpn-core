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
            "IP-CIDR,127.0.0.0/8,DIRECT,no-resolve","IP-CIDR,172.31.41.0/24,DIRECT,no-resolve",
            "OR,((IP-CIDR,10.0.0.0/8,no-resolve),(IP-CIDR,172.16.0.0/12,no-resolve),(IP-CIDR,192.168.0.0/16,no-resolve)),TRANSIT",
            "MATCH,SELECTOR"]
    });
    json!({"id":BASE,"profile":"","channel":"DIRECT","model":{},"local_zones":[],
        "config":{},"main":main,"home":""})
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
        for (name, data) in initial_files() {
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
        fs::remove_file(&source).unwrap();
        initialize(&dir).unwrap();
        for (key, value) in initial_files() {
            let data: Value = serde_json::from_slice(&fs::read(dir.join(key)).unwrap()).unwrap();
            assert_eq!(data, value);
        }
        fs::write(&source, b"custom").unwrap();
        initialize(&dir).unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"custom");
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
