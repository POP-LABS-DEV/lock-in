//! End-to-end smoke test of the Mac daemon UDS gRPC server.

use std::io;

use lockin_macos::ipc::DaemonState;
use lockin_macos::ipc::server::serve_unix_socket;
use lockin_macos::paths::MacPaths;
use lockin_proto::device::v1::DeviceState;
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use lockin_proto::ipc::v1::{InvokeDeviceRequest, InvokeEnforcerRequest, rpc_value};
use prost::Message;
use tokio::net::UnixStream;
use tokio::sync::watch;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

#[tokio::test]
async fn uds_daemon_round_trips_enforcer_and_device_state() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = MacPaths::sandbox(tmp.path());
    let sock = paths.socket_path.clone();
    let state = DaemonState::open(paths).expect("daemon state");

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let srv = tokio::spawn(async move {
        let _ = serve_unix_socket(state, shutdown_rx).await;
    });

    for _ in 0..40 {
        if sock.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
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

    let ver = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "coreVersion".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("coreVersion")
        .into_inner();
    assert!(ver.error_code.is_empty(), "{}", ver.error_message);
    assert_ne!(extract_string(ver.result.as_ref()), "");

    let bundle = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "readBundle".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("readBundle")
        .into_inner();
    assert!(bundle.error_code.is_empty(), "{}", bundle.error_message);
    assert_ne!(extract_bytes(bundle.result.as_ref()), [] as [u8; 0]);

    let device = client
        .invoke_device(InvokeDeviceRequest {
            method: "deviceState".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("deviceState")
        .into_inner();
    assert!(device.error_code.is_empty(), "{}", device.error_message);
    let decoded =
        DeviceState::decode(extract_bytes(device.result.as_ref()).as_slice()).expect("DeviceState");
    assert!(
        decoded
            .provisioning
            .as_ref()
            .is_some_and(|status| status.device_owner),
        "live UDS daemon must report the enforcer as on"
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

    let wifi = client
        .invoke_device(InvokeDeviceRequest {
            method: "observedWifiSsids".to_owned(),
            args: Vec::new(),
        })
        .await
        .expect("observedWifiSsids")
        .into_inner();
    assert!(wifi.error_code.is_empty(), "{}", wifi.error_message);

    let _ = shutdown_tx.send(true);
    let _ = srv.await;
}

fn extract_string(v: Option<&lockin_proto::ipc::v1::RpcValue>) -> String {
    match v.and_then(|x| x.kind.as_ref()) {
        Some(rpc_value::Kind::StringValue(s)) => s.clone(),
        _ => String::new(),
    }
}

fn extract_bytes(v: Option<&lockin_proto::ipc::v1::RpcValue>) -> Vec<u8> {
    match v.and_then(|x| x.kind.as_ref()) {
        Some(rpc_value::Kind::BytesValue(b)) => b.clone(),
        _ => Vec::new(),
    }
}
