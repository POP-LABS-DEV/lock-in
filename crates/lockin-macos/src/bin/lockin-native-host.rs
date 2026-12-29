//! `lockin-native-host` — Chrome/Firefox `WebExtension` native messaging shim.
//!
//! Speaks standard 4-byte little-endian length-prefixed JSON on stdin/stdout (matching
//! `extensions/src/lib/wire.ts`) and bridges to `lockind` over `DaemonService::NativeHostStream`
//! on the Mac daemon socket (`MacPaths::resolve_socket` / `LOCKIN_SOCKET`), attaching
//! the parent browser executable so browsers cannot spoof their identity.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::io::{self, Read, Write};
use std::path::PathBuf;

use lockin_macos::browser::native_host::resolve_browser_app_id;
use lockin_macos::paths::MacPaths;
use lockin_proto::browser::v1::{
    ActionStatusReport, BrowserHeartbeat, BrowserHello, BrowserProxyReport, CapabilityReport,
    ExtensionToHost, HostToExtension, NetworkControlRequest, PageAction, PageBlockResult,
    PageCheck, PageUsage, PolicyPull, ScreenBlockResult, ViewportCaptureResult, extension_to_host,
    host_to_extension, page_action,
};
use lockin_proto::ipc::v1::NativeHostStreamRequest;
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use serde_json::{Value, json};
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

#[tokio::main]
async fn main() {
    let sock_path = MacPaths::resolve_socket();
    let (ppid, exe, cgroup) = inspect_parent_browser();
    let resolved_app_id = resolve_browser_app_id(&exe, &cgroup, "");

    let channel = match connect_uds(sock_path).await {
        Ok(c) => c,
        Err(err) => {
            eprintln!("lockin-native-host: failed to connect to lockind: {err}");
            std::process::exit(1);
        }
    };
    let mut client = DaemonServiceClient::new(channel);
    let (tx, rx) = mpsc::channel::<NativeHostStreamRequest>(64);

    let response = match client.native_host_stream(ReceiverStream::new(rx)).await {
        Ok(r) => r,
        Err(err) => {
            eprintln!("lockin-native-host: stream refused: {err}");
            std::process::exit(1);
        }
    };
    let mut inbound = response.into_inner();

    // Forward lockind -> browser stdout (JSON framed).
    let writer_task = tokio::spawn(async move {
        let mut stdout = io::stdout();
        while let Ok(Some(resp)) = inbound.message().await {
            if let Some(msg) = resp.message {
                let val = host_to_json(&msg);
                if let Ok(bytes) = serde_json::to_vec(&val)
                    && write_native_frame(&mut stdout, &bytes).is_err()
                {
                    break;
                }
            }
        }
    });

    // Blocking stdin reader loop -> lockind gRPC stream.
    let reader_task = tokio::task::spawn_blocking(move || {
        let mut stdin = io::stdin();
        while let Ok(Some(frame)) = read_native_frame(&mut stdin) {
            if let Ok(val) = serde_json::from_slice::<Value>(&frame)
                && let Some(ext_msg) = json_to_extension(&val)
            {
                let req = NativeHostStreamRequest {
                    browser_pid: ppid,
                    browser_exe: exe.clone(),
                    browser_cgroup: cgroup.clone(),
                    resolved_app_id: resolved_app_id.clone(),
                    message: Some(ext_msg),
                };
                if tx.blocking_send(req).is_err() {
                    break;
                }
            }
        }
    });

    let _ = tokio::join!(reader_task, writer_task);
}

async fn connect_uds(
    sock_path: PathBuf,
) -> Result<tonic::transport::Channel, tonic::transport::Error> {
    Endpoint::try_from("http://[::]:50051")?
        .connect_with_connector(service_fn(move |_: Uri| {
            let p = sock_path.clone();
            async move {
                let stream = UnixStream::connect(p).await?;
                Ok::<_, io::Error>(hyper_util::rt::TokioIo::new(stream))
            }
        }))
        .await
}

fn inspect_parent_browser() -> (u32, String, String) {
    let ppid = std::os::unix::process::parent_id();
    let exe = pid_path(ppid).unwrap_or_default();
    (ppid, exe, String::new())
}

#[allow(unsafe_code)]
fn pid_path(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn proc_pidpath(pid: i32, buffer: *mut u8, buffersize: u32) -> i32;
        }
        let pid = i32::try_from(pid).unwrap_or(0);
        let mut buf = vec![0u8; 4096];
        let n = unsafe {
            proc_pidpath(
                pid,
                buf.as_mut_ptr(),
                u32::try_from(buf.len()).unwrap_or(4096),
            )
        };
        if n <= 0 {
            return None;
        }
        buf.truncate(usize::try_from(n).unwrap_or(0));
        String::from_utf8(buf).ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::fs::read_link(format!("/proc/{pid}/exe"))
            .ok()
            .map(|path| path.to_string_lossy().into_owned())
    }
}

fn read_native_frame(reader: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_ne_bytes(len_buf) as usize;
    if len == 0 || len > 16 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid frame len",
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(Some(buf))
}

fn write_native_frame(writer: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    writer.write_all(&len.to_ne_bytes())?;
    writer.write_all(payload)?;
    writer.flush()
}

#[allow(clippy::too_many_lines)]
fn json_to_extension(v: &Value) -> Option<ExtensionToHost> {
    let request_id = v
        .get("requestId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let kind = if let Some(h) = v.get("hello") {
        Some(extension_to_host::Kind::Hello(BrowserHello {
            app_id: str_field(h, "appId"),
            extension_version: str_field(h, "extensionVersion"),
            user_agent: str_field(h, "userAgent"),
            pairing_token: Vec::new(),
        }))
    } else if let Some(hb) = v.get("heartbeat") {
        let nonce = hb
            .get("nonce")
            .and_then(|n| n.as_u64().or_else(|| n.as_str()?.parse().ok()))
            .unwrap_or(0);
        Some(extension_to_host::Kind::Heartbeat(BrowserHeartbeat {
            nonce,
        }))
    } else if let Some(pp) = v.get("policyPull") {
        let since = pp
            .get("sinceRevision")
            .and_then(|n| n.as_i64().or_else(|| n.as_str()?.parse().ok()))
            .unwrap_or(0);
        Some(extension_to_host::Kind::PolicyPull(PolicyPull {
            since_revision: since,
        }))
    } else if let Some(pc) = v.get("pageCheck") {
        let page_selectors = pc
            .get("pageSelectors")
            .and_then(Value::as_array)
            .map_or_default(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let extension_id = str_field(item, "extensionId");
                        let kind = str_field(item, "kind");
                        let key = str_field(item, "key");
                        if extension_id.is_empty() || kind.is_empty() || key.is_empty() {
                            return None;
                        }
                        Some(lockin_proto::extension::v1::SelectorRef {
                            extension_id,
                            kind,
                            key,
                            ..lockin_proto::extension::v1::SelectorRef::default()
                        })
                    })
                    .collect()
            });
        Some(extension_to_host::Kind::PageCheck(PageCheck {
            url: str_field(pc, "url"),
            tab_id: i32::try_from(pc.get("tabId").and_then(Value::as_i64).unwrap_or(0))
                .unwrap_or(0),
            top_frame: pc.get("topFrame").and_then(Value::as_bool).unwrap_or(true),
            page_selectors,
        }))
    } else if let Some(sig) = v.get("appSignal") {
        Some(extension_to_host::Kind::AppSignal(
            lockin_proto::browser::v1::AppSignalReport {
                extension_id: str_field(sig, "extensionId"),
                signal_prefix: str_field(sig, "signalPrefix"),
                active: sig.get("active").and_then(Value::as_bool).unwrap_or(false),
                target: str_field(sig, "target"),
                elapsed_ms: i64_field(sig, "elapsedMs"),
                at_unix_ms: i64_field(sig, "atUnixMs"),
            },
        ))
    } else if let Some(u) = v.get("usage") {
        Some(extension_to_host::Kind::Usage(PageUsage {
            host: str_field(u, "host"),
            path: str_field(u, "path"),
            foreground_ms: i64_field(u, "foregroundMs"),
            at_unix_ms: i64_field(u, "atUnixMs"),
            is_private: u.get("isPrivate").and_then(Value::as_bool).unwrap_or(false),
        }))
    } else if let Some(cap) = v.get("capabilityReport") {
        Some(extension_to_host::Kind::CapabilityReport(
            CapabilityReport {
                extension_version: str_field(cap, "extensionVersion"),
                private_browsing_supported: cap
                    .get("privateBrowsingSupported")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                private_browsing_granted: cap
                    .get("privateBrowsingGranted")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                dnr_supported: cap
                    .get("dnrSupported")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                dnr_with_host_access: cap
                    .get("dnrWithHostAccess")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                offscreen_documents: cap
                    .get("offscreenDocuments")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                unsupported_actions: Vec::new(),
                viewport_capture: cap
                    .get("viewportCapture")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                night_cover: cap
                    .get("nightCover")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            },
        ))
    } else if let Some(vp) = v.get("viewportCaptureResult") {
        use base64::Engine as _;
        let jpeg_bytes = vp
            .get("jpegBytes")
            .and_then(Value::as_str)
            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
            .unwrap_or_default();
        Some(extension_to_host::Kind::ViewportCaptureResult(
            ViewportCaptureResult {
                ok: vp.get("ok").and_then(Value::as_bool).unwrap_or(false),
                mime: str_field(vp, "mime"),
                width: i32::try_from(vp.get("width").and_then(Value::as_i64).unwrap_or(0))
                    .unwrap_or(0),
                height: i32::try_from(vp.get("height").and_then(Value::as_i64).unwrap_or(0))
                    .unwrap_or(0),
                jpeg_bytes,
                error: str_field(vp, "error"),
            },
        ))
    } else if let Some(pb) = v.get("pageBlockResult") {
        Some(extension_to_host::Kind::PageBlockResult(PageBlockResult {
            flow_id: str_field(pb, "flowId"),
            redirected: pb
                .get("redirected")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            reason: str_field(pb, "reason"),
        }))
    } else if v.get("nightRouteRequest").is_some_and(Value::is_object) {
        Some(extension_to_host::Kind::NightRouteRequest(
            lockin_proto::browser::v1::NightRouteRequest {},
        ))
    } else if let Some(report) = v.get("proxyReport") {
        Some(extension_to_host::Kind::ProxyReport(BrowserProxyReport {
            proxy_extension_ids: report
                .get("proxyExtensionIds")
                .and_then(Value::as_array)
                .map_or_default(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                }),
            controlled_by_other: report
                .get("controlledByOther")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }))
    } else if let Some(req) = v.get("networkControl") {
        Some(extension_to_host::Kind::NetworkControl(
            NetworkControlRequest {
                action: str_field(req, "action"),
                upstream_id: str_field(req, "upstreamId"),
                route: str_field(req, "route"),
            },
        ))
    } else if let Some(sb) = v.get("screenBlockResult") {
        Some(extension_to_host::Kind::ScreenBlockResult(
            ScreenBlockResult {
                redirected: sb
                    .get("redirected")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                reason: str_field(sb, "reason"),
            },
        ))
    } else {
        v.get("actionStatus").map(|ar| {
            extension_to_host::Kind::ActionStatus(ActionStatusReport {
                action_id: str_field(ar, "actionId"),
                supported: ar
                    .get("supported")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                error: str_field(ar, "error"),
            })
        })
    }?;
    Some(ExtensionToHost {
        request_id,
        kind: Some(kind),
    })
}

fn host_to_json(msg: &HostToExtension) -> Value {
    let mut obj = serde_json::Map::new();
    if !msg.request_id.is_empty() {
        obj.insert(
            "requestId".to_owned(),
            Value::String(msg.request_id.clone()),
        );
    }
    match &msg.kind {
        Some(host_to_extension::Kind::Welcome(w)) => {
            obj.insert(
                "welcome".to_owned(),
                json!({
                    "deviceId": w.device_id,
                    "heartbeatSeconds": w.heartbeat_seconds,
                }),
            );
        }
        Some(host_to_extension::Kind::PolicyPush(p)) => {
            obj.insert("policyPush".to_owned(), policy_push_json(p));
        }
        Some(host_to_extension::Kind::PageCheckResult(res)) => {
            let verdict_json = res
                .verdict
                .as_ref()
                .map_or_else(|| json!({}), verdict_to_json);
            obj.insert(
                "pageCheckResult".to_owned(),
                json!({ "verdict": verdict_json }),
            );
        }
        Some(host_to_extension::Kind::LockState(ls)) => {
            obj.insert(
                "lockState".to_owned(),
                json!({ "locked": ls.locked, "levelId": ls.level_id }),
            );
        }
        Some(host_to_extension::Kind::ViewportCapture(vp)) => {
            obj.insert(
                "viewportCapture".to_owned(),
                json!({
                    "tabHint": vp.tab_hint,
                    "maxEdgePx": vp.max_edge_px,
                    "jpegQuality": vp.jpeg_quality,
                }),
            );
        }
        Some(host_to_extension::Kind::ScreenBlock(sb)) => {
            obj.insert(
                "screenBlock".to_owned(),
                json!({
                    "viewportRequestId": sb.viewport_request_id,
                    "flowId": sb.flow_id,
                    "headline": sb.headline,
                    "detail": sb.detail,
                }),
            );
        }
        Some(host_to_extension::Kind::NightRecheck(_)) => {
            obj.insert("nightRecheck".to_owned(), json!({}));
        }
        Some(host_to_extension::Kind::NetworkControlResult(result)) => {
            obj.insert(
                "networkControlResult".to_owned(),
                json!({
                    "ok": result.ok,
                    "reason": result.reason,
                    "running": result.running,
                    "activeUpstreamId": result.active_upstream_id,
                    "servers": result.servers.iter().map(|server| json!({
                        "id": server.id,
                        "name": server.name,
                    })).collect::<Vec<_>>(),
                }),
            );
        }
        None => {}
    }
    Value::Object(obj)
}

fn policy_push_json(p: &lockin_proto::browser::v1::PolicyPush) -> Value {
    let flows_json: Vec<Value> = p.flows.iter().map(flow_to_json).collect();
    // Signed desktop extensions through 1.0.2 reject unknown JSON keys
    // and drop the whole push. Keep this object inside that schema.
    let actions_json: Vec<Value> = p
        .page_actions
        .iter()
        .filter_map(page_action_to_json)
        .collect();
    let mut push_obj = json!({
        "revision": p.revision.to_string(),
        "flows": flows_json,
        "locked": p.locked,
        "forceSafeSearch": p.force_safe_search,
        "youtubeRestrictedMode": p.youtube_restricted_mode,
        "requirePrivateBrowsing": p.require_private_browsing,
    });
    if !actions_json.is_empty() {
        push_obj["pageActions"] = Value::Array(actions_json);
    }
    if !p.service_hosts.is_empty() {
        push_obj["serviceHosts"] = Value::Array(
            p.service_hosts
                .iter()
                .map(|g| {
                    json!({
                        "serviceId": g.service_id,
                        "canonicalHosts": g.canonical_hosts,
                        "aliasHosts": g.alias_hosts,
                    })
                })
                .collect(),
        );
    }
    push_obj
}

fn verdict_to_json(v: &lockin_proto::policy::v1::Verdict) -> Value {
    let dec_name = match lockin_proto::policy::v1::Decision::try_from(v.decision) {
        Ok(lockin_proto::policy::v1::Decision::Block) => "DECISION_BLOCK",
        Ok(lockin_proto::policy::v1::Decision::Warn) => "DECISION_WARN",
        Ok(lockin_proto::policy::v1::Decision::Friction) => "DECISION_FRICTION",
        _ => "DECISION_ALLOW",
    };
    let mut map = json!({
        "decision": dec_name,
        "flowId": v.flow_id,
        "stepIndex": v.step_index,
        "notifyBuddy": v.notify_buddy,
    });
    if !v.contributing_flow_ids.is_empty() {
        map["contributingFlowIds"] = json!(v.contributing_flow_ids);
    }
    if v.ends_at_unix_ms != 0 {
        map["endsAtUnixMs"] = Value::String(v.ends_at_unix_ms.to_string());
    }
    if v.lockout_until_unix_ms != 0 {
        map["lockoutUntilUnixMs"] = Value::String(v.lockout_until_unix_ms.to_string());
    }
    if let Some(exp) = &v.explanation {
        map["explanation"] = explanation_to_json(exp);
    }
    if let Some(step) = &v.step {
        map["step"] = response_step_to_json(step);
    }
    map
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
}

fn i64_field(v: &Value, key: &str) -> i64 {
    v.get(key)
        .and_then(|n| n.as_i64().or_else(|| n.as_str()?.parse().ok()))
        .unwrap_or(0)
}

fn explanation_to_json(exp: &lockin_proto::policy::v1::Explanation) -> Value {
    json!({
        "headline": exp.headline,
        "detail": exp.detail,
        "next": exp.next,
    })
}

fn page_action_to_json(action: &PageAction) -> Option<Value> {
    let mut obj = serde_json::Map::new();
    obj.insert("id".to_owned(), Value::String(action.id.clone()));
    obj.insert("origin".to_owned(), Value::String(action.origin.clone()));
    obj.insert(
        "revision".to_owned(),
        Value::String(action.revision.to_string()),
    );
    if action.expires_at_unix_ms != 0 {
        obj.insert(
            "expiresAtUnixMs".to_owned(),
            Value::String(action.expires_at_unix_ms.to_string()),
        );
    }
    match &action.action {
        Some(page_action::Action::Hide(h)) => {
            obj.insert("hide".to_owned(), json!({ "selector": h.selector }));
        }
        Some(page_action::Action::Remove(r)) => {
            obj.insert("remove".to_owned(), json!({ "selector": r.selector }));
        }
        // filterCards and control are unknown to the signed 1.0.2 extension.
        _ => return None,
    }
    Some(Value::Object(obj))
}

fn gate_to_json(gate: &lockin_proto::policy::v1::Gate) -> Option<Value> {
    use lockin_proto::policy::v1::gate::Kind;
    let mut obj = serde_json::Map::new();
    match gate.kind.as_ref()? {
        Kind::All(list) => {
            obj.insert(
                "all".to_owned(),
                json!({ "gates": list.gates.iter().filter_map(gate_to_json).collect::<Vec<_>>() }),
            );
        }
        Kind::Any(list) => {
            obj.insert(
                "any".to_owned(),
                json!({ "gates": list.gates.iter().filter_map(gate_to_json).collect::<Vec<_>>() }),
            );
        }
        Kind::Negate(inner) => {
            obj.insert(
                "negate".to_owned(),
                gate_to_json(inner).unwrap_or_else(|| json!({})),
            );
        }
        Kind::Schedule(schedule) => {
            let windows: Vec<Value> = schedule
                .windows
                .iter()
                .map(|window| {
                    json!({
                        "days": window.days.iter().map(|d| day_name(*d)).collect::<Vec<_>>(),
                        "startMinute": window.start_minute,
                        "endMinute": window.end_minute,
                        "allDay": window.all_day,
                    })
                })
                .collect();
            obj.insert("schedule".to_owned(), json!({ "windows": windows }));
        }
        Kind::Quota(quota) => {
            obj.insert(
                "quota".to_owned(),
                json!({
                    "metric": quota_metric_name(quota.metric),
                    "window": quota_window_name(quota.window),
                    "rollingMinutes": quota.rolling_minutes,
                    "limit": quota.limit.to_string(),
                    "direction": quota_direction_name(quota.direction),
                    "counted": quota.counted.iter().map(selector_ref_to_json).collect::<Vec<_>>(),
                    "countMedia": quota.count_media,
                    "pool": quota_pool_name(quota.pool),
                }),
            );
        }
        Kind::Signal(signal) => {
            let mut body = serde_json::Map::new();
            body.insert(
                "extensionId".to_owned(),
                Value::String(signal.extension_id.clone()),
            );
            body.insert(
                "signalId".to_owned(),
                Value::String(signal.signal_id.clone()),
            );
            if !signal.key.is_empty() {
                body.insert("key".to_owned(), Value::String(signal.key.clone()));
            }
            if let Some(cmp) = &signal.comparison {
                body.insert("comparison".to_owned(), comparison_to_json(cmp));
            }
            body.insert("whenMissing".to_owned(), Value::Bool(signal.when_missing));
            obj.insert("signal".to_owned(), Value::Object(body));
        }
        Kind::Cooldown(cooldown) => {
            obj.insert(
                "cooldown".to_owned(),
                json!({
                    "useMinutes": cooldown.use_minutes,
                    "waitMinutes": cooldown.wait_minutes,
                }),
            );
        }
        Kind::Profile(profile) => {
            obj.insert(
                "profile".to_owned(),
                json!({ "profileId": profile.profile_id }),
            );
        }
    }
    if !gate.node_id.is_empty() {
        obj.insert("nodeId".to_owned(), Value::String(gate.node_id.clone()));
    }
    Some(Value::Object(obj))
}

fn day_name(day: i32) -> &'static str {
    match lockin_proto::common::v1::DayOfWeek::try_from(day) {
        Ok(lockin_proto::common::v1::DayOfWeek::Monday) => "DAY_OF_WEEK_MONDAY",
        Ok(lockin_proto::common::v1::DayOfWeek::Tuesday) => "DAY_OF_WEEK_TUESDAY",
        Ok(lockin_proto::common::v1::DayOfWeek::Wednesday) => "DAY_OF_WEEK_WEDNESDAY",
        Ok(lockin_proto::common::v1::DayOfWeek::Thursday) => "DAY_OF_WEEK_THURSDAY",
        Ok(lockin_proto::common::v1::DayOfWeek::Friday) => "DAY_OF_WEEK_FRIDAY",
        Ok(lockin_proto::common::v1::DayOfWeek::Saturday) => "DAY_OF_WEEK_SATURDAY",
        Ok(lockin_proto::common::v1::DayOfWeek::Sunday) => "DAY_OF_WEEK_SUNDAY",
        _ => "DAY_OF_WEEK_UNSPECIFIED",
    }
}

fn quota_metric_name(metric: i32) -> &'static str {
    match lockin_proto::policy::v1::QuotaMetric::try_from(metric) {
        Ok(lockin_proto::policy::v1::QuotaMetric::ForegroundMinutes) => {
            "QUOTA_METRIC_FOREGROUND_MINUTES"
        }
        Ok(lockin_proto::policy::v1::QuotaMetric::Opens) => "QUOTA_METRIC_OPENS",
        _ => "QUOTA_METRIC_UNSPECIFIED",
    }
}

fn quota_window_name(window: i32) -> &'static str {
    match lockin_proto::policy::v1::QuotaWindow::try_from(window) {
        Ok(lockin_proto::policy::v1::QuotaWindow::Day) => "QUOTA_WINDOW_DAY",
        Ok(lockin_proto::policy::v1::QuotaWindow::Hour) => "QUOTA_WINDOW_HOUR",
        Ok(lockin_proto::policy::v1::QuotaWindow::Rolling) => "QUOTA_WINDOW_ROLLING",
        _ => "QUOTA_WINDOW_UNSPECIFIED",
    }
}

fn quota_direction_name(direction: i32) -> &'static str {
    match lockin_proto::policy::v1::QuotaDirection::try_from(direction) {
        Ok(lockin_proto::policy::v1::QuotaDirection::Reached) => "QUOTA_DIRECTION_REACHED",
        Ok(lockin_proto::policy::v1::QuotaDirection::NotReached) => "QUOTA_DIRECTION_NOT_REACHED",
        _ => "QUOTA_DIRECTION_UNSPECIFIED",
    }
}

fn quota_pool_name(pool: i32) -> &'static str {
    match lockin_proto::policy::v1::QuotaPool::try_from(pool) {
        Ok(lockin_proto::policy::v1::QuotaPool::Combined) => "QUOTA_POOL_COMBINED",
        Ok(lockin_proto::policy::v1::QuotaPool::PerTarget) => "QUOTA_POOL_PER_TARGET",
        _ => "QUOTA_POOL_UNSPECIFIED",
    }
}

fn comparison_to_json(cmp: &lockin_proto::common::v1::Comparison) -> Value {
    let op = match lockin_proto::common::v1::ComparisonOp::try_from(cmp.op) {
        Ok(lockin_proto::common::v1::ComparisonOp::Eq) => "COMPARISON_OP_EQ",
        Ok(lockin_proto::common::v1::ComparisonOp::Ne) => "COMPARISON_OP_NE",
        Ok(lockin_proto::common::v1::ComparisonOp::Lt) => "COMPARISON_OP_LT",
        Ok(lockin_proto::common::v1::ComparisonOp::Le) => "COMPARISON_OP_LE",
        Ok(lockin_proto::common::v1::ComparisonOp::Gt) => "COMPARISON_OP_GT",
        Ok(lockin_proto::common::v1::ComparisonOp::Ge) => "COMPARISON_OP_GE",
        Ok(lockin_proto::common::v1::ComparisonOp::Contains) => "COMPARISON_OP_CONTAINS",
        _ => "COMPARISON_OP_UNSPECIFIED",
    };
    let mut obj = json!({ "op": op });
    if let Some(operand) = &cmp.operand {
        obj["operand"] = value_to_json(operand);
    }
    obj
}

fn value_to_json(value: &lockin_proto::common::v1::Value) -> Value {
    use lockin_proto::common::v1::value::Kind;
    match value.kind.as_ref() {
        Some(Kind::BoolValue(v)) => json!({ "boolValue": v }),
        Some(Kind::IntValue(v)) => json!({ "intValue": v.to_string() }),
        Some(Kind::DoubleValue(v)) => json!({ "doubleValue": v }),
        Some(Kind::StringValue(v)) => json!({ "stringValue": v }),
        None => json!({}),
    }
}

fn selector_ref_to_json(s: &lockin_proto::extension::v1::SelectorRef) -> Value {
    let mut map = json!({
        "extensionId": s.extension_id,
        "kind": s.kind,
        "key": s.key,
    });
    if !s.params.is_empty() {
        map["params"] = json!(s.params);
    }
    map
}

fn response_step_to_json(step: &lockin_proto::policy::v1::ResponseStep) -> Value {
    use lockin_proto::policy::v1::response_step::Action;
    let mut obj = serde_json::Map::new();
    if step.from_attempt != 0 {
        obj.insert("fromAttempt".to_owned(), json!(step.from_attempt));
    }
    if let Some(gate) = step.gate.as_ref().and_then(gate_to_json) {
        obj.insert("gate".to_owned(), gate);
    }
    match &step.action {
        Some(Action::Warn(_)) => {
            obj.insert("warn".to_owned(), json!({}));
        }
        Some(Action::Reflect(r)) => {
            obj.insert("reflect".to_owned(), json!({ "seconds": r.seconds }));
        }
        Some(Action::WhyPrompt(w)) => {
            obj.insert("whyPrompt".to_owned(), json!({ "minChars": w.min_chars }));
        }
        Some(Action::Delay(d)) => {
            obj.insert("delay".to_owned(), json!({ "seconds": d.seconds }));
        }
        Some(Action::Redirect(r)) => {
            let mut m = serde_json::Map::new();
            if let Some(t) = &r.target {
                m.insert("target".to_owned(), selector_ref_to_json(t));
            }
            obj.insert("redirect".to_owned(), Value::Object(m));
        }
        Some(Action::HideSurface(_)) => {
            obj.insert("hideSurface".to_owned(), json!({}));
        }
        Some(Action::Block(b)) => {
            obj.insert(
                "block".to_owned(),
                json!({
                    "lockoutMinutes": b.lockout_minutes,
                    "dismiss": b.dismiss,
                }),
            );
        }
        Some(Action::DisplayFilter(df)) => {
            obj.insert(
                "displayFilter".to_owned(),
                json!({
                    "grayscale": df.grayscale,
                    "muteNotifications": df.mute_notifications,
                    "dimPercent": df.dim_percent,
                }),
            );
        }
        Some(Action::Ping(p)) => {
            obj.insert(
                "ping".to_owned(),
                json!({
                    "intervalMinutes": p.interval_minutes,
                    "vibrate": p.vibrate,
                    "sound": p.sound,
                }),
            );
        }
        Some(Action::StopMedia(sm)) => {
            obj.insert(
                "stopMedia".to_owned(),
                json!({ "abandonFocus": sm.abandon_focus }),
            );
        }
        Some(Action::Alarm(a)) => {
            obj.insert(
                "alarm".to_owned(),
                json!({
                    "soundId": a.sound_id,
                    "volumePercent": a.volume_percent,
                    "intervalMs": a.interval_ms,
                    "title": a.title,
                    "body": a.body,
                }),
            );
        }
        None => {}
    }
    if step.notify_buddy {
        obj.insert("notifyBuddy".to_owned(), Value::Bool(true));
    }
    if let Some(exp) = &step.explanation {
        obj.insert("explanation".to_owned(), explanation_to_json(exp));
    }
    Value::Object(obj)
}

fn flow_to_json(f: &lockin_proto::policy::v1::Flow) -> Value {
    let selects: Vec<Value> = f.selects.iter().map(selector_ref_to_json).collect();
    let exceptions: Vec<Value> = f.exceptions.iter().map(selector_ref_to_json).collect();
    let mut obj = serde_json::Map::new();
    obj.insert("id".to_owned(), Value::String(f.id.clone()));
    obj.insert("title".to_owned(), Value::String(f.title.clone()));
    obj.insert("enabled".to_owned(), Value::Bool(f.enabled));
    match lockin_proto::policy::v1::SelectMode::try_from(f.select_mode) {
        Ok(lockin_proto::policy::v1::SelectMode::Listed) => {
            obj.insert(
                "selectMode".to_owned(),
                Value::String("SELECT_MODE_LISTED".to_owned()),
            );
        }
        Ok(lockin_proto::policy::v1::SelectMode::AllExceptListed) => {
            obj.insert(
                "selectMode".to_owned(),
                Value::String("SELECT_MODE_ALL_EXCEPT_LISTED".to_owned()),
            );
        }
        _ => {}
    }
    if !selects.is_empty() {
        obj.insert("selects".to_owned(), Value::Array(selects));
    }
    if !exceptions.is_empty() {
        obj.insert("exceptions".to_owned(), Value::Array(exceptions));
    }
    if let Some(gate) = f.gate.as_ref().and_then(gate_to_json) {
        obj.insert("gate".to_owned(), gate);
    }
    if let Some(ladder) = &f.respond {
        let steps: Vec<Value> = ladder.steps.iter().map(response_step_to_json).collect();
        obj.insert("respond".to_owned(), json!({ "steps": steps }));
    }
    if let Some(exp) = &f.explanation {
        obj.insert("explanation".to_owned(), explanation_to_json(exp));
    }
    // The extension treats a site list with no gate and no profile as fail-closed
    // for every other host. A profile is that gate.
    if !f.profile_id.is_empty() {
        obj.insert("profileId".to_owned(), Value::String(f.profile_id.clone()));
    }
    Value::Object(obj)
}

#[cfg(test)]
mod tests {
    use lockin_proto::policy::v1::Flow;

    use super::{flow_to_json, gate_to_json, host_to_json, json_to_extension};

    #[test]
    fn a_schedule_gate_keeps_its_windows() {
        use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
        use lockin_proto::policy::v1::{Gate, ScheduleGate, gate};
        let gate = Gate {
            node_id: "evening".into(),
            kind: Some(gate::Kind::Schedule(ScheduleGate {
                windows: vec![WeeklyWindow {
                    days: vec![i32::from(DayOfWeek::Monday)],
                    start_minute: 21 * 60,
                    end_minute: 23 * 60,
                    all_day: false,
                }],
            })),
        };
        let json = gate_to_json(&gate).expect("gate");
        assert_eq!(json["nodeId"], "evening");
        assert_eq!(json["schedule"]["windows"][0]["startMinute"], 21 * 60);
        assert_eq!(
            json["schedule"]["windows"][0]["days"][0],
            "DAY_OF_WEEK_MONDAY"
        );
        assert!(json["schedule"].as_object().is_some_and(|o| !o.is_empty()));
    }

    #[test]
    fn a_profile_reaches_the_extension() {
        let flow = Flow {
            id: "rule-sites".into(),
            profile_id: "profile-safety".into(),
            ..Flow::default()
        };
        let json = flow_to_json(&flow);
        assert_eq!(json["profileId"], "profile-safety");
    }

    #[test]
    fn an_ungated_flow_omits_an_empty_profile() {
        let flow = Flow {
            id: "rule-sites".into(),
            ..Flow::default()
        };
        assert!(flow_to_json(&flow).get("profileId").is_none());
    }

    #[test]
    fn a_policy_push_stays_inside_the_signed_extension_schema() {
        use lockin_proto::browser::v1::{
            FilterCards, HideElement, HostToExtension, PageAction, PolicyPush, WebAppPack,
            host_to_extension, page_action,
        };
        use lockin_proto::extension::v1::SelectorRef;
        use serde_json::json;

        let push = PolicyPush {
            revision: 3,
            flows: vec![Flow {
                id: "kw".into(),
                enabled: true,
                selects: vec![SelectorRef {
                    extension_id: "lockin.builtin.keyword".into(),
                    kind: "keyword".into(),
                    key: "casino".into(),
                    params: [
                        ("keywords".into(), "casino|gambling".into()),
                        ("scanScope".into(), "browsers_only".into()),
                        ("browserEnforcement".into(), "smart_filter".into()),
                    ]
                    .into(),
                    ..SelectorRef::default()
                }],
                ..Flow::default()
            }],
            web_app_packs: vec![WebAppPack {
                extension_id: "lock-in.extension.social.instagram".into(),
                hosts: vec!["instagram.com".into()],
                ..WebAppPack::default()
            }],
            page_actions: vec![
                PageAction {
                    id: "hide-1".into(),
                    origin: "https://www.instagram.com".into(),
                    action: Some(page_action::Action::Hide(HideElement {
                        selector: "svg".into(),
                        ancestor_selector: "div".into(),
                        match_text: vec!["Reels".into()],
                        path_prefixes: vec!["/reels".into()],
                    })),
                    ..PageAction::default()
                },
                PageAction {
                    id: "cards".into(),
                    origin: "https://www.instagram.com".into(),
                    action: Some(page_action::Action::FilterCards(FilterCards::default())),
                    ..PageAction::default()
                },
            ],
            ..PolicyPush::default()
        };
        let json = host_to_json(&HostToExtension {
            request_id: String::new(),
            kind: Some(host_to_extension::Kind::PolicyPush(push)),
        });
        let policy = &json["policyPush"];
        // Older signed builds accept arbitrary params, not new message fields.
        assert!(policy.get("browserEnforcement").is_none());
        assert_eq!(
            policy["flows"],
            json!([{
                "id": "kw", "title": "", "enabled": true,
                "selects": [{
                    "extensionId": "lockin.builtin.keyword", "kind": "keyword", "key": "casino",
                    "params": {
                        "keywords": "casino|gambling",
                        "scanScope": "browsers_only",
                        "browserEnforcement": "smart_filter"
                    }
                }]
            }])
        );
        assert!(policy.get("webAppPacks").is_none());
        assert_eq!(policy["pageActions"].as_array().map(Vec::len), Some(1));
        assert_eq!(policy["pageActions"][0]["hide"]["selector"], "svg");
        assert!(
            policy["pageActions"][0]["hide"]
                .get("ancestorSelector")
                .is_none()
        );
        assert!(policy["pageActions"][0]["hide"].get("matchText").is_none());
    }

    #[test]
    fn hello_and_policy_pull_use_the_linux_nested_shape() {
        use lockin_proto::browser::v1::extension_to_host;
        use serde_json::json;

        let hello = json_to_extension(&json!({
            "requestId": "h1",
            "hello": {
                "appId": "com.google.chrome",
                "extensionVersion": "2.0.0",
                "userAgent": "Chrome"
            }
        }))
        .expect("hello");
        match hello.kind {
            Some(extension_to_host::Kind::Hello(h)) => {
                assert_eq!(h.app_id, "com.google.chrome");
                assert_eq!(h.extension_version, "2.0.0");
            }
            other => panic!("expected hello, got {other:?}"),
        }

        let pull = json_to_extension(&json!({
            "requestId": "p1",
            "policyPull": { "sinceRevision": 4 }
        }))
        .expect("policy pull");
        match pull.kind {
            Some(extension_to_host::Kind::PolicyPull(p)) => {
                assert_eq!(p.since_revision, 4);
            }
            other => panic!("expected policy pull, got {other:?}"),
        }
    }

    #[test]
    fn proxy_and_network_control_messages_parse() {
        use lockin_proto::browser::v1::extension_to_host;
        use serde_json::json;

        let proxy = json_to_extension(&json!({
            "requestId": "proxy-report",
            "proxyReport": {
                "proxyExtensionIds": ["surfshark"],
                "controlledByOther": true
            }
        }))
        .expect("proxy report");
        match proxy.kind {
            Some(extension_to_host::Kind::ProxyReport(report)) => {
                assert_eq!(report.proxy_extension_ids, vec!["surfshark"]);
                assert!(report.controlled_by_other);
            }
            other => panic!("expected proxy report, got {other:?}"),
        }

        let control = json_to_extension(&json!({
            "requestId": "network-start",
            "networkControl": {
                "action": "start",
                "upstreamId": "",
                "route": "/network"
            }
        }))
        .expect("network control");
        match control.kind {
            Some(extension_to_host::Kind::NetworkControl(request)) => {
                assert_eq!(request.action, "start");
                assert_eq!(request.route, "/network");
            }
            other => panic!("expected network control, got {other:?}"),
        }
    }
}
