use lockin_crypto::open_emergency;
use lockin_proto::relay::v1::emergency_service_server::EmergencyService;
use lockin_proto::relay::v1::*;
use tonic::{Request, Response, Status};

use super::App;
use super::status_of;

#[tonic::async_trait]
impl EmergencyService for App {
    async fn get_emergency_state(
        &self,
        request: Request<GetEmergencyStateRequest>,
    ) -> Result<Response<GetEmergencyStateResponse>, Status> {
        let _device = self.caller(&request)?;
        match self.inner.store.emergency() {
            Ok((generation, message, signature)) => {
                let mut signed_reset = signature;
                signed_reset.extend_from_slice(&message);
                Ok(Response::new(GetEmergencyStateResponse {
                    generation,
                    signed_reset,
                }))
            }
            Err(super::store::StoreError::Missing) => {
                Ok(Response::new(GetEmergencyStateResponse {
                    generation: 0,
                    signed_reset: Vec::new(),
                }))
            }
            Err(err) => Err(status_of(err)),
        }
    }

    async fn request_emergency_reset(
        &self,
        request: Request<RequestEmergencyResetRequest>,
    ) -> Result<Response<RequestEmergencyResetResponse>, Status> {
        let device = self.caller(&request)?;
        let reason = request.into_inner().reason;
        if reason.len() > 1024 {
            return Err(Status::invalid_argument("reason"));
        }
        let code = self
            .inner
            .store
            .insert_reset(&device.account_id, &reason, self.now())
            .map_err(status_of)?;
        tracing::info!(account = %device.account_id, "emergency reset requested");
        Ok(Response::new(RequestEmergencyResetResponse {
            request_code: code,
        }))
    }

    async fn submit_emergency_reset(
        &self,
        request: Request<SubmitEmergencyResetRequest>,
    ) -> Result<Response<SubmitEmergencyResetResponse>, Status> {
        self.admit(&request)?;
        let Some(admin) = self.inner.admin else {
            return Err(Status::failed_precondition("admin"));
        };
        let body = request.into_inner();
        let claim = open_emergency(&admin, &body.signed_reset, &body.signature)
            .map_err(|_| Status::permission_denied("signature"))?;
        if claim.generation != body.generation {
            return Err(Status::invalid_argument("generation"));
        }
        self.inner
            .store
            .submit_emergency(body.generation, &body.signed_reset, &body.signature)
            .map_err(status_of)?;
        tracing::info!(generation = body.generation, "emergency reset stored");
        Ok(Response::new(SubmitEmergencyResetResponse {}))
    }
}
