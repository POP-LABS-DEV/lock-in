use lockin_proto::relay::v1::pairing_service_server::PairingService;
use lockin_proto::relay::v1::*;
use tonic::{Request, Response, Status};

use super::App;
use super::status_of;

const INVITE_MS: i64 = 24 * 60 * 60 * 1000;
const UNLINK_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const TEST_BUDDY_CODE: &str = "000000";

#[tonic::async_trait]
impl PairingService for App {
    async fn create_invite(
        &self,
        request: Request<CreateInviteRequest>,
    ) -> Result<Response<CreateInviteResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let ed = super::key32(&body.ed25519_public_key)?;
        let x = super::key32(&body.x25519_public_key)?;
        if device.ed25519.as_slice() != ed || device.x25519.as_slice() != x {
            return Err(Status::permission_denied("key"));
        }
        if body.signature.len() != 64 {
            return Err(Status::invalid_argument("signature"));
        }
        handshake(&body.pair_x25519, &body.kem_public)?;
        let expires = self.now().saturating_add(INVITE_MS);
        let (token, code) = self
            .inner
            .store
            .put_invite(
                &device.account_id,
                &ed,
                &x,
                &body.signature,
                expires,
                &body.pair_x25519,
                &body.kem_public,
                self.test_buddy_pinned(&ed).then_some(TEST_BUDDY_CODE),
            )
            .map_err(status_of)?;
        Ok(Response::new(CreateInviteResponse {
            token,
            code,
            expires_at_unix_ms: expires,
        }))
    }

    async fn get_invite(
        &self,
        request: Request<GetInviteRequest>,
    ) -> Result<Response<GetInviteResponse>, Status> {
        self.admit(&request)?;
        let ip = super::client_ip(&request);
        let now = self.now();
        if self.inner.store.ip_locked(&ip, now).map_err(status_of)? {
            return Err(Status::failed_precondition("locked"));
        }
        let code = request.into_inner().code;
        let Some(invite) = self.inner.store.invite_by_code(&code).map_err(status_of)? else {
            self.inner.store.ip_fail(&ip, now).ok();
            return Err(Status::not_found("invite"));
        };
        if invite.accepted || invite.expires <= now {
            self.inner.store.ip_fail(&ip, now).ok();
            return Err(Status::not_found("invite"));
        }
        self.inner.store.ip_clear(&ip).ok();
        Ok(Response::new(GetInviteResponse {
            token: invite.token,
            ed25519_public_key: invite.ed25519,
            x25519_public_key: invite.x25519,
            signature: invite.signature,
            pair_x25519: invite.pair_x,
            kem_public: invite.kem_public,
        }))
    }

    async fn accept_invite(
        &self,
        request: Request<AcceptInviteRequest>,
    ) -> Result<Response<AcceptInviteResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let ed = super::key32(&body.ed25519_public_key)?;
        let x = super::key32(&body.x25519_public_key)?;
        if device.ed25519.as_slice() != ed
            || device.x25519.as_slice() != x
            || body.signature.len() != 64
        {
            return Err(Status::invalid_argument("key"));
        }
        handshake(&body.pair_x25519, &body.kem_ciphertext)?;
        let Some(invite) = self
            .inner
            .store
            .invite_by_token(&body.token)
            .map_err(status_of)?
        else {
            return Err(Status::not_found("invite"));
        };
        if invite.accepted || invite.expires <= self.now() {
            return Err(Status::not_found("invite"));
        }
        if invite.account_id == device.account_id {
            return Err(Status::failed_precondition("self"));
        }
        let id = self
            .inner
            .store
            .accept_invite_and_insert(
                &body.token,
                self.now(),
                &invite.account_id,
                &invite.ed25519,
                &invite.x25519,
                &device.account_id,
                &ed,
                &x,
                &invite.pair_x,
                &invite.kem_public,
                &body.pair_x25519,
                &body.kem_ciphertext,
            )
            .map_err(status_of)?;
        let row = self.inner.store.partnership(&id).map_err(status_of)?;
        Ok(Response::new(AcceptInviteResponse {
            partnership: Some(view_for(&device.account_id, &row)),
        }))
    }

    async fn list_partnerships(
        &self,
        request: Request<ListPartnershipsRequest>,
    ) -> Result<Response<ListPartnershipsResponse>, Status> {
        let device = self.caller(&request)?;
        let now = self.now();
        let rows = self
            .inner
            .store
            .partnerships_for(&device.account_id)
            .map_err(status_of)?;
        let mut partnerships = Vec::new();
        for row in rows {
            let row = self.settle(row, now)?;
            partnerships.push(view_for(&device.account_id, &row));
        }
        Ok(Response::new(ListPartnershipsResponse { partnerships }))
    }

    async fn unlink(
        &self,
        request: Request<UnlinkRequest>,
    ) -> Result<Response<UnlinkResponse>, Status> {
        let device = self.caller(&request)?;
        let id = request.into_inner().partnership_id;
        let row = self.inner.store.partnership(&id).map_err(status_of)?;
        if row.account_a != device.account_id && row.account_b != device.account_id {
            return Err(Status::permission_denied("partnership"));
        }
        let now = self.now();
        let eligible = if row.unlinked {
            row.unlink_eligible
        } else if !row.unlinking {
            let eligible = now.saturating_add(UNLINK_MS);
            self.inner
                .store
                .mark_unlinking(&id, eligible)
                .map_err(status_of)?;
            eligible
        } else if now >= row.unlink_eligible {
            self.inner.store.mark_unlinked(&id).map_err(status_of)?;
            row.unlink_eligible
        } else {
            row.unlink_eligible
        };
        Ok(Response::new(UnlinkResponse {
            unlink_eligible_at_unix_ms: eligible,
        }))
    }
}

impl App {
    /// True when the test-buddy fixture is enabled and this key is the pinned
    /// buddy device. The pin file is re-read per call so the sidecar can start
    /// after the relay.
    fn test_buddy_pinned(&self, ed25519: &[u8; 32]) -> bool {
        self.inner.test_buddy_pin.as_ref().is_some_and(|path| {
            std::fs::read_to_string(path).is_ok_and(|hex| {
                hex.trim()
                    .eq_ignore_ascii_case(&lockin_crypto::hex_encode(ed25519))
            })
        })
    }

    pub(crate) fn member(
        &self,
        partnership_id: &str,
        account_id: &str,
    ) -> Result<super::codes::PartnershipRow, Status> {
        let row = self
            .inner
            .store
            .partnership(partnership_id)
            .map_err(status_of)?;
        if row.account_a != account_id && row.account_b != account_id {
            return Err(Status::permission_denied("partnership"));
        }
        if row.unlinked {
            return Err(Status::failed_precondition("unlinked"));
        }
        let now = self.now();
        if row.unlinking && now >= row.unlink_eligible {
            self.inner.store.mark_unlinked(&row.id).map_err(status_of)?;
            return Err(Status::failed_precondition("unlinked"));
        }
        Ok(row)
    }

    fn settle(
        &self,
        row: super::codes::PartnershipRow,
        now: i64,
    ) -> Result<super::codes::PartnershipRow, Status> {
        if row.unlinking && !row.unlinked && now >= row.unlink_eligible {
            self.inner.store.mark_unlinked(&row.id).map_err(status_of)?;
            return self.inner.store.partnership(&row.id).map_err(status_of);
        }
        Ok(row)
    }
}

fn view_for(account_id: &str, row: &super::codes::PartnershipRow) -> RelayPartnership {
    let (partner, ed, x, pair_x, kem) = if account_id == row.account_a {
        (
            &row.account_b,
            &row.b_ed,
            &row.b_x,
            &row.b_pair_x,
            &row.b_kem,
        )
    } else {
        (
            &row.account_a,
            &row.a_ed,
            &row.a_x,
            &row.a_pair_x,
            &row.a_kem,
        )
    };
    RelayPartnership {
        partnership_id: row.id.clone(),
        partner_account_id: partner.clone(),
        partner_ed25519_public_key: ed.clone(),
        partner_x25519_public_key: x.clone(),
        unlink_eligible_at_unix_ms: row.unlink_eligible,
        unlinked: row.unlinked,
        partner_pair_x25519: pair_x.clone(),
        partner_kem: kem.clone(),
    }
}

fn handshake(pair_x: &[u8], kem: &[u8]) -> Result<(), Status> {
    if !pair_x.is_empty() && pair_x.len() != 32 {
        return Err(Status::invalid_argument("pair"));
    }
    if kem.len() > 2048 {
        return Err(Status::invalid_argument("kem"));
    }
    if pair_x.is_empty() != kem.is_empty() {
        return Err(Status::invalid_argument("pair"));
    }
    Ok(())
}
