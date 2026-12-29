//! HTTP inspector and interactive control plane for `lockin-test-buddy`.

use std::sync::Arc;
use std::time::Duration;

use lockin_proto::commitment::v1::GrantRequestStatus;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::{Buddy, Error, PartnershipInfo, Result, TEST_BUDDY_CODE, now_ms, read_all_blobs};

#[derive(Serialize)]
struct StatusResponse {
    buddy_ed25519: String,
    buddy_x25519: String,
    device_id: Option<String>,
    account_id: Option<String>,
    has_session: bool,
    invite_code: Option<String>,
    auto_approve: bool,
    sharing: crate::seed::SharingConfig,
    partnerships: Vec<PartnershipInfo>,
}

pub async fn handle_http(mut stream: TcpStream, buddy: Arc<Buddy>) -> Result<()> {
    let mut buf = vec![0u8; 16_384];
    let n = match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buf)).await {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => return Err(Error::Io(e)),
        Err(_) => return Ok(()),
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let raw_target = parts.next().unwrap_or("/");
    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));
    let body_str = req.split_once("\r\n\r\n").map_or("", |(_, b)| b.trim());

    let (status_line, body) = match (method, path) {
        ("GET", "/status") => {
            let p = buddy.persisted.lock().await;
            let partnerships = p
                .links
                .iter()
                .map(|(pid, l)| PartnershipInfo {
                    partnership_id: pid.clone(),
                    partner_ed25519: l.partner_ed.clone(),
                    content_key: l.content_key.clone(),
                    blobs_received: l.seen.len(),
                    seeded: l.seeded,
                })
                .collect();
            let resp = StatusResponse {
                buddy_ed25519: p.ed25519_key.clone(),
                buddy_x25519: p.x25519_key.clone(),
                device_id: p.device_id.clone(),
                account_id: p.account_id.clone(),
                has_session: p.token.is_some(),
                invite_code: Some(TEST_BUDDY_CODE.into()),
                auto_approve: p.auto_approve,
                sharing: p.sharing.clone(),
                partnerships,
            };
            ("200 OK", serde_json::to_string_pretty(&resp)?)
        }
        ("GET", "/blobs") => {
            let blobs = read_all_blobs(&buddy.dir).await?;
            ("200 OK", serde_json::to_string_pretty(&blobs)?)
        }
        ("GET", "/requests") => {
            let p = buddy.persisted.lock().await;
            ("200 OK", serde_json::to_string_pretty(&p.pending_requests)?)
        }
        ("GET", "/health") => ("200 OK", "\"ok\"".into()),
        ("POST", "/sharing") => {
            let patch_json: serde_json::Value =
                serde_json::from_str(body_str).unwrap_or_else(|_| serde_json::json!({}));
            let current = buddy.update_sharing(&patch_json).await?;
            ("200 OK", serde_json::to_string_pretty(&current)?)
        }
        ("POST", "/seed") => {
            let sent = buddy.reseed_all().await?;
            (
                "200 OK",
                serde_json::json!({"seeded_blobs": sent}).to_string(),
            )
        }
        ("POST", "/config") => {
            let cfg: serde_json::Value =
                serde_json::from_str(body_str).unwrap_or_else(|_| serde_json::json!({}));
            let auto = buddy
                .set_auto_approve(cfg.get("auto_approve").and_then(serde_json::Value::as_bool))
                .await?;
            (
                "200 OK",
                serde_json::json!({"auto_approve": auto}).to_string(),
            )
        }
        ("POST", p) if p.starts_with("/requests/") => {
            handle_request_action(&buddy, p, query).await?
        }
        _ => ("404 Not Found", "{\"error\":\"not found\"}".into()),
    };

    let resp = format!(
        "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.flush().await?;
    Ok(())
}

async fn handle_request_action(
    buddy: &Buddy,
    path: &str,
    query: &str,
) -> Result<(&'static str, String)> {
    let rest = path.trim_start_matches("/requests/");
    let Some((req_id, action)) = rest.rsplit_once('/') else {
        return Ok((
            "400 Bad Request",
            "{\"error\":\"expected /requests/<id>/<action>\"}".into(),
        ));
    };
    let minutes_param = query_param(query, "minutes").and_then(|v| v.parse::<i32>().ok());
    let (status, approved_minutes, delay_until_ms, note) = match action {
        "approve" => (
            GrantRequestStatus::Approved,
            minutes_param.unwrap_or(0),
            0,
            "Approved via test buddy HTTP",
        ),
        "deny" => (
            GrantRequestStatus::Denied,
            0,
            0,
            "Denied via test buddy HTTP",
        ),
        "delay" => {
            let mins = i64::from(minutes_param.unwrap_or(15).max(1));
            (
                GrantRequestStatus::Delayed,
                0,
                now_ms() + mins * 60_000,
                "Delayed via test buddy HTTP",
            )
        }
        _ => {
            return Ok(("404 Not Found", "{\"error\":\"unknown action\"}".into()));
        }
    };
    match buddy
        .answer_request(req_id, status, approved_minutes, delay_until_ms, note)
        .await
    {
        Ok(true) => Ok((
            "200 OK",
            serde_json::json!({"ok": true, "request_id": req_id, "action": action}).to_string(),
        )),
        Ok(false) => Ok((
            "404 Not Found",
            serde_json::json!({"error": "request not found"}).to_string(),
        )),
        Err(Error::Status(s)) => Ok((
            "502 Bad Gateway",
            serde_json::json!({"error": s.message()}).to_string(),
        )),
        Err(e) => Err(e),
    }
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}
