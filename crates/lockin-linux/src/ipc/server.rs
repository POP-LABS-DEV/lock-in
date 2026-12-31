//! Tonic Unix-domain-socket gRPC server implementing `lockin.ipc.v1.DaemonService`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use lockin_proto::browser::v1::extension_to_host;
use lockin_proto::common::v1::Platform;
use lockin_proto::ipc::v1::daemon_service_server::{DaemonService, DaemonServiceServer};
use lockin_proto::ipc::v1::{
    ApproveReversePairRequest, ApproveReversePairResponse, ConfirmRecoveryBackupRequest,
    ConfirmRecoveryBackupResponse, CreatePairCodeRequest, CreatePairCodeResponse,
    ExportOfflineBackupRequest, ExportOfflineBackupResponse, GenerateRecoveryKeyRequest,
    GenerateRecoveryKeyResponse, GetAccountProfileRequest, GetAccountProfileResponse,
    GetAccountRecoveryStatusRequest, GetAccountRecoveryStatusResponse, GetSourceEditLeaseRequest,
    GetSourceEditLeaseResponse, GetSyncStatusRequest, GetSyncStatusResponse,
    GetSyncedDeviceAppsRequest, GetSyncedDeviceAppsResponse, GetTunnelReadinessRequest,
    GetTunnelReadinessResponse, ImportOfflineBackupRequest, ImportOfflineBackupResponse,
    InvokeDeviceRequest, InvokeDeviceResponse, InvokeEnforcerRequest, InvokeEnforcerResponse,
    JoinWithCodeRequest, JoinWithCodeResponse, NativeHostStreamRequest, NativeHostStreamResponse,
    PollReversePairRequest, PollReversePairResponse, RecoverWithKeyRequest, RecoverWithKeyResponse,
    RelayCallRequest, RelayCallResponse, RelayWatchRequest, RelayWatchResponse,
    RemoveLinkedDeviceRequest, RemoveLinkedDeviceResponse, RequestSourceEditRequest,
    RequestSourceEditResponse, RevokeSourceEditRequest, RevokeSourceEditResponse,
    SetAccountProfileRequest, SetAccountProfileResponse, SetDeviceNameRequest,
    SetDeviceNameResponse, StartReversePairRequest, StartReversePairResponse, TriggerSyncRequest,
    TriggerSyncResponse, WatchEventsRequest, WatchEventsResponse, watch_events_response,
};
use lockin_proto::sync::v1::PolicyBundle;
use lockin_sync::engine::SyncEngine;
use lockin_sync::store::SyncStore;
use prost::Message;
use tokio::net::UnixListener;
use tokio::sync::{mpsc, watch};
use tokio_stream::wrappers::{ReceiverStream, UnixListenerStream};
use tokio_stream::{Stream, StreamExt};
use tonic::transport::Server;
use tonic::transport::server::UdsConnectInfo;
use tonic::{Request, Response, Status, Streaming};

use crate::browser::native_host::resolve_browser_app_id;
use crate::hardening::source_freeze;
use crate::ipc::dispatch_device::dispatch_device;
use crate::ipc::dispatch_enforcer::dispatch_enforcer;
use crate::ipc::peer::PeerInfo;
use crate::ipc::relay;
use crate::ipc::socket_access;
use crate::ipc::{DaemonState, active_linux_protections};
use crate::window::session_env::GraphicalSession;

/// Serves `DaemonService` on `state.paths.socket_path` until `shutdown` triggers.
///
/// # Errors
/// Returns an IO/transport error if the Unix socket cannot be bound or served.
pub async fn serve_unix_socket(
    state: DaemonState,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let sock_path = state.paths.socket_path.clone();
    if let Some(parent) = sock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if sock_path.exists() {
        let _ = fs::remove_file(&sock_path);
    }
    let listener = UnixListener::bind(&sock_path)?;
    // Session user and root may connect. Unrelated UIDs fail closed.
    // `chown` cannot do this: lockind has no CAP_CHOWN, and that failure used
    // to be ignored, which left the socket root-only.
    fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o660))?;
    let production = state.paths.is_production();
    let session_uid = state.session.as_ref().map(|session| session.uid);
    let cached_session_uid = Arc::new(std::sync::atomic::AtomicU32::new(session_uid.unwrap_or(0)));
    let granted = grant_socket_access(&sock_path, session_uid, production);
    if production && !granted {
        spawn_socket_access_retry(
            sock_path.clone(),
            Arc::clone(&cached_session_uid),
            shutdown.clone(),
        );
    }
    tracing::info!(
        socket = %sock_path.display(),
        state_dir = %state.paths.state_dir.display(),
        device_id = %state.device_id,
        production,
        "lockind UDS gRPC server listening"
    );

    let incoming = UnixListenerStream::new(listener);
    let svc = DaemonServiceImpl {
        state: Arc::new(state),
        cached_session_uid,
        shutdown: shutdown.clone(),
    };
    Server::builder()
        .add_service(DaemonServiceServer::new(svc))
        .serve_with_incoming_shutdown(incoming, async move {
            let _ = shutdown.changed().await;
        })
        .await?;
    let _ = fs::remove_file(&sock_path);
    Ok(())
}

fn grant_socket_access(
    sock_path: &std::path::Path,
    session_uid: Option<u32>,
    production: bool,
) -> bool {
    if !production {
        return true;
    }
    let Some(uid) = session_uid else {
        tracing::warn!("daemon socket stays root-only until a session user is known");
        return false;
    };
    match socket_access::grant_session_user(sock_path, uid) {
        Ok(()) => true,
        Err(err) => {
            tracing::error!(
                %err,
                uid,
                "could not grant the session user access to the daemon socket"
            );
            false
        }
    }
}

fn spawn_socket_access_retry(
    sock_path: std::path::PathBuf,
    cached_session_uid: Arc<std::sync::atomic::AtomicU32>,
    mut shutdown: watch::Receiver<bool>,
) {
    tokio::spawn(async move {
        let mut acl_failures = 0u32;
        loop {
            tokio::select! {
                _ = shutdown.changed() => break,
                () = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
            let Some(session) = tokio::task::spawn_blocking(|| GraphicalSession::discover(None))
                .await
                .ok()
                .flatten()
            else {
                continue;
            };
            cached_session_uid.store(session.uid, std::sync::atomic::Ordering::Relaxed);
            if grant_socket_access(&sock_path, Some(session.uid), true) {
                tracing::info!(
                    uid = session.uid,
                    "granted session user access to the daemon socket"
                );
                break;
            }
            acl_failures = acl_failures.saturating_add(1);
            if acl_failures >= 5 {
                tracing::warn!(
                    uid = session.uid,
                    "stopping socket ACL retry after repeated failures (filesystem may lack POSIX ACLs)"
                );
                break;
            }
        }
    });
}

#[derive(Clone)]
struct DaemonServiceImpl {
    state: Arc<DaemonState>,
    cached_session_uid: Arc<std::sync::atomic::AtomicU32>,
    shutdown: watch::Receiver<bool>,
}

impl DaemonServiceImpl {
    fn peer_info<T>(&self, req: &Request<T>) -> Result<PeerInfo, Status> {
        let prod = self.state.paths.is_production();
        let cred = req
            .extensions()
            .get::<UdsConnectInfo>()
            .and_then(|info| info.peer_cred)
            .ok_or_else(|| Status::permission_denied("missing peer credentials"))?;
        let uid = cred.uid();
        let pid = cred.pid().and_then(|p| u32::try_from(p).ok());
        Ok(PeerInfo::classify(uid, pid, prod))
    }

    fn peer_uid_ok(&self, peer: &PeerInfo) -> bool {
        crate::ipc::peer::uid_allowed(
            peer.uid,
            self.session_uid(),
            self.state.paths.is_production(),
        )
    }

    fn session_uid(&self) -> Option<u32> {
        if let Some(session) = self.state.session.as_ref() {
            return Some(session.uid);
        }
        let cached = self
            .cached_session_uid
            .load(std::sync::atomic::Ordering::Relaxed);
        if cached != 0 {
            return Some(cached);
        }
        let discovered = GraphicalSession::discover(None).map(|session| session.uid);
        if let Some(uid) = discovered {
            self.cached_session_uid
                .store(uid, std::sync::atomic::Ordering::Relaxed);
        }
        discovered
    }

    fn require_ui<T>(&self, req: &Request<T>) -> Result<PeerInfo, Status> {
        let peer = self.peer_info(req)?;
        if self.peer_uid_ok(&peer) && peer.can_invoke_ui(self.state.paths.is_production()) {
            Ok(peer)
        } else {
            Err(Status::permission_denied(format!(
                "unauthorized peer exe: {}",
                peer.exe
            )))
        }
    }

    fn require_watch<T>(&self, req: &Request<T>) -> Result<(), Status> {
        let peer = self.peer_info(req)?;
        if self.peer_uid_ok(&peer) && peer.can_watch_events(self.state.paths.is_production()) {
            Ok(())
        } else {
            Err(Status::permission_denied("unauthorized watcher peer"))
        }
    }

    fn require_native_host<T>(&self, req: &Request<T>) -> Result<(), Status> {
        let peer = self.peer_info(req)?;
        if self.peer_uid_ok(&peer) && peer.can_native_host(self.state.paths.is_production()) {
            Ok(())
        } else {
            Err(Status::permission_denied("unauthorized native host peer"))
        }
    }

    fn current_sync_status(&self) -> lockin_proto::ipc::v1::SyncStatusEvent {
        self.state
            .sync_status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

type EventStream = Pin<Box<dyn Stream<Item = Result<WatchEventsResponse, Status>> + Send>>;
type NativeStream = Pin<Box<dyn Stream<Item = Result<NativeHostStreamResponse, Status>> + Send>>;
type RelayWatchStreamInner = Pin<Box<dyn Stream<Item = Result<RelayWatchResponse, Status>> + Send>>;

#[tonic::async_trait]
impl DaemonService for DaemonServiceImpl {
    type WatchEventsStream = EventStream;
    type NativeHostStreamStream = NativeStream;
    type RelayWatchStream = RelayWatchStreamInner;

    async fn invoke_enforcer(
        &self,
        request: Request<InvokeEnforcerRequest>,
    ) -> Result<Response<InvokeEnforcerResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let state = Arc::clone(&self.state);
        let resp =
            tokio::task::spawn_blocking(move || dispatch_enforcer(&state, &req.method, &req.args))
                .await
                .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(resp))
    }

    async fn invoke_device(
        &self,
        request: Request<InvokeDeviceRequest>,
    ) -> Result<Response<InvokeDeviceResponse>, Status> {
        let peer = self.require_ui(&request)?;
        let caller_user = peer.uid;
        let caller_process = peer.pid;
        let req = request.into_inner();
        let state = Arc::clone(&self.state);
        let resp = tokio::task::spawn_blocking(move || {
            dispatch_device(&state, &req.method, &req.args, caller_user, caller_process)
        })
        .await
        .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(resp))
    }

    async fn watch_events(
        &self,
        request: Request<WatchEventsRequest>,
    ) -> Result<Response<Self::WatchEventsStream>, Status> {
        self.require_watch(&request)?;
        let mut rx = self.state.events_tx.subscribe();
        let (tx, out_rx) = mpsc::channel(64);

        // Push immediate initial bundle + tray + sync snapshots.
        let bundle_bytes = self.state.read_bundle_bytes();
        let bundle = PolicyBundle::decode(bundle_bytes.as_slice()).unwrap_or_default();
        let tray = self
            .state
            .build_tray_state(&bundle, DaemonState::now_unix_ms());
        let sync = self.current_sync_status();
        let _ = tx
            .send(Ok(WatchEventsResponse {
                event: Some(watch_events_response::Event::Bundle(bundle_bytes)),
            }))
            .await;
        let _ = tx
            .send(Ok(WatchEventsResponse {
                event: Some(watch_events_response::Event::TrayState(tray)),
            }))
            .await;
        let _ = tx
            .send(Ok(WatchEventsResponse {
                event: Some(watch_events_response::Event::SyncStatus(sync)),
            }))
            .await;

        let mut shutdown = self.shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            break;
                        }
                    }
                    ev = rx.recv() => {
                        match ev {
                            Ok(item) => {
                                if tx.send(Ok(item)).await.is_err() {
                                    break;
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                }
            }
        });

        Ok(Response::new(Box::pin(ReceiverStream::new(out_rx))))
    }

    async fn native_host_stream(
        &self,
        request: Request<Streaming<NativeHostStreamRequest>>,
    ) -> Result<Response<Self::NativeHostStreamStream>, Status> {
        self.require_native_host(&request)?;
        let mut inbound = request.into_inner();
        let state = Arc::clone(&self.state);
        let (out_tx, out_rx) = mpsc::channel(64);
        let (push_tx, mut push_rx) = mpsc::channel(32);

        let out_tx_push = out_tx.clone();
        tokio::spawn(async move {
            while let Some(msg) = push_rx.recv().await {
                let resp = NativeHostStreamResponse { message: Some(msg) };
                if out_tx_push.send(Ok(resp)).await.is_err() {
                    break;
                }
            }
        });

        tokio::spawn(async move {
            let mut active_app_id = String::new();
            let mut night_cover = false;
            while let Some(Ok(frame)) = inbound.next().await {
                let app_id = if !frame.resolved_app_id.is_empty() {
                    frame.resolved_app_id.clone()
                } else {
                    resolve_browser_app_id(&frame.browser_exe, &frame.browser_cgroup, "")
                };
                if active_app_id.is_empty() && !app_id.is_empty() {
                    active_app_id = app_id.clone();
                    state
                        .browsers
                        .register_sender(&active_app_id, push_tx.clone());
                }
                if let Some(msg) = frame.message {
                    if let Some(extension_to_host::Kind::CapabilityReport(report)) = &msg.kind {
                        // Page checks use this stream's capability, never a sibling browser profile's.
                        night_cover = report.night_cover;
                    }
                    let bundle = state.read_bundle_bytes();
                    if let Some(
                        lockin_proto::browser::v1::extension_to_host::Kind::NetworkControl(request),
                    ) = msg.kind.as_ref()
                    {
                        let result = if app_id.is_empty() {
                            lockin_proto::browser::v1::NetworkControlResult {
                                ok: false,
                                reason: "Connect the Lock-In extension first.".to_owned(),
                                ..Default::default()
                            }
                        } else {
                            crate::browser::network_control::handle(&state, request)
                        };
                        let reply = lockin_proto::browser::v1::HostToExtension {
                            request_id: msg.request_id.clone(),
                            kind: Some(
                                lockin_proto::browser::v1::host_to_extension::Kind::NetworkControlResult(
                                    result,
                                ),
                            ),
                        };
                        let resp = NativeHostStreamResponse {
                            message: Some(reply),
                        };
                        if out_tx.send(Ok(resp)).await.is_err() {
                            break;
                        }
                        continue;
                    }
                    if let Some(reply) = state.browsers.handle_message(
                        &app_id,
                        &state.device_id,
                        &bundle,
                        msg,
                        DaemonState::now_unix_ms(),
                        night_cover,
                    ) {
                        let resp = NativeHostStreamResponse {
                            message: Some(reply),
                        };
                        if out_tx.send(Ok(resp)).await.is_err() {
                            break;
                        }
                    }
                    if state.browsers.take_latched_dirty() {
                        let latest = state.read_bundle_bytes();
                        let now = DaemonState::now_unix_ms();
                        let ctx = lockin_proto::policy::v1::EvalContext {
                            now_unix_ms: now,
                            trusted_unix_ms: state.trusted_unix_ms(now),
                            utc_offset_minutes: DaemonState::local_utc_offset_minutes(),
                            device_id: state.device_id.clone(),
                            platform: i32::from(lockin_proto::common::v1::Platform::Linux),
                            ..lockin_proto::policy::v1::EvalContext::default()
                        };
                        let _ = lockin_ffi::hosts::net_apply_bundle_at(&latest, &ctx);
                        state.vpn.refresh_dns_block_table(&latest);
                        state.browsers.broadcast_policy(&latest).await;
                    }
                }
            }
            if !active_app_id.is_empty() {
                state.browsers.unregister_sender(&active_app_id, &push_tx);
                let flush_state = Arc::clone(&state);
                let (_, bundle) = state.read_bundle_cached();
                let now = DaemonState::now_unix_ms();
                tokio::task::spawn_blocking(move || {
                    flush_state.browsers.flush_pending_usage(&bundle, now);
                });
            }
        });

        Ok(Response::new(Box::pin(ReceiverStream::new(out_rx))))
    }

    async fn get_sync_status(
        &self,
        request: Request<GetSyncStatusRequest>,
    ) -> Result<Response<GetSyncStatusResponse>, Status> {
        self.require_ui(&request)?;
        Ok(Response::new(GetSyncStatusResponse {
            status: Some(self.current_sync_status()),
        }))
    }

    async fn trigger_sync(
        &self,
        request: Request<TriggerSyncRequest>,
    ) -> Result<Response<TriggerSyncResponse>, Status> {
        self.require_ui(&request)?;
        let status = self.state.sync_once(true).await;
        Ok(Response::new(TriggerSyncResponse {
            status: Some(status),
        }))
    }

    async fn start_reverse_pair(
        &self,
        request: Request<StartReversePairRequest>,
    ) -> Result<Response<StartReversePairResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let addr = resolve_relay_addr(&store, &req.relay_addr)?;
        let display = if req.display_name.is_empty() {
            default_display_name()
        } else {
            req.display_name
        };
        let pending = lockin_sync::pairing::start_reverse_pair(
            &self.state.paths.state_dir,
            &addr,
            Platform::Linux,
            &display,
        )
        .await
        .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(StartReversePairResponse {
            join_id: pending.join_id,
            qr_payload: pending.qr_payload,
            expires_at_unix_ms: pending.expires_at_unix_ms,
        }))
    }

    async fn poll_reverse_pair(
        &self,
        request: Request<PollReversePairRequest>,
    ) -> Result<Response<PollReversePairResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let addr = resolve_relay_addr(&store, "")?;
        let display = default_display_name();
        let poll = lockin_sync::pairing::poll_reverse_pair(
            &self.state.paths.state_dir,
            &addr,
            &req.join_id,
            &display,
        )
        .await
        .map_err(|e| Status::internal(e.to_string()))?;
        if poll.approved {
            let mut status = self
                .state
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.connected = true;
            status.account_id = poll.account_id.clone();
            status.device_id = poll.device_id.clone();
            status.relay_addr = addr;
            status.last_error.clear();
        }
        Ok(Response::new(PollReversePairResponse {
            approved: poll.approved,
            expired: poll.expired,
            account_id: poll.account_id,
            device_id: poll.device_id,
            sas_digits: poll.sas_digits,
        }))
    }

    async fn approve_reverse_pair(
        &self,
        request: Request<ApproveReversePairRequest>,
    ) -> Result<Response<ApproveReversePairResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let info = lockin_sync::pairing::approve_reverse_pair(
            &self.state.paths.state_dir,
            &req.qr_payload,
        )
        .await
        .map_err(|e| Status::invalid_argument(e.to_string()))?;
        Ok(Response::new(ApproveReversePairResponse {
            device_id: info.device_id,
            display_name: info.display_name,
            platform: info.platform,
        }))
    }

    async fn join_with_code(
        &self,
        request: Request<JoinWithCodeRequest>,
    ) -> Result<Response<JoinWithCodeResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let addr = resolve_relay_addr(&store, &req.relay_addr)?;
        let display = if req.display_name.is_empty() {
            default_display_name()
        } else {
            req.display_name
        };
        let (account_id, device_id) = lockin_sync::pairing::join_with_code(
            &self.state.paths.state_dir,
            &addr,
            Platform::Linux,
            &display,
            &req.code,
        )
        .await
        .map_err(|e| Status::invalid_argument(e.to_string()))?;
        {
            let mut status = self
                .state
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            status.connected = true;
            status.account_id = account_id.clone();
            status.device_id = device_id.clone();
            status.relay_addr = addr;
            status.last_error.clear();
        }
        Ok(Response::new(JoinWithCodeResponse {
            account_id,
            device_id,
            sas_digits: String::new(),
        }))
    }

    async fn create_pair_code(
        &self,
        request: Request<CreatePairCodeRequest>,
    ) -> Result<Response<CreatePairCodeResponse>, Status> {
        self.require_ui(&request)?;
        let engine = SyncEngine::new(
            &self.state.paths.state_dir,
            Platform::Linux,
            &default_display_name(),
        );
        let (code, expires_at_unix_ms, account_id, relay_host) = engine
            .create_link_code()
            .await
            .map_err(|e| Status::failed_precondition(e.to_string()))?;
        Ok(Response::new(CreatePairCodeResponse {
            code,
            expires_at_unix_ms,
            account_id,
            relay_host,
        }))
    }

    async fn remove_linked_device(
        &self,
        request: Request<RemoveLinkedDeviceRequest>,
    ) -> Result<Response<RemoveLinkedDeviceResponse>, Status> {
        self.require_ui(&request)?;
        let target_id = request.into_inner().device_id;
        let engine = SyncEngine::new(
            &self.state.paths.state_dir,
            Platform::Linux,
            &default_display_name(),
        );
        engine
            .remove_device(&target_id)
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        let status = {
            let mut st = self
                .state
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.devices.retain(|d| d.device_id != target_id);
            st.linked_device_count = i32::try_from(st.devices.len()).unwrap_or(0);
            st.clone()
        };
        let _ = self.state.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::SyncStatus(status.clone())),
        });
        let bg = self.state.clone();
        tokio::spawn(async move {
            let _ = bg.sync_once(false).await;
        });
        Ok(Response::new(RemoveLinkedDeviceResponse {
            status: Some(status),
        }))
    }

    async fn get_synced_device_apps(
        &self,
        request: Request<GetSyncedDeviceAppsRequest>,
    ) -> Result<Response<GetSyncedDeviceAppsResponse>, Status> {
        self.require_ui(&request)?;
        let store = SyncStore::new(&self.state.paths.state_dir);
        let apps = store.load_device_apps();
        Ok(Response::new(GetSyncedDeviceAppsResponse {
            device_apps: apps.encode_to_vec(),
        }))
    }

    async fn set_device_name(
        &self,
        request: Request<SetDeviceNameRequest>,
    ) -> Result<Response<SetDeviceNameResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let name = req.display_name.trim().to_owned();
        let target = req.device_id.trim().to_owned();
        if name.is_empty() || name.len() > 64 {
            return Err(Status::invalid_argument("display_name"));
        }
        let store = SyncStore::new(&self.state.paths.state_dir);
        let current = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &current);
        let saved = if target.is_empty() {
            engine.rename_this_device(&name).await
        } else {
            engine.rename_linked_device(&target, &name).await
        }
        .map_err(|e| Status::internal(e.to_string()))?;
        let profile = store.load_account_profile();
        let status = {
            let mut st = self
                .state
                .sync_status
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let self_id = st.device_id.clone();
            let renamed = if target.is_empty() {
                self_id.clone()
            } else {
                target.clone()
            };
            for dev in &mut st.devices {
                let label = lockin_sync::device_names::synced_device_label(
                    &profile,
                    &dev.device_id,
                    &dev.display_name,
                );
                if !label.is_empty() {
                    dev.display_name = label;
                } else if dev.device_id == renamed {
                    dev.display_name.clone_from(&saved);
                }
            }
            let self_label = lockin_sync::device_names::synced_device_label(
                &profile,
                &self_id,
                &st.display_name,
            );
            if !self_label.is_empty() {
                st.display_name = self_label;
            } else if renamed == self_id {
                st.display_name.clone_from(&saved);
            }
            st.clone()
        };
        let _ = self.state.events_tx.send(WatchEventsResponse {
            event: Some(watch_events_response::Event::SyncStatus(status.clone())),
        });
        Ok(Response::new(SetDeviceNameResponse {
            status: Some(status),
        }))
    }

    async fn get_account_profile(
        &self,
        request: Request<GetAccountProfileRequest>,
    ) -> Result<Response<GetAccountProfileResponse>, Status> {
        self.require_ui(&request)?;
        let store = SyncStore::new(&self.state.paths.state_dir);
        let profile = store.load_account_profile();
        Ok(Response::new(GetAccountProfileResponse {
            profile: profile.encode_to_vec(),
        }))
    }

    async fn set_account_profile(
        &self,
        request: Request<SetAccountProfileRequest>,
    ) -> Result<Response<SetAccountProfileResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        let avatar = if req.update_avatar {
            Some(req.avatar_bytes.as_slice())
        } else {
            None
        };
        let profile = engine
            .set_account_profile(&req.display_name, avatar, req.clear_avatar)
            .await
            .map_err(|e| Status::invalid_argument(e.to_string()))?;
        Ok(Response::new(SetAccountProfileResponse {
            profile: profile.encode_to_vec(),
        }))
    }

    async fn get_account_recovery_status(
        &self,
        request: Request<GetAccountRecoveryStatusRequest>,
    ) -> Result<Response<GetAccountRecoveryStatusResponse>, Status> {
        self.require_ui(&request)?;
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        let info = engine
            .get_recovery_status()
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(GetAccountRecoveryStatusResponse {
            configured: info.configured,
            updated_at_unix_ms: info.updated_at_unix_ms,
            backed_up_at_unix_ms: info.backed_up_at_unix_ms,
        }))
    }

    async fn generate_recovery_key(
        &self,
        request: Request<GenerateRecoveryKeyRequest>,
    ) -> Result<Response<GenerateRecoveryKeyResponse>, Status> {
        self.require_ui(&request)?;
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        let (key, updated_at_unix_ms) = engine
            .generate_and_register_recovery_key()
            .await
            .map_err(|e| Status::failed_precondition(e.to_string()))?;
        Ok(Response::new(GenerateRecoveryKeyResponse {
            recovery_key: key,
            updated_at_unix_ms,
        }))
    }

    async fn confirm_recovery_backup(
        &self,
        request: Request<ConfirmRecoveryBackupRequest>,
    ) -> Result<Response<ConfirmRecoveryBackupResponse>, Status> {
        self.require_ui(&request)?;
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        let backed_up_at_unix_ms = engine
            .confirm_recovery_backup()
            .await
            .map_err(|e| Status::internal(e.to_string()))?;
        Ok(Response::new(ConfirmRecoveryBackupResponse {
            backed_up_at_unix_ms,
        }))
    }

    async fn recover_with_key(
        &self,
        request: Request<RecoverWithKeyRequest>,
    ) -> Result<Response<RecoverWithKeyResponse>, Status> {
        self.require_ui(&request)?;
        let bundle =
            PolicyBundle::decode(self.state.read_bundle_bytes().as_slice()).unwrap_or_default();
        if lockin_ffi::flows::protection_active(bundle.commitment.as_ref()) {
            return Err(Status::failed_precondition(
                "Turn off Device Protection before restoring an account.",
            ));
        }
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = if req.display_name.trim().is_empty() {
            store.effective_display_name(&default_display_name())
        } else {
            req.display_name.trim().to_owned()
        };
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        engine
            .recover_with_key(
                &req.relay_addr,
                &req.recovery_key,
                Platform::Linux,
                &display,
            )
            .await
            .map_err(|e| Status::invalid_argument(e.to_string()))?;
        let status = self.state.sync_once(true).await;
        Ok(Response::new(RecoverWithKeyResponse {
            status: Some(status),
        }))
    }

    async fn export_offline_backup(
        &self,
        request: Request<ExportOfflineBackupRequest>,
    ) -> Result<Response<ExportOfflineBackupResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        let bundle_bytes = self.state.read_bundle_bytes();
        let archive = engine
            .export_offline_backup(&req.passphrase, &bundle_bytes)
            .map_err(|e| Status::invalid_argument(e.to_string()))?;
        Ok(Response::new(ExportOfflineBackupResponse { archive }))
    }

    async fn import_offline_backup(
        &self,
        request: Request<ImportOfflineBackupRequest>,
    ) -> Result<Response<ImportOfflineBackupResponse>, Status> {
        self.require_ui(&request)?;
        let current =
            PolicyBundle::decode(self.state.read_bundle_bytes().as_slice()).unwrap_or_default();
        if lockin_ffi::flows::protection_active(current.commitment.as_ref()) {
            return Err(Status::failed_precondition(
                "Turn off Device Protection before importing a backup.",
            ));
        }
        let req = request.into_inner();
        let store = SyncStore::new(&self.state.paths.state_dir);
        let display = store.effective_display_name(&default_display_name());
        let engine = SyncEngine::new(&self.state.paths.state_dir, Platform::Linux, &display);
        let imported = engine
            .import_offline_backup(&req.passphrase, &req.archive)
            .map_err(|e| Status::invalid_argument(e.to_string()))?;
        if !imported.policy_bundle.is_empty() {
            let decoded = PolicyBundle::decode(imported.policy_bundle.as_slice())
                .map_err(|e| Status::invalid_argument(e.to_string()))?;
            let bytes = decoded.encode_to_vec();
            let _ = lockin_ffi::flow_edit::publish_bundle(self.state.files_dir(), bytes.clone());
            let _ = lockin_runtime::restore::write_synced_edits_mirror(
                &self.state.paths.state_dir,
                &decoded,
            );
            self.state.notify_bundle_changed(bytes);
        }
        let status = self.state.sync_once(false).await;
        Ok(Response::new(ImportOfflineBackupResponse {
            status: Some(status),
        }))
    }

    async fn request_source_edit(
        &self,
        request: Request<RequestSourceEditRequest>,
    ) -> Result<Response<RequestSourceEditResponse>, Status> {
        self.require_ui(&request)?;
        let req = request.into_inner();
        let now = DaemonState::now_unix_ms();
        let bundle =
            PolicyBundle::decode(self.state.read_bundle_bytes().as_slice()).unwrap_or_default();
        let commitment = bundle.commitment.clone().unwrap_or_default();
        let prot = active_linux_protections(&bundle);

        if lockin_ffi::flows::protection_active(bundle.commitment.as_ref()) {
            match lockin_ffi::protection::prove_barrier(
                &self.state.files_dir(),
                &commitment,
                req.passphrase.trim(),
                req.sentence.trim(),
                &req.grant,
                req.buddy_linked,
                now,
                req.trusted_secret.trim(),
                0,
                req.route_id.trim(),
                req.typed.trim(),
            ) {
                Ok(Some(wait)) if wait > 0 => {
                    return Ok(Response::new(RequestSourceEditResponse {
                        granted: false,
                        ends_at_unix_ms: 0,
                        wait_minutes: wait,
                        error: String::new(),
                    }));
                }
                Ok(_) => {}
                Err(err) => {
                    return Ok(Response::new(RequestSourceEditResponse {
                        granted: false,
                        ends_at_unix_ms: 0,
                        wait_minutes: 0,
                        error: err.to_string(),
                    }));
                }
            }
        }

        let mins = i64::from(req.duration_minutes.clamp(5, 240));
        let ends_at = now + mins * 60_000;
        let lease = source_freeze::grant_lease(
            &self.state.paths,
            &prot.source_roots,
            req.paths,
            now,
            ends_at,
        )
        .map_err(|e| Status::internal(e.to_string()))?;
        // Reconcile hardening to allow daemon restart during active edit lease.
        self.state
            .notify_bundle_changed(self.state.read_bundle_bytes());
        Ok(Response::new(RequestSourceEditResponse {
            granted: true,
            ends_at_unix_ms: lease.ends_at_unix_ms,
            wait_minutes: 0,
            error: String::new(),
        }))
    }

    async fn get_source_edit_lease(
        &self,
        request: Request<GetSourceEditLeaseRequest>,
    ) -> Result<Response<GetSourceEditLeaseResponse>, Status> {
        self.require_ui(&request)?;
        let now = DaemonState::now_unix_ms();
        match source_freeze::active_lease(&self.state.paths, now) {
            Some(lease) => Ok(Response::new(GetSourceEditLeaseResponse {
                active: true,
                paths: lease.paths,
                starts_at_unix_ms: lease.starts_at_unix_ms,
                ends_at_unix_ms: lease.ends_at_unix_ms,
            })),
            None => Ok(Response::new(GetSourceEditLeaseResponse {
                active: false,
                paths: Vec::new(),
                starts_at_unix_ms: 0,
                ends_at_unix_ms: 0,
            })),
        }
    }

    async fn revoke_source_edit(
        &self,
        request: Request<RevokeSourceEditRequest>,
    ) -> Result<Response<RevokeSourceEditResponse>, Status> {
        self.require_ui(&request)?;
        let bundle =
            PolicyBundle::decode(self.state.read_bundle_bytes().as_slice()).unwrap_or_default();
        let prot = active_linux_protections(&bundle);
        source_freeze::revoke_lease(
            &self.state.paths,
            &prot.source_roots,
            lockin_ffi::flows::protection_active(bundle.commitment.as_ref()),
        )
        .map_err(|e| Status::internal(e.to_string()))?;
        self.state
            .notify_bundle_changed(self.state.read_bundle_bytes());
        Ok(Response::new(RevokeSourceEditResponse {}))
    }

    async fn get_tunnel_readiness(
        &self,
        request: Request<GetTunnelReadinessRequest>,
    ) -> Result<Response<GetTunnelReadinessResponse>, Status> {
        self.require_ui(&request)?;
        Ok(Response::new(relay::tunnel_readiness(&self.state)))
    }

    async fn relay_call(
        &self,
        request: Request<RelayCallRequest>,
    ) -> Result<Response<RelayCallResponse>, Status> {
        self.require_ui(&request)?;
        let response = relay::relay_call(request.into_inner()).await?;
        Ok(Response::new(response))
    }

    async fn relay_watch(
        &self,
        request: Request<RelayWatchRequest>,
    ) -> Result<Response<Self::RelayWatchStream>, Status> {
        self.require_ui(&request)?;
        let stream = relay::relay_watch(request.into_inner())?;
        Ok(Response::new(stream))
    }
}

fn resolve_relay_addr(store: &SyncStore, requested: &str) -> Result<String, Status> {
    let trimmed = requested.trim();
    if !trimmed.is_empty() {
        return Ok(trimmed.to_owned());
    }
    let stored = store.relay_addr();
    if stored.is_empty() {
        Err(Status::invalid_argument("relay_addr_missing"))
    } else {
        Ok(stored)
    }
}

fn default_display_name() -> String {
    fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Linux Desktop".to_owned())
}
