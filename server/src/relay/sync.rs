use std::pin::Pin;
use std::time::Duration;

use lockin_crypto::{blob_channel, self_channel, state_channel};
use lockin_proto::relay::v1::sync_service_server::SyncService;
use lockin_proto::relay::v1::*;
use tokio_stream::Stream;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::{BroadcastStream, ReceiverStream};
use tonic::{Request, Response, Status};

use super::App;
use super::guard::{accept, decode};
use super::status_of;

#[tonic::async_trait]
impl SyncService for App {
    type WatchAccountStream =
        Pin<Box<dyn Stream<Item = Result<WatchAccountResponse, Status>> + Send + 'static>>;

    async fn put_blob(
        &self,
        request: Request<PutBlobRequest>,
    ) -> Result<Response<PutBlobResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let row = self.member(&body.partnership_id, &device.account_id)?;
        let envelope = body
            .envelope
            .ok_or_else(|| Status::invalid_argument("envelope"))?;
        let channel = blob_channel(&body.partnership_id);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::Accountability as i32,
            self.inner.limits.envelope,
        )?;
        let blob_id = self
            .inner
            .store
            .put_blob(&row.id, &device.device_id, &bytes, self.now())
            .map_err(status_of)?;
        let partner = if row.account_a == device.account_id {
            &row.account_b
        } else {
            &row.account_a
        };
        let count = self.inner.store.push_count(partner);
        self.publish_change(
            partner,
            AccountChangeKind::BuddyBlob,
            &row.id,
            0,
            &device.device_id,
        );
        tracing::info!(partnership = %row.id, bytes = bytes.len(), wakes = count, "blob stored");
        Ok(Response::new(PutBlobResponse { blob_id }))
    }

    async fn list_blobs(
        &self,
        request: Request<ListBlobsRequest>,
    ) -> Result<Response<ListBlobsResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        self.member(&body.partnership_id, &device.account_id)?;
        let rows = self
            .inner
            .store
            .list_blobs(&body.partnership_id, body.since_unix_ms, self.now())
            .map_err(status_of)?;
        let mut blobs = Vec::new();
        for row in rows {
            blobs.push(StoredBlob {
                blob_id: row.blob_id,
                partnership_id: body.partnership_id.clone(),
                from_device_id: row.from_device_id,
                envelope: Some(decode(&row.envelope)?),
                stored_at_unix_ms: row.stored_unix_ms,
            });
        }
        Ok(Response::new(ListBlobsResponse { blobs }))
    }

    async fn put_self_blob(
        &self,
        request: Request<PutSelfBlobRequest>,
    ) -> Result<Response<PutSelfBlobResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let envelope = body
            .envelope
            .ok_or_else(|| Status::invalid_argument("envelope"))?;
        let channel = self_channel(&device.account_id);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::SelfBundle as i32,
            self.inner.limits.self_blob,
        )?;
        let version = self
            .inner
            .store
            .put_self(
                &device.account_id,
                &device.device_id,
                body.expected_version,
                &bytes,
            )
            .map_err(status_of)?;
        self.publish_change(
            &device.account_id,
            AccountChangeKind::SelfBlob,
            "",
            version,
            &device.device_id,
        );
        Ok(Response::new(PutSelfBlobResponse { version }))
    }

    async fn get_self_blob(
        &self,
        request: Request<GetSelfBlobRequest>,
    ) -> Result<Response<GetSelfBlobResponse>, Status> {
        let device = self.caller(&request)?;
        let (bytes, version, from_device_id) = self
            .inner
            .store
            .get_self(&device.account_id)
            .map_err(status_of)?;
        Ok(Response::new(GetSelfBlobResponse {
            envelope: Some(decode(&bytes)?),
            version,
            from_device_id,
        }))
    }

    async fn put_state_blob(
        &self,
        request: Request<PutStateBlobRequest>,
    ) -> Result<Response<PutStateBlobResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        if !valid_namespace(&body.namespace) {
            return Err(Status::invalid_argument("namespace"));
        }
        let envelope = body
            .envelope
            .ok_or_else(|| Status::invalid_argument("envelope"))?;
        let channel = state_channel(&device.account_id, &body.namespace);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::StateBlob as i32,
            self.inner.limits.self_blob,
        )?;
        let version = self
            .inner
            .store
            .put_state(
                &device.account_id,
                &body.namespace,
                &device.device_id,
                body.expected_version,
                &bytes,
            )
            .map_err(status_of)?;
        self.publish_change(
            &device.account_id,
            AccountChangeKind::StateBlob,
            &body.namespace,
            version,
            &device.device_id,
        );
        Ok(Response::new(PutStateBlobResponse { version }))
    }

    async fn get_state_blob(
        &self,
        request: Request<GetStateBlobRequest>,
    ) -> Result<Response<GetStateBlobResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        if !valid_namespace(&body.namespace) {
            return Err(Status::invalid_argument("namespace"));
        }
        let (bytes, version, from_device_id) = self
            .inner
            .store
            .get_state(&device.account_id, &body.namespace)
            .map_err(status_of)?;
        Ok(Response::new(GetStateBlobResponse {
            envelope: Some(decode(&bytes)?),
            version,
            from_device_id,
        }))
    }

    async fn watch_account(
        &self,
        request: Request<WatchAccountRequest>,
    ) -> Result<Response<Self::WatchAccountStream>, Status> {
        let token = bearer_token(&request)?;
        let device = self.caller(&request)?;
        let expires = self
            .inner
            .store
            .session_expires(&token, self.now())
            .map_err(|_| Status::unauthenticated("session"))?;
        let mut cancel = self.watch_cancel(&device.device_id);
        let rx = self.subscribe_account(&device.account_id);
        let (tx, out) = tokio::sync::mpsc::channel(64);
        let remaining = expires.saturating_sub(self.now());
        tokio::spawn(async move {
            let mut events = BroadcastStream::new(rx);
            let sleep = tokio::time::sleep(Duration::from_millis(
                u64::try_from(remaining.max(0)).unwrap_or(0),
            ));
            tokio::pin!(sleep);
            loop {
                tokio::select! {
                    () = tx.closed() => break,
                    _ = cancel.changed() => break,
                    () = &mut sleep => break,
                    item = events.next() => {
                        match item {
                            Some(Ok(event)) => {
                                if tx.send(Ok(event)).await.is_err() {
                                    break;
                                }
                            }
                            Some(Err(_)) => {}
                            None => break,
                        }
                    }
                }
            }
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(out))))
    }
}

fn valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace.len() <= 128
        && !namespace.bytes().any(|byte| byte == 0 || byte < 0x20)
}

fn bearer_token<T>(request: &Request<T>) -> Result<String, Status> {
    request
        .metadata()
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(ToOwned::to_owned)
        .ok_or_else(|| Status::unauthenticated("session"))
}
