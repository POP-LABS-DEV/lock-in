//! `lockin-native-host` — Chrome/Firefox `WebExtension` native messaging shim.
//!
//! Speaks standard 4-byte little-endian length-prefixed JSON on stdin/stdout (matching
//! `extensions/src/lib/wire.ts`) and bridges to `lockind` over `DaemonService::NativeHostStream`
//! on `/run/lockin/lockind.sock` (or `LOCKIN_SOCKET`), attaching authoritative `/proc/$PPID/exe`
//! and cgroup browser identification so browsers cannot spoof their identity.

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;

use lockin_linux::browser::native_host::resolve_browser_app_id;
use lockin_proto::browser::v1::{
    ActionStatusReport, BrowserHeartbeat, BrowserHello, BrowserProxyReport, CapabilityReport,
    ExtensionToHost, HostToExtension, NetworkControlRequest, PageAction, PageBlockResult,
    PageCheck, PageUsage, PolicyPull, ScreenBlockResult, ViewportCaptureResult, extension_to_host,
    host_to_extension, page_action,
};
use lockin_proto::ipc::v1::NativeHostStreamRequest;
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

#[tokio::main]
async fn main() {
    let sock_path = std::env::var("LOCKIN_SOCKET")
        .map_or_else(|_| PathBuf::from("/run/lockin/lockind.sock"), PathBuf::from);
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

    let supports_v110 = Arc::new(AtomicBool::new(false));
    let writer_supports_v110 = Arc::clone(&supports_v110);
    let reader_supports_v110 = Arc::clone(&supports_v110);

    // Forward lockind -> browser stdout (JSON framed).
    let writer_task = tokio::spawn(async move {
        let mut stdout = io::stdout();
        while let Ok(Some(resp)) = inbound.message().await {
            if let Some(msg) = resp.message {
                let val = host_to_json(&msg, writer_supports_v110.load(Ordering::Acquire));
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
                if let Some(extension_to_host::Kind::Hello(hello)) = &ext_msg.kind {
                    reader_supports_v110.store(
                        version_supports_v110(&hello.extension_version),
                        Ordering::Release,
                    );
                }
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
    let ppid = fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|s| s.rsplit_once(')').map(|(_, rest)| rest.to_owned()))
        .and_then(|rest| rest.split_whitespace().nth(1)?.parse::<u32>().ok())
        .unwrap_or(0);
    let exe = fs::read_link(format!("/proc/{ppid}/exe"))
        .ok()
        .map_or_default(|p| p.to_string_lossy().into_owned());
    let cgroup = fs::read_to_string(format!("/proc/{ppid}/cgroup")).unwrap_or_default();
    (ppid, exe, cgroup)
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

fn version_supports_v110(version: &str) -> bool {
    let core = version.trim().split(['-', '+']).next().unwrap_or("");
    let mut parts = core.split('.');
    let Some(major) = parts.next().and_then(|p| p.parse::<u32>().ok()) else {
        return false;
    };
    let minor = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .unwrap_or(0);
    (major, minor) >= (1, 1)
}

fn host_to_json(msg: &HostToExtension, supports_v110: bool) -> Value {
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
            obj.insert("policyPush".to_owned(), policy_push_json(p, supports_v110));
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

fn policy_push_json(p: &lockin_proto::browser::v1::PolicyPush, supports_v110: bool) -> Value {
    let flows_json: Vec<Value> = p.flows.iter().map(flow_to_json).collect();
    // Both signed 1.0.2 and 1.1.0 decode with `ignoreUnknownFields: false` and
    // drop the entire push on unknown keys. Only emit 1.1.0 fields once the
    // extension reports >= 1.1.0 in BrowserHello.
    let actions_json: Vec<Value> = p
        .page_actions
        .iter()
        .filter_map(|a| page_action_to_json(a, supports_v110))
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
    if supports_v110 && !p.web_app_packs.is_empty() {
        push_obj["webAppPacks"] =
            Value::Array(p.web_app_packs.iter().map(web_app_pack_to_json).collect());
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

fn page_action_to_json(action: &PageAction, supports_v110: bool) -> Option<Value> {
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
            let scoped = !h.ancestor_selector.is_empty()
                || !h.match_text.is_empty()
                || !h.path_prefixes.is_empty();
            if supports_v110 {
                let mut hide_obj = json!({ "selector": h.selector });
                if !h.ancestor_selector.is_empty() {
                    hide_obj["ancestorSelector"] = Value::String(h.ancestor_selector.clone());
                }
                if !h.match_text.is_empty() {
                    hide_obj["matchText"] = json!(h.match_text);
                }
                if !h.path_prefixes.is_empty() {
                    hide_obj["pathPrefixes"] = json!(h.path_prefixes);
                }
                obj.insert("hide".to_owned(), hide_obj);
            } else {
                // Never strip scoping qualifiers into a broad selector that
                // would hide every matching ancestor on the whole origin.
                if scoped {
                    return None;
                }
                obj.insert("hide".to_owned(), json!({ "selector": h.selector }));
            }
        }
        Some(page_action::Action::Remove(r)) => {
            obj.insert("remove".to_owned(), json!({ "selector": r.selector }));
        }
        Some(page_action::Action::FilterCards(fc)) if supports_v110 => {
            obj.insert(
                "filterCards".to_owned(),
                json!({
                    "extensionId": fc.extension_id,
                    "entityKind": fc.entity_kind,
                    "cardSelector": fc.card_selector,
                    "entitySelectors": fc.entity_selectors,
                    "entityAttr": fc.entity_attr,
                    "entityRegex": fc.entity_regex,
                    "stripPrefix": fc.strip_prefix,
                    "allowlistMode": fc.allowlist_mode,
                    "keys": fc.keys,
                    "requiredPathPrefixes": fc.required_path_prefixes,
                }),
            );
        }
        Some(page_action::Action::Control(c)) if supports_v110 => {
            obj.insert(
                "control".to_owned(),
                json!({
                    "extensionId": c.extension_id,
                    "controlKey": c.control_key,
                    "controlKind": web_control_kind_name(c.control_kind),
                    "pathPrefixes": c.path_prefixes,
                    "params": c.params,
                }),
            );
        }
        // filterCards and control are unknown to signed 1.0.2 extensions.
        _ => return None,
    }
    Some(Value::Object(obj))
}

fn web_control_kind_name(kind: i32) -> &'static str {
    use lockin_proto::builtin::v1::WebControlKind;
    match WebControlKind::try_from(kind) {
        Ok(WebControlKind::DisableAutoplay) => "WEB_CONTROL_KIND_DISABLE_AUTOPLAY",
        Ok(WebControlKind::RewriteUrlPrefix) => "WEB_CONTROL_KIND_REWRITE_URL_PREFIX",
        Ok(WebControlKind::ForceAudioOnly) => "WEB_CONTROL_KIND_FORCE_AUDIO_ONLY",
        Ok(WebControlKind::PauseMedia) => "WEB_CONTROL_KIND_PAUSE_MEDIA",
        Ok(WebControlKind::HideThumbnails) => "WEB_CONTROL_KIND_HIDE_THUMBNAILS",
        Ok(WebControlKind::MutePreviews) => "WEB_CONTROL_KIND_MUTE_PREVIEWS",
        Ok(WebControlKind::ForceRestrictedMode) => "WEB_CONTROL_KIND_FORCE_RESTRICTED_MODE",
        _ => "WEB_CONTROL_KIND_UNSPECIFIED",
    }
}

fn web_app_pack_to_json(pack: &lockin_proto::browser::v1::WebAppPack) -> Value {
    json!({
        "extensionId": pack.extension_id,
        "displayName": pack.display_name,
        "hosts": pack.hosts,
        "defaultRedirectSurface": pack.default_redirect_surface,
        "surfaces": pack.surfaces.iter().map(|s| json!({
            "key": s.key,
            "webPathPrefixes": s.web_path_prefixes,
            "webCanonicalUrl": s.web_canonical_url,
            "isModal": s.is_modal,
        })).collect::<Vec<_>>(),
        "entityRules": pack.entity_rules.iter().map(|r| json!({
            "selectorKind": r.selector_kind,
            "hosts": r.hosts,
            "requiredSurfaceKeys": r.required_surface_keys,
            "urlPathRegex": r.url_path_regex,
            "captureGroup": r.capture_group,
            "domSelectors": r.dom_selectors,
            "domAttr": r.dom_attr,
            "domValueRegex": r.dom_value_regex,
            "stripPrefix": r.strip_prefix,
            "ignoreValues": r.ignore_values,
            "emitUnknownOnSurface": r.emit_unknown_on_surface,
        })).collect::<Vec<_>>(),
        "controls": pack.controls.iter().map(|c| json!({
            "key": c.key,
            "displayName": c.display_name,
            "description": c.description,
            "controlKind": web_control_kind_name(c.control_kind),
            "hosts": c.hosts,
            "surfaceKeys": c.surface_keys,
            "params": c.params,
        })).collect::<Vec<_>>(),
        "callSignals": pack.call_signals.iter().map(|cs| json!({
            "signalPrefix": cs.signal_prefix,
            "webHosts": cs.web_hosts,
            "webActiveSelectors": cs.web_active_selectors,
            "webTargetSelectors": cs.web_target_selectors,
        })).collect::<Vec<_>>(),
    })
}

fn gate_stub_json(gate: &lockin_proto::policy::v1::Gate) -> Option<Value> {
    use lockin_proto::policy::v1::gate::Kind;
    let key = match gate.kind.as_ref()? {
        Kind::All(_) => "all",
        Kind::Any(_) => "any",
        Kind::Negate(_) => "negate",
        Kind::Schedule(_) => "schedule",
        Kind::Quota(_) => "quota",
        Kind::Signal(_) => "signal",
        Kind::Cooldown(_) => "cooldown",
        Kind::Profile(_) => "profile",
    };
    let mut obj = serde_json::Map::new();
    obj.insert(key.to_owned(), json!({}));
    if !gate.node_id.is_empty() {
        obj.insert("nodeId".to_owned(), Value::String(gate.node_id.clone()));
    }
    Some(Value::Object(obj))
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
    if let Some(gate) = step.gate.as_ref().and_then(gate_stub_json) {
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
    if let Some(gate) = f.gate.as_ref().and_then(gate_stub_json) {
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

    use super::{flow_to_json, host_to_json, json_to_extension, version_supports_v110};

    #[allow(clippy::too_many_lines)]
    fn sample_policy_push() -> lockin_proto::browser::v1::PolicyPush {
        use lockin_proto::browser::v1::{
            ApplyControl, FilterCards, HideElement, PageAction, PolicyPush, RemoveElement,
            ServiceHostGroup, WebAppPack, WebSurfaceRule, page_action,
        };
        use lockin_proto::builtin::v1::{
            CallSignalPattern, WebControlKind, WebControlPattern, WebEntityRule,
        };
        use lockin_proto::extension::v1::SelectorRef;
        use lockin_proto::policy::v1::{Explanation, SelectMode};

        PolicyPush {
            revision: 7,
            flows: vec![
                Flow {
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
                },
                Flow {
                    id: "site-example".into(),
                    title: "Example".into(),
                    enabled: true,
                    select_mode: i32::from(SelectMode::Listed),
                    selects: vec![SelectorRef {
                        extension_id: "lockin.builtin.web".into(),
                        kind: "host".into(),
                        key: "example.com".into(),
                        ..SelectorRef::default()
                    }],
                    explanation: Some(Explanation {
                        headline: "Blocked".into(),
                        detail: "Site rule".into(),
                        next: String::new(),
                    }),
                    ..Flow::default()
                },
            ],
            locked: true,
            force_safe_search: true,
            youtube_restricted_mode: true,
            service_hosts: vec![ServiceHostGroup {
                service_id: "youtube".into(),
                canonical_hosts: vec!["youtube.com".into()],
                alias_hosts: vec!["invidious.example.org".into()],
            }],
            web_app_packs: vec![WebAppPack {
                extension_id: "lock-in.extension.social.instagram".into(),
                display_name: "Instagram".into(),
                hosts: vec!["instagram.com".into()],
                default_redirect_surface: "dm".into(),
                surfaces: vec![WebSurfaceRule {
                    key: "reels".into(),
                    web_path_prefixes: vec!["/reels".into()],
                    web_canonical_url: "https://www.instagram.com/reels/".into(),
                    is_modal: false,
                }],
                entity_rules: vec![WebEntityRule {
                    selector_kind: "profile".into(),
                    hosts: vec!["instagram.com".into()],
                    url_path_regex: "/([^/]+)".into(),
                    capture_group: 1,
                    ..WebEntityRule::default()
                }],
                controls: vec![WebControlPattern {
                    key: "no_autoplay".into(),
                    display_name: "No Autoplay".into(),
                    description: "Stop autoplay".into(),
                    control_kind: i32::from(WebControlKind::DisableAutoplay),
                    hosts: vec!["instagram.com".into()],
                    surface_keys: vec!["reels".into()],
                    params: [("mode".into(), "off".into())].into(),
                }],
                call_signals: vec![CallSignalPattern {
                    signal_prefix: "call_".into(),
                    web_hosts: vec!["discord.com".into()],
                    web_active_selectors: vec![".rtc".into()],
                    web_target_selectors: vec![".target".into()],
                    ..CallSignalPattern::default()
                }],
            }],
            page_actions: vec![
                PageAction {
                    id: "hide-plain".into(),
                    origin: "https://www.instagram.com".into(),
                    revision: 7,
                    expires_at_unix_ms: 4_102_444_800_000,
                    action: Some(page_action::Action::Hide(HideElement {
                        selector: ".reels-tab".into(),
                        ..HideElement::default()
                    })),
                },
                PageAction {
                    id: "hide-scoped".into(),
                    origin: "https://www.instagram.com".into(),
                    revision: 7,
                    expires_at_unix_ms: 4_102_444_800_000,
                    action: Some(page_action::Action::Hide(HideElement {
                        selector: "div".into(),
                        ancestor_selector: "div".into(),
                        match_text: vec!["Reels".into()],
                        path_prefixes: vec!["/reels".into()],
                    })),
                },
                PageAction {
                    id: "rm-1".into(),
                    origin: "https://www.instagram.com".into(),
                    revision: 7,
                    expires_at_unix_ms: 4_102_444_800_000,
                    action: Some(page_action::Action::Remove(RemoveElement {
                        selector: ".explore-tab".into(),
                    })),
                },
                PageAction {
                    id: "cards".into(),
                    origin: "https://www.instagram.com".into(),
                    revision: 7,
                    expires_at_unix_ms: 4_102_444_800_000,
                    action: Some(page_action::Action::FilterCards(FilterCards {
                        extension_id: "lock-in.extension.social.instagram".into(),
                        entity_kind: "profile".into(),
                        card_selector: "article".into(),
                        entity_selectors: vec!["a".into()],
                        keys: vec!["spam".into()],
                        ..FilterCards::default()
                    })),
                },
                PageAction {
                    id: "ctrl".into(),
                    origin: "https://www.instagram.com".into(),
                    revision: 7,
                    expires_at_unix_ms: 4_102_444_800_000,
                    action: Some(page_action::Action::Control(ApplyControl {
                        extension_id: "lock-in.extension.social.instagram".into(),
                        control_key: "no_autoplay".into(),
                        control_kind: i32::from(WebControlKind::DisableAutoplay),
                        path_prefixes: vec!["/reels".into()],
                        params: [("mode".into(), "off".into())].into(),
                    })),
                },
            ],
            ..PolicyPush::default()
        }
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
    fn version_supports_v110_parses_extension_versions() {
        assert!(!version_supports_v110(""));
        assert!(!version_supports_v110("garbage"));
        assert!(!version_supports_v110("0.3.10"));
        assert!(!version_supports_v110("1.0.2"));
        assert!(!version_supports_v110("1.0.9"));
        assert!(version_supports_v110("1.1.0"));
        assert!(version_supports_v110("1.1.1"));
        assert!(version_supports_v110("1.10.0"));
        assert!(version_supports_v110("2.0.0"));
        assert!(version_supports_v110("1.1.0-rc.1"));
    }

    #[test]
    fn a_policy_push_stays_inside_the_signed_102_extension_schema() {
        use lockin_proto::browser::v1::{HostToExtension, host_to_extension};
        use serde_json::json;

        let json = host_to_json(
            &HostToExtension {
                request_id: String::new(),
                kind: Some(host_to_extension::Kind::PolicyPush(sample_policy_push())),
            },
            false,
        );
        let policy = &json["policyPush"];
        let allowed_top: std::collections::BTreeSet<&str> = [
            "revision",
            "flows",
            "locked",
            "forceSafeSearch",
            "youtubeRestrictedMode",
            "requirePrivateBrowsing",
            "pageActions",
            "serviceHosts",
        ]
        .into_iter()
        .collect();
        for key in policy.as_object().expect("policyPush object").keys() {
            assert!(
                allowed_top.contains(key.as_str()),
                "key {key} is rejected by signed 1.0.2"
            );
        }
        // Older signed builds accept arbitrary params, not new message fields.
        assert!(policy.get("browserEnforcement").is_none());
        assert_eq!(
            policy["flows"][0],
            json!({
                "id": "kw", "title": "", "enabled": true,
                "selects": [{
                    "extensionId": "lockin.builtin.keyword", "kind": "keyword", "key": "casino",
                    "params": {
                        "keywords": "casino|gambling",
                        "scanScope": "browsers_only",
                        "browserEnforcement": "smart_filter"
                    }
                }]
            })
        );
        assert!(policy.get("webAppPacks").is_none());
        // Scoped hide (with ancestorSelector/matchText/pathPrefixes), filterCards,
        // and control are omitted so 1.0.2 neither drops the push nor hides every
        // matching ancestor on the page.
        let actions = policy["pageActions"].as_array().expect("pageActions");
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0]["id"], "hide-plain");
        assert_eq!(actions[0]["hide"], json!({ "selector": ".reels-tab" }));
        assert_eq!(actions[1]["id"], "rm-1");
        assert_eq!(actions[1]["remove"], json!({ "selector": ".explore-tab" }));
    }

    #[test]
    fn a_policy_push_keeps_full_schema_for_signed_110_and_newer() {
        use lockin_proto::browser::v1::{HostToExtension, host_to_extension};
        use serde_json::json;

        let json = host_to_json(
            &HostToExtension {
                request_id: String::new(),
                kind: Some(host_to_extension::Kind::PolicyPush(sample_policy_push())),
            },
            true,
        );
        let policy = &json["policyPush"];
        let allowed_top: std::collections::BTreeSet<&str> = [
            "revision",
            "flows",
            "locked",
            "forceSafeSearch",
            "youtubeRestrictedMode",
            "requirePrivateBrowsing",
            "pageActions",
            "serviceHosts",
            "webAppPacks",
        ]
        .into_iter()
        .collect();
        for key in policy.as_object().expect("policyPush object").keys() {
            assert!(
                allowed_top.contains(key.as_str()),
                "key {key} is rejected by signed 1.1.0"
            );
        }
        let actions = policy["pageActions"].as_array().expect("pageActions");
        assert_eq!(actions.len(), 5);
        assert_eq!(
            actions[1]["hide"],
            json!({
                "selector": "div",
                "ancestorSelector": "div",
                "matchText": ["Reels"],
                "pathPrefixes": ["/reels"],
            })
        );
        assert_eq!(actions[3]["filterCards"]["entityKind"], "profile");
        assert_eq!(
            actions[4]["control"]["controlKind"],
            "WEB_CONTROL_KIND_DISABLE_AUTOPLAY"
        );
        assert_eq!(
            policy["webAppPacks"][0]["extensionId"],
            "lock-in.extension.social.instagram"
        );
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
