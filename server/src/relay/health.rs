use lockin_crypto::report_data;
use lockin_proto::relay::v1::relay_service_server::RelayService;
use lockin_proto::relay::v1::{HealthRequest, HealthResponse};
use tonic::{Request, Response, Status};

use super::App;

#[tonic::async_trait]
impl RelayService for App {
    async fn health(
        &self,
        request: Request<HealthRequest>,
    ) -> Result<Response<HealthResponse>, Status> {
        self.admit(&request)?;
        let nonce = request.into_inner().nonce;
        let bound = report_data(&self.inner.tls_spki, &nonce);
        Ok(Response::new(HealthResponse {
            version: env!("CARGO_PKG_VERSION").into(),
            attestation: self.inner.attest.report(&bound),
            vcek_chain: Vec::new(),
            tls_spki: self.inner.tls_spki.clone(),
            relay_signing_public_key: self.inner.signer.public_key().to_vec(),
        }))
    }
}
