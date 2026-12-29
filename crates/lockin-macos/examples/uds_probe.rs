//! Live UDS probe for a running `lockind-macos`.
//!
//! `LOCKIN_SOCKET=/path/lockind.sock cargo run -p lockin-macos --example uds_probe`

use lockin_proto::device::v1::{DeviceState, InstalledApps};
use lockin_proto::ipc::v1::daemon_service_client::DaemonServiceClient;
use lockin_proto::ipc::v1::{
    EventClientKind, InvokeDeviceRequest, InvokeEnforcerRequest, RpcValue, WatchEventsRequest,
};
use prost::Message;
use tokio::net::UnixStream;
use tonic::transport::{Endpoint, Uri};
use tower::service_fn;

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

#[tokio::main]
async fn main() {
    let sock = std::env::var("LOCKIN_SOCKET").expect("LOCKIN_SOCKET");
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
        .expect("uds");
    let mut client = DaemonServiceClient::new(channel);

    let version = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "coreVersion".into(),
            args: vec![],
        })
        .await
        .expect("coreVersion")
        .into_inner();
    println!("coreVersion={}", string_of(version.result));

    let bundle = client
        .invoke_enforcer(InvokeEnforcerRequest {
            method: "readBundle".into(),
            args: vec![],
        })
        .await
        .expect("readBundle")
        .into_inner();
    println!("readBundle_bytes={}", bytes_of(bundle.result).len());

    let device = client
        .invoke_device(InvokeDeviceRequest {
            method: "deviceState".into(),
            args: vec![],
        })
        .await
        .expect("deviceState")
        .into_inner();
    let state = DeviceState::decode(bytes_of(device.result).as_slice()).expect("DeviceState");
    let owner = state.provisioning.as_ref().is_some_and(|p| p.device_owner);
    println!("deviceState.daemon_on={owner}");
    if let Some(steps) = state.provisioning.as_ref() {
        for step in &steps.steps {
            println!("setup.{}={}", step.id, step.title);
        }
    }

    let apps = client
        .invoke_device(InvokeDeviceRequest {
            method: "installedApps".into(),
            args: vec![],
        })
        .await
        .expect("installedApps")
        .into_inner();
    let installed = InstalledApps::decode(bytes_of(apps.result).as_slice()).expect("apps");
    println!("installedApps={}", installed.apps.len());
    if let Some(safari) = installed
        .apps
        .iter()
        .find(|app| app.package_name == "com.apple.safari")
    {
        println!("safari={}", safari.label);
    }

    let mut watch = client
        .watch_events(WatchEventsRequest {
            client_kind: i32::from(EventClientKind::Ui),
        })
        .await
        .expect("watch")
        .into_inner();
    let first = watch.message().await.expect("watch msg").expect("event");
    println!("watchEvents={}", first.event.is_some());
}
