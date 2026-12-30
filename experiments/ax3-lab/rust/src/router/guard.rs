//! The watchdog is administered by RouterOS. Only the exact entry rules
//! precede our generated policy. They are never adopted or deleted by it.
use super::select::{FILTER, MANGLE, NAT, RAW};
use super::*;
const OWNER: &str = "uvpn-guard/v1";
const PROBE:&str="tool/netwatch?name=uvpn-guard&.proplist=name,comment,type,disabled,status,dns-server,src-address";
const SCOPE: &str = "uvpn-main-lan";
const LIVE: &str = "!uvpn-guard-ok";

pub(super) fn head(path: &str, r: &Value) -> bool {
    if r["src-address-list"] != SCOPE
        || r["in-interface-list"] != "LAN"
        || yes(&r["disabled"])
        || yes(&r["invalid"])
        || yes(&r["dynamic"])
    {
        return false;
    }
    let (comment, chain, action, jump, dst, out) = match path {
        FILTER => (
            "uvpn-guard/v1 wan",
            "forward",
            "jump",
            "uvpn-guard-wan",
            "",
            "WAN",
        ),
        NAT => (
            "uvpn-guard/v1 dns",
            "dstnat",
            "jump",
            "uvpn-guard-dns",
            LIVE,
            "",
        ),
        MANGLE => ("uvpn-guard/v1 route", "prerouting", "accept", "", LIVE, ""),
        RAW => (
            "uvpn-guard/v1 raw",
            "prerouting",
            "jump",
            "uvpn-guard-down",
            LIVE,
            "",
        ),
        _ => return false,
    };
    r["comment"] == comment
        && r["chain"] == chain
        && r["action"] == action
        && s(r, "jump-target") == jump
        && s(r, "dst-address-list") == dst
        && s(r, "out-interface-list") == out
        && r.as_object().is_some_and(|fields| {
            fields.iter().all(|(k, v)| {
                matches!(
                    k.as_str(),
                    ".id"
                        | "bytes"
                        | "packets"
                        | "dynamic"
                        | "disabled"
                        | "invalid"
                        | "comment"
                        | "chain"
                        | "action"
                        | "in-interface-list"
                        | "out-interface-list"
                        | "src-address-list"
                        | "dst-address-list"
                        | "jump-target"
                        | "log-prefix"
                        | "log"
                        | "last-logged"
                ) || v == ""
                    || v.is_null()
            })
        })
}

pub(crate) fn status() -> Checked<Value> {
    let api = Session::new()?;
    inspect(&api)
}
pub(crate) fn installed() -> Checked<bool> {
    let api = Session::new()?;
    Ok(
        !list(&api.get("ip/firewall/address-list?list=uvpn-guard-meta&.proplist=list")?)?
            .is_empty(),
    )
}

fn inspect(api: &impl Rest) -> Checked<Value> {
    let probes = api.get(PROBE)?;
    let probes = list(&probes)?;
    let entries = select::guard_addresses(api)?;
    let entries = list(&entries)?;
    let owned = |v: &Value| v["comment"] == OWNER && !yes(&v["disabled"]);
    let mut locks = Vec::new();
    let mut live = false;
    let mut damaged = false;
    let mut snapshot = false;
    let mut bound = 0;
    let mut full = false;
    let mut known = 0;
    for row in entries
        .iter()
        .filter(|v| s(v, "list").starts_with("uvpn-guard-"))
    {
        if row["list"] == "uvpn-guard-drive"
            && yes(&row["disabled"])
            && s(row, "comment").starts_with("uvpn-guard/v1 disk,")
        {
            bound += 1;
            continue;
        }
        if row["list"] == "uvpn-guard-meta"
            && yes(&row["disabled"])
            && row["address"] == "127.0.0.1"
            && s(row, "comment").starts_with("uvpn-guard/v1 scope ")
        {
            snapshot = !s(row, "comment").ends_with("initial");
            continue;
        }
        if !owned(row) {
            damaged = true;
            continue;
        }
        match s(row, "list") {
            "uvpn-guard-ok" if yes(&row["dynamic"]) && row["address"] == "0.0.0.0/0" => live = true,
            "uvpn-guard-lock" if !yes(&row["dynamic"]) => {
                let address = s(row, "address");
                if address == "0.0.0.0/0" || net_parts(address, true).is_ok() {
                    locks.push(address)
                } else {
                    damaged = true
                }
            }
            "uvpn-guard-full" if !yes(&row["dynamic"]) => full |= row["address"] == "0.0.0.0/0",
            "uvpn-guard-prefix" if !yes(&row["dynamic"]) => known += 1,
            "uvpn-guard-bypass" if !yes(&row["dynamic"]) => {}
            "uvpn-guard-proof" | "uvpn-guard-miss" if yes(&row["dynamic"]) => {}
            _ => damaged = true,
        }
    }
    let mut hooks = 0;
    for path in [MANGLE, NAT, FILTER, RAW] {
        let rows = select::guard_firewall(api, path)?;
        let rows = list(&rows)?;
        if rows
            .iter()
            .any(|r| s(r, "comment").starts_with("uvpn-guard/"))
        {
            let count = match path {
                FILTER => 7,
                NAT => 3,
                RAW => 13,
                _ => 0,
            };
            let children = rows
                .iter()
                .filter(|r| owned(r) && s(r, "chain").starts_with("uvpn-guard-"))
                .count();
            if children == count
                && rows
                    .iter()
                    .find(|r| !yes(&r["dynamic"]))
                    .is_some_and(|r| head(path, r))
            {
                hooks += 1
            } else {
                damaged = true
            }
        }
    }
    if hooks == 0 && probes.is_empty() && locks.is_empty() && !live && !damaged {
        return Ok(json!({"ok":true,"state":"off"}));
    }
    let healthy_probe = probes.len() == 1
        && owned(&probes[0])
        && probes[0]["type"] == "dns"
        && probes[0]["dns-server"] == veth_ip()
        && probes[0]["src-address"] == crate::veth::current().gateway;
    let mode = if locks.is_empty() {
        "open"
    } else if locks.contains(&"0.0.0.0/0") {
        "closed"
    } else {
        "individual"
    };
    let state = if damaged || hooks != 4 || !healthy_probe || !snapshot {
        "check"
    } else if live {
        "normal"
    } else {
        "emergency"
    };
    Ok(
        json!({"ok":true,"state":state,"mode":mode,"locks":locks,"volumes":bound,"full":full,"prefixes":known,
        "dns_up":healthy_probe && probes[0]["status"]=="up"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake(Value);
    impl Rest for Fake {
        fn send(&self, path: &str, method: &str, body: &Value) -> Checked<Value> {
            if select::is_print(path, method, body) {
                return select::mock_print(self, path, body);
            }
            assert_eq!(method, "GET");
            let key = path.split('?').next().unwrap();
            Ok(self.0.get(key).cloned().unwrap_or_else(|| json!([])))
        }
    }

    #[test]
    fn observed_mode_requires_matching_hooks_and_never_exports_volume_ids() {
        let mut api = Fake(json!({}));
        assert_eq!(inspect(&api).unwrap()["state"], "off");
        api.0["tool/netwatch"] = json!([{"name":"uvpn-guard","type":"dns","comment":OWNER,
            "status":"up","dns-server":veth_ip(),"src-address":crate::veth::current().gateway}]);
        api.0[ACL] = json!([
            {"list":"uvpn-guard-meta","disabled":true,"address":"127.0.0.1","comment":"uvpn-guard/v1 scope none-false"},
            {"list":"uvpn-guard-drive","disabled":true,"address":"127.0.0.12","comment":"uvpn-guard/v1 disk,private-id,usb1-part1"},
            {"list":"uvpn-guard-lock","address":"10.77.0.2","comment":OWNER},
            {"list":"uvpn-guard-ok","address":"0.0.0.0/0","dynamic":true,"comment":OWNER}
        ]);
        for (path, chain, tag, target, count) in [
            (MANGLE, "prerouting", "route", "", 0),
            (NAT, "dstnat", "dns", "uvpn-guard-dns", 3),
            (RAW, "prerouting", "raw", "uvpn-guard-down", 13),
            (FILTER, "forward", "wan", "uvpn-guard-wan", 7),
        ] {
            let mut r = json!({".id":"*1","chain":chain,"in-interface-list":"LAN","src-address-list":SCOPE,"comment":format!("{OWNER} {tag}"),
                "action":if target.is_empty(){"accept"}else{"jump"},"jump-target":target});
            if path == FILTER {
                r["out-interface-list"] = "WAN".into();
            } else {
                r["dst-address-list"] = LIVE.into();
            }
            let mut rows = vec![r];
            rows.extend((0..count).map(|i| json!({".id":format!("*{:X}", i+2),"comment":OWNER,"chain":target})));
            api.0[path] = rows.into();
        }
        let state = inspect(&api).unwrap();
        assert_eq!(state["state"], "normal");
        assert_eq!(state["mode"], "individual");
        assert_eq!(state["volumes"], 1);
        assert!(!state.to_string().contains("private-id"));
        let rules = api.0[RAW].as_array_mut().unwrap();
        rules.insert(0, json!({".id":"*FE","dynamic":true,"comment":"counter"}));
        assert_eq!(inspect(&api).unwrap()["state"], "normal");
        api.0[RAW][0]["dynamic"] = false.into();
        assert_eq!(inspect(&api).unwrap()["state"], "check");
        api.0[RAW].as_array_mut().unwrap().remove(0);
        api.0[ACL].as_array_mut().unwrap().pop();
        assert_eq!(inspect(&api).unwrap()["state"], "emergency");
        api.0[NAT][0]["disabled"] = true.into();
        assert_eq!(inspect(&api).unwrap()["state"], "check");
    }
}
