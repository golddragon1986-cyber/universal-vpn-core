//! Local identities never enter native state, the action queue, logs or exports.
use super::{failure, send, send_json, Request};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::{
    pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    net::IpAddr,
    num::NonZeroU32,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

const STORE: &str = "/etc/mihomo/native/.panel-users.json";
const CODE: &str = "/tmp/uvpnc-setup-code";
const TTL: Duration = Duration::from_secs(8 * 3600);
const ITERATIONS: u32 = 600_000;
const LIMIT: usize = 64;
const FORBIDDEN: &str = "403 Forbidden";
const BAD: &str = "400 Bad Request";
const CONFLICT: &str = "409 Conflict";
const INVALID: Error = ("401 Unauthorized", "Неверное имя или пароль");
const UNAVAILABLE: Error = (
    "503 Service Unavailable",
    "Хранилище пользователей недоступно",
);
const BUSY: Error = ("429 Too Many Requests", "Повторите попытку позже");
type Error = (&'static str, &'static str);
type Checked<T> = Result<T, Error>;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Role {
    Full,
    Read,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct User {
    name: String,
    role: Role,
    salt: String,
    pbkdf2_sha256: String,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Database {
    version: u8,
    users: Vec<User>,
}

fn random<const N: usize>() -> Checked<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    Ok(bytes)
}
fn valid_name(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}
fn rounds() -> NonZeroU32 {
    NonZeroU32::new(ITERATIONS).unwrap()
}
// Enforce this only when setting a password. Existing hashes stay valid on login.
fn valid_new_password(password: &str) -> bool {
    (8..=16).contains(&password.chars().count())
        && password.chars().any(char::is_uppercase)
        && password.chars().any(char::is_lowercase)
        && password.bytes().any(|b| b.is_ascii_digit())
}
impl User {
    fn new(name: &str, role: Role, password: &str) -> Checked<Self> {
        if !valid_name(name) {
            return Err((BAD,"Имя должно содержать от 1 до 48 латинских букв, цифр, точек, дефисов или подчёркиваний"));
        }
        if !valid_new_password(password) {
            return Err((BAD, "Пароль должен содержать от 8 до 16 символов, заглавную и строчную буквы и цифру."));
        }
        let salt = random::<16>()?;
        let mut hash = [0; 32];
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            rounds(),
            &salt,
            password.as_bytes(),
            &mut hash,
        );
        Ok(Self {
            name: name.to_owned(),
            role,
            salt: B64.encode(salt),
            pbkdf2_sha256: B64.encode(hash),
        })
    }
    fn matches(&self, password: &str) -> bool {
        let (Ok(salt), Ok(hash)) = (B64.decode(&self.salt), B64.decode(&self.pbkdf2_sha256)) else {
            return false;
        };
        pbkdf2::verify(
            pbkdf2::PBKDF2_HMAC_SHA256,
            rounds(),
            &salt,
            password.as_bytes(),
            &hash,
        )
        .is_ok()
    }
    fn public(&self) -> Value {
        json!({"name":self.name,"role":self.role})
    }
}
struct Accounts {
    users: Vec<User>,
    code: Option<String>,
    failures: Vec<(Instant, IpAddr)>,
}
struct Session {
    peer: IpAddr,
    host: String,
    expires: Instant,
    name: String,
    role: Role,
}
#[derive(Clone)]
pub(super) struct Identity {
    pub name: String,
    pub role: Role,
}
pub(super) struct Access {
    path: PathBuf,
    code_path: PathBuf,
    // Only one KDF may run at a time on low-memory routers. Session lookups
    // and stream revalidation never wait on password hashing or disk writes.
    accounts: Mutex<Accounts>,
    sessions: Mutex<HashMap<String, Session>>,
    setup: AtomicBool,
}

fn token<'a>(request: &Request<'a>) -> Option<&'a str> {
    std::str::from_utf8(request.cookie)
        .ok()?
        .split(';')
        .find_map(|s| s.trim().strip_prefix("uvpnc_session="))
        .filter(|s| s.len() == 43)
}

impl Access {
    pub fn open() -> io::Result<Self> {
        Self::load(STORE.into(), CODE.into())
    }
    pub(super) fn load(path: PathBuf, code_path: PathBuf) -> io::Result<Self> {
        let mut users = Vec::new();
        let mut code = None;
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= 65536 => {
                let db: Database = serde_json::from_slice(&fs::read(&path)?)?;
                let mut seen = std::collections::HashSet::new();
                if db.version != 1
                    || db.users.len() > LIMIT
                    || !db.users.iter().any(|u| u.role == Role::Full)
                    || !db.users.iter().all(|u| {
                        valid_name(&u.name)
                            && seen.insert(u.name.to_ascii_lowercase())
                            && B64.decode(&u.salt).is_ok_and(|s| s.len() == 16)
                            && B64.decode(&u.pbkdf2_sha256).is_ok_and(|h| h.len() == 32)
                    })
                {
                    return Err(super::invalid());
                }
                users = db.users;
                let _ = fs::remove_file(&code_path);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // Only a local container operator can claim a new or upgraded panel.
                // Never use the public wizard installation ID as a credential.
                let value = B64.encode(random::<12>().map_err(|_| super::invalid())?);
                let mut opts = fs::OpenOptions::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    opts.mode(0o600);
                }
                let _ = fs::remove_file(&code_path);
                let mut f = opts.create_new(true).write(true).open(&code_path)?;
                writeln!(f, "{value}")?;
                code = Some(value);
            }
            _ => return Err(super::invalid()),
        }
        Ok(Self {
            path,
            code_path,
            setup: AtomicBool::new(code.is_some()),
            accounts: Mutex::new(Accounts {
                users,
                code,
                failures: vec![],
            }),
            sessions: Mutex::new(HashMap::new()),
        })
    }
    pub fn pending(&self) -> bool {
        self.setup.load(Ordering::Acquire)
    }
    // Both files live on the same volume. An upgrade without local accounts
    // must not recreate Quick Setup or change a previous deferral.
    pub fn wizard_pending(&self) -> bool {
        self.path
            .parent()
            .and_then(crate::bootstrap::pending_at)
            .is_some()
    }
    pub fn identity(&self, req: &Request, peer: IpAddr) -> Option<Identity> {
        let key = token(req)?;
        let sessions = self.sessions.lock().ok()?;
        let s = sessions.get(key)?;
        (s.expires > Instant::now() && s.peer == peer && req.host.eq_ignore_ascii_case(&s.host))
            .then(|| Identity {
                name: s.name.clone(),
                role: s.role,
            })
    }
    fn commit(&self, a: &mut Accounts, users: Vec<User>, changed: &str) -> Checked<()> {
        if !users.iter().any(|u| u.role == Role::Full) {
            return Err((
                CONFLICT,
                "Нужен хотя бы один пользователь с полным доступом",
            ));
        }
        let db = Database { version: 1, users };
        let data = serde_json::to_value(&db).map_err(|_| UNAVAILABLE)?;
        crate::native::save(self.path.to_str().ok_or(UNAVAILABLE)?, &data)
            .map_err(|_| UNAVAILABLE)?;
        a.users = db.users;
        self.sessions
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .retain(|_, s| s.name != changed);
        if a.code.take().is_some() {
            self.setup.store(false, Ordering::Release);
            let _ = fs::remove_file(&self.code_path);
        }
        Ok(())
    }
    fn issue(
        &self,
        req: &Request,
        peer: IpAddr,
        user: &User,
        key: String,
    ) -> Checked<(Value, String)> {
        let mut sessions = self.sessions.lock().map_err(|_| UNAVAILABLE)?;
        let now = Instant::now();
        sessions.retain(|_, s| s.expires > now);
        if let Some(old) = token(req) {
            sessions.remove(old);
        }
        if sessions.len() >= 128 {
            if let Some(old) = sessions
                .iter()
                .min_by_key(|(_, s)| s.expires)
                .map(|(k, _)| k.clone())
            {
                sessions.remove(&old);
            }
        }
        sessions.insert(
            key.clone(),
            Session {
                peer,
                host: req.host.to_owned(),
                expires: now + TTL,
                name: user.name.clone(),
                role: user.role,
            },
        );
        Ok((
            json!({"ok":true,"user":user.public()}),
            cookie(req, &key, TTL.as_secs()),
        ))
    }
    fn action(
        &self,
        req: &Request,
        peer: IpAddr,
        op: &str,
        body: &[u8],
    ) -> Checked<(Value, String)> {
        if !req.auth_header || req.host.is_empty() {
            return Err((FORBIDDEN, "Обновите страницу"));
        }
        if op == "logout" {
            if let Some(old) = token(req) {
                self.sessions.lock().map_err(|_| UNAVAILABLE)?.remove(old);
            }
            return Ok((json!({"ok":true}), cookie(req, "", 0)));
        }
        let mut a = self.accounts.try_lock().map_err(|_| BUSY)?;
        let input: Input =
            serde_json::from_slice(body).map_err(|_| (BAD, "Проверьте поля формы"))?;
        let name = input.name.trim();
        let pos = a
            .users
            .iter()
            .position(|u| u.name.eq_ignore_ascii_case(name));
        if matches!(op, "setup" | "login") {
            if (op == "setup") != a.code.is_some() {
                return Err((CONFLICT, "Обновите страницу и войдите в панель"));
            }
            let now = Instant::now();
            a.failures
                .retain(|(at, _)| now.duration_since(*at) < Duration::from_secs(60));
            if a.failures.len() >= 30
                || a.failures.iter().filter(|(_, ip)| *ip == peer).count() >= 5
            {
                return Err(BUSY);
            }
            let key = B64.encode(random::<32>()?);
            if let Some(code) = &a.code {
                if input.code.trim() != code {
                    a.failures.push((now, peer));
                    return Err((FORBIDDEN, "Неверный код установки"));
                }
                let user = User::new(name, Role::Full, &input.password)?;
                self.commit(&mut a, vec![user.clone()], name)?;
                return self.issue(req, peer, &user, key);
            }
            // Even an unknown login performs one verification.
            let user = &a.users[pos.unwrap_or(0)];
            if !user.matches(&input.password) || pos.is_none() {
                a.failures.push((now, peer));
                return Err(INVALID);
            }
            let reply = self.issue(req, peer, user, key)?;
            a.failures.retain(|(_, ip)| *ip != peer);
            return Ok(reply);
        }
        let me = self
            .identity(req, peer)
            .filter(|i| i.role == Role::Full)
            .ok_or((FORBIDDEN, "Требуется полный доступ"))?;
        let mut users = a.users.clone();
        let mut renew = None;
        let changed = match op {
            "create" => {
                if pos.is_some() {
                    return Err((CONFLICT, "Это имя уже занято"));
                }
                if users.len() >= LIMIT {
                    return Err((CONFLICT, "Достигнут предел пользователей"));
                }
                users.push(User::new(
                    name,
                    input.role.ok_or((BAD, "Выберите уровень доступа"))?,
                    &input.password,
                )?);
                name.to_owned()
            }
            "update" | "delete" => {
                let i = pos.ok_or((CONFLICT, "Пользователь не найден"))?;
                let who = users[i].name.clone();
                let role = input.role.unwrap_or(users[i].role);
                if who == me.name && (op == "delete" || role != Role::Full) {
                    return Err((
                        CONFLICT,
                        "Нельзя удалить себя или понизить собственные права",
                    ));
                }
                if op == "delete" {
                    users.remove(i);
                } else if !input.password.is_empty() {
                    users[i] = User::new(&who, role, &input.password)?;
                    if who == me.name {
                        renew = Some((users[i].clone(), B64.encode(random::<32>()?)));
                    }
                } else if users[i].role != role {
                    users[i].role = role;
                } else {
                    return Err((BAD, "Укажите новый пароль или измените уровень доступа"));
                }
                who
            }
            _ => return Err(("404 Not Found", "Нет такого метода")),
        };
        self.commit(&mut a, users, &changed)?;
        if let Some((user, key)) = renew {
            return self.issue(req, peer, &user, key);
        }
        Ok((json!({"ok":true}), String::new()))
    }
    pub fn handle(
        &self,
        w: &mut impl Write,
        req: &Request,
        peer: IpAddr,
        op: &str,
        body: &[u8],
    ) -> io::Result<()> {
        if req.post {
            return match self.action(req, peer, op, body) {
                Ok((v, h)) => send(
                    w,
                    "200 OK",
                    "application/json; charset=utf-8",
                    &format!("Cache-Control: no-store\r\n{h}"),
                    v.to_string().as_bytes(),
                ),
                Err((status, msg)) => send_json(w, status, json!({"ok":false,"message":msg})),
            };
        }
        let user = self.identity(req, peer);
        match op {
            "session" => send_json(
                w,
                "200 OK",
                json!({"ok":true,"setup":self.pending(),"container":self.pending().then(|| &crate::install_profile::current().container),"wizard":self.pending() && self.wizard_pending(),"peer":peer,
                "user":user.map(|i|json!({"name":i.name,"role":i.role}))}),
            ),
            "users" => {
                let Ok(a) = self.accounts.try_lock() else {
                    return failure(w, BUSY.0);
                };
                if self.identity(req,peer).is_none() {
                    return failure(w, FORBIDDEN);
                }
                send_json(
                    w,
                    "200 OK",
                    json!({"ok":true,"users":a.users.iter().map(User::public).collect::<Vec<_>>()}),
                )
            }
            "overview" if !self.pending() && req.target == "/api/auth/overview" => {
                super::overview::dashboard(w, peer)
            }
            "lookup" if !self.pending() => {
                super::overview::lookup(w, peer, req.target.split_once('?').map_or("", |(_, q)| q))
            }
            "entries" if !self.pending() => {
                super::overview::entries(w, peer, req.target.split_once('?').map_or("", |(_, q)| q))
            }
            "home" | "view" | "stats" if !self.pending() => {
                let query = req.target.split_once('?').map_or("", |(_, q)| q);
                let ip = if query.is_empty() {
                    peer
                } else if user.is_some() {
                    let Some(ip) = query
                        .strip_prefix("ip=")
                        .and_then(|v| v.parse::<std::net::Ipv4Addr>().ok())
                    else {
                        return failure(w, BAD);
                    };
                    IpAddr::V4(ip)
                } else {
                    return failure(w, FORBIDDEN);
                };
                super::overview::respond(w, ip, user.is_some(), op)
            }
            _ => failure(w, FORBIDDEN),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    name: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
    role: Option<Role>,
}
fn cookie(req: &Request, key: &str, age: u64) -> String {
    let secure = if req.secure { "; Secure" } else { "" };
    format!("Set-Cookie: uvpnc_session={key}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict{secure}\r\n")
}

#[test]
fn new_password_policy_counts_characters_and_preserves_legacy_login() {
    for password in ["Abcdefg1", "Пароль42", "Ab3456789012345🙂"] {
        assert!(valid_new_password(password));
    }
    for password in ["Abcdef1", "Ab345678901234567", "abcdefgh1", "ABCDEFG1", "UpperAndLower", "12345678"] {
        assert!(!valid_new_password(password));
    }
    let old = "existing long password";
    let salt = [7u8; 16];
    let mut hash = [0; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, rounds(), &salt, old.as_bytes(), &mut hash);
    let account = User {
        name: "existing".into(),
        role: Role::Full,
        salt: B64.encode(salt),
        pbkdf2_sha256: B64.encode(hash),
    };
    assert!(!valid_new_password(old));
    assert!(account.matches(old));
}

#[test]
fn session_requires_matching_host_peer_and_an_unexpired_token() {
    let a = Access {
        path: PathBuf::new(),
        code_path: PathBuf::new(),
        accounts: Mutex::new(Accounts {
            users: vec![],
            code: None,
            failures: vec![],
        }),
        sessions: Mutex::new(HashMap::new()),
        setup: AtomicBool::new(false),
    };
    let peer = "10.0.0.11".parse().unwrap();
    let other = "10.0.0.12".parse().unwrap();
    let key = B64.encode(random::<32>().unwrap());
    let head = format!(
        "GET / HTTP/1.1\r\nHost: panel:9091\r\nCookie: ui_language=en; uvpnc_session={key}\r\n\r\n"
    );
    let request = super::parse(head.as_bytes(), peer).unwrap();
    let u = User {
        name: "demo".into(),
        role: Role::Full,
        salt: String::new(),
        pbkdf2_sha256: String::new(),
    };
    a.issue(&request, peer, &u, key.clone()).unwrap();
    assert!(a.identity(&request, peer).is_some());
    assert!(a.identity(&request, other).is_none());
    let changed = head.replace("panel:9091", "other:9091");
    assert!(a
        .identity(&super::parse(changed.as_bytes(), peer).unwrap(), peer)
        .is_none());
    a.sessions.lock().unwrap().get_mut(&key).unwrap().expires = Instant::now();
    assert!(a.identity(&request, peer).is_none());
}
