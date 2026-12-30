//! Exact, ordered child rules from veth/guard.rsc. A comment alone is not
//! authority to edit an existing redirect or a shared firewall chain.
use super::*;

pub(super) const CHAIN: &str = "uvpn-guard-dns";

pub(super) fn dns_rule(protocol: &str, dns: &str) -> Value {
    let mut row = json!({"chain":CHAIN,"comment":OWNER,"protocol":protocol,
        "dst-port":"53","to-ports":"53","action":"redirect"});
    if dns != "router" {
        row["action"] = "dst-nat".into();
        row["to-addresses"] = dns.into();
    }
    row
}

fn rules(path: &str, dns: &str) -> Vec<Value> {
    let (chain, mut rows) = match path {
        NAT => (
            CHAIN,
            vec![
                dns_rule("tcp", dns),
                dns_rule("udp", dns),
                json!({"action":"return"}),
            ],
        ),
        FILTER => (
            "uvpn-guard-wan",
            vec![
                json!({"dst-address":"198.18.0.0/15","action":"drop"}),
                json!({"dst-address":veth_ip(),"action":"drop"}),
                json!({"src-address-list":"!uvpn-guard-lock","action":"return"}),
                json!({"src-address-list":"uvpn-guard-bypass","action":"return"}),
                json!({"src-address-list":"uvpn-guard-full","action":"drop"}),
                json!({"dst-address-list":"uvpn-guard-prefix","action":"drop"}),
                json!({"action":"return"}),
            ],
        ),
        RAW => {
            let mut rows = vec![
                json!({"src-address-list":"!uvpn-guard-lock","action":"return"}),
                json!({"src-address-list":"uvpn-guard-bypass","action":"return"}),
                json!({"dst-address-list":"uvpn-guard-prefix","action":"drop"}),
                json!({"src-address-list":"!uvpn-guard-full","action":"return"}),
                json!({"protocol":"tcp","dst-port":"53","action":"drop"}),
                json!({"protocol":"udp","dst-port":"53","action":"drop"}),
                json!({"dst-address-type":"local","action":"return"}),
            ];
            for local in [
                "10.0.0.0/8",
                "172.16.0.0/12",
                "192.168.0.0/16",
                "169.254.0.0/16",
                "224.0.0.0/3",
            ] {
                rows.push(json!({"dst-address":local,"action":"return"}));
            }
            rows.push(json!({"action":"drop"}));
            ("uvpn-guard-down", rows)
        }
        _ => return vec![],
    };
    for row in &mut rows {
        row["chain"] = chain.into();
        row["comment"] = OWNER.into();
    }
    rows
}

pub(super) fn matches(row: &Value, expected: &Value) -> bool {
    let Some(fields) = row.as_object() else {
        return false;
    };
    !yes(&row["disabled"])
        && !yes(&row["dynamic"])
        && !yes(&row["invalid"])
        && expected.as_object().unwrap().iter().all(|(k, want)| {
            let got = &row[k];
            got == want
                || match k.as_str() {
                    "dst-address" => s(row, k).strip_suffix("/32") == want.as_str(),
                    "dst-port" | "to-ports" => got == 53 || got == "53-53",
                    _ => false,
                }
        })
        && fields.iter().all(|(k, v)| {
            expected.get(k).is_some()
                || v.is_null()
                || v == ""
                || matches!(
                    k.as_str(),
                    ".id"
                        | "bytes"
                        | "packets"
                        | "dynamic"
                        | "disabled"
                        | "invalid"
                        | "log-prefix"
                        | "log"
                        | "last-logged"
                )
        })
}

// Include foreign rows and jump references in the reserved namespace.
// Only the two NAT rules can change. Return all other ids in firewall order.
pub(super) fn inspect(
    path: &str,
    rows: &[Value],
    guard: &mut Snapshot,
    identity: &mut Sha256,
) -> Checked<bool> {
    let reserved = |r: &&Value| {
        s(r, "comment").starts_with("uvpn-guard/")
            || ["chain", "jump-target"]
                .iter()
                .any(|k| s(r, k).starts_with("uvpn-guard-"))
    };
    if !rows.iter().any(|r| reserved(&r)) {
        return Ok(false);
    }
    // A v1 install into an empty RAW table appended the prerouting jump
    // after its detached child chain. Only that exact order is also valid.
    let index = rows.iter().position(|r| head(path, r)).ok_or(INVALID)?;
    let preceding = rows[..index]
        .iter()
        .filter(|r| !yes(&r["dynamic"]))
        .collect::<Vec<_>>();
    if !preceding.is_empty()
        && (path != RAW
            || preceding.len() != 13
            || !preceding
                .iter()
                .all(|r| r["chain"] == "uvpn-guard-down" && r["comment"] == OWNER))
    {
        return Err(INVALID);
    }
    let first = &rows[index];
    identity.update(path);
    identity.update(rid(first)?);
    let children = rows
        .iter()
        .enumerate()
        .filter(|(i, r)| *i != index && reserved(r))
        .map(|(_, r)| r)
        .collect::<Vec<_>>();
    let mut ids = BTreeSet::from([rid(first)?]);
    let dns = if path == NAT && children.first().is_some_and(|r| r["action"] == "dst-nat") {
        let address = s(children[0], "to-addresses");
        if address == "router" || policy::resolver(address).is_err() {
            return Err(INVALID);
        }
        address
    } else {
        "router"
    };
    let expected = rules(path, dns);
    if children.len() != expected.len() {
        return Err(INVALID);
    }
    for (i, (row, template)) in children.iter().zip(&expected).enumerate() {
        let id = rid(row)?;
        if !ids.insert(id) || !matches(row, template) {
            return Err(INVALID);
        }
        if path == NAT && i < 2 {
            guard.redirects[i] = id.to_owned();
        } else {
            if path == NAT {
                guard.dns_return = id.into();
            }
            identity.update(id);
        }
    }
    if path == NAT {
        guard.dns = dns.into();
    }
    Ok(true)
}

#[cfg(test)]
pub(super) fn fixture(path: &str) -> Vec<Value> {
    rules(path, "router")
}
