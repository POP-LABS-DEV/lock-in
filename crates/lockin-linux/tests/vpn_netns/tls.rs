//! TLS client helpers, including a Firefox-style hello with ECH grease.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

pub fn https_get(host: &str, port: u16, server_name: &str, cert_pem: &[u8]) -> String {
    let stream = TcpStream::connect((host, port)).expect("https connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    let mut roots = rustls::RootCertStore::empty();
    let mut reader = std::io::BufReader::new(cert_pem);
    for cert in rustls_pemfile::certs(&mut reader) {
        roots.add(cert.expect("cert")).expect("root");
    }
    let _ = rustls::crypto::ring::default_provider().install_default();
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(server_name.to_owned()).expect("name");
    let conn = rustls::ClientConnection::new(Arc::new(config), name).expect("client");
    let mut tls = rustls::StreamOwned::new(conn, stream);
    write!(
        tls,
        "GET / HTTP/1.1\r\nHost: {server_name}\r\nConnection: close\r\n\r\n"
    )
    .expect("write");
    let mut body = Vec::new();
    match tls.read_to_end(&mut body) {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof && !body.is_empty() => {}
        Err(err) => panic!("read: {err}"),
    }
    String::from_utf8_lossy(&body).into_owned()
}

/// Minimal TLS 1.2 ClientHello. `ech` adds extension 0xfe0d. `sni` may be empty.
pub fn client_hello(sni: &str, ech: bool) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&[0x03, 0x03]);
    body.extend_from_slice(&[0x11; 32]);
    body.push(0);
    body.extend_from_slice(&[0x00, 0x02, 0x00, 0x2f]);
    body.extend_from_slice(&[0x01, 0x00]);
    let mut ext = Vec::new();
    if !sni.is_empty() {
        let host = sni.as_bytes();
        let mut list = Vec::new();
        list.push(0);
        list.extend_from_slice(&(host.len() as u16).to_be_bytes());
        list.extend_from_slice(host);
        let mut sni_ext = Vec::new();
        sni_ext.extend_from_slice(&(list.len() as u16).to_be_bytes());
        sni_ext.extend_from_slice(&list);
        ext.extend_from_slice(&0u16.to_be_bytes());
        ext.extend_from_slice(&(sni_ext.len() as u16).to_be_bytes());
        ext.extend_from_slice(&sni_ext);
    }
    if ech {
        // NSS GREASE uses outer type 0x00 and real HPKE suite ids, not GREASE ids.
        let ech = [0x00, 0x00, 0x01, 0x00, 0x01];
        ext.extend_from_slice(&0xfe0du16.to_be_bytes());
        ext.extend_from_slice(&(ech.len() as u16).to_be_bytes());
        ext.extend_from_slice(&ech);
    }
    body.extend_from_slice(&(ext.len() as u16).to_be_bytes());
    body.extend_from_slice(&ext);
    let mut handshake = vec![0x01, 0, 0, 0];
    let len = body.len();
    handshake[2] = ((len >> 8) & 0xff) as u8;
    handshake[3] = (len & 0xff) as u8;
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01, 0, 0];
    record[3] = ((handshake.len() >> 8) & 0xff) as u8;
    record[4] = (handshake.len() & 0xff) as u8;
    record.extend_from_slice(&handshake);
    record
}

pub fn send_hello(host: &str, port: u16, hello: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect((host, port))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(hello)?;
    let mut buf = vec![0u8; 64];
    match stream.read(&mut buf) {
        Ok(0) => Ok(Vec::new()),
        Ok(n) => Ok(buf[..n].to_vec()),
        Err(err) => Err(err),
    }
}
