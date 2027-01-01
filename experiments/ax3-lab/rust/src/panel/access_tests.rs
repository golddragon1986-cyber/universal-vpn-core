use super::*;
use std::path::PathBuf;
use std::sync::Arc;

struct Local(PathBuf);
impl Local {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "uvpnc-access-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn open(&self) -> io::Result<Access> {
        Access::load(self.0.join("users"), self.0.join("code"))
    }
    fn code(&self) -> String {
        fs::read_to_string(self.0.join("code"))
            .unwrap()
            .trim()
            .to_owned()
    }
}
impl Drop for Local {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn exchange(a: &Access, action: &str, cookie: &str, body: Value) -> String {
    let method = if body.is_null() { "GET" } else { "POST" };
    let data = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let raw=format!("{method} {action} HTTP/1.1\r\nHost: panel\r\nOrigin: https://panel\r\nCookie: {cookie}\r\nX-Uvpnc-Auth: 1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nX-Forwarded-For: 192.0.2.35\r\n\r\n",data.len());
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(socket.local_addr().unwrap()).unwrap();
    client.write_all(raw.as_bytes()).unwrap();
    client.write_all(data.as_bytes()).unwrap();
    thread::scope(|scope| {
        scope.spawn(|| handle(socket.accept().unwrap().0, Some(a)).unwrap());
        let mut out = String::new();
        client.read_to_string(&mut out).unwrap();
        out
    })
}
fn status(s: &str, expected: u16) {
    assert!(
        s.starts_with(&format!("HTTP/1.1 {expected} ")),
        "Unexpected response: {:?}",
        s.lines().next()
    )
}
fn session(s: &str) -> &str {
    status(s, 200);
    assert!(s.contains("HttpOnly; SameSite=Strict; Secure"));
    s.lines()
        .find_map(|s| s.strip_prefix("Set-Cookie: "))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
}
#[test]
fn http_bootstrap_permissions_persistence_and_revocation() {
    let files = Local::new();
    let a = files.open().unwrap();
    let get = |url, cookie| exchange(&a, url, cookie, Value::Null);
    // Existing volume without a local administrator: stay on registration
    // and do not confuse it with first boot of the VPN configuration.
    status(&get("/", ""), 200);
    assert!(get("/api/auth/session", "").contains(r#""wizard":false"#));
    let marker = files.0.join(".quick-setup-pending");
    fs::write(
        &marker,
        json!({"version":crate::native::PANEL_VERSION,"installation":"17"}).to_string(),
    )
    .unwrap();
    let redirect = get("/", "");
    status(&redirect, 302);
    assert!(redirect.contains("Location: /?tab=quick-setup"));
    let code = files.code();
    assert!(!get("/api/auth/session", "").contains(&code));
    status(&get("/api/auth/view", ""), 403);
    status(&get("/api/auth/overview", ""), 403);
    status(&get("/api/auth/lookup?q=", ""), 403);
    status(&get("/api/auth/live", ""), 403);
    status(
        &exchange(
            &a,
            "/api/auth/setup",
            "",
            json!({"name":"A","password":"long-password","code":"wrong"}),
        ),
        403,
    );
    for invalid in ["shortA1", "NoNumbers", "lowercase7", "UPPERCASE7", "TooLong1234567890"] {
        let payload = json!({"name":"owner","password":invalid,"code":code});
        status(&exchange(&a, "/api/auth/setup", "", payload), 400);
    }
    let setup = json!({"name":"owner","password":"OwnerA12","code":code,"role":"read"});
    let first = exchange(&a, "/api/auth/setup", "", setup.clone());
    let owner = session(&first);
    assert!(get("/api/auth/users",owner).contains(r#""idle_minutes":5"#));
    status(&exchange(&a,"/api/auth/activity","",json!({})),403);
    status(&exchange(&a,"/api/auth/idle","",json!({"minutes":0})),403);
    for bad in [json!({"minutes":-1}),json!({"minutes":0.1}),json!({"minutes":"0"}),json!({})] {
        status(&exchange(&a,"/api/auth/idle",owner,bad),400);
    }
    status(&exchange(&a,"/api/auth/idle",owner,json!({"minutes":0})),200);
    assert!(get("/api/auth/session",owner).contains(r#""idle_ms":null"#));
    let restored=files.open().unwrap();
    let credentials=json!({"name":"owner","password":"OwnerA12"});
    let after=exchange(&restored,"/api/auth/login","",credentials);
    assert!(exchange(&restored,"/api/auth/users",session(&after),Value::Null).contains(r#""idle_minutes":0"#));
    status(&exchange(&a,"/api/auth/idle",owner,json!({"minutes":5})),200);
    assert!(exchange(&a,"/api/auth/activity",owner,json!({})).contains(r#""idle_ms":300000"#));
    let cross_origin = b"POST /api/auth/setup HTTP/1.1\r\nHost: panel\r\nOrigin: https://unrelated.example\r\nX-Uvpnc-Auth: 1\r\n\r\n";
    assert!(matches!(
        parse(cross_origin, "127.0.0.1".parse().unwrap()),
        Err("403 Forbidden")
    ));
    assert!(first.contains(r#""role":"full""#));
    assert!(!files.0.join("code").exists());
    status(&get("/", owner), 302);
    assert_eq!(
        crate::bootstrap::pending_at(&files.0).as_deref(),
        Some("17")
    );
    fs::remove_file(marker).unwrap();
    status(&get("/", owner), 200);
    status(&exchange(&a, "/api/auth/setup", "", setup), 409);
    let invalid = json!({"name":"tester","password":"no-upper-case1","role":"read"});
    status(&exchange(&a, "/api/auth/create", owner, invalid), 400);
    let other = json!({"name":"tester","password":"Reader1234567890","role":"read"});
    status(&exchange(&a, "/api/auth/create", owner, other.clone()), 200);
    status(&exchange(&a, "/api/auth/create", owner, other.clone()), 409);
    let data = fs::read_to_string(files.0.join("users")).unwrap();
    for secret in [
        "OwnerA12",
        "Reader1234567890",
        owner,
        code.as_str(),
    ] {
        assert!(!data.contains(secret))
    }
    let users = get("/api/auth/users", owner);
    assert!(users.contains("tester") && !users.contains("pbkdf2") && !users.contains("salt"));
    status(
        &exchange(&a, "/api/auth/delete", owner, json!({"name":"OWNER"})),
        409,
    );
    status(
        &exchange(
            &a,
            "/api/auth/update",
            owner,
            json!({"name":"owner","role":"read"}),
        ),
        409,
    );
    let login = exchange(&a, "/api/auth/login", "", other.clone());
    let reader = session(&login);
    status(&exchange(&a,"/api/auth/idle",reader,json!({"minutes":0})),403);
    status(&exchange(&a,"/api/auth/activity",reader,json!({})),200);
    assert!(login.contains(r#""role":"read""#));
    let panel = get("/", reader);
    assert!(panel.contains("id=\"sections\"") && panel.contains("/assets/reader.js"));
    let status_view = get("/api/native/status", reader);
    status(&status_view, 200);
    assert!(
        status_view.contains(r#""read_only":true"#)
            && status_view.contains(r#""account":"tester""#)
    );
    assert!(!status_view.contains("quick_setup_id"));
    for path in [
        "/api/lab/status",
        "/api/dashboard",
        "/api/native/events",
        "/api/native/image-state",
        "/api/auth/users",
    ] {
        let response = get(path, reader);
        status(&response, 200);
        assert!(!response.contains("pbkdf2") && !response.contains("password"));
    }
    let history = exchange(
        &a,
        "/api/native/run",
        reader,
        json!({"module":"queue","action":"events","args":{}}),
    );
    status(&history, 200);
    for url in [
        "/api/native/status",
        "/api/native/stream?tab=logs",
        "/api/dashboard",
        "/api/lab/status",
        "/api/native/image-state",
        "/api/native/events",
        "/api/native/upgrade-check",
    ] {
        status(&get(url, ""), 401)
    }
    status(&get("/api/auth/users", ""), 403);
    for (cookie, err) in [("", 401), (reader, 403)] {
        for url in ["/api/native/veth-health", "/api/future"] {
            status(&get(url, cookie), err)
        }
        for url in [
            "/api/native/quick-setup",
            "/api/native/apply",
            "/api/native/run",
            "/api/native/edit",
            "/api/native/switch",
            "/api/native/pool",
            "/api/native/draft",
            "/api/native/discard",
            "/api/native/policy",
            "/api/native/probe",
        ] {
            status(
                &exchange(&a, url, cookie, json!({"module":"queue","action":"submit"})),
                err,
            )
        }
        status(
            &exchange(&a, "/api/auth/create", cookie, other.clone()),
            403,
        );
    }
    let stats = get("/api/auth/stats", "");
    assert!(
        stats.contains("127.0.0.1")
            && !stats.contains("192.0.2.35")
            && !stats.contains("clients")
            && !stats.contains("connections")
    );
    status(&get("/api/auth/home?ip=192.0.2.35", ""), 403);
    status(&get("/api/auth/lookup?q=x&ip=192.0.2.35", ""), 400);
    status(&get("/api/auth/lookup?set=unknown", ""), 400);
    status(&get("/api/auth/overview?ip=192.0.2.35", ""), 403);
    status(&get("/api/auth/live?tab=logs&monitor=1", ""), 403);
    let public = get("/", "");
    assert!(public.contains("id=\"guest-home\"") && public.contains("id=\"traffic\""));
    for private in [
        "id=\"sections\"",
        "id=\"home-routes\"",
        "id=\"usage-kind\"",
        "id=\"menu-toggle\"",
        "id=\"draft-apply\"",
        "/assets/vpn.js",
    ] {
        assert!(!public.contains(private))
    }
    status(&get("/api/auth/entries?set=test&ip=192.0.2.35", ""), 400);
    status(&get("/api/auth/entries?set=test&path=file", ""), 400);
    status(&get("/api/auth/entries?set=test&page=0", ""), 400);
    status(&get("/api/auth/entries?set=test&set=other", ""), 400);
    status(&get("/api/auth/view?ip=192.0.2.35", ""), 403);
    status(&get("/api/auth/stats?ip=192.0.2.35", reader), 200);
    for op in ["create", "update", "delete"] {
        status(
            &exchange(
                &a,
                &format!("/api/auth/{op}"),
                reader,
                json!({"name":"tester","role":"full"}),
            ),
            403,
        );
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut observer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    observer
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        observer,
        "GET /api/native/stream?tab=logs HTTP/1.1\r\nHost: panel\r\nCookie: {reader}\r\n\r\n"
    )
    .unwrap();
    let channel = listener.accept().unwrap().0;
    thread::scope(|scope| {
        scope.spawn(|| handle(channel, Some(&a)).unwrap());
        let mut input = BufReader::new(&observer);
        let headers = head(&mut input, Duration::from_secs(3)).unwrap();
        status(std::str::from_utf8(&headers).unwrap(), 200);
        status(
            &exchange(
                &a,
                "/api/auth/update",
                owner,
                json!({"name":"tester","role":"full"}),
            ),
            200,
        );
        let mut rest = Vec::new();
        input.read_to_end(&mut rest).unwrap();
    });
    assert!(get("/api/auth/session", reader).contains(r#""user":null"#));
    let login = exchange(&a, "/api/auth/login", "", other.clone());
    let full = session(&login);
    status(&get("/api/auth/users", full), 200);
    status(
        &exchange(
            &a,
            "/api/auth/update",
            owner,
            json!({"name":"tester","role":"read"}),
        ),
        200,
    );
    status(&get("/api/auth/users", full), 403);
    let invalid = json!({"name":"owner","password":"NoDigits"});
    status(&exchange(&a, "/api/auth/update", owner, invalid), 400);
    let changed = exchange(
        &a,
        "/api/auth/update",
        owner,
        json!({"name":"owner","password":"Сменили8"}),
    );
    let fresh = session(&changed);
    let stream = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut subscriber = TcpStream::connect(stream.local_addr().unwrap()).unwrap();
    subscriber
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        subscriber,
        "GET /api/native/stream?tab=security HTTP/1.1\r\nHost: panel\r\nCookie: {fresh}\r\n\r\n"
    )
    .unwrap();
    let worker = stream.accept().unwrap().0;
    assert_ne!(fresh, owner);
    status(&get("/api/auth/users", owner), 403);
    status(
        &exchange(&a, "/api/auth/delete", fresh, json!({"name":"tester"})),
        200,
    );
    thread::scope(|scope| {
        scope.spawn(|| handle(worker, Some(&a)).unwrap());
        let mut reader = BufReader::new(&subscriber);
        let headers = head(&mut reader, Duration::from_secs(3)).unwrap();
        status(std::str::from_utf8(&headers).unwrap(), 200);
        status(&exchange(&a, "/api/auth/logout", fresh, json!({})), 200);
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
    });
    status(&get("/api/auth/users", fresh), 403);
    let again = files.open().unwrap();
    assert!(!again.pending());
    status(
        &exchange(
            &again,
            "/api/auth/login",
            "",
            json!({"name":"owner","password":"OwnerA12"}),
        ),
        401,
    );
    status(
        &exchange(
            &again,
            "/api/auth/login",
            "",
            json!({"name":"owner","password":"Сменили8"}),
        ),
        200,
    );
    status(&exchange(&again, "/api/auth/login", "", other), 401)
}
#[test]
fn invalid_store_never_reopens_setup_and_failed_claims_are_bounded() {
    let files = Local::new();
    let a = files.open().unwrap();
    for _ in 0..5 {
        status(
            &exchange(&a, "/api/auth/setup", "", json!({"code":"bad"})),
            403,
        )
    }
    status(
        &exchange(&a, "/api/auth/setup", "", json!({"code":files.code()})),
        429,
    );
    fs::write(files.0.join("users"), br#"{"version":1,"users":[]}"#).unwrap();
    assert!(files.open().is_err());
    fs::write(files.0.join("users"), b"{").unwrap();
    assert!(files.open().is_err());
}

// Invoked by test_access.cjs. Run this one test alone in a child process,
// with a disposable directory and only a loopback listener.
#[test]
#[ignore]
fn browser_listener() {
    let dir = PathBuf::from(std::env::var_os("UVPNC_ACCESS_TEST").unwrap());
    assert!(dir.is_absolute() && dir.read_dir().unwrap().next().is_none());
    if std::env::var("UVPNC_ACCESS_FRESH").as_deref() == Ok("1") {
        fs::write(
            dir.join(".quick-setup-pending"),
            json!({"version":crate::native::PANEL_VERSION,"installation":"17"}).to_string(),
        )
        .unwrap();
    }
    let access = Arc::new(Access::load(dir.join("users"), dir.join("code")).unwrap());
    let view = json!({"active":"0000000000000000","revision":1,"pending":false,
        "scenarios":[{"id":"0000000000000000","name":"Дом"},{"id":"1111111111111111","name":"Офис"}],
        "version":"0.93b","channel":"DIRECT","preferred":"DIRECT","channels":["DIRECT","TRANSIT"],
        "targets":[{"value":"DIRECT","label":"DIRECT"},{"value":"SELECTOR","label":"Основной маршрут"}],
        "source_rules":["DOMAIN-SUFFIX,example.org,DIRECT","RULE-SET,blocked-from-ru,SELECTOR","MATCH,SELECTOR"],
        "settings":{"mode":"redir-host","rules":[],"upstreams":[],"fallback":"inherit"},
        "network":{"clients":[{"id":"laptop","name":"Другой клиент","address":"192.0.2.34","route":"DIRECT","enabled":true}],
            "rules":[],"routes":[],"providers":["blocked-from-ru"],"targets":[{"value":"DIRECT","label":"DIRECT"}],"groups":[],"zones":[],"hosts":[]},
        "rules":[{"type":"DOMAIN-SUFFIX","payload":"example.org","target":"DIRECT"},
            {"type":"RULE-SET","payload":"blocked-from-ru","target":"SELECTOR"},
            {"type":"MATCH","payload":"","target":"SELECTOR"}],
        "nodes":[{"name":"private-route","protocol":"VLESS","label":"Test","subscription_id":"internal-id","enabled":true}],
        "subs":[{"id":"internal-id","name":"Demo","url":"https://private.test/key","count":7,"enabled":5,"used_bytes":420000,"total_bytes":0,"expire":0}],
        "automation":{"balancers":{},"tasks":{},"templates":{},"profiles":{}},"vpn":{},"traffic":{}});
    crate::native::browser_fixture(view.clone());
    let records: Vec<_> = (0..47).map(|i| format!("domain{i}.example.org")).collect();
    overview::publish(
        &json!({"id":"0000000000000000","view":view}),
        &json!({"dns":{"enhanced-mode":"fake-ip","fake-ip-filter-mode":"rule"},
        "rule-providers":{"blocked-from-ru":{"type":"inline","behavior":"domain","payload":records}}}),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    fs::write(
        dir.join("port"),
        listener.local_addr().unwrap().port().to_string(),
    )
    .unwrap();
    for stream in listener.incoming() {
        let a = access.clone();
        let client = stream.unwrap();
        thread::spawn(move || {
            let _ = handle(client, Some(&a));
        });
    }
}
