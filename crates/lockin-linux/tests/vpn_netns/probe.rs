//! Connection probes used by the namespace cases.

use std::io::{Read, Write};
use std::net::{TcpStream, UdpSocket};
use std::time::Duration;

use super::client::{SITE, cmd_stdout};

pub fn wait_tcp_result(host: &str, port: u16) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::time::Instant::now() < deadline {
        let addr = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        if let Ok(parsed) = addr.parse()
            && TcpStream::connect_timeout(&parsed, Duration::from_millis(200)).is_ok()
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("timed out waiting for {host}:{port}"))
}

pub fn http_get(host: &str, port: u16) -> String {
    http_get_path(host, port, "/")
}

pub fn http_get_path(host: &str, port: u16, path: &str) -> String {
    let addr = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut stream =
        TcpStream::connect_timeout(&addr.parse().expect("addr"), Duration::from_secs(3))
            .unwrap_or_else(|err| panic!("connect {host}:{port}: {err}"));
    stream
        .set_read_timeout(Some(Duration::from_secs(8)))
        .expect("timeout");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {SITE}\r\nConnection: close\r\n\r\n"
    )
    .expect("write");
    let mut body = Vec::new();
    stream.read_to_end(&mut body).expect("read");
    String::from_utf8_lossy(&body).into_owned()
}

pub fn dns_query(server: &str, name: &str) -> Vec<u8> {
    dns_query_type(server, name, 1)
}

pub fn dns_query_type(server: &str, name: &str, qtype: u16) -> Vec<u8> {
    dns_query_at(server, 53, name, qtype)
}

fn dns_query_at(server: &str, port: u16, name: &str, qtype: u16) -> Vec<u8> {
    let socket = UdpSocket::bind("0.0.0.0:0").expect("dns socket");
    socket
        .set_read_timeout(Some(Duration::from_secs(4)))
        .expect("dns timeout");
    socket
        .send_to(&dns_question(name, qtype), (server, port))
        .expect("dns send");
    let mut buf = [0u8; 512];
    let (n, _) = socket.recv_from(&mut buf).expect("dns recv");
    buf[..n].to_vec()
}

pub fn dns_question(name: &str, qtype: u16) -> Vec<u8> {
    let mut out = vec![
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    for label in name.split('.') {
        out.push(u8::try_from(label.len()).unwrap());
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out.extend_from_slice(&qtype.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out
}

pub fn tcp_connects(host: &str, port: u16) -> bool {
    TcpStream::connect_timeout(
        &format!("{host}:{port}").parse().expect("addr"),
        Duration::from_secs(2),
    )
    .is_ok()
}

pub fn sockets_from(addr: &str) -> String {
    cmd_stdout("ss", &["-tan"])
        .lines()
        .filter(|line| line.contains(addr))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn ping_ok(host: &str) -> bool {
    super::client::run_cmd_ok("ping", &["-c", "1", "-W", "1", host])
}

pub fn ping6_ok(host: &str) -> bool {
    super::client::run_cmd_ok("ping", &["-6", "-c", "1", "-W", "1", host])
}

pub fn parse_a(answer: &[u8]) -> Option<String> {
    if answer.len() < 16 {
        return None;
    }
    let mut i = 12;
    while i < answer.len() {
        let len = answer[i] as usize;
        if len == 0 {
            i += 1;
            break;
        }
        i += 1 + len;
    }
    i += 4;
    while i + 12 <= answer.len() {
        if answer[i] & 0xc0 == 0xc0 {
            i += 2;
        } else {
            while i < answer.len() && answer[i] != 0 {
                i += 1 + answer[i] as usize;
            }
            i += 1;
        }
        if i + 10 > answer.len() {
            return None;
        }
        let qtype = u16::from_be_bytes([answer[i], answer[i + 1]]);
        let rdlen = u16::from_be_bytes([answer[i + 8], answer[i + 9]]) as usize;
        i += 10;
        if qtype == 1 && rdlen == 4 && i + 4 <= answer.len() {
            return Some(format!(
                "{}.{}.{}.{}",
                answer[i],
                answer[i + 1],
                answer[i + 2],
                answer[i + 3]
            ));
        }
        i += rdlen;
    }
    None
}

pub fn udp_echo(host: &str, port: u16) -> bool {
    let bind = if host.contains(':') {
        "[::]:0"
    } else {
        "0.0.0.0:0"
    };
    let Ok(socket) = UdpSocket::bind(bind) else {
        return false;
    };
    let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
    let dest = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    if socket.send_to(b"lockin-udp", &dest).is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    socket
        .recv_from(&mut buf)
        .map(|(n, _)| &buf[..n] == b"lockin-udp")
        .unwrap_or(false)
}

pub fn dns_rcode(answer: &[u8]) -> u8 {
    answer.get(3).copied().unwrap_or(0) & 0x0f
}
