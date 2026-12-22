//! Transport shared by the GitHub version catalog and verified release downloads.
use super::Checked;
use std::time::{Duration, Instant};
use ureq::unversioned::transport::DefaultConnector;

#[cfg(target_os = "linux")]
mod dns;

#[cfg(target_os = "linux")]
use dns::GithubResolver;
#[cfg(not(target_os = "linux"))]
use crate::fetch::External as GithubResolver;

type Reply = ureq::http::Response<ureq::Body>;
const LIMIT: &str = "GitHub ограничил частоту запросов. Повторите проверку позже";
const DNS: &str = "DNS не вернул доступный публичный адрес GitHub";
const TIMEOUT: &str = "Превышено время ожидания ответа GitHub";
const TLS: &str = "Не удалось установить защищённое соединение с GitHub";
const CONNECTION: &str = "Соединение с GitHub не установлено или прервано";
const UNAVAILABLE: &str = "Сервис GitHub временно недоступен";

fn failure(err: &ureq::Error) -> (&'static str, bool) {
    use ureq::Error::*;
    match err {
        HostNotFound | Timeout(ureq::Timeout::Resolve) => (DNS, true),
        Timeout(_) => (TIMEOUT, true),
        Tls(_) | Rustls(_) => (TLS, false),
        Io(_) | ConnectionFailed => (CONNECTION, true),
        _ => ("Ошибка запроса к GitHub", false),
    }
}

fn status(code: u16, headers: &ureq::http::HeaderMap) -> Option<(&'static str, bool)> {
    let wait = headers.contains_key("retry-after");
    match code {
        403 if wait || headers.get("x-ratelimit-remaining").is_some_and(|v| v == "0") =>
            Some((LIMIT, false)),
        429 => Some((LIMIT, false)),
        403 => Some(("GitHub отклонил запрос (HTTP 403)", false)),
        404 => Some(("Выпуск или файл не найден на GitHub (HTTP 404)", false)),
        500 | 502..=504 => Some((UNAVAILABLE, !wait)),
        400..=599 => Some(("GitHub вернул ошибку HTTP", false)),
        _ => None,
    }
}

// Retry only a failed GET before its body has been handed to the caller.
// The second attempt shares the original deadline. Never replay an install.
fn request<T>(budget: Duration, mut send: impl FnMut(Duration) -> Result<T, (&'static str, bool)>) -> Checked<T> {
    let start = Instant::now();
    let delay = Duration::from_millis(300);
    match send(budget) {
        Err((_, true)) if start.elapsed() + delay < budget => {
            std::thread::sleep(delay);
            let remaining = budget.checked_sub(start.elapsed()).ok_or(TIMEOUT)?;
            send(remaining).map_err(|e| e.0)
        }
        result => result.map_err(|e| e.0),
    }
}

pub(crate) fn get(url: &str, seconds: u64, etag: Option<&str>) -> Checked<Reply> {
    request(Duration::from_secs(seconds), |remaining| {
        let cfg = ureq::Agent::config_builder()
            .proxy(None)
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(remaining))
            .build();
        let agent = ureq::Agent::with_parts(cfg, DefaultConnector::default(), GithubResolver);
        let mut req = agent.get(url).header("User-Agent", "Universal-VPN-Core");
        if url.starts_with("https://api.github.com/") {
            req = req.header("Accept", "application/vnd.github+json");
            if let Some(tag) = etag {
                req = req.header("If-None-Match", tag);
            }
        } else {
            req = req.header("Accept-Encoding", "identity");
        }
        let response = req.call().map_err(|e| failure(&e))?;
        if let Some(error) = status(response.status().as_u16(), response.headers()) {
            return Err(error);
        }
        Ok(response)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_once_with_remaining_time_and_never_repeat_permanent_errors() {
        let budget = Duration::from_secs(8);
        let mut calls = 0;
        let answer = request(budget, |left| {
            calls += 1;
            if calls == 1 { return Err(failure(&ureq::Error::HostNotFound)); }
            assert!(left < budget);
            Ok(304)
        });
        assert_eq!(answer, Ok(304));
        assert_eq!(calls, 2);
        let mut attempts = 0;
        assert_eq!(request::<()>(budget, |_| {
            attempts += 1;
            Err((CONNECTION, true))
        }), Err(CONNECTION));
        assert_eq!(attempts, 2);
        for err in [(LIMIT, false), failure(&ureq::Error::Tls("invalid certificate"))] {
            let mut count = 0;
            assert_eq!(request::<()>(budget, |_| { count += 1; Err(err) }), Err(err.0));
            assert_eq!(count, 1);
        }
    }

    #[test]
    fn distinguish_quota_from_forbidden_and_honor_retry_after() {
        let mut headers = ureq::http::HeaderMap::new();
        for code in [200, 302, 304] { assert_eq!(status(code, &headers), None); }
        assert_eq!(status(429, &headers), Some((LIMIT, false)));
        assert_ne!(status(403, &headers).unwrap().0, LIMIT);
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        assert_eq!(status(403, &headers), Some((LIMIT, false)));
        assert_eq!(status(503, &headers), Some((UNAVAILABLE, true)));
        headers.insert("retry-after", "100".parse().unwrap());
        assert_eq!(status(503, &headers), Some((UNAVAILABLE, false)));
    }
}
