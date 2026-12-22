//! Public downloads never share the RouterOS client or its trust roots.
use std::{collections::BTreeMap, net::IpAddr, time::Duration};
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};

#[derive(Debug)]
pub(crate) struct External;

pub(crate) fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => !matches!(
            ip.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 168, ..]
                | [192, 0, 0 | 2, _]
                | [192, 88, 99, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(ip) => {
            (ip.segments()[0] & 0xe000) == 0x2000
                && !matches!(ip.segments(), [0x2001, 0 | 0xdb8, ..] | [0x2002, ..])
        }
    }
}

// The only proxy used by GeoDAT is the existing loopback SELECTOR listener.
// Keep target resolution local so the public-address check applies to each redirect.
const SELECTED: &str = "socks5://127.0.0.1:19074";
impl Resolver for External {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        config: &ureq::config::Config,
        t: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if uri.scheme_str() == Some("socks5")
            && uri.authority().is_some_and(|a| a.as_str() == "127.0.0.1:19074")
        {
            let mut addr = self.empty();
            addr.push(([127, 0, 0, 1], 19074).into());
            return Ok(addr);
        }
        let set = DefaultResolver::default().resolve(uri, config, t)?;
        let mut result = self.empty();
        for a in set.iter().filter(|a| public(a.ip())) {
            result.push(*a);
        }
        if result.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(result)
    }
}
pub type Response = (Vec<u8>, BTreeMap<String, String>);
pub fn get(url: &str, headers: &[(&str, &str)], limit: usize) -> Result<Response, &'static str> {
    download(url, headers, limit, false, None, false)
}
pub fn usage(url: &str, headers: &[(&str, &str)], limit: usize) -> Result<Response, &'static str> {
    download(url, headers, limit, true, None, false)
}
pub(crate) fn geodata(url: &str, limit: usize, route: &str, saving: bool) -> Result<Response, &'static str> {
    let proxy = match route {
        "DIRECT" | "" => None,
        "SELECTOR" => Some(ureq::Proxy::new(SELECTED).map_err(|_| "Нет основного маршрута")?),
        _ => return Err("Неизвестный маршрут загрузки GeoDAT"),
    };
    if saving {
        crate::storage::Target::Data.check(1)?;
    }
    download(url, &[], limit, false, proxy, saving)
}
fn download(
    url: &str,
    headers: &[(&str, &str)],
    limit: usize,
    usage_only: bool,
    proxy: Option<ureq::Proxy>,
    saving: bool,
) -> Result<Response, &'static str> {
    let mut uri = url::Url::parse(url).map_err(|_| "Проверьте адрес загрузки")?;
    let cfg = ureq::Agent::config_builder()
        .proxy(proxy)
        .https_only(true)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(50)))
        .build();
    let agent = ureq::Agent::with_parts(cfg, DefaultConnector::default(), External);
    let origin = uri.origin();
    for _ in 0..5 {
        if uri.scheme() != "https"
            || uri.host().is_none()
            || !uri.username().is_empty()
            || uri.password().is_some()
            || uri.fragment().is_some()
        {
            return Err("Нужен HTTPS-адрес без логина и пароля");
        }
        let mut req = agent.get(uri.as_str());
        if saving {
            req = req.header("accept-encoding", "identity");
        }
        for (name, value) in headers {
            if uri.origin() == origin
                || name.eq_ignore_ascii_case("user-agent")
                || name.eq_ignore_ascii_case("accept")
            {
                req = req.header(*name, *value);
            }
        }
        let mut r = req.call().map_err(|e| match e {
            ureq::Error::StatusCode(401 | 403) => "Провайдер отклонил запрос",
            ureq::Error::StatusCode(404) => "Файл не найден",
            ureq::Error::Timeout(_) => "Загрузка превысила таймаут",
            ureq::Error::HostNotFound => "Не найден публичный адрес сервера",
            _ => "Не удалось получить данные через HTTPS",
        })?;
        if r.status().is_redirection() {
            let next = r
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or("Нет адреса перенаправления")?;
            uri = uri.join(next).map_err(|_| "Проверьте перенаправление")?;
            continue;
        }
        if r.status().as_u16() != 200 {
            return Err("Неожиданный код ответа сервера");
        }
        let meta: BTreeMap<String, String> = r
            .headers()
            .iter()
            .filter_map(|(k, v)| {
                // Some providers send their title as raw UTF-8 rather than Base64.
                let value = if k.as_str().eq_ignore_ascii_case("profile-title") {
                    std::str::from_utf8(v.as_bytes()).ok()?.trim()
                } else {
                    v.to_str().ok()?
                };
                Some((k.as_str().to_lowercase(), value.to_string()))
            })
            .collect();
        // Some subscription providers keep counters in a comment in the body.
        if usage_only
            && meta
                .get("subscription-userinfo")
                .is_some_and(|s| !s.trim().is_empty())
        {
            return Ok((Vec::new(), meta));
        }
        if saving {
            use std::io::Read;
            // Check before consuming the body. Chunked/encoded responses
            // are bounded by the remaining budget even without a length.
            let size = meta.get("content-length").and_then(|v| v.parse::<u64>().ok());
            if size.is_some_and(|n| n > limit as u64) {
                return Err("Ответ повреждён или слишком велик");
            }
            let budget = crate::storage::Target::Data.check(size.unwrap_or(1))?;
            let mut payload = Vec::new();
            r.body_mut().as_reader().take(budget.min(limit as u64) + 1)
                .read_to_end(&mut payload).map_err(|_| "Ответ повреждён или слишком велик")?;
            if payload.len() > limit {
                return Err("Ответ повреждён или слишком велик");
            }
            crate::storage::Target::Data.check(payload.len() as u64)?;
            return Ok((payload, meta));
        }
        let bytes = r
            .body_mut()
            .with_config()
            .limit(limit as u64)
            .read_to_vec()
            .map_err(|_| "Ответ повреждён или слишком велик")?;
        return Ok((bytes, meta));
    }
    Err("Слишком много перенаправлений")
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geodata_checks_targets_and_only_accepts_named_routes() {
        assert!(ureq::Proxy::new(SELECTED).unwrap().resolve_target());
        assert!(geodata("https://127.0.0.1/", 128, "SELECTOR", false).is_err());
        assert!(geodata("https://example.org/", 128, "socks5://localhost", false).is_err());
        crate::storage::with_free(0, || {
            assert!(crate::storage::fatal(geodata("bad url", 128, "DIRECT", true).unwrap_err()));
            assert!(!crate::storage::fatal(geodata("bad url", 128, "DIRECT", false).unwrap_err()));
        });
    }
    #[test]
    fn deny_local_targets() {
        for s in [
            "127.0.0.1",
            crate::veth::current().gateway.as_str(),
            crate::veth::current().ip.as_str(),
            "169.254.169.254",
            "10.0.0.253",
            "198.18.11.1",
            "::1",
            "fc00::1",
            "::ffff:192.168.0.1",
        ] {
            assert!(!public(s.parse().unwrap()))
        }
        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(get("http://example.org", &[], 20).is_err());
    }
}
