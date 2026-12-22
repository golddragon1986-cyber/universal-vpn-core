//! On RouterOS, simultaneous A and AAAA queries on one musl socket can stall for
//! a retransmission interval. ureq's IpFamily filters only *after* getaddrinfo.
use crate::fetch::public;
use std::ffi::CString;
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc;
use ureq::unversioned::{
    resolver::{ResolvedSocketAddrs, Resolver},
    transport::NextTimeout,
};

#[derive(Debug)]
pub(super) struct GithubResolver;

fn ipv4(host: &str) -> Vec<SocketAddr> {
    let Ok(name) = CString::new(host) else { return Vec::new() };
    let mut addrs = Vec::new();
    // SAFETY: name is NUL terminated. getaddrinfo owns a linked list until
    // freeaddrinfo. Copy only AF_INET addresses of at least sockaddr_in size.
    unsafe {
        let mut hints: libc::addrinfo = std::mem::zeroed();
        hints.ai_family = libc::AF_INET;
        hints.ai_socktype = libc::SOCK_STREAM;
        let mut head = std::ptr::null_mut();
        if libc::getaddrinfo(name.as_ptr(), std::ptr::null(), &hints, &mut head) != 0 {
            return addrs;
        }
        let mut node = head;
        while let Some(item) = node.as_ref() {
            if item.ai_family == libc::AF_INET && !item.ai_addr.is_null()
                && item.ai_addrlen as usize >= std::mem::size_of::<libc::sockaddr_in>()
            {
                let addr = item.ai_addr.cast::<libc::sockaddr_in>().read_unaligned();
                let ip = Ipv4Addr::from(addr.sin_addr.s_addr.to_ne_bytes());
                addrs.push(SocketAddr::new(ip.into(), 443));
            }
            node = item.ai_next;
        }
        libc::freeaddrinfo(head);
    }
    addrs
}

fn lookup(host: &str) -> Result<ResolvedSocketAddrs, ureq::Error> {
    let mut found = ipv4(host);
    // Fall back to the system's dual-stack lookup if there is no A record.
    // Filter private addresses and FakeIP even for GitHub redirects.
    if found.is_empty() {
        found = (host, 443).to_socket_addrs().map_err(|_| ureq::Error::HostNotFound)?.collect();
    }
    let mut result = GithubResolver.empty();
    for addr in found.into_iter().filter(|a| public(a.ip())) {
        if result.try_push(addr).is_err() { break; }
    }
    if result.is_empty() { return Err(ureq::Error::HostNotFound); }
    Ok(result)
}

impl Resolver for GithubResolver {
    fn resolve(
        &self, uri: &ureq::http::Uri, _: &ureq::config::Config, timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if uri.scheme_str() != Some("https") || uri.port_u16().unwrap_or(443) != 443 {
            return Err(ureq::Error::HostNotFound);
        }
        let host = uri.host().ok_or(ureq::Error::HostNotFound)?.to_owned();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new().name("github-dns".into()).spawn(move || {
            let _ = tx.send(lookup(&host));
        })?;
        rx.recv_timeout(*timeout.after).map_err(|_| ureq::Error::Timeout(ureq::Timeout::Resolve))?
    }
}

#[cfg(test)]
#[test]
fn address_order_and_public_filter() {
    let result = lookup("140.82.121.6").unwrap();
    assert_eq!(result[0].to_string(), "140.82.121.6:443");
    for ip in ["127.0.0.1", "172.31.41.2", "198.18.3.7", "169.254.169.254"] {
        assert!(matches!(lookup(ip), Err(ureq::Error::HostNotFound)));
    }
}
