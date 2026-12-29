use lockin_crypto::{release_channel, share_channel};
use lockin_proto::relay::v1::share_service_server::ShareService;
use lockin_proto::relay::v1::*;
use tonic::{Request, Response, Status};

use super::App;
use super::guard::{accept, decode};
use super::status_of;

#[tonic::async_trait]
impl ShareService for App {
    async fn put_shares(
        &self,
        request: Request<PutSharesRequest>,
    ) -> Result<Response<PutSharesResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        self.member(&body.partnership_id, &device.account_id)?;
        let envelope = required(body.envelope)?;
        let channel = share_channel(&body.partnership_id);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::Share as i32,
            self.inner.limits.envelope,
        )?;
        let share_id = self
            .inner
            .store
            .put_share(
                &device.account_id,
                &body.partnership_id,
                &device.device_id,
                &bytes,
            )
            .map_err(status_of)?;
        Ok(Response::new(PutSharesResponse { share_id }))
    }

    async fn request_release(
        &self,
        request: Request<RequestReleaseRequest>,
    ) -> Result<Response<RequestReleaseResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        self.member(&body.partnership_id, &device.account_id)?;
        let envelope = required(body.envelope)?;
        let channel = share_channel(&body.partnership_id);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::Share as i32,
            self.inner.limits.envelope,
        )?;
        let request_id = self
            .inner
            .store
            .put_release(
                &device.account_id,
                &body.partnership_id,
                &device.device_id,
                &bytes,
            )
            .map_err(status_of)?;
        Ok(Response::new(RequestReleaseResponse { request_id }))
    }

    async fn list_release_requests(
        &self,
        request: Request<ListReleaseRequestsRequest>,
    ) -> Result<Response<ListReleaseRequestsResponse>, Status> {
        let device = self.caller(&request)?;
        let partnership_id = request.into_inner().partnership_id;
        self.member(&partnership_id, &device.account_id)?;
        let rows = self
            .inner
            .store
            .list_releases(&partnership_id)
            .map_err(status_of)?;
        let mut requests = Vec::new();
        for row in rows {
            requests.push(ReleaseRequest {
                request_id: row.blob_id,
                from_device_id: row.from_device_id,
                envelope: Some(decode(&row.envelope)?),
            });
        }
        Ok(Response::new(ListReleaseRequestsResponse { requests }))
    }

    async fn post_released_share(
        &self,
        request: Request<PostReleasedShareRequest>,
    ) -> Result<Response<PostReleasedShareResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let (partnership_id, _) = self
            .inner
            .store
            .release_partnership(&body.request_id)
            .map_err(status_of)?;
        self.member(&partnership_id, &device.account_id)?;
        let envelope = required(body.envelope)?;
        let channel = release_channel(&body.request_id);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::ReleasedShare as i32,
            self.inner.limits.envelope,
        )?;
        self.inner
            .store
            .put_released(&body.request_id, &device.device_id, &bytes)
            .map_err(status_of)?;
        Ok(Response::new(PostReleasedShareResponse {}))
    }

    async fn get_released_shares(
        &self,
        request: Request<GetReleasedSharesRequest>,
    ) -> Result<Response<GetReleasedSharesResponse>, Status> {
        let device = self.caller(&request)?;
        let request_id = request.into_inner().request_id;
        let (partnership_id, _) = self
            .inner
            .store
            .release_partnership(&request_id)
            .map_err(status_of)?;
        self.member(&partnership_id, &device.account_id)?;
        let rows = self.inner.store.released(&request_id).map_err(status_of)?;
        let mut shares = Vec::new();
        for (from_device_id, envelope) in rows {
            shares.push(ReleasedShare {
                from_device_id,
                envelope: Some(decode(&envelope)?),
            });
        }
        Ok(Response::new(GetReleasedSharesResponse { shares }))
    }
}

fn required(envelope: Option<SealedEnvelope>) -> Result<SealedEnvelope, Status> {
    envelope.ok_or_else(|| Status::invalid_argument("envelope"))
}
