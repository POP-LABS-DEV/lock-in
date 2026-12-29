//! Live UDS roundtrip against a sandbox `lockind-macos`.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lockin_proto::device::v1::{DeviceState, InstalledApps};
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use lockin_proto::ipc::v1::{
    EventClientKind, InvokeDeviceRequest, InvokeEnforcerRequest, RpcValue, WatchEventsRequest,
};
use prost::Message;
use tokio::net::UnixStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

struct DaemonGuard {
    child: Child,
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn connect(sock: std::path::PathBuf) -> DaemonServiceClient<tonic::transport::Channel> {
    let channel = Endpoint::try_from("http://[::]:50051")
        .expect("endpoint")
        .connect_with_connector(service_fn(move |_: Uri| {
            let path = sock.clone();
            async move {
                let stream = UnixStream::connect(path).await?;
                Ok::<_, std::io::Error>(hyper_util::rt::TokioIo::new(stream))
            }
        }))
        .await
        .expect("uds connect");
    DaemonServiceClient::new(channel)
}

fn start_daemon(root: &std::path::Path) -> DaemonGuard {
    let bin = env!("CARGO_BIN_EXE_lockind-macos");
    let child = Command::new(bin)
        .args(["--sandbox", &root.to_string_lossy()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn lockind-macos");
    DaemonGuard { child }
}

fn wait_for_socket(path: &std::path::Path) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("daemon socket {} did not appear", path.display());
}

fn bytes_of(value: Option<RpcValue>) -> Vec<u8> {
    match value.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::BytesValue(bytes)) => bytes,
        other => panic!("expected bytes, got {other:?}"),
    }
}

fn string_of(value: Option<RpcValue>) -> String {
    match value.and_then(|v| v.kind) {
        Some(lockin_proto::ipc::v1::rpc_value::Kind::StringValue(text)) => text,
        other => panic!("expected string, got {other:?}"),
    }
}

#[tokio::test]
async fn sandbox_daemon_uds_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _guard = start_daemon(dir.path());
    let sock = dir.path().join("lockind.sock");
    wait_for_socket(&sock);
    let mut client = connect(sock).await;

    let version = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "coreVersion".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("coreVersion")
        .into_inner();
    assert!(version.error_code.is_empty(), "{}", version.error_message);
    assert_ne!(string_of(version.result), "");

    let bundle = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "readBundle".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("readBundle")
        .into_inner();
    assert!(bundle.error_code.is_empty(), "{}", bundle.error_message);
    assert_ne!(bytes_of(bundle.result), Vec::<u8>::new());

    let device = client
        .invoke_device(InvokeDeviceRequest {
            method: "deviceState".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("deviceState")
        .into_inner();
    assert!(device.error_code.is_empty(), "{}", device.error_message);
    let state = DeviceState::decode(bytes_of(device.result).as_slice()).expect("DeviceState");
    assert!(
        state.provisioning.as_ref().is_some_and(|p| p.device_owner),
        "sandbox daemon must report itself on"
    );

    let apps = client
        .invoke_device(InvokeDeviceRequest {
            method: "installedApps".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("installedApps")
        .into_inner();
    assert!(apps.error_code.is_empty(), "{}", apps.error_message);
    let installed = InstalledApps::decode(bytes_of(apps.result).as_slice()).expect("InstalledApps");
    #[cfg(target_os = "macos")]
    assert!(
        installed
            .apps
            .iter()
            .any(|app| app.package_name == "com.apple.safari"
                || app.label.eq_ignore_ascii_case("Safari")),
        "installedApps must include Safari"
    );
    #[cfg(not(target_os = "macos"))]
    let _ = installed;

    let mut watch = client
        .watch_events(WatchEventsRequest {
            client_kind: i32::from(EventClientKind::Ui),
        })
        .await
        .expect("watchEvents")
        .into_inner();
    let first = tokio::time::timeout(Duration::from_secs(5), watch.message())
        .await
        .expect("watch timeout")
        .expect("watch status")
        .expect("watch event");
    assert!(
        first.event.is_some(),
        "WatchEvents must emit an initial event"
    );
}
