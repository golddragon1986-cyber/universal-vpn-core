//! Editable scenario body between local-management guards and network policy.
//! Original expressions are round-tripped verbatim. Validate newly entered
//! conditions through the same parser as the visual network rule editor.
use serde_json::{json, Value};
type Checked<T> = Result<T, &'static str>;

pub(crate) fn pieces(text: &str) -> Checked<(&str, &str, bool)> {
    let body = text.strip_suffix(",no-resolve").unwrap_or(text);
    let (expr, target) = body.rsplit_once(',').ok_or("У правила нет маршрута")?;
    Ok((expr, target, body != text))
}

/// Convert a target-free Mihomo expression to the 0.7.3 condition tree.
/// Keep nested flags on their leaf, including inside AND/OR/NOT.
pub(crate) fn parse(text: &str) -> Checked<Value> {
    fn inner(text: &str, depth: u8, left: &mut usize) -> Checked<Value> {
        if depth > 12 || *left == 0 {
            return Err("Слишком сложное правило, разрешено 12 уровней и 128 условий");
        }
        *left -= 1;
        let (kind, payload) = text
            .split_once(',')
            .ok_or("Ожидается тип и условие правила")?;
        if !matches!(kind, "AND" | "OR" | "NOT") {
            let val = payload.strip_suffix(",no-resolve").unwrap_or(payload);
            if val.is_empty()
                || kind.is_empty()
                || (val.contains(',')
                    && !matches!(
                        kind,
                        "DOMAIN-REGEX" | "PROCESS-NAME-REGEX" | "PROCESS-PATH-REGEX"
                    ))
            {
                return Err("Проверьте значение условия");
            }
            return Ok(json!({"kind":kind,"value":val,"no_resolve":payload!=val}));
        }
        const BAD: &str = "Проверьте скобки и состав логического условия";
        let parts = payload
            .strip_prefix('(')
            .and_then(|s| s.strip_suffix(')'))
            .ok_or(BAD)?;
        let mut children = Vec::new();
        let mut start = 0;
        let mut nesting = 0usize;
        for (pos, b) in parts.bytes().chain(std::iter::once(b',')).enumerate() {
            match b {
                b'(' => nesting += 1,
                b')' => nesting = nesting.checked_sub(1).ok_or(BAD)?,
                b',' if nesting == 0 => {
                    let leaf = parts[start..pos]
                        .strip_prefix('(')
                        .and_then(|s| s.strip_suffix(')'))
                        .ok_or(BAD)?;
                    children.push(inner(leaf, depth + 1, left)?);
                    start = pos + 1;
                }
                _ => (),
            }
        }
        if nesting != 0
            || if kind == "NOT" {
                children.len() != 1
            } else {
                children.len() < 2
            }
        {
            return Err(BAD);
        }
        Ok(json!({"kind":kind,"children":children}))
    }
    if text.len() > 32768 || text.chars().any(char::is_control) {
        return Err("Проверьте длину и формат условия");
    }
    inner(text, 0, &mut 128)
}
pub fn body(config: &Value) -> Checked<Value> {
    let rows = config["rules"].as_array().ok_or("Нет правил")?;
    Ok(rows[crate::settings::protected_prefix(rows)..]
        .to_vec()
        .into())
}

pub fn apply(config: &mut Value, settings: &Value, choices: &Value) -> Checked<Value> {
    let mut simple = settings.clone();
    let Some(routing) = simple.as_object_mut().and_then(|v| v.remove("routing")) else {
        return Ok(simple);
    };
    let rows = routing
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 2048)
        .ok_or("Нужно от 1 до 2048 правил сценария")?;
    let current = body(config)?;
    if routing == current {
        return Ok(simple);
    }
    let mut original = std::collections::BTreeSet::new();
    let mut targets = std::collections::BTreeSet::new();
    for row in current.as_array().into_iter().flatten() {
        let (expr, target, nr) =
            pieces(row.as_str().ok_or("Неизвестный формат исходного правила")?)?;
        original.insert((expr, nr));
        targets.insert(target);
    }
    for choice in choices.as_array().into_iter().flatten() {
        if let Some(t) = choice["value"].as_str() {
            targets.insert(t);
        }
    }
    for (i, row) in rows.iter().enumerate() {
        let text = row.as_str().ok_or("Правила сценария задаются строками")?;
        let (expr, target, nr) = pieces(text)?;
        if !targets.contains(target) || text.chars().any(char::is_control) || text.len() > 32768 {
            return Err("Проверьте длину правила и выбранный маршрут");
        }
        if (expr == "MATCH") != (i + 1 == rows.len()) || expr == "MATCH" && nr {
            return Err("Завершите список единственным правилом MATCH");
        }
        if expr == "MATCH" || original.contains(&(expr, nr)) {
            continue;
        }
        let value = parse(&format!("{expr}{}", if nr { ",no-resolve" } else { "" }))?;
        if expr == "PROTOCOL,bittorrent" && !matches!(target, "DIRECT" | "TRANSIT") {
            return Err("Для BitTorrent выберите прямой выход или маршрут через роутер");
        }
        crate::network::scenario_condition(config, value, target, text)?;
    }
    let rules = config["rules"].as_array_mut().ok_or("Нет списка правил")?;
    let prefix = crate::settings::protected_prefix(rules);
    rules.truncate(prefix);
    rules.extend(rows.iter().cloned());
    Ok(simple)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_guard_and_validates_replacement() {
        let mut cfg = json!({"rules":["IP-CIDR,127.0.0.0/8,DIRECT,no-resolve","DOMAIN,source.example,DIRECT","MATCH,SELECTOR"]});
        let choices = json!([{"value":"REJECT"}]);
        let before = cfg.clone();
        for bad in [
            json!([]),
            json!(["MATCH,REJECT", "MATCH,DIRECT"]),
            json!(["MATCH,unknown"]),
            json!(["DST-PORT,99999,DIRECT", "MATCH,DIRECT"]),
            json!(["DOMAIN,bad,host,DIRECT", "MATCH,DIRECT"]),
        ] {
            assert!(apply(&mut cfg, &json!({"routing":bad}), &choices).is_err());
            assert_eq!(before, cfg)
        }
        let next = json!([
            "DOMAIN-SUFFIX,edited.example,REJECT",
            "DOMAIN,source.example,SELECTOR",
            "MATCH,DIRECT"
        ]);
        assert_eq!(
            apply(
                &mut cfg,
                &json!({"routing":next,"mode":"fake-ip"}),
                &choices
            )
            .unwrap(),
            json!({"mode":"fake-ip"})
        );
        assert_eq!(body(&cfg).unwrap(), next);
        assert_eq!(cfg["rules"][0], before["rules"][0]);
    }

    #[test]
    fn nested_conditions_match_network_policy() {
        let mut cfg = json!({"rules":["MATCH,DIRECT"]});
        let choices = json!([{"value":"REJECT"}]);
        let expr =
            "AND,((NETWORK,tcp),(OR,((DST-PORT,443),(NOT,((IP-CIDR,8.8.8.0/24,no-resolve))))))";
        assert_eq!(
            parse(expr).unwrap()["children"][1]["children"][1]["children"][0]["no_resolve"],
            true
        );
        let good = json!([format!("{expr},REJECT"), "MATCH,DIRECT"]);
        apply(&mut cfg, &json!({"routing":good}), &choices).unwrap();
        assert_eq!(body(&cfg).unwrap(), good);
        let before = cfg.clone();
        for bad in [
            "NOT,((NETWORK,tcp),(NETWORK,udp))",
            "AND,((DST-PORT,0),(DOMAIN,x.test))",
            "OR,((DOMAIN,x.test))",
            "OR,((NETWORK,tcp),((DOMAIN,b.test))",
            "NOT,((IP-CIDR,10.0.0.0/7,no-resolve))),REJECT",
            "NOT,((DOMAIN,x.test,no-resolve))",
            "NOT,((NETWORK,tcp)),no-resolve",
        ] {
            assert!(
                apply(
                    &mut cfg,
                    &json!({"routing":[format!("{bad},REJECT"),"MATCH,DIRECT"]}),
                    &choices
                )
                .is_err(),
                "{bad}"
            );
            assert_eq!(cfg, before);
        }
    }
}
