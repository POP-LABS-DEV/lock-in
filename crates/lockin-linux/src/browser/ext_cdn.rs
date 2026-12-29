//! Minimal localhost HTTP server (`127.0.0.1:8765`) serving the packaged Firefox `.xpi`,
//! Chromium `.crx`, and `updates.xml` to managed browser policies without requiring external internet.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::timeout;

use crate::browser::policy_writer::{
    EXT_CDN_PORT, resolve_chromium_ext_id, resolve_chromium_ext_version,
};

const CDN_MAX_IN_FLIGHT: usize = 32;
const CDN_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Serves read-only extension packages from `extensions_dir` on `127.0.0.1:8765`.
///
/// # Errors
/// Returns an IO error if the loopback port cannot be bound.
pub async fn run_extension_cdn(
    extensions_dir: PathBuf,
    port: u16,
    mut shutdown: watch::Receiver<bool>,
) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let limit = Arc::new(Semaphore::new(CDN_MAX_IN_FLIGHT));
    loop {
        tokio::select! {
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    continue;
                };
                let Ok(permit) = Arc::clone(&limit).try_acquire_owned() else {
                    continue;
                };
                let dir = extensions_dir.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = timeout(CDN_IO_TIMEOUT, serve_cdn_client(stream, dir, port)).await;
                });
            }
        }
    }
    Ok(())
}

async fn serve_cdn_client(mut stream: TcpStream, dir: PathBuf, port: u16) -> io::Result<()> {
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).await?;
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_path = parts.next().unwrap_or("/");
    let (status, content_type, body) = handle_route(&dir, raw_path, port);
    tracing::info!(
        method,
        path = raw_path,
        status,
        bytes = body.len(),
        "extension CDN request"
    );
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    if !method.eq_ignore_ascii_case("HEAD") {
        stream.write_all(&body).await?;
    }
    Ok(())
}

fn handle_route(dir: &Path, raw_path: &str, port: u16) -> (&'static str, &'static str, Vec<u8>) {
    let route = raw_path.split('?').next().unwrap_or(raw_path);
    match route {
        "/lockin-firefox.xpi" => match std::fs::read(dir.join("lockin-firefox.xpi")) {
            Ok(bytes) => ("200 OK", "application/x-xpinstall", bytes),
            Err(_) => ("404 Not Found", "text/plain", b"missing xpi".to_vec()),
        },
        "/lockin-chromium.crx" => match std::fs::read(dir.join("lockin-chromium.crx")) {
            Ok(bytes) => ("200 OK", "application/x-chrome-extension", bytes),
            Err(_) => ("404 Not Found", "text/plain", b"missing crx".to_vec()),
        },
        "/updates.xml" => {
            let ext_id = resolve_chromium_ext_id(dir);
            let version = resolve_chromium_ext_version(dir);
            let xml = render_updates_xml(&ext_id, &version, port);
            ("200 OK", "application/xml", xml.into_bytes())
        }
        _ => ("404 Not Found", "text/plain", b"not found".to_vec()),
    }
}

/// Renders Chromium Omaha v2 `updates.xml` pointing back to `127.0.0.1:<port>/lockin-chromium.crx`.
#[must_use]
pub fn render_updates_xml(ext_id: &str, version: &str, port: u16) -> String {
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n\
         <gupdate xmlns='http://www.google.com/update2/response' protocol='2.0'>\n\
           <app appid='{ext_id}' status='ok'>\n\
             <updatecheck codebase='http://127.0.0.1:{port}/lockin-chromium.crx' version='{version}' status='ok' />\n\
           </app>\n\
         </gupdate>\n"
    )
}

#[must_use]
pub const fn default_cdn_port() -> u16 {
    EXT_CDN_PORT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn updates_xml_route_accepts_chromium_query_parameters() {
        let dir = Path::new("/nonexistent-lockin-cdn-test");
        let (status, content_type, body) = handle_route(
            dir,
            "/updates.xml?os=linux&arch=x64&x=id%3Dabc%26installsource%3Dnotfromwebstore%26uc",
            8765,
        );
        assert_eq!(status, "200 OK");
        assert_eq!(content_type, "application/xml");
        let xml = String::from_utf8(body).expect("utf8");
        assert!(xml.contains("status='ok'"));
        assert!(xml.contains("http://127.0.0.1:8765/lockin-chromium.crx"));
    }

    #[test]
    fn firefox_xpi_route_ignores_the_version_query() {
        let dir = Path::new("/nonexistent-lockin-cdn-test");
        let (status, _, body) = handle_route(dir, "/lockin-firefox.xpi?v=1.0.0", 8765);
        assert_eq!(status, "404 Not Found");
        assert_eq!(body, b"missing xpi");
    }
}
