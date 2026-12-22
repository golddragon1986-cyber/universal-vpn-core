use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
fn empty() -> Value {
    json!({"nodes":[],"subscriptions":{},"original":[]})
}
fn wg_ini(options: &str, allowed: &str) -> String {
    format!("[Interface]\r\nPrivateKey = {}\r\nAddress = 172.16.0.2, 2001:db8::1/128\r\nDNS = 1.1.1.1, 1.0.0.1\r\nMTU = 1280\r\nJc = 6\r\nJmin = 10\r\nJmax = 50\r\n{options}\r\n[Peer]\r\nPublicKey = {}\r\nAllowedIPs = {allowed}\r\nEndpoint = engage.cloudflareclient.com:500\r\nPersistentKeepalive = 25\r\n",
        STANDARD.encode([1;32]),STANDARD.encode([2;32]))
}
fn clash() -> String {
    format!(
        r#"warp-common: &warp-common
  type: wireguard
  ip: 172.16.0.2
  private-key: {}
  public-key: {}
  allowed-ips: ['0.0.0.0/0']
  udp: true
  mtu: 1280
  dns: [1.1.1.1, 1.0.0.1]
awg: &awg
  amnezia-wg-option:
   version: 3
   jc: 6
   jmin: 10
   jmax: 50
   i1: <b 0xaaff>
   rekey-timeout: 5
   disable-cookies: true
proxies:
- name: "Стандартный 1"
  <<: *warp-common
  server: 162.159.192.1
  port: 4500
  amnezia-wg-option:
   version: 3
   i1: <b 0xab>
- name: "[LTE] 🇵🇱 PL"
  <<: [ *warp-common, *awg ]
  server: pl.example.org
  port: 500
proxy-groups:
- name: WARP
  type: select
  proxies: ["[LTE] 🇵🇱 PL", "Стандартный 1"]
rules:
- MATCH,WARP"#,
        STANDARD.encode([1; 32]),
        STANDARD.encode([2; 32])
    )
}
fn xray_file() -> Value {
    json!({"remarks":"WARP","dns":{"servers":["1.1.1.1"]},
    "inbounds":[{"port":10808,"protocol":"socks"}],
    "outbounds":[
        {"protocol":"wireguard","tag":"warp",
          "settings":{"secretKey":STANDARD.encode([1;32]),"address":["172.16.0.2/32"],"mtu":1280,
            "peers":[{"publicKey":STANDARD.encode([2;32]),"keepAlive":25,"allowedIPs":["0.0.0.0/0"],"endpoint":"example.org:500"}]},
          "streamSettings":{"sockopt":{"dialerProxy":"noise-out"}}},
        {"protocol":"freedom","tag":"noise-out","settings":{"noises":[{"type":"hex","packet":"aff0"},{"type":"rand","packet":"23-911"}]}}],
    "routing":{"domainStrategy":"IPIfNonMatch","rules":[{"outboundTag":"noise-out","port":"53","type":"field"},{"network":"tcp,udp","outboundTag":"warp","type":"field"}]}})
}
fn imported(src: &str) -> Value {
    let mut db = empty();
    crate::vpn::edit(
        &mut db,
        "import",
        &json!({"text":src,"enabled":true,"client":"mihomo"}),
        &json!({}),
    )
    .unwrap();
    let mut view = json!({"scenarios":[{"id":"existing","name":"Existing"}],"active":"existing","default":"existing"});
    catalog(&db, &mut view).unwrap();
    assert_eq!(view["active"], "existing");
    assert_eq!(view["default"], "existing");
    assert_eq!(list(&view["scenarios"]).len(), 2);
    assert!(!view.to_string().contains(&STANDARD.encode([1; 32])));
    let n = &db["nodes"][0];
    assert!(n["balance"] != true && n["independent"] != true && n["subscription"].is_null());
    let mut image = image(super::super::tests::base(), n).unwrap();
    image["config"]["pool"] = initial(&image["model"]).unwrap();
    let merged = crate::merge::merge(
        image["main"].take(),
        json!({(node_name(n)):image["config"].take()}),
    )
    .unwrap();
    assert!(!merged.to_string().contains("10808"));
    assert!(list(&merged["proxy-groups"])
        .iter()
        .any(|g| g["type"] == "select" && g["name"] == node_name(n)));
    detail(&db, n, &Value::Null).unwrap();
    crate::vpn::validate_backup(&mut db).unwrap();
    db
}
#[test]
fn default_dns_uses_own_transport_except_explicit_xray_direct() {
    for (text, direct) in [
        (wg_ini("I1 = <b 0x01>", "192.0.2.0/24"), false),
        (clash(), false),
        (xray_file().to_string(), true),
    ] {
        let db=imported(&text);
        let node=&db["nodes"][0];
        let channel=format!("CHANNEL-{}",node_name(node));
        let id=s(&node["dynamic"]["id"]);
        let options=json!([{"value":"DIRECT"},{"value":channel}]);
        let mut cfg=image(super::super::tests::base(),node).unwrap()["main"].clone();
        let original=cfg["dns"].clone();
        let mut scope=crate::network::dns_scope(&cfg,&options);
        dns_defaults("unrelated",&db,&mut scope,&mut cfg,&options).unwrap();
        assert_eq!(cfg["dns"],original);
        dns_defaults(id,&db,&mut scope,&mut cfg,&options).unwrap();
        let target=if direct {"DIRECT"} else {channel.as_str()};
        let group=list(&scope["groups"]).iter().find(|g|list(&g["zones"]).is_empty()).unwrap();
        assert_eq!(group["route"],target);
        assert_eq!(group["addresses"],original["nameserver"]);
        let servers=list(&cfg["dns"]["nameserver"]);
        assert!(!servers.is_empty()&&servers.iter().all(|v|s(v).ends_with(&format!("#{target}"))));
        let mut edited=group.clone();
        edited["route"]="INHERIT".into();
        crate::network::scenario_groups(&json!([edited]),&mut cfg,&options).unwrap();
        assert_eq!(cfg["dns"]["nameserver"],original["nameserver"]);
    }
}

#[test]
fn split_and_dual_stack() {
    let cfg=wg_ini("S1 = 0\nH1 = 1\nI1 = <b 0x1234>\nI2 = <b 0x1235>\nRandomTrailers = on\nDisableCookies = on","192.0.2.1/24, 192.0.2.0/24, 2001:db8:1::/64");
    let db = imported(&cfg);
    let def = &db["nodes"][0]["dynamic"];
    let p = &def["model"]["proxies"]["WARP"];
    assert_eq!(p["persistent-keepalive"], 25);
    assert_eq!(p["ipv6"], "2001:db8::1");
    assert_eq!(p["amnezia-wg-option"]["version"], 3);
    assert_eq!(p["amnezia-wg-option"]["disable-cookies"], true);
    assert_eq!(p["amnezia-wg-option"]["random-trailers"], true);
    assert_eq!(p["amnezia-wg-option"]["i2"], "<b 0x1235>");
    assert_eq!(def["rules"].as_array().unwrap().len(), 3);
    assert!(s(&def["rules"][0]).starts_with("IP-CIDR,192.0.2.0/24,CHANNEL-"));
    assert_eq!(def["rules"][2], "MATCH,DIRECT");
    let full = imported(&wg_ini("I1 = <b 0x01>", "0.0.0.0/0, ::/0"));
    assert!(s(&full["nodes"][0]["dynamic"]["rules"][0]).starts_with("MATCH,CHANNEL-"));
}
#[test]
fn wire_sock_and_xray() {
    let db = imported(&wg_ini(
        "Id = example.org\nIp = quic\nIb = curl",
        "0.0.0.0/0",
    ));
    let p = &db["nodes"][0]["dynamic"]["model"]["proxies"]["WARP"];
    let i = s(&p["amnezia-wg-option"]["i1"]);
    assert!(i.starts_with("<b 0x") && i.ends_with('>') && i.len() == 2406);
    let db = imported(&xray_file().to_string());
    let def = &db["nodes"][0]["dynamic"];
    assert_eq!(def["rules"][0], "DST-PORT,53,DIRECT");
    assert!(s(&def["rules"][1]).starts_with("MATCH,CHANNEL-"));
    assert_eq!(
        def["model"]["proxies"]["WARP"]["amnezia-wg-option"]["i1"],
        "<b 0xaff0>"
    );
}
#[test]
fn clash_group_order_and_safe_merge() {
    let db = imported(&clash());
    let model = &db["nodes"][0]["dynamic"]["model"];
    assert_eq!(
        model["policy"]["candidate_tags"],
        json!(["LTE PL", "Стандартный 1"])
    );
    assert_eq!(
        model["proxies"]["LTE PL"]["amnezia-wg-option"]["rekey-timeout"],
        "5"
    );
    assert_eq!(model["proxies"]["Стандартный 1"]["server"], "162.159.192.1");
    let mut twice = db.clone();
    assert!(import(&mut twice, &json!({"text":clash()})).unwrap());
    assert_ne!(
        twice["nodes"][0]["dynamic"]["id"],
        twice["nodes"][1]["dynamic"]["id"]
    );
}
#[test]
fn unsupported_documents_cannot_change_existing_state() {
    let mut x = xray_file();
    x["routing"]["rules"][0]["outboundTag"] = "other".into();
    let mut db = empty();
    for doc in [
        wg_ini("I1 = <b 0xaf>\nPostUp = should-never-run", "0.0.0.0/0"),
        wg_ini("I1 = <b 0xaa>", "1.2.3.4/35"),
        wg_ini("Id = example.org\nIp = quic\nIb = unknown", "::/0"),
        clash().replace("MATCH,WARP", "MATCH,DIRECT"),
        clash().replace("<<: *warp-common", "<<: *other"),
        clash().replace("type: wireguard", "type: wireguard\n  extra: &x [*x]"),
        clash().replace("type: wireguard", "type: wireguard\n  script: bad"),
        clash().replace("port: 4500", "port: 0"),
        x.to_string(),
    ] {
        assert!(import(&mut db, &json!({"text":doc})).is_err());
        assert_eq!(db, empty())
    }
    assert!(detect(
        &wg_ini("I1 = <b 0xa0>", "0.0.0.0/0")
            .replace("Jc = 6", "Jc = 8")
            .replace("172.16.0.2", "192.0.2.1"),
        false
    )
    .unwrap()
    .is_none());
}
