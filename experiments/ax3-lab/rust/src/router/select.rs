//! Fixed RouterOS table reads. POST .../print is a read, including during
//! journal inspection. The table, property names and operators are internal;
//! a list name is a value in one JSON word, never a URL or a command.
use super::*;

pub(super) const ADDRESS: &str = "ip/address";
pub(super) const MEMBERS: &str = "interface/list/member";
pub(super) const TABLE: &str = "routing/table";
pub(super) const NAT: &str = "ip/firewall/nat";
pub(super) const FILTER: &str = "ip/firewall/filter";
pub(super) const MANGLE: &str = "ip/firewall/mangle";
pub(super) const RAW: &str = "ip/firewall/raw";
pub(super) const CLIENT_TAG: &str = "uvpn-main: rust clients ";
pub(super) const ACL_FIELDS: &str = ".id,list,address,comment,disabled,dynamic,invalid,timeout";
pub(super) const ROUTE_FIELDS: &str = ".id,comment,dst-address,gateway,routing-table,active,disabled,dynamic,invalid,distance";
pub(super) const RULE_FIELDS: &str = ".id,comment,src-address,dst-address,action,table,disabled,invalid,interface,routing-mark";
pub(super) const IP_FIELDS: &str = "address,interface,disabled,invalid";
pub(super) const LEASE_FIELDS: &str = ".id,status,address,active-address,mac-address,active-mac-address,server,active-server,client-id,active-client-id,disabled,dynamic,comment,host-name,expires-after,last-seen";
const INVALID: &str = "Некорректная выборка RouterOS";

fn supported(table: &str) -> bool {
    matches!(table, ACL | FILTER | NAT | MANGLE | RAW | TABLE | ROUTE | RULE | MEMBERS | ADDRESS
        | LEASE | "ip/service" | "ip/arp" | "ip/pool" | "interface/veth" | "interface/bridge/port"
        | "ipv6/address" | "ip/dns/static" | "ip/dns/forwarders" | "ip/firewall/connection")
}

// Do not classify arbitrary POSTs or a print-to-file command as a read.
pub(super) fn is_print(path: &str, method: &str, body: &Value) -> bool {
    method == "POST" && path.strip_suffix("/print").is_some_and(supported)
        && body.as_object().is_some_and(|o| !o.is_empty() && o.iter().all(|(k, v)| match k.as_str() {
            ".proplist" => v.as_str().is_some_and(|s| !s.is_empty()),
            ".query" => v.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(Value::is_string)),
            _ => false,
        }))
}

pub(super) type Query = Vec<String>;
pub(super) fn eq(field: &'static str, value: &str) -> Query {
    vec![format!("{field}={value}")]
}
pub(super) fn any(expr: impl IntoIterator<Item = Query>) -> Query {
    let mut result = Vec::new();
    for term in expr {
        let join = !result.is_empty();
        result.extend(term);
        if join { result.push("#|".into()); }
    }
    result
}
// REST does not accept a regexp in a query word. These are half-open
// ranges on *string* properties only. Include a bare prefix as malformed
// ownership evidence rather than letting it disappear from validation.
fn range(field: &str, lo: &str, hi: &str) -> Query {
    vec![format!("<{field}={lo}"), "#!".into(), format!("<{field}={hi}"), "#&".into()]
}
pub(super) fn tagged() -> Query {
    range("comment", CLIENT_TAG, "uvpn-main: rust clients!")
}
pub(super) fn service(field: &'static str) -> Query {
    range(field, "uvpn-rc-", "uvpn-rc.")
}

pub(super) fn rows(api: &impl Rest, path: &str, fields: &str, query: Query) -> Checked<Value> {
    if !supported(path) || (fields.is_empty() && query.is_empty()) {
        return Err(INVALID);
    }
    let mut body = json!({});
    if !fields.is_empty() { body[".proplist"] = fields.into(); }
    if !query.is_empty() { body[".query"] = json!(query); }
    let data = api.send(&format!("{path}/print"), "POST", &body)?;
    if list(&data)?.iter().any(|r| !r.is_object()) { return Err(INVALID); }
    Ok(data)
}

pub(super) fn fields(api: &impl Rest, path: &str, fields: &str) -> Checked<Value> {
    rows(api, path, fields, vec![])
}

// A bounded OR stack avoids one round trip per address / network. Callers
// use these results as sets, never for firewall order. Empty means no rows.
pub(super) fn one_of<'a>(
    api: &impl Rest, path: &str, fields: &str, field: &'static str,
    values: impl IntoIterator<Item = &'a str>,
) -> Checked<Value> {
    let names = values.into_iter().collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
    let mut out = vec![];
    for batch in names.chunks(32) {
        let query = any(batch.iter().map(|name| eq(field, name)));
        let Value::Array(part) = rows(api, path, fields, query)? else {return Err(INVALID)};
        if part.iter().any(|row| !batch.contains(&s(row,field))) {
            return Err(INVALID);
        }
        out.extend(part);
    }
    Ok(Value::Array(out))
}

// Only generated management names are passed here. Keep the negated
// references as well, including repeated ! on older/manual configurations.
pub(super) fn used_management(
    api: &impl Rest, path: &str, names: &BTreeSet<String>,
) -> Checked<BTreeSet<String>> {
    let mut result = BTreeSet::new();
    let names = names.iter().collect::<Vec<_>>();
    let fields = ["src-address-list","dst-address-list","address-list"];
    for group in names.chunks(4) {
        let mut terms = Vec::new();
        for field in fields {
            for name in group {
                terms.push(eq(field,name));
                terms.push(eq(field,&format!("!{name}")));
            }
            terms.push(range(field, "!!", "!\""));
        }
        let refs = rows(api, path, &fields.join(","), any(terms))?;
        for row in list(&refs)? {
            for field in fields {
                let name = s(row,field).trim_start_matches('!');
                if group.iter().any(|n| n.as_str()==name) { result.insert(name.to_owned()); }
            }
        }
    }
    Ok(result)
}

// Only the reserved namespace and its negations can collide. Preserve
// repeated negations for the same trim_start_matches check as validation.
fn reserved(field: &'static str) -> Query {
    any([service(field), range(field,"!uvpn-rc-","!uvpn-rc."), range(field,"!!","!\"")])
}
pub(super) fn capture_acl(api: &impl Rest, audit: bool) -> Checked<Value> {
    rows(api, ACL, if audit { "" } else { ACL_FIELDS }, any([tagged(), reserved("list")]))
}
pub(super) fn capture_tables(api: &impl Rest, audit: bool) -> Checked<Value> {
    rows(api, TABLE, if audit { "" } else { ".id,name,fib,disabled,dynamic,invalid,comment" },
        any([tagged(), reserved("name")]))
}
pub(super) fn capture_routes(api: &impl Rest, audit: bool) -> Checked<Value> {
    rows(api, ROUTE, if audit { "" } else { ROUTE_FIELDS }, any([
        tagged(), reserved("routing-table"),
        eq("comment","uvpn-main: base"), eq("comment","uvpn-main: routing"),
        eq("dst-address","198.18.0.0/16"),
    ]))
}

pub(super) fn guard_addresses(api: &impl Rest) -> Checked<Value> {
    rows(api, ACL, ACL_FIELDS, range("list", "uvpn-guard-", "uvpn-guard."))
}

fn guard_comments() -> Query {
    range("comment", "uvpn-guard/", "uvpn-guard0")
}

// Keep the first static position even if another rule precedes the guard.
// Only the guard's own rows need full matcher and ownership checks.
pub(super) fn guard_firewall(api: &impl Rest, path: &str) -> Checked<Value> {
    let order = fields(api, path, ".id,dynamic")?;
    let details = rows(api, path, "", any([
        guard_comments(),
        range("chain", "uvpn-guard-", "uvpn-guard."),
        range("jump-target", "uvpn-guard-", "uvpn-guard."),
    ]))?;
    merge(order, details)
}

// Preserve ALL positions (including disabled anchors), references and match
// fields used to identify a foreign duplicate. Fetch complete metadata only
// for the managed subset: extra matchers and stale-write checks need it.
pub(super) fn firewall(api: &impl Rest, path: &str, audit: bool) -> Checked<Value> {
    const ORDER: &str = ".id,dynamic,disabled,chain,src-address-list,dst-address-list,address-list,jump-target,new-routing-mark,routing-mark";
    const PREDICATES: &str = "action,src-address,dst-address,in-interface-list,in-interface,out-interface-list,out-interface,protocol,dst-port,connection-state,connection-nat-state,dst-address-type,ipsec-policy,to-addresses,to-ports,passthrough";
    let (index, query) = if audit {
        // Audit must also recognise a foreign copy with the tag removed.
        (fields(api, path, &format!("{ORDER},{PREDICATES}"))?,
         any([tagged(), eq("comment","uvpn-main: base"), eq("comment","uvpn-main: routing"),
              // Only complete IPsec matches can prove a separate management path.
              eq("ipsec-policy","in,ipsec")]))
    } else {
        (fields(api, path, ORDER)?, tagged())
    };
    // Both deployment and repair must recognise the exact Netwatch hooks
    // before choosing where to insert a replacement client policy.
    let details = rows(api, path, "", any([query, guard_comments()]))?;
    merge(index, details)
}

pub(super) fn merge(index: Value, details: Value) -> Checked<Value> {
    let Value::Array(mut order) = index else { return Err(INVALID) };
    let Value::Array(full) = details else { return Err(INVALID) };
    let mut by_id = BTreeMap::new();
    for r in full {
        if by_id.insert(rid(&r)?.to_owned(),Some(r)).is_some() { return Err(INVALID); }
    }
    for brief in &mut order {
        if let Some(record) = by_id.get_mut(s(brief,".id")) {
            let full = record.take().ok_or(INVALID)?;
            if brief.as_object().ok_or(INVALID)?.iter().any(|(k, v)| full[k] != *v) {
                return Err("Правила изменились во время чтения RouterOS. Повторите проверку");
            }
            *brief = full;
        }
    }
    if by_id.values().any(Option::is_some) { return Err(INVALID); }
    Ok(Value::Array(order))
}

// Interpret the subset of RouterOS query words emitted above against the
// existing stateful doubles. Mocks must not silently return unrequested fields.
#[cfg(test)]
pub(super) fn mock_print(api: &impl Rest, path: &str, body: &Value) -> Checked<Value> {
    let source = api.get(path.strip_suffix("/print").unwrap())?;
    mock_rows(&source,body)
}
#[cfg(test)]
fn mock_rows(source: &Value, body: &Value) -> Checked<Value> {
    let mut result = vec![];
    for row in list(source)? {
        let mut stack: Vec<bool> = vec![];
        for word in body[".query"].as_array().into_iter().flatten() {
            let word = word.as_str().unwrap();
            let value = match word {
                "#!" => !stack.pop().unwrap(),
                "#|" => stack.pop().unwrap() | stack.pop().unwrap(),
                "#&" => stack.pop().unwrap() & stack.pop().unwrap(),
                _ => match word.split_once('=') {
                    Some((k, needle)) => {
                        let name = k.trim_start_matches('<');
                        let attr = &row[name];
                        let raw = attr.as_str().map(str::to_owned).unwrap_or_else(||attr.to_string());
                        !attr.is_null() && if k.starts_with('<') {raw.as_str() < needle} else {raw == needle}
                    }
                    None => match word.strip_prefix('-') {
                        Some(k) => row[k].is_null(),
                        None => !row[word].is_null(),
                    },
                },
            };
            stack.push(value);
        }
        assert!(stack.len()<=1, "invalid expression: {body}");
        if stack.first()==Some(&false) { continue; }
        let mut selected = row.clone();
        if let Some(keys) = body[".proplist"].as_str() {
            selected.as_object_mut().unwrap().retain(|k,_|keys.split(',').any(|field|field==k));
        }
        result.push(selected);
    }
    Ok(Value::Array(result))
}

#[cfg(test)]
mod tests;
