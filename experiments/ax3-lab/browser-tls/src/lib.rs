//! A single rustls connection per WebAssembly instance. The caller pumps
//! opaque records to/from the panel, and owns the plaintext and timers.
use rustls::{ClientConfig, ClientConnection, RootCertStore};
use std::cell::RefCell;
use std::io::{Read, Write};

const CAP: usize = 65536;
thread_local! {
    static BUFFER: RefCell<[u8; CAP]> = const { RefCell::new([0; CAP]) };
    static TLS: RefCell<Option<ClientConnection>> = const { RefCell::new(None) };
}

#[no_mangle]
pub extern "C" fn buffer() -> *mut u8 {
    BUFFER.with(|b| b.borrow_mut().as_mut_ptr())
}

fn connection() -> Option<ClientConnection> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    #[allow(deprecated)]
    let mut provider = rustls::crypto::ring::default_provider();
    // Portable software cipher in a browser with no native AES instructions.
    provider
        .cipher_suites
        .sort_by_key(|s| s.suite() != rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256);
    let mut config = ClientConfig::builder_with_provider(provider.into())
        .with_safe_default_protocol_versions()
        .ok()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    ClientConnection::new(config.into(), "speed.cloudflare.com".try_into().ok()?).ok()
}

#[no_mangle]
pub extern "C" fn tls(op: u32, length: usize) -> i32 {
    if length > CAP {
        return -1;
    }
    TLS.with(|cell| {
        BUFFER.with(|buf| {
            let mut slot = cell.borrow_mut();
            if op == 0 {
                *slot = connection();
            }
            let Some(c) = slot.as_mut() else { return -1 };
            let mut a = buf.borrow_mut();
            match op {
                0 => 0,
                1 => c.write_tls(&mut &mut a[..]).map_or(-1, |n| n as i32),
                2 => {
                    let Ok(n) = c.read_tls(&mut &a[..length]) else {
                        return -1;
                    };
                    if c.process_new_packets().is_err() {
                        return -2;
                    }
                    n as i32
                }
                3 => match c.reader().read(&mut a[..]) {
                    Ok(n) => n as i32,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => 0,
                    Err(_) => -1,
                },
                4 if !c.is_handshaking() => c.writer().write(&a[..length]).map_or(-1, |n| n as i32),
                5 => i32::from(!c.is_handshaking()),
                _ => -1,
            }
        })
    })
}
