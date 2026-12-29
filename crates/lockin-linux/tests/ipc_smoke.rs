//! End-to-end smoke test of the Linux daemon UDS gRPC server (`DaemonService`),
//! exercising `InvokeEnforcer`, `InvokeDevice`, `WatchEvents`, `NativeHostStream`, and `SourceEditLease`.

#![allow(clippy::too_many_lines, clippy::assert_is_empty)]

use std::io;

use lockin_linux::ipc::DaemonState;
use lockin_linux::ipc::server::serve_unix_socket;
use lockin_linux::paths::LinuxPaths;
use lockin_proto::browser::v1::{
    BrowserHello, ExtensionToHost, PageCheck, extension_to_host, host_to_extension,
};
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use lockin_proto::ipc::v1::{
    EventClientKind, GetSourceEditLeaseRequest, InvokeDeviceRequest, InvokeEnforcerRequest,
    NativeHostStreamRequest, RequestSourceEditRequest, RevokeSourceEditRequest, RpcValue,
    WatchEventsRequest, rpc_value,
};
use lockin_proto::network::v1::{CaptureState, NetworkRuntimeState, OperationPhase};
use lockin_proto::policy::v1::Decision;
use lockin_proto::sync::v1::PolicyBundle;
use prost::Message;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

#[tokio::test]
async fn uds_daemon_round_trips_enforcer_device_events_and_native_host() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = LinuxPaths::sandbox(tmp.path());
    let sock = paths.socket_path.clone();
    let state = DaemonState::open(paths).expect("daemon state");

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let srv = tokio::spawn(async move {
        let _ = serve_unix_socket(state, shutdown_rx).await;
    });

    // Wait briefly for UDS bind.
    for _ in 0..30 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    let channel = Endpoint::try_from("http://[::]:50051")
        .expect("uri")
        .connect_with_connector(service_fn(move |_: Uri| {
            let p = sock.clone();
            async move {
                let s = UnixStream::connect(p).await?;
                Ok::<_, io::Error>(hyper_util::rt::TokioIo::new(s))
            }
        }))
        .await
        .expect("connect uds");

    let mut client = DaemonServiceClient::new(channel);

    // 1. InvokeEnforcer: coreVersion + readBundle
    let ver = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "coreVersion".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("coreVersion")
        .into_inner();
    assert_eq!(ver.error_code.len(), 0);
    assert!(!extract_string(ver.result.as_ref()).is_empty());

    let bundle_resp = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "readBundle".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("readBundle")
        .into_inner();
    let bundle_bytes = extract_bytes(bundle_resp.result.as_ref());
    let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).expect("decode bundle");
    assert!(bundle.apps.is_some(), "Linux startup bundle seeded");

    // 2. InvokeDevice: deviceState + netState
    let dev = client
        .invoke_device(InvokeDeviceRequest {
            method: "deviceState".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("deviceState")
        .into_inner();
    let dev_state = lockin_proto::device::v1::DeviceState::decode(
        extract_bytes(dev.result.as_ref()).as_slice(),
    )
    .expect("decode DeviceState");
    assert!(!dev_state.provisioning.expect("prov").steps.is_empty());

    let net = client
        .invoke_device(InvokeDeviceRequest {
            method: "netState".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("netState")
        .into_inner();
    assert_eq!(net.error_code.len(), 0);

    let start = client
        .invoke_device(InvokeDeviceRequest {
            method: "netStart".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("netStart")
        .into_inner();
    assert_eq!(start.error_code.len(), 0);

    let stop = client
        .invoke_device(InvokeDeviceRequest {
            method: "netStop".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("netStop")
        .into_inner();
    assert_eq!(stop.error_code.len(), 0);
    assert_eq!(extract_string(stop.result.as_ref()), "applied");
    let runtime = client
        .invoke_device(InvokeDeviceRequest {
            method: "netRuntime".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("netRuntime")
        .into_inner();
    let runtime = NetworkRuntimeState::decode(extract_bytes(runtime.result.as_ref()).as_slice())
        .expect("decode NetworkRuntimeState");
    assert_eq!(runtime.operation_phase(), OperationPhase::Disabled);
    assert_eq!(runtime.android_capture(), CaptureState::Absent);

    // 3. WatchEvents receives initial bundle + tray + sync snapshots
    let mut events = client
        .watch_events(WatchEventsRequest {
            client_kind: i32::from(EventClientKind::Ui),
        })
        .await
        .expect("watchEvents")
        .into_inner();
    let first = events.message().await.expect("first").expect("some");
    assert!(first.event.is_some());

    // 4. NativeHostStream Hello -> Welcome and PageCheck -> Allow
    let (ntx, nrx) = mpsc::channel(8);
    let mut native = client
        .native_host_stream(ReceiverStream::new(nrx))
        .await
        .expect("nativeHostStream")
        .into_inner();
    ntx.send(NativeHostStreamRequest {
        browser_pid: 1234,
        browser_exe: "/usr/lib/firefox/firefox".to_owned(),
        browser_cgroup: String::new(),
        resolved_app_id: "firefox".to_owned(),
        message: Some(ExtensionToHost {
            request_id: "h1".to_owned(),
            kind: Some(extension_to_host::Kind::Hello(BrowserHello {
                app_id: "firefox".to_owned(),
                extension_version: "2.0.0".to_owned(),
                user_agent: "Firefox".to_owned(),
                pairing_token: Vec::new(),
            })),
        }),
    })
    .await
    .expect("send hello");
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

    ntx.send(NativeHostStreamRequest {
        browser_pid: 1234,
        browser_exe: "/usr/lib/firefox/firefox".to_owned(),
        browser_cgroup: String::new(),
        resolved_app_id: "firefox".to_owned(),
        message: Some(ExtensionToHost {
            request_id: "p1".to_owned(),
            kind: Some(extension_to_host::Kind::PageCheck(PageCheck {
                url: "https://example.org/".to_owned(),
                tab_id: 1,
                top_frame: true,
                page_selectors: Vec::new(),
            })),
        }),
    })
    .await
    .expect("send pagecheck");
    let pc = native
        .message()
        .await
        .expect("recv")
        .expect("pc")
        .message
        .expect("msg");
    match pc.kind {
        Some(host_to_extension::Kind::PageCheckResult(res)) => {
            assert_eq!(res.verdict.expect("v").decision(), Decision::Allow);
        }
        other => panic!("unexpected native host reply: {other:?}"),
    }
    drop(ntx);

    // 5. SourceEditLease grant/get/revoke while unlocked
    let granted = client
        .request_source_edit(RequestSourceEditRequest {
            paths: vec!["/home/alice/projects/lock-in".to_owned()],
            duration_minutes: 15,
            ..RequestSourceEditRequest::default()
        })
        .await
        .expect("request lease")
        .into_inner();
    assert!(granted.granted);
    let lease = client
        .get_source_edit_lease(GetSourceEditLeaseRequest {})
        .await
        .expect("get lease")
        .into_inner();
    assert!(lease.active);
    let _ = client
        .revoke_source_edit(RevokeSourceEditRequest {})
        .await
        .expect("revoke");
    let after = client
        .get_source_edit_lease(GetSourceEditLeaseRequest {})
        .await
        .expect("after")
        .into_inner();
    assert!(!after.active);

    drop(events);
    drop(native);
    drop(client);
    let _ = shutdown_tx.send(true);
    let _ = srv.await;
}

fn extract_string(v: Option<&RpcValue>) -> String {
    match v.and_then(|x| x.kind.as_ref()) {
        Some(rpc_value::Kind::StringValue(s)) => s.clone(),
        _ => String::new(),
    }
}

fn extract_bytes(v: Option<&RpcValue>) -> Vec<u8> {
    match v.and_then(|x| x.kind.as_ref()) {
        Some(rpc_value::Kind::BytesValue(b)) => b.clone(),
        _ => Vec::new(),
    }
}
