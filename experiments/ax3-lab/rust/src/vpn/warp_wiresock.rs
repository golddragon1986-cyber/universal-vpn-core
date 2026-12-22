//! WireSock's Id/Ip/Ib dialect doesn't supply an AWG I1. Build a QUIC v1
//! Initial locally with the chosen hostname. This is a rustls ClientHello,
//! not a reproduction of WireSock's curl TLS fingerprint. No socket is opened.
use super::{Checked, INVALID};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::{pki_types::ServerName, quic, ClientConfig, RootCertStore, Side};
use std::fmt::Write;

pub(super) fn initial(domain: &str) -> Checked<String> {
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') {
        return Err(INVALID);
    }
    let name = ServerName::try_from(domain.to_owned()).map_err(|_| INVALID)?;
    if !matches!(name, ServerName::DnsName(_)) {
        return Err(INVALID);
    }
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = ClientConfig::builder_with_provider(provider.into())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| INVALID)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h3".to_vec()];
    let version = quic::Version::V1;
    let mut client = quic::ClientConnection::new(config.into(), version, name, vec![0x0f, 0])
        .map_err(|_| INVALID)?;
    let mut hello = Vec::new();
    client.write_hs(&mut hello);
    let mut id = [0; 8];
    SystemRandom::new().fill(&mut id).map_err(|_| INVALID)?;
    let keys = rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .and_then(|s| s.quic_suite())
        .ok_or(INVALID)?
        .keys(&id, Side::Client, version)
        .local;
    // RFC 9000: long header, empty token, one byte packet number, CRYPTO frame.
    let mut head = vec![0xc0, 0, 0, 0, 1, 8];
    head.extend_from_slice(&id);
    head.extend_from_slice(&[0, 0]);
    let len = 1200 - head.len() - 2;
    head.extend_from_slice(&(0x4000 | len as u16).to_be_bytes());
    let pn = head.len();
    head.push(0);
    let mut body = vec![0x06, 0];
    if hello.is_empty() || hello.len() + 4 + keys.packet.tag_len() + 1 > len {
        return Err(INVALID);
    }
    body.extend_from_slice(&(0x4000 | hello.len() as u16).to_be_bytes());
    body.extend_from_slice(&hello);
    body.resize(len - 1 - keys.packet.tag_len(), 0);
    let tag = keys
        .packet
        .encrypt_in_place(0, &head, &mut body)
        .map_err(|_| INVALID)?;
    body.extend_from_slice(tag.as_ref());
    let (header, number) = head.split_at_mut(pn);
    keys.header
        .encrypt_in_place(
            &body[3..3 + keys.header.sample_len()],
            &mut header[0],
            number,
        )
        .map_err(|_| INVALID)?;
    let mut result = String::from("<b 0x");
    for byte in head.iter().chain(&body) {
        write!(&mut result, "{byte:02x}").map_err(|_| INVALID)?
    }
    result.push('>');
    Ok(result)
}
