//! Authenticated gRPC client for `lockin-relay` with automatic 24h `RefreshSession` renewal.

#![allow(clippy::missing_errors_doc)]

use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lockin_proto::relay::v1::catalog_service_client::CatalogServiceClient;
use lockin_proto::relay::v1::device_service_client::DeviceServiceClient;
use lockin_proto::relay::v1::sync_service_client::SyncServiceClient;
use lockin_proto::relay::v1::{
    ApproveJoinRequestRequest, ApproveJoinRequestResponse, CreateJoinRequestRequest,
    CreateJoinRequestResponse, CreateLinkCodeRequest, CreateLinkCodeResponse, GetChallengeRequest,
    GetKeyTransferRequest, GetKeyTransferResponse, GetRecoveryChallengeRequest,
    GetRecoveryChallengeResponse, GetRecoveryStatusRequest, GetRecoveryStatusResponse,
    GetSelfBlobRequest, GetSelfBlobResponse, GetSiteFaviconRequest, GetSiteFaviconResponse,
    GetStateBlobRequest, GetStateBlobResponse, LinkDeviceRequest, LinkDeviceResponse,
    ListDevicesRequest, ListDevicesResponse, MigrateSoloDeviceRequest, MigrateSoloDeviceResponse,
    PollJoinRequestRequest, PollJoinRequestResponse, PutKeyTransferRequest, PutSelfBlobRequest,
    PutSelfBlobResponse, PutStateBlobRequest, PutStateBlobResponse, RecoverAccountRequest,
    RecoverAccountResponse, RefreshSessionRequest, RegisterDeviceRequest, RegisterDeviceResponse,
    RemoveDeviceRequest, RenameDeviceRequest, RenameDeviceResponse, SetRecoveryKeyRequest,
    SetRecoveryKeyResponse, WatchAccountRequest, WatchAccountResponse,
};
use lockin_runtime::identity::DeviceIdentity;
use tonic::metadata::MetadataValue;
use tonic::transport::{Channel, Endpoint};
use tonic::{Code, Request, Status, Streaming};

use crate::store::{SyncMetadata, SyncStore};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("transport: {0}")]
    Transport(#[from] tonic::transport::Error),
    #[cfg(not(feature = "relay-tls"))]
    #[error("https relay requires the relay-tls feature")]
    HttpsWithoutTls,
    #[error("grpc: {0}")]
    Grpc(#[from] Status),
    #[error("store: {0}")]
    Store(#[from] crate::store::StoreError),
    #[error("identity: {0}")]
    Identity(#[from] lockin_runtime::identity::IdentityError),
    #[error("invalid metadata")]
    Metadata,
    #[error("not registered")]
    NotRegistered,
    #[error("challenge nonce")]
    Challenge,
}

#[derive(Clone)]
pub struct RelayClient {
    channel: Channel,
    endpoint: String,
}

impl RelayClient {
    /// Connects to the relay at `addr` (`http://` stays plaintext, `https://` uses TLS).
    ///
    /// `https://` needs the `relay-tls` feature. Without it, tonic would send raw HTTP/2
    /// to port 443, Cloudflare would answer with a TLS record, and h2 would report that
    /// record as `FRAME_SIZE_ERROR`.
    ///
    /// # Errors
    /// Returns a transport error if the URI is invalid or unreachable.
    pub async fn connect(addr: &str) -> Result<Self, ClientError> {
        let url = crate::store::normalize_relay_url(addr);
        #[cfg(not(feature = "relay-tls"))]
        if url.starts_with("https://") {
            return Err(ClientError::HttpsWithoutTls);
        }
        let endpoint = Endpoint::from_shared(url.clone())?
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30));
        // `from_shared` does not turn TLS on by itself. Without this, tonic
        // opens a plaintext socket to port 443.
        #[cfg(feature = "relay-tls")]
        let endpoint = if url.starts_with("https://") {
            endpoint.tls_config(tonic::transport::ClientTlsConfig::new().with_enabled_roots())?
        } else {
            endpoint
        };
        let channel = endpoint.connect().await?;
        Ok(Self {
            channel,
            endpoint: url,
        })
    }

    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    fn device_client(&self) -> DeviceServiceClient<Channel> {
        DeviceServiceClient::new(self.channel.clone()).max_decoding_message_size(8 * 1024 * 1024)
    }

    fn sync_client(&self) -> SyncServiceClient<Channel> {
        SyncServiceClient::new(self.channel.clone()).max_decoding_message_size(8 * 1024 * 1024)
    }

    fn catalog_client(&self) -> CatalogServiceClient<Channel> {
        CatalogServiceClient::new(self.channel.clone()).max_decoding_message_size(256 * 1024)
    }

    pub async fn get_site_favicon(
        &self,
        host: &str,
    ) -> Result<GetSiteFaviconResponse, ClientError> {
        let resp = self
            .catalog_client()
            .get_site_favicon(Request::new(GetSiteFaviconRequest {
                host: host.to_owned(),
            }))
            .await?;
        Ok(resp.into_inner())
    }

    fn auth_request<T>(token: &str, body: T) -> Result<Request<T>, ClientError> {
        let mut req = Request::new(body);
        let header = format!("Bearer {token}");
        let val = MetadataValue::from_str(&header).map_err(|_| ClientError::Metadata)?;
        req.metadata_mut().insert("authorization", val);
        Ok(req)
    }

    /// Ensures the session token in `meta` is fresh (refreshing proactively within 5 min of expiry).
    ///
    /// # Errors
    /// Returns an error if challenge/refresh fails or the device is not enrolled.
    pub async fn ensure_fresh_session(
        &self,
        store: &SyncStore,
        id: &DeviceIdentity,
        meta: &mut SyncMetadata,
    ) -> Result<String, ClientError> {
        if meta.device_id.is_empty() {
            return Err(ClientError::NotRegistered);
        }
        let now = now_unix_ms();
        let margin = 5 * 60 * 1000;
        if !meta.session_token.is_empty() && meta.session_expires_at_unix_ms > now + margin {
            return Ok(meta.session_token.clone());
        }
        self.force_refresh_session(store, id, meta).await
    }

    /// Runs `GetChallenge` + Ed25519 signature + `RefreshSession` and persists the new token.
    ///
    /// # Errors
    /// Returns an error if the relay rejects the proof or persistence fails.
    pub async fn force_refresh_session(
        &self,
        store: &SyncStore,
        id: &DeviceIdentity,
        meta: &mut SyncMetadata,
    ) -> Result<String, ClientError> {
        let mut dev = self.device_client();
        let challenge = dev
            .get_challenge(GetChallengeRequest {
                device_id: id.device_id.clone(),
            })
            .await?
            .into_inner();
        crate::proofs::require_nonce32(&challenge.nonce)?;
        let message = crate::proofs::session_challenge_message(&id.device_id, &challenge.nonce);
        let proof = id.ed25519.sign(&message);
        let refreshed = dev
            .refresh_session(RefreshSessionRequest {
                proof: proof.to_vec(),
                device_id: id.device_id.clone(),
                display_name: meta.display_name.clone(),
            })
            .await?
            .into_inner();
        meta.session_token.clone_from(&refreshed.session_token);
        meta.session_expires_at_unix_ms = refreshed.session_expires_at_unix_ms;
        store.save_meta(meta)?;
        Ok(refreshed.session_token)
    }

    pub async fn register_device(
        &self,
        req: RegisterDeviceRequest,
    ) -> Result<RegisterDeviceResponse, ClientError> {
        Ok(self
            .device_client()
            .register_device(req)
            .await?
            .into_inner())
    }

    pub async fn create_link_code(
        &self,
        token: &str,
    ) -> Result<CreateLinkCodeResponse, ClientError> {
        Ok(self
            .device_client()
            .create_link_code(Self::auth_request(token, CreateLinkCodeRequest {})?)
            .await?
            .into_inner())
    }

    pub async fn link_device(
        &self,
        req: LinkDeviceRequest,
    ) -> Result<LinkDeviceResponse, ClientError> {
        Ok(self.device_client().link_device(req).await?.into_inner())
    }

    pub async fn migrate_solo_device(
        &self,
        token: &str,
        req: MigrateSoloDeviceRequest,
    ) -> Result<MigrateSoloDeviceResponse, ClientError> {
        Ok(self
            .device_client()
            .migrate_solo_device(Self::auth_request(token, req)?)
            .await?
            .into_inner())
    }

    pub async fn create_join_request(
        &self,
        req: CreateJoinRequestRequest,
    ) -> Result<CreateJoinRequestResponse, ClientError> {
        Ok(self
            .device_client()
            .create_join_request(req)
            .await?
            .into_inner())
    }

    pub async fn approve_join_request(
        &self,
        token: &str,
        req: ApproveJoinRequestRequest,
    ) -> Result<ApproveJoinRequestResponse, ClientError> {
        Ok(self
            .device_client()
            .approve_join_request(Self::auth_request(token, req)?)
            .await?
            .into_inner())
    }

    pub async fn poll_join_request(
        &self,
        req: PollJoinRequestRequest,
    ) -> Result<PollJoinRequestResponse, ClientError> {
        Ok(self
            .device_client()
            .poll_join_request(req)
            .await?
            .into_inner())
    }

    pub async fn list_devices(&self, token: &str) -> Result<ListDevicesResponse, ClientError> {
        Ok(self
            .device_client()
            .list_devices(Self::auth_request(token, ListDevicesRequest {})?)
            .await?
            .into_inner())
    }

    pub async fn remove_device(&self, token: &str, device_id: &str) -> Result<(), ClientError> {
        self.device_client()
            .remove_device(Self::auth_request(
                token,
                RemoveDeviceRequest {
                    device_id: device_id.to_owned(),
                },
            )?)
            .await?;
        Ok(())
    }

    pub async fn rename_device(
        &self,
        token: &str,
        display_name: &str,
    ) -> Result<RenameDeviceResponse, ClientError> {
        Ok(self
            .device_client()
            .rename_device(Self::auth_request(
                token,
                RenameDeviceRequest {
                    display_name: display_name.to_owned(),
                },
            )?)
            .await?
            .into_inner())
    }

    pub async fn set_recovery_key(
        &self,
        token: &str,
        req: SetRecoveryKeyRequest,
    ) -> Result<SetRecoveryKeyResponse, ClientError> {
        Ok(self
            .device_client()
            .set_recovery_key(Self::auth_request(token, req)?)
            .await?
            .into_inner())
    }

    pub async fn get_recovery_status(
        &self,
        token: &str,
    ) -> Result<GetRecoveryStatusResponse, ClientError> {
        Ok(self
            .device_client()
            .get_recovery_status(Self::auth_request(token, GetRecoveryStatusRequest {})?)
            .await?
            .into_inner())
    }

    pub async fn get_recovery_challenge(
        &self,
        recovery_ed25519_public_key: Vec<u8>,
    ) -> Result<GetRecoveryChallengeResponse, ClientError> {
        Ok(self
            .device_client()
            .get_recovery_challenge(GetRecoveryChallengeRequest {
                recovery_ed25519_public_key,
            })
            .await?
            .into_inner())
    }

    pub async fn recover_account(
        &self,
        req: RecoverAccountRequest,
    ) -> Result<RecoverAccountResponse, ClientError> {
        Ok(self
            .device_client()
            .recover_account(req)
            .await?
            .into_inner())
    }

    pub async fn put_key_transfer(
        &self,
        token: &str,
        req: PutKeyTransferRequest,
    ) -> Result<(), ClientError> {
        self.device_client()
            .put_key_transfer(Self::auth_request(token, req)?)
            .await?;
        Ok(())
    }

    pub async fn get_key_transfer(
        &self,
        token: &str,
    ) -> Result<GetKeyTransferResponse, ClientError> {
        Ok(self
            .device_client()
            .get_key_transfer(Self::auth_request(token, GetKeyTransferRequest {})?)
            .await?
            .into_inner())
    }

    pub async fn put_self_blob(
        &self,
        token: &str,
        req: PutSelfBlobRequest,
    ) -> Result<PutSelfBlobResponse, ClientError> {
        Ok(self
            .sync_client()
            .put_self_blob(Self::auth_request(token, req)?)
            .await?
            .into_inner())
    }

    pub async fn get_self_blob(&self, token: &str) -> Result<GetSelfBlobResponse, ClientError> {
        Ok(self
            .sync_client()
            .get_self_blob(Self::auth_request(token, GetSelfBlobRequest {})?)
            .await?
            .into_inner())
    }

    pub async fn put_state_blob(
        &self,
        token: &str,
        req: PutStateBlobRequest,
    ) -> Result<PutStateBlobResponse, ClientError> {
        Ok(self
            .sync_client()
            .put_state_blob(Self::auth_request(token, req)?)
            .await?
            .into_inner())
    }

    pub async fn get_state_blob(
        &self,
        token: &str,
        namespace: &str,
    ) -> Result<GetStateBlobResponse, ClientError> {
        Ok(self
            .sync_client()
            .get_state_blob(Self::auth_request(
                token,
                GetStateBlobRequest {
                    namespace: namespace.to_owned(),
                },
            )?)
            .await?
            .into_inner())
    }

    pub async fn watch_account(
        &self,
        token: &str,
    ) -> Result<Streaming<WatchAccountResponse>, ClientError> {
        Ok(self
            .sync_client()
            .watch_account(Self::auth_request(token, WatchAccountRequest {})?)
            .await?
            .into_inner())
    }
}

#[must_use]
pub fn is_unauthenticated(err: &ClientError) -> bool {
    matches!(err, ClientError::Grpc(status) if status.code() == Code::Unauthenticated)
}

#[must_use]
pub fn is_not_found(err: &ClientError) -> bool {
    matches!(err, ClientError::Grpc(status) if status.code() == Code::NotFound)
}

#[must_use]
pub fn is_conflict(err: &ClientError) -> bool {
    matches!(err, ClientError::Grpc(status) if status.code() == Code::Aborted)
}

#[must_use]
pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "relay-tls"))]
    use super::ClientError;
    use super::RelayClient;

    #[cfg(not(feature = "relay-tls"))]
    #[tokio::test]
    async fn https_without_the_tls_feature_is_refused() {
        let Err(err) = RelayClient::connect("https://lockin.poplabs.dev").await else {
            panic!("https connected without tls");
        };
        assert!(matches!(err, ClientError::HttpsWithoutTls));
    }

    /// Set `LOCKIN_RELAY_LIVE=1` to dial the public relay. Default `cargo test` skips it.
    #[cfg(feature = "relay-tls")]
    #[tokio::test]
    async fn public_relay_completes_the_tls_handshake() {
        if std::env::var_os("LOCKIN_RELAY_LIVE").is_none() {
            return;
        }
        RelayClient::connect("https://lockin.poplabs.dev")
            .await
            .expect("tls handshake");
    }
}
