//! PID 1 watches the panel and core. Re-exec only the panel for panel updates,
//! keeping the running Mihomo and its TUN. Changes of core restart both.
use super::*;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}
fn stopping() -> bool {
    STOP.load(Ordering::Relaxed)
}
fn wait() {
    thread::sleep(Duration::from_millis(250))
}
// Supervision survives an exec of PID 1. Children stay in their own
// process groups and keep their PIDs (including an untouched Mihomo).
#[derive(Clone, Copy)]
struct Service(libc::pid_t);
impl Service {
    fn running(&self) -> bool {
        // SAFETY: wait only for this direct child, without retaining its status.
        loop {
            let rc = unsafe { libc::waitpid(self.0, std::ptr::null_mut(), libc::WNOHANG) };
            if rc >= 0 {
                return rc == 0;
            }
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return false;
            }
        }
    }
    fn adopt(s: &str) -> Checked<Self> {
        let id = s.parse::<libc::pid_t>().map_err(|_| BAD)?;
        // SAFETY: getpgid only reads a kernel identifier.
        if id <= 1 || unsafe { libc::getpgid(id) } != id {
            return Err(BAD);
        }
        let status = fs::read_to_string(format!("/proc/{id}/status")).map_err(|_| BAD)?;
        if !status
            .lines()
            .any(|l| l.strip_prefix("PPid:").is_some_and(|p| p.trim() == "1"))
        {
            return Err(BAD);
        }
        Ok(Self(id))
    }
}
const HANDOVER: &str = "UVPNC_WATCH_HANDOVER";
fn process(executable: &Path, args: &[&str]) -> Checked<Service> {
    Command::new(executable)
        .env_remove(HANDOVER)
        .env("UVPNC_WATCH_RAM", "1")
        .env("UVPNC_WATCH_RESTART", "1")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|child| Service(child.id() as libc::pid_t))
        .map_err(|_| "Не удалось запустить компонент")
}
fn running(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}
fn terminate_service(child: Service) {
    // A crashed panel may still have clients in its process group.
    // SAFETY: this is a dedicated group started by process() or adopted from PID 1.
    unsafe {
        libc::kill(-child.0, libc::SIGTERM);
    }
    let start = Instant::now();
    while child.running() && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(50));
    }
    unsafe {
        libc::kill(-child.0, libc::SIGKILL);
        libc::waitpid(child.0, std::ptr::null_mut(), 0);
    }
}
fn terminate(child: &mut Child) {
    // The panel owns its sidecar clients. Stop the whole isolated process group.
    let group = -(child.id() as i32);
    unsafe {
        libc::kill(group, libc::SIGTERM);
    }
    let start = Instant::now();
    while running(child) && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(50))
    }
    unsafe {
        libc::kill(group, libc::SIGKILL);
    }
    let _ = child.wait();
}
const ABI_REJECTED: &str = "Несовместимая сборка";
const PROBE_TIMEOUT: &str = "Истекло время проверки совместимости";
fn rejection(error: &str) -> &'static str {
    match error {
        ABI_REJECTED => "CMP_ABI",
        PROBE_TIMEOUT => "CMP_PROBE_TIMEOUT",
        IO => "CMP_WRITE",
        _ => "CMP_REJECTED",
    }
}
fn preflight(job: &Job) -> Checked<()> {
    let path = job.input();
    let option = if job.component == Kind::Panel {
        // A pre-REDIRECT panel can report ready while silently omitting the
        // redir listener on the next apply. Check before creating the journal.
        if crate::tcp_ingress::enabled() {
            "native-redirect-abi"
        } else {
            "native-abi"
        }
    } else {
        "-v"
    };
    let mut child = Command::new(path)
        .arg(option)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| BAD)?;
    let start = Instant::now();
    while running(&mut child) {
        if stopping() || start.elapsed() > Duration::from_secs(8) {
            terminate(&mut child);
            return Err(if stopping() { BUSY } else { PROBE_TIMEOUT });
        }
        thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().map_err(|_| BAD)?;
    let version = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || !compatible(job.component, version.trim()) {
        return Err(ABI_REJECTED);
    }
    Ok(())
}
#[derive(Default)]
struct Services {
    panel: Option<Service>,
    core: Option<Service>,
}
impl Services {
    fn start(&mut self) -> Checked<()> {
        self.start_from(None)
    }
    fn start_from(&mut self, trial: Option<(Kind, &Path)>) -> Checked<()> {
        let binary = |k: Kind| match trial {
            Some((kind, path)) if kind == k => path,
            _ => k.live(),
        };
        if self.core.is_none() {
            self.core = Some(process(
                binary(Kind::Mihomo),
                &["-d", "/etc/mihomo", "-f", "/etc/mihomo/native/run.json"],
            )?);
        }
        let _ = fs::remove_file(READY);
        self.panel = Some(process(binary(Kind::Panel), &["native"])?);
        Ok(())
    }
    fn alive(&mut self) -> bool {
        self.panel.as_ref().is_some_and(Service::running)
            && self.core.as_ref().is_some_and(Service::running)
    }
    fn pause(&mut self, core: bool) {
        if let Some(p) = self.panel.take() {
            terminate_service(p);
        }
        if core {
            if let Some(p) = self.core.take() {
                let _ = crate::meter::flush();
                terminate_service(p);
            }
        }
        while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
    }
    fn healthy(&mut self) -> bool {
        let start = Instant::now();
        let Some(panel) = self.panel.as_ref() else {
            return false;
        };
        let wanted = panel.0.to_string();
        let mut checks = 0;
        while !stopping() && start.elapsed() < Duration::from_secs(55) && self.alive() {
            // The child writes its PID only after routes, selected profile, DNS,
            // sidecars and HTTP listener have all been initialized.
            if fs::read_to_string(READY).ok().as_deref() == Some(&wanted) {
                checks += 1;
                if checks >= 6 {
                    return crate::native::query("/connections/uvpnc-meter").is_ok_and(|value| {
                        value["session"].as_str().is_some_and(|s| s.len() == 36)
                    }) && self.alive();
                }
            }
            wait();
        }
        false
    }
    fn restart(&mut self, request: &str) -> Checked<()> {
        self.pause(true);
        let healthy = !stopping() && self.start().is_ok() && self.healthy();
        if !healthy && !stopping() {
            self.pause(true);
            self.start()?;
        }
        let report = json!({"component":"mihomo","request":request,
            "result":if healthy {"restarted"} else {"failed"}});
        write(
            &Path::new(DIR).join("result"),
            report.to_string().as_bytes(),
        )
    }
    fn exchange(&mut self, job: &Job) -> Checked<()> {
        job.verify()?;
        preflight(job)?;
        if stopping() {
            return Err(BUSY);
        }
        if job.ram {
            return self.exchange_ram(job);
        }
        let k = job.component;
        replace(k.live(), &k.slot("rescue"))?;
        write(&journal(), &serde_json::to_vec(job).map_err(|_| IO)?)?;
        self.pause(k == Kind::Mihomo);
        let ok = replace(&job.input(), k.live())
            .and_then(|_| {
                if digest(k.live())? != job.digest {
                    return Err(BAD);
                }
                self.start()
            })
            .is_ok()
            && self.healthy();
        if ok {
            return complete(job, true);
        }
        // A bad panel must not interrupt a still healthy data plane.
        let stop_core = k == Kind::Mihomo || !self.core.as_ref().is_some_and(Service::running);
        self.pause(stop_core);
        complete(job, false)?;
        if !stopping() {
            self.start()?
        }
        Ok(())
    }
}
mod memory;
impl Drop for Services {
    fn drop(&mut self) {
        self.pause(true);
        let _ = fs::remove_file(WATCH);
    }
}

pub(crate) fn supervise() -> Checked<()> {
    if !crate::native::enabled() || std::process::id() != 1 {
        return Err("Запускайте под контролем контейнера");
    }
    unsafe {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(sig, stop as *const () as libc::sighandler_t);
        }
    }
    fs::create_dir_all(DIR).map_err(|_| IO)?;
    let _ = low::dir(0);
    if journal().exists() {
        complete(&read_job(&journal())?, false)?;
    }
    let mut pair = match std::env::var(HANDOVER) {
        Ok(value) => Services::adopt(&value)?,
        Err(_) => {
            let _ = fs::remove_file(REQUEST);
            fs::write(WATCH, std::process::id().to_string()).map_err(|_| IO)?;
            if !Command::new(PANEL)
                .arg("native-prepare")
                .status()
                .map_err(|_| IO)?
                .success()
            {
                return Err("Ошибка подготовки конфигурации");
            }
            let mut pair = Services::default();
            pair.start()?;
            pair
        }
    };
    while !stopping() && pair.alive() {
        if Path::new(REQUEST).exists() {
            // Let the response reach the browser before restarting the HTTP server.
            wait();
            let path = Path::new(REQUEST);
            // Never stop working services because a control file is malformed.
            let data: Value = regular(path, 1024)
                .ok()
                .and_then(|_| fs::read(path).ok())
                .and_then(|body| serde_json::from_slice(&body).ok())
                .unwrap_or(Value::Null);
            if let Some(id) = data["restart"]
                .as_str()
                .filter(|s| s.parse::<u128>().is_ok())
            {
                pair.restart(id)?;
            } else if let Ok(job) = read_job(path) {
                let outcome = pair.exchange(&job);
                if job.ram {
                    if let Err(e) = outcome {
                        record_detail(
                            &job,
                            if e == low::RESTORE {
                                "restore_failed"
                            } else {
                                "rejected"
                            },
                            Some(rejection(e)),
                        )?;
                    }
                    if outcome != Err(low::RESTORE) {
                        memory::clear_input(&job);
                    }
                } else if let Err(e) = outcome {
                    if journal().exists() {
                        pair.pause(true);
                        complete(&job, false)?;
                        pair.start()?;
                    } else {
                        record_detail(&job, "rejected", Some(rejection(e)))?;
                    }
                }
            }
            fs::remove_file(REQUEST).map_err(|_| IO)?;
            pair.resume_disk();
        }
        wait();
    }
    if stopping() {
        Ok(())
    } else {
        Err("Остановился процесс панели или Mihomo")
    }
}
