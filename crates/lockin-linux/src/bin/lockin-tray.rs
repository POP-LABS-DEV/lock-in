//! `lockin-tray` — lightweight Waybar JSON / `StatusNotifier` tray subscriber for Lock-In v2.
//!
//! Subscribes to `DaemonService::WatchEvents(EVENT_CLIENT_KIND_TRAY)` over `/run/lockin/lockind.sock`
//! (or `LOCKIN_SOCKET`) and streams Waybar-compatible status JSON (`text`, `tooltip`, `class`).

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use lockin_proto::ipc::v1::{EventClientKind, WatchEventsRequest, watch_events_response};
use serde_json::json;
use tokio::net::UnixStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

#[tokio::main]
async fn main() {
    let sock_path = std::env::var("LOCKIN_SOCKET")
        .map_or_else(|_| PathBuf::from("/run/lockin/lockind.sock"), PathBuf::from);
    let mut stdout = io::stdout();

    loop {
        let channel = Endpoint::try_from("http://[::]:50051").ok().map(|ep| {
            let p = sock_path.clone();
            async move {
                ep.connect_with_connector(service_fn(move |_: Uri| {
                    let p2 = p.clone();
                    async move {
                        let s = UnixStream::connect(p2).await?;
                        Ok::<_, io::Error>(hyper_util::rt::TokioIo::new(s))
                    }
                }))
                .await
            }
        });
        let Some(fut) = channel else {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let Ok(ch) = fut.await else {
            emit_waybar(&mut stdout, "󰌿", "Lock-In daemon offline", "offline");
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let mut client = DaemonServiceClient::new(ch);
        let req = WatchEventsRequest {
            client_kind: i32::from(EventClientKind::Tray),
        };
        let Ok(resp) = client.watch_events(req).await else {
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        };
        let mut stream = resp.into_inner();
        while let Ok(Some(ev)) = stream.message().await {
            if let Some(watch_events_response::Event::TrayState(tray)) = ev.event {
                let icon = if tray.degraded {
                    "󰀦"
                } else if tray.locked {
                    "󰌾"
                } else {
                    "󰿆"
                };
                let class = if tray.degraded {
                    "degraded"
                } else if tray.locked {
                    "locked"
                } else {
                    "unlocked"
                };
                let tooltip = format!(
                    "{}{}",
                    tray.status_line,
                    if tray.vpn_connected {
                        " • VPN active"
                    } else {
                        ""
                    }
                );
                emit_waybar(&mut stdout, icon, &tooltip, class);
            }
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

fn emit_waybar(out: &mut impl Write, text: &str, tooltip: &str, class: &str) {
    let line = json!({
        "text": text,
        "tooltip": tooltip,
        "class": class,
    });
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}
