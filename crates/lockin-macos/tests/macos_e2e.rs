//! Sandbox end-to-end checks for `lockind-macos`.
//!
//! These start a real daemon on a temp root. They do not claim Accessibility,
//! Screen Recording, root, or signing succeeded.

#![allow(clippy::too_many_lines)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lockin_netmacos::{PfSpec, pf_anchor_rules, pf_rules_stay_scoped};
use lockin_proto::browser::v1::{
    BrowserHello, ExtensionToHost, extension_to_host, host_to_extension,
};
use lockin_proto::detect::v1::ScreenWatchStatus;
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use lockin_proto::ipc::v1::{
    EventClientKind, InvokeEnforcerRequest, NativeHostStreamRequest, OverlayAction,
    RelayCallRequest, RpcValue, WatchEventsRequest, rpc_value, watch_events_response,
};
use lockin_proto::policy::v1::{
    Decision, EvalContext, Event, Flow, HitSource, ResponseLadder, ResponseStep, SelectorHit,
    event as event_kind, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

const FAKE_APP: &str = "com.lockin.e2e.blocked";

struct DaemonGuard {
    child: Child,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn bytes_arg(v: Vec<u8>) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::BytesValue(v)),
    }
}

fn bool_arg(v: bool) -> RpcValue {
    RpcValue {
        kind: Some(rpc_value::Kind::BoolValue(v)),
    }
}

fn extract_bytes(v: Option<&RpcValue>) -> Vec<u8> {
    match v.and_then(|x| x.kind.as_ref()) {
        Some(rpc_value::Kind::BytesValue(b)) => b.clone(),
        _ => Vec::new(),
    }
}

fn wait_for(path: &std::path::Path, timeout: Duration) {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {}", path.display());
}

async fn connect_daemon(
    sock: std::path::PathBuf,
) -> DaemonServiceClient<tonic::transport::Channel> {
    let channel = Endpoint::try_from("http://[::]:50051")
        .expect("uri")
        .connect_with_connector(service_fn(move |_: Uri| {
            let p = sock.clone();
            async move {
                let s = UnixStream::connect(p).await?;
                Ok::<_, std::io::Error>(hyper_util::rt::TokioIo::new(s))
            }
        }))
        .await
        .expect("connect uds");
    DaemonServiceClient::new(channel)
}

fn blocking_flow() -> Flow {
    Flow {
        id: "e2e-block-fake".to_owned(),
        title: "Block fake app".to_owned(),
        enabled: true,
        selects: vec![SelectorRef {
            extension_id: "lockin.builtin.apps".to_owned(),
            kind: "app".to_owned(),
            key: FAKE_APP.to_owned(),
            ..SelectorRef::default()
        }],
        respond: Some(ResponseLadder {
            steps: vec![ResponseStep {
                from_attempt: 1,
                action: Some(response_step::Action::Block(
                    lockin_proto::policy::v1::BlockAction::default(),
                )),
                ..ResponseStep::default()
            }],
            ..ResponseLadder::default()
        }),
        ..Flow::default()
    }
}

fn eval_context() -> EvalContext {
    EvalContext {
        now_unix_ms: 1_700_000_000_000,
        trusted_unix_ms: 1_700_000_000_000,
        platform: i32::from(lockin_proto::common::v1::Platform::Macos),
        ..EvalContext::default()
    }
}

fn hit_event(app_id: &str) -> Event {
    Event {
        at_unix_ms: 1_700_000_000_000,
        event_id: "e2e-hit".to_owned(),
        kind: Some(event_kind::Kind::Hit(SelectorHit {
            source: i32::from(HitSource::Foreground),
            app_id: app_id.to_owned(),
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: app_id.to_owned(),
                ..SelectorRef::default()
            }],
            ..SelectorHit::default()
        })),
        ..Event::default()
    }
}

#[tokio::test]
async fn sandbox_daemon_blocks_fake_app_and_roundtrips_host() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let sock = tmp.path().join("lockind.sock");
    let host_sock = tmp.path().join("state").join("host.sock");
    let daemon_bin = tmp.path().join("lockind-macos");
    std::fs::copy(env!("CARGO_BIN_EXE_lockind-macos"), &daemon_bin).expect("copy daemon");
    let child = Command::new(&daemon_bin)
        .args(["--sandbox", tmp.path().to_str().expect("utf8")])
        .current_dir(tmp.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn lockind-macos");
    let mut daemon = DaemonGuard { child };
    wait_for(&sock, Duration::from_secs(15));
    wait_for(&host_sock, Duration::from_secs(15));

    let mut client = connect_daemon(sock).await;

    let bundle_resp = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "readBundle".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("readBundle")
        .into_inner();
    assert!(
        bundle_resp.error_code.is_empty(),
        "{}",
        bundle_resp.error_message
    );
    let bundle_bytes = extract_bytes(bundle_resp.result.as_ref());
    let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).expect("decode bundle");
    assert!(bundle.apps.is_some(), "Mac startup bundle seeded");

    let missing = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "evaluate".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("evaluate missing")
        .into_inner();
    assert_eq!(missing.error_code, "invalid_argument");

    let empty = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "evaluate".to_owned(),
            args: vec![
                bytes_arg(Vec::new()),
                bytes_arg(Vec::new()),
                bytes_arg(Vec::new()),
            ],
        })
        .await
        .expect("evaluate empty")
        .into_inner();
    assert_eq!(empty.error_code, "invalid_argument");

    let applied = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "applyFlow".to_owned(),
            args: vec![bytes_arg(blocking_flow().encode_to_vec()), bool_arg(false)],
        })
        .await
        .expect("applyFlow")
        .into_inner();
    assert!(
        applied.error_code.is_empty(),
        "applyFlow: {} {}",
        applied.error_code,
        applied.error_message
    );
    let live_bundle = extract_bytes(applied.result.as_ref());
    assert_ne!(live_bundle, [] as [u8; 0]);

    let verdict_bytes = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "evaluate".to_owned(),
            args: vec![
                bytes_arg(live_bundle.clone()),
                bytes_arg(eval_context().encode_to_vec()),
                bytes_arg(hit_event(FAKE_APP).encode_to_vec()),
            ],
        })
        .await
        .expect("evaluate")
        .into_inner();
    assert!(
        verdict_bytes.error_code.is_empty(),
        "{}",
        verdict_bytes.error_message
    );
    let verdict = lockin_proto::policy::v1::Verdict::decode(
        extract_bytes(verdict_bytes.result.as_ref()).as_slice(),
    )
    .expect("verdict");
    assert_eq!(verdict.decision(), Decision::Block);
    assert_eq!(verdict.flow_id, "e2e-block-fake");

    let screen = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "screenStatus".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("screenStatus")
        .into_inner();
    let status = ScreenWatchStatus::decode(extract_bytes(screen.result.as_ref()).as_slice())
        .expect("screen");
    if !lockin_macos::screen::permission_granted() {
        assert!(
            status.watch_down,
            "missing Screen Recording must be degraded"
        );
        assert!(status.reason.contains("SENSOR_SCREEN_WATCH"));
    }

    let bad = client
        .relay_call(RelayCallRequest {
            method: "POST".to_owned(),
            path: "/lockin.relay.v1.SyncService/../Admin".to_owned(),
            headers: HashMap::default(),
            body: Vec::new(),
        })
        .await;
    assert!(bad.is_err(), "relay allowlist must reject traversal");

    let mut events = client
        .watch_events(WatchEventsRequest {
            client_kind: i32::from(EventClientKind::Ui),
        })
        .await
        .expect("watch")
        .into_inner();

    let mut host = StdUnixStream::connect(&host_sock).expect("host.sock");
    host.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("timeout");
    writeln!(host, "activate\t4242\t{FAKE_APP}\tFake").expect("activate");
    host.flush().expect("flush");

    let mut reader = BufReader::new(host.try_clone().expect("clone"));
    let mut saw_show = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if line.starts_with("overlay show") && line.contains(FAKE_APP) {
                    saw_show = true;
                    break;
                }
            }
        }
    }
    assert!(
        saw_show,
        "host must receive overlay show for the blocked app"
    );

    writeln!(host, "activate\t1\tcom.apple.finder\tFinder").expect("finder");
    host.flush().expect("flush finder");
    let mut saw_hide = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                if line.trim() == "overlay hide" {
                    saw_hide = true;
                    break;
                }
            }
        }
    }
    assert!(saw_hide, "leaving the blocked app hides the overlay");

    let overlay_deadline = Instant::now() + Duration::from_secs(3);
    let mut saw_overlay_event = false;
    while Instant::now() < overlay_deadline {
        if let Ok(Ok(Some(ev))) =
            tokio::time::timeout(Duration::from_millis(200), events.message()).await
            && let Some(watch_events_response::Event::OverlayCommand(cmd)) = ev.event
            && cmd.app_id == FAKE_APP
            && cmd.action == i32::from(OverlayAction::Show)
        {
            saw_overlay_event = true;
            break;
        }
    }
    assert!(
        saw_overlay_event,
        "WatchEvents must emit OverlayCommand show"
    );

    let (ntx, nrx) = mpsc::channel(8);
    let mut native = client
        .native_host_stream(ReceiverStream::new(nrx))
        .await
        .expect("nativeHostStream")
        .into_inner();
    ntx.send(NativeHostStreamRequest {
        browser_pid: 99,
        browser_exe: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".to_owned(),
        browser_cgroup: String::new(),
        resolved_app_id: "com.google.chrome".to_owned(),
        message: Some(ExtensionToHost {
            request_id: "h1".to_owned(),
            kind: Some(extension_to_host::Kind::Hello(BrowserHello {
                app_id: "com.google.chrome".to_owned(),
                extension_version: "2.0.0".to_owned(),
                user_agent: "Chrome".to_owned(),
                pairing_token: Vec::new(),
            })),
        }),
    })
    .await
    .expect("hello");
    let welcome = native
        .message()
        .await
        .expect("recv")
        .expect("welcome")
        .message
        .expect("msg");
    assert!(matches!(
        welcome.kind,
        Some(host_to_extension::Kind::Welcome(_))
    ));

    let _ = daemon.child.kill();
}

#[test]
fn pf_rules_stay_scoped_for_the_mac_tunnel() {
    let rules = pf_anchor_rules(&PfSpec::default()).expect("rules");
    assert!(pf_rules_stay_scoped(&rules));
    assert!(!rules.to_ascii_lowercase().contains("-f all"));
    assert!(!rules.contains("block drop all"));
}

#[test]
fn install_dry_run_prints_the_user_socket() {
    let tmp = tempfile::tempdir().expect("home");
    let script =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/macos-install.sh");
    let out = Command::new("bash")
        .arg(&script)
        .arg("--dry-run")
        .env("HOME", tmp.path())
        .output()
        .expect("dry-run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Library/Application Support/Lock-In/lockind.sock"));
    assert!(text.contains("--user"));
    assert!(
        !tmp.path()
            .join("Library/Application Support/Lock-In")
            .exists(),
        "dry-run must not write HOME"
    );
}
