//! A user scenario borrows a validated transport image. Routing, DNS,
//! selection settings and local rules are independent across copies.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
type Checked<T> = Result<T, &'static str>;
pub(crate) const PRESETS: [(&str, &str); 4] = [
    ("all", "Всё через VPN"),
    ("blocked", "Всё что заблокировано через VPN"),
    ("outside-ru", "Всё кроме России через VPN"),
    ("whitelist", "Работа в белые списки"),
];
fn uid(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))[..16].into()
}
fn row<'a>(v: &'a Value, id: &str) -> Checked<&'a Value> {
    v["scenarios"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"] == id)
        .ok_or("Сценарий не найден")
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub fn resolve(data: &Value, id: &str, v: &mut Value) -> Checked<String> {
    let initial = v["default"].clone();
    let source = row(v, text(&initial))?.clone();
    let mut items = vec![];
    for (kind, name) in PRESETS {
        // Keep the active VPN pool for built-in routing presets.
        items.push(json!({"id":uid(kind),"name":name,"kind":kind,"builtin":true,"source":initial,"profile":source["profile"]}));
    }
    for (k, item) in data["entries"].as_object().into_iter().flatten() {
        let base = row(v, text(&item["source"]))?;
        items.push(json!({"id":k,"custom":true,"source":item["source"],"name":item["name"],"profile":base["profile"],"kind":item["kind"]}));
    }
    let rows = v["scenarios"]
        .as_array_mut()
        .ok_or("Нет списка сценариев")?;
    rows.extend(items);
    let selected = row(v, id)?;
    Ok(text(selected.get("source").unwrap_or(&selected["id"])).into())
}
fn unique_name(v:&Value, name:&str, except:Option<&str>) -> Checked<()> {
    if name.is_empty() || name.len()>240 || name.chars().any(char::is_control)
        || v["scenarios"].as_array().into_iter().flatten()
            .any(|r| r["name"]==name && (except.is_none() || r["id"].as_str()!=except)) {
        return Err("Укажите уникальное название сценария");
    }
    Ok(())
}

fn insert(data:&mut Value, v:&Value, source:&str, item:Value)->Checked<String>{
    if data["entries"].as_object().is_some_and(|o|o.len()>=128) {
        return Err("Достигнут лимит сценариев");
    }
    let name=text(&item["name"]);
    let id=uid(&format!("{source}-{name}-{:?}",std::time::SystemTime::now()));
    if row(v,&id).is_ok() || data["entries"].get(&id).is_some(){return Err("Укажите уникальное название сценария")}
    data["entries"][&id]=item;
    Ok(id)
}

// Ignore the file's ID and revision. A subscription scenario must use a
// transport that actually exists in this installation, never a file path.
pub(crate) fn import_entry(data:&mut Value, v:&Value, args:&Value)->Checked<String>{
    let document=&args["document"];
    if !document.is_object() || serde_json::to_vec(document).map_or(true,|b|b.len()>2*1024*1024){
        return Err("Выберите JSON сценария размером до 2 МиБ");
    }
    let name=text(&args["name"]).trim();
    unique_name(v,name,None)?;
    let (source,kind)=if let Some(profile)=document.get("profile"){
        let kind=text(&profile["base"]);
        if kind!="custom" && !PRESETS.iter().any(|(key,_)|*key==kind) {
            return Err("Неизвестная основа сценария");
        }
        let template=row(v,&uid("all"))?;
        (text(&template["source"]),json!(kind))
    }else{
        let local=row(v,text(&args["key"]))?;
        if local["custom"]==true || local["builtin"]==true || !text(&local["kind"]).is_empty(){
            return Err("Выберите исходный профиль на этом устройстве");
        }
        (text(&local["id"]),Value::Null)
    };
    row(v,source)?;
    insert(data,v,source,json!({"name":name,"source":source,"kind":kind}))
}

pub fn edit(data: &mut Value, action: &str, args: &Value, v: &Value, base: &Value) -> Checked<()> {
    let key = text(&args["key"]);
    let name = text(&args["name"]).trim();
    let item = row(v, key)?;
    if action != "delete" { unique_name(v,name,(action=="rename").then_some(key))?; }
    match action {
        "rename" if item["custom"] == true => data["entries"][key]["name"] = name.into(),
        "delete" if item["custom"] == true => {
            if v["active"] == key {
                return Err("Сначала выберите другой сценарий");
            }
            data["entries"]
                .as_object_mut()
                .ok_or("Нет сценариев")?
                .remove(key);
        }
        "create" | "clone" => {
            let mut new = json!({"name":name,"source":item.get("source").unwrap_or(&item["id"]),"kind":item["kind"]});
            if action == "create" {
                new["kind"] = "custom".into()
            } else {
                let old = if v["active"] == key {
                    &v["settings"]
                } else {
                    base["overrides"]
                        .get(key)
                        .unwrap_or(&data["entries"][key]["settings"])
                };
                if old.is_object() {
                    new["settings"] = old.clone()
                }
            }
            insert(data,v,key,new)?;
        }
        _ => return Err("Для редактирования создайте копию сценария"),
    };
    Ok(())
}
pub(crate) fn preset_sets(kind: &str) -> &'static [(&'static str, &'static str)] {
    match kind {
        "blocked" => &[
            ("blocked-from-ru", "domain"),
            ("blocked-for-ru", "domain"),
            ("telegram-ip", "ipcidr"),
        ],
        "outside-ru" => &[("ru-available-only-inside", "domain"), ("geoip-ru", "ipcidr")],
        "whitelist" => &[("ru-whitelist-domain", "domain"), ("ru-whitelist-ip", "ipcidr")],
        _ => &[],
    }
}

pub(crate) fn blocked_ready(cfg: &Value) -> bool {
    preset_sets("blocked").iter()
        .all(|&(name, behavior)| cfg["rule-providers"][name]["behavior"] == behavior)
}

pub fn apply(data: &Value, id: &str, cfg: &mut Value, v: &mut Value) -> Checked<()> {
    render(data, id, cfg, v, false, None)
}

// Edits to inactive templates can precede their GeoDAT downloads. Selecting
// a template for activation still requires all of its providers.
pub fn inspect(data: &Value, id: &str, cfg: &mut Value, v: &mut Value) -> Checked<()> {
    render(data, id, cfg, v, true, None)
}

pub(crate) fn render(
    data: &Value, id: &str, cfg: &mut Value, v: &mut Value, preview: bool, settings: Option<&Value>,
) -> Checked<()> {
    let kind = text(&row(v, id)?["kind"]).to_owned();
    v["seed_settings"] = data["entries"][id]["settings"].clone();
    if kind.is_empty() {
        return Ok(());
    }
    let old = cfg["rules"].as_array().ok_or("Нет правил сценария")?;
    let prefix = crate::settings::protected_prefix(old);
    let mut rules = old[..prefix].to_vec();
    let settings = settings.unwrap_or(&v["seed_settings"]);
    let (omitted, skip_dns) = crate::legacy_scenario::preset_overrides(settings, &kind)?;
    // Keep the entire original list for reset. customize() installs the
    // validated override before the candidate can be used or activated.
    for &(name, behavior) in preset_sets(&kind) {
        if !preview && !omitted.contains(name)
            && cfg["rule-providers"][name]["behavior"] != behavior
        {
            return Err(if kind == "blocked" {
                "Сначала загрузите GeoDAT для сценария «Всё что заблокировано через VPN»"
            } else {
                "Обновите источники GeoDAT для сценария"
            });
        }
        let dest = if kind == "blocked" { "SELECTOR" } else { "TRANSIT" };
        rules.push(format!("RULE-SET,{name},{dest}").into());
    }
    match kind.as_str() {
        "blocked" => (),
        "outside-ru" | "whitelist" => {
            if kind == "outside-ru" {
                for domain in [
                    "ru",
                    "su",
                    "xn--p1ai",
                    "xn--p1acf",
                    "xn--80adxhks",
                    "xn--d1acj3b",
                    "xn--80asehdb",
                    "xn--80aswg",
                    "xn--j1aef",
                    "xn--c1avg",
                ] {
                    rules.push(format!("DOMAIN-SUFFIX,{domain},TRANSIT").into())
                }
            }
        }
        "custom" | "all" => (),
        _ => return Err("Неизвестный тип сценария"),
    }
    rules.push(
        if kind == "blocked" || kind == "custom" {
            "MATCH,DIRECT"
        } else {
            "MATCH,SELECTOR"
        }
        .into(),
    );
    cfg["rules"] = rules.into();
    if kind == "blocked" {
        // Only the two domain sets get synthetic addresses. The third provider
        // contains IP networks and is evaluated only at the routing layer.
        let dns = &mut cfg["dns"];
        if !dns.is_object() {
            return Err("Нет настроек DNS");
        }
        dns["enhanced-mode"] = "fake-ip".into();
        if dns["fake-ip-range"].is_null() {
            dns["fake-ip-range"] = "198.18.0.0/16".into();
        }
        dns["fake-ip-filter-mode"] = "rule".into();
        let mut filters = vec![
            json!("DOMAIN,router.lan,real-ip"),
            json!("DOMAIN-SUFFIX,lan,real-ip"),
            json!("DOMAIN-SUFFIX,local,real-ip"),
        ];
        for &(name, behavior) in preset_sets("blocked") {
            if behavior == "domain" && !skip_dns.contains(name) {
                filters.push(format!("RULE-SET,{name},fake-ip").into());
            }
        }
        filters.push(json!("MATCH,real-ip"));
        dns["fake-ip-filter"] = filters.into();
    }
    if matches!(kind.as_str(), "outside-ru" | "blocked") && v["seed_settings"].is_null() {
        let mut seed = crate::settings::defaults(cfg)?;
        seed["mode"] = "fake-ip".into();
        v["seed_settings"] = seed;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_import_allocates_an_inactive_copy_using_local_sources_only() {
        let mut v=json!({"default":"a","active":"a","scenarios":[{"id":"a","name":"Root","profile":"P"}]});
        let mut d=json!({});
        resolve(&d,"a",&mut v).unwrap();
        let original=v.clone();
        let mut request=json!({"key":"../../not-a-path","name":"Added","document":{
            "id":"a","profile":{"base":"custom","name":"Root"}}});
        let id=import_entry(&mut d,&v,&request).unwrap();
        assert_ne!(id,"a");
        assert_eq!(d["entries"][&id],json!({"source":"a","name":"Added","kind":"custom"}));
        assert_eq!(v,original);
        request["document"]=json!({"id":"a","name":"Root"});
        assert!(import_entry(&mut d,&v,&request).is_err());
        request["key"]="a".into();
        request["name"]="Root".into();
        assert!(import_entry(&mut d,&v,&request).is_err());
        request["name"]="Profile copy".into();
        let other=import_entry(&mut d,&v,&request).unwrap();
        assert_eq!(d["entries"][&other]["source"],"a");
        assert_eq!(v["active"],"a");
    }
    #[test]
    fn offline_template_edits_do_not_enable_activation() {
        for kind in ["outside-ru", "whitelist", "blocked"] {
            let mut view = json!({"scenarios":[{"id":"offline","kind":kind}]});
            let mut config = json!({"rules":["MATCH,DIRECT"],"dns":{"nameserver":["1.1.1.1"]}});
            let data = json!({"entries":{"offline":{"settings":{"mode":"redir-host"}}}});
            inspect(&data, "offline", &mut config, &mut view).unwrap();
            assert!(config["rules"][0].as_str().unwrap().starts_with("RULE-SET,"));
            assert!(apply(&data, "offline", &mut config, &mut view).is_err());
        }
    }

    #[test]
    fn clone_is_local() {
        let mut v = json!({"default":"a","scenarios":[{"id":"a","name":"A","profile":"P"}],"settings":{"fallback":"DIRECT"},"active":"a"});
        let mut d = json!({});
        edit(
            &mut d,
            "clone",
            &json!({"key":"a","name":"B"}),
            &v,
            &json!({}),
        )
        .unwrap();
        let id = d["entries"]
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap()
            .clone();
        assert_eq!(resolve(&d, &id, &mut v).unwrap(), "a");
        assert_eq!(d["entries"][&id]["settings"]["fallback"], "DIRECT");
        assert!(edit(&mut d, "delete", &json!({"key":"a"}), &v, &json!({})).is_err());
    }
}
