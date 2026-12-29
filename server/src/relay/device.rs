use lockin_crypto::{AuthorTicket, sign_ticket, transfer_channel, verify};
use lockin_proto::relay::v1::device_service_server::DeviceService;
use lockin_proto::relay::v1::*;
use tonic::{Request, Response, Status};

use super::App;
use super::codes::six_digits;
use super::guard::{accept, decode};
use super::status_of;
use super::store::DeviceRow;

const LINK_MS: i64 = 10 * 60 * 1000;
const CHALLENGE_MS: i64 = 5 * 60 * 1000;
const TICKET_MS: i64 = 10 * 60 * 1000;
const TICKET_QUOTA: u32 = 50;

#[tonic::async_trait]
impl DeviceService for App {
    async fn register_device(
        &self,
        request: Request<RegisterDeviceRequest>,
    ) -> Result<Response<RegisterDeviceResponse>, Status> {
        self.admit(&request)?;
        let body = request.into_inner();
        let ed = super::key32(&body.ed25519_public_key)?;
        let x = super::key32(&body.x25519_public_key)?;
        let now = self.now();
        if self
            .inner
            .store
            .device_by_key(&ed)
            .map_err(status_of)?
            .is_some()
        {
            // This request cannot carry a signature, so it must not mint a
            // session or consume the challenge refresh_session verifies.
            return Err(Status::unauthenticated("proof"));
        }
        let account = super::store::fresh_id();
        let device = self
            .inner
            .store
            .insert_device(&account, body.platform, &ed, &x, &body.display_name, now)
            .map_err(status_of)?;
        let (token, expires) = self
            .inner
            .store
            .issue_session(&device, now)
            .map_err(status_of)?;
        Ok(Response::new(RegisterDeviceResponse {
            device_id: device.device_id,
            account_id: device.account_id,
            session_token: token,
            session_expires_at_unix_ms: expires,
        }))
    }

    async fn create_link_code(
        &self,
        request: Request<CreateLinkCodeRequest>,
    ) -> Result<Response<CreateLinkCodeResponse>, Status> {
        let device = self.caller(&request)?;
        let now = self.now();
        let code = six_digits();
        let expires = now.saturating_add(LINK_MS);
        self.inner
            .store
            .put_link_code(&device.account_id, &code, expires)
            .map_err(status_of)?;
        Ok(Response::new(CreateLinkCodeResponse {
            code,
            expires_at_unix_ms: expires,
        }))
    }

    async fn link_device(
        &self,
        request: Request<LinkDeviceRequest>,
    ) -> Result<Response<LinkDeviceResponse>, Status> {
        self.admit(&request)?;
        let ip = super::client_ip(&request);
        let body = request.into_inner();
        self.link(&ip, &body)
    }

    async fn list_devices(
        &self,
        request: Request<ListDevicesRequest>,
    ) -> Result<Response<ListDevicesResponse>, Status> {
        let device = self.caller(&request)?;
        let rows = self
            .inner
            .store
            .list_devices(&device.account_id)
            .map_err(status_of)?;
        let devices = rows.into_iter().map(relay_device).collect();
        Ok(Response::new(ListDevicesResponse { devices }))
    }

    async fn remove_device(
        &self,
        request: Request<RemoveDeviceRequest>,
    ) -> Result<Response<RemoveDeviceResponse>, Status> {
        let device = self.caller(&request)?;
        let target_id = request.into_inner().device_id;
        self.inner
            .store
            .remove_device(&device.account_id, &target_id)
            .map_err(status_of)?;
        self.revoke_watch(&target_id);
        self.publish_change(
            &device.account_id,
            AccountChangeKind::DeviceList,
            "",
            0,
            &device.device_id,
        );
        Ok(Response::new(RemoveDeviceResponse {}))
    }

    async fn refresh_session(
        &self,
        request: Request<RefreshSessionRequest>,
    ) -> Result<Response<RefreshSessionResponse>, Status> {
        self.admit(&request)?;
        let body = request.into_inner();
        let device = self
            .inner
            .store
            .device(&body.device_id)
            .map_err(status_of)?;
        let now = self.now();
        let nonce = self
            .inner
            .store
            .take_challenge(&device.device_id, now)
            .map_err(status_of)?;
        super::proofs::require_nonce32(&nonce)?;
        let message = super::proofs::session_challenge_message(&device.device_id, &nonce);
        verify(&device.ed25519, &message, &body.proof)
            .map_err(|_| Status::unauthenticated("proof"))?;
        if !body.display_name.trim().is_empty() {
            let _ = self
                .inner
                .store
                .set_display_name(&device.device_id, &body.display_name);
        }
        let (token, expires) = self
            .inner
            .store
            .issue_session(&device, now)
            .map_err(status_of)?;
        Ok(Response::new(RefreshSessionResponse {
            session_token: token,
            session_expires_at_unix_ms: expires,
        }))
    }

    async fn set_push_token(
        &self,
        request: Request<SetPushTokenRequest>,
    ) -> Result<Response<SetPushTokenResponse>, Status> {
        let device = self.caller(&request)?;
        self.inner
            .store
            .set_push(&device.device_id, &request.into_inner().token)
            .map_err(status_of)?;
        Ok(Response::new(SetPushTokenResponse {}))
    }

    async fn get_challenge(
        &self,
        request: Request<GetChallengeRequest>,
    ) -> Result<Response<GetChallengeResponse>, Status> {
        self.admit(&request)?;
        let device_id = request.into_inner().device_id;
        let device = self.inner.store.device(&device_id).map_err(status_of)?;
        let nonce = lockin_crypto::random_bytes::<32>();
        let expires = self.now().saturating_add(CHALLENGE_MS);
        self.inner
            .store
            .put_challenge(&device.device_id, &nonce, expires)
            .map_err(status_of)?;
        Ok(Response::new(GetChallengeResponse {
            nonce: nonce.to_vec(),
            expires_at_unix_ms: expires,
        }))
    }

    async fn put_key_transfer(
        &self,
        request: Request<PutKeyTransferRequest>,
    ) -> Result<Response<PutKeyTransferResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let envelope = body
            .envelope
            .ok_or_else(|| Status::invalid_argument("envelope"))?;
        let target = self
            .inner
            .store
            .device(&body.to_device_id)
            .map_err(status_of)?;
        if target.account_id != device.account_id {
            return Err(Status::permission_denied("device"));
        }
        let channel = transfer_channel(&body.to_device_id);
        let bytes = accept(
            self,
            &device,
            &envelope,
            &channel,
            EnvelopeKind::KeyTransfer as i32,
            self.inner.limits.envelope,
        )?;
        self.inner
            .store
            .put_transfer(&device.account_id, &body.to_device_id, &bytes)
            .map_err(status_of)?;
        if envelope.key_epoch > 0 {
            self.inner
                .store
                .bump_key_epoch(&body.to_device_id, envelope.key_epoch);
        }
        self.publish_change(
            &device.account_id,
            AccountChangeKind::KeyTransfer,
            &body.to_device_id,
            i64::from(envelope.key_epoch),
            &device.device_id,
        );
        Ok(Response::new(PutKeyTransferResponse {}))
    }

    async fn get_key_transfer(
        &self,
        request: Request<GetKeyTransferRequest>,
    ) -> Result<Response<GetKeyTransferResponse>, Status> {
        let device = self.caller(&request)?;
        let bytes = self
            .inner
            .store
            .get_transfer(&device.account_id, &device.device_id)
            .map_err(status_of)?;
        Ok(Response::new(GetKeyTransferResponse {
            envelope: Some(decode(&bytes)?),
        }))
    }

    async fn issue_author_ticket(
        &self,
        request: Request<IssueAuthorTicketRequest>,
    ) -> Result<Response<IssueAuthorTicketResponse>, Status> {
        let device = self.caller(&request)?;
        let expires = self.now().saturating_add(TICKET_MS);
        let ticket = sign_ticket(
            &self.inner.signer,
            &AuthorTicket {
                device_id: device.device_id,
                expires_at_unix_ms: expires,
                daily_quota: TICKET_QUOTA,
            },
        )
        .map_err(|_| Status::internal("ticket"))?;
        Ok(Response::new(IssueAuthorTicketResponse {
            ticket,
            expires_at_unix_ms: expires,
        }))
    }

    async fn create_join_request(
        &self,
        request: Request<CreateJoinRequestRequest>,
    ) -> Result<Response<CreateJoinRequestResponse>, Status> {
        self.admit(&request)?;
        let body = request.into_inner();
        let ed = super::key32(&body.ed25519_public_key)?;
        let x = super::key32(&body.x25519_public_key)?;
        let message = super::proofs::join_create_message(&ed, &x);
        verify(&ed, &message, &body.key_proof).map_err(|_| Status::unauthenticated("key_proof"))?;
        let expires = self.now().saturating_add(LINK_MS);
        let join_id = self
            .inner
            .store
            .create_join_request(body.platform, &body.display_name, &ed, &x, expires)
            .map_err(status_of)?;
        Ok(Response::new(CreateJoinRequestResponse {
            join_id,
            expires_at_unix_ms: expires,
        }))
    }

    async fn approve_join_request(
        &self,
        request: Request<ApproveJoinRequestRequest>,
    ) -> Result<Response<ApproveJoinRequestResponse>, Status> {
        let approver = self.caller(&request)?;
        let body = request.into_inner();
        let now = self.now();
        let join = self
            .inner
            .store
            .join_request(&body.join_id)
            .map_err(status_of)?;
        if join.status != i32::from(JoinRequestStatus::Pending) || join.expires_unix_ms <= now {
            return Err(Status::failed_precondition("expired"));
        }
        let expected_ed = super::key32(&body.expected_ed25519_public_key)?;
        if join.ed25519.as_slice() != expected_ed {
            return Err(Status::permission_denied("key_mismatch"));
        }
        let ed = super::key32(&join.ed25519)?;
        let x = super::key32(&join.x25519)?;
        let envelope = body
            .key_transfer
            .ok_or_else(|| Status::invalid_argument("key_transfer"))?;
        let target_device_id =
            if let Some(existing) = self.inner.store.device_by_key(&ed).map_err(status_of)? {
                existing.device_id
            } else {
                lockin_crypto::device_id(&ed)
            };
        let channel = transfer_channel(&target_device_id);
        let transfer_bytes = accept(
            self,
            &approver,
            &envelope,
            &channel,
            EnvelopeKind::KeyTransfer as i32,
            self.inner.limits.envelope,
        )?;
        let new_device =
            if let Some(existing) = self.inner.store.device_by_key(&ed).map_err(status_of)? {
                if existing.account_id == approver.account_id {
                    existing
                } else {
                    self.inner
                        .store
                        .migrate_solo_device(
                            &existing.account_id,
                            &existing.device_id,
                            &approver.account_id,
                            &join.display_name,
                        )
                        .map_err(status_of)?
                }
            } else {
                self.inner
                    .store
                    .insert_device(
                        &approver.account_id,
                        join.platform,
                        &ed,
                        &x,
                        &join.display_name,
                        now,
                    )
                    .map_err(status_of)?
            };
        let (token, expires) = self
            .inner
            .store
            .issue_session(&new_device, now)
            .map_err(status_of)?;
        self.inner
            .store
            .approve_join_request(
                &join.join_id,
                &approver.account_id,
                &new_device.device_id,
                &token,
                expires,
                &transfer_bytes,
                &approver,
            )
            .map_err(status_of)?;
        self.publish_change(
            &approver.account_id,
            AccountChangeKind::DeviceList,
            "",
            0,
            &approver.device_id,
        );
        Ok(Response::new(ApproveJoinRequestResponse {
            device: Some(relay_device(new_device)),
        }))
    }

    async fn poll_join_request(
        &self,
        request: Request<PollJoinRequestRequest>,
    ) -> Result<Response<PollJoinRequestResponse>, Status> {
        self.admit(&request)?;
        let body = request.into_inner();
        let join = self
            .inner
            .store
            .join_request(&body.join_id)
            .map_err(status_of)?;
        let mut msg = b"lockin-join-poll-v1".to_vec();
        msg.extend_from_slice(join.join_id.as_bytes());
        verify(&join.ed25519, &msg, &body.proof).map_err(|_| Status::unauthenticated("proof"))?;
        if join.status == i32::from(JoinRequestStatus::Approved) {
            if join.session_token.is_empty() || join.key_transfer.is_empty() {
                return Ok(Response::new(PollJoinRequestResponse {
                    status: i32::from(JoinRequestStatus::Approved),
                    device_id: join.device_id,
                    account_id: join.account_id,
                    session_expires_at_unix_ms: join.session_expires_unix_ms,
                    approver_device_id: join.approver_device_id,
                    approver_ed25519_public_key: join.approver_ed25519,
                    approver_x25519_public_key: join.approver_x25519,
                    ..PollJoinRequestResponse::default()
                }));
            }
            match self.inner.store.take_join_delivery(&join.join_id) {
                Ok((token, expires, transfer)) => {
                    return Ok(Response::new(PollJoinRequestResponse {
                        status: i32::from(JoinRequestStatus::Approved),
                        device_id: join.device_id,
                        account_id: join.account_id,
                        session_token: token,
                        session_expires_at_unix_ms: expires,
                        key_transfer: Some(decode(&transfer)?),
                        approver_device_id: join.approver_device_id,
                        approver_ed25519_public_key: join.approver_ed25519,
                        approver_x25519_public_key: join.approver_x25519,
                    }));
                }
                Err(super::store::StoreError::Conflict) => {
                    return Ok(Response::new(PollJoinRequestResponse {
                        status: i32::from(JoinRequestStatus::Approved),
                        device_id: join.device_id,
                        account_id: join.account_id,
                        session_expires_at_unix_ms: join.session_expires_unix_ms,
                        approver_device_id: join.approver_device_id,
                        approver_ed25519_public_key: join.approver_ed25519,
                        approver_x25519_public_key: join.approver_x25519,
                        ..PollJoinRequestResponse::default()
                    }));
                }
                Err(err) => return Err(status_of(err)),
            }
        }
        let status = if join.expires_unix_ms <= self.now() {
            JoinRequestStatus::Expired
        } else {
            JoinRequestStatus::Pending
        };
        Ok(Response::new(PollJoinRequestResponse {
            status: i32::from(status),
            ..PollJoinRequestResponse::default()
        }))
    }

    async fn migrate_solo_device(
        &self,
        request: Request<MigrateSoloDeviceRequest>,
    ) -> Result<Response<MigrateSoloDeviceResponse>, Status> {
        let caller = self.caller(&request)?;
        let ip = super::client_ip(&request);
        let body = request.into_inner();
        let now = self.now();
        if self.inner.store.ip_locked(&ip, now).map_err(status_of)? {
            return Err(Status::failed_precondition("locked"));
        }
        let Some(code) = self.inner.store.link_code(&body.code).map_err(status_of)? else {
            self.inner.store.ip_fail(&ip, now).ok();
            return Err(Status::not_found("code"));
        };
        if self
            .inner
            .store
            .account_locked(&code.account_id, now)
            .map_err(status_of)?
        {
            return Err(Status::failed_precondition("locked"));
        }
        if code.used || code.expires <= now {
            self.inner
                .store
                .bump_account_fail(&code.account_id, now)
                .ok();
            return Err(Status::not_found("code"));
        }
        let ed = super::key32(&caller.ed25519)?;
        self.inner
            .store
            .consume_link_code(&body.code, &ed, now)
            .map_err(|_| Status::not_found("code"))?;
        let migrated = if caller.account_id == code.account_id {
            caller
        } else {
            self.inner
                .store
                .migrate_solo_device(
                    &caller.account_id,
                    &caller.device_id,
                    &code.account_id,
                    &body.display_name,
                )
                .map_err(status_of)?
        };
        self.inner.store.clear_account_fail(&code.account_id).ok();
        self.inner.store.ip_clear(&ip).ok();
        let (token, expires) = self
            .inner
            .store
            .issue_session(&migrated, now)
            .map_err(status_of)?;
        self.publish_change(
            &code.account_id,
            AccountChangeKind::DeviceList,
            "",
            0,
            &migrated.device_id,
        );
        Ok(Response::new(MigrateSoloDeviceResponse {
            device_id: migrated.device_id,
            account_id: migrated.account_id,
            session_token: token,
            session_expires_at_unix_ms: expires,
        }))
    }

    async fn rename_device(
        &self,
        request: Request<RenameDeviceRequest>,
    ) -> Result<Response<RenameDeviceResponse>, Status> {
        let device = self.caller(&request)?;
        let name = request.into_inner().display_name.trim().to_owned();
        if name.is_empty() || name.len() > 64 {
            return Err(Status::invalid_argument("display_name"));
        }
        self.inner
            .store
            .set_display_name(&device.device_id, &name)
            .map_err(status_of)?;
        let updated = self
            .inner
            .store
            .device(&device.device_id)
            .map_err(status_of)?;
        self.publish_change(
            &device.account_id,
            AccountChangeKind::DeviceList,
            "",
            0,
            &device.device_id,
        );
        Ok(Response::new(RenameDeviceResponse {
            device: Some(relay_device(updated)),
        }))
    }

    async fn set_recovery_key(
        &self,
        request: Request<SetRecoveryKeyRequest>,
    ) -> Result<Response<SetRecoveryKeyResponse>, Status> {
        let device = self.caller(&request)?;
        let body = request.into_inner();
        let pub_key = super::key32(&body.recovery_ed25519_public_key)?;
        if body.wrapped_account_blob.is_empty() || body.wrapped_account_blob.len() > 64 * 1024 {
            return Err(Status::invalid_argument("wrapped_account_blob"));
        }
        let now = self.now();
        self.inner
            .store
            .set_recovery_key(
                &device.account_id,
                &pub_key,
                &body.wrapped_account_blob,
                now,
            )
            .map_err(status_of)?;
        Ok(Response::new(SetRecoveryKeyResponse {
            updated_at_unix_ms: now,
        }))
    }

    async fn get_recovery_status(
        &self,
        request: Request<GetRecoveryStatusRequest>,
    ) -> Result<Response<GetRecoveryStatusResponse>, Status> {
        let device = self.caller(&request)?;
        let row = self
            .inner
            .store
            .get_recovery_by_account(&device.account_id)
            .map_err(status_of)?;
        Ok(Response::new(match row {
            Some(r) => GetRecoveryStatusResponse {
                configured: true,
                updated_at_unix_ms: r.updated_unix_ms,
                recovery_ed25519_public_key: r.recovery_ed25519,
            },
            None => GetRecoveryStatusResponse {
                configured: false,
                updated_at_unix_ms: 0,
                recovery_ed25519_public_key: Vec::new(),
            },
        }))
    }

    async fn get_recovery_challenge(
        &self,
        request: Request<GetRecoveryChallengeRequest>,
    ) -> Result<Response<GetRecoveryChallengeResponse>, Status> {
        self.admit(&request)?;
        let pub_key = super::key32(&request.into_inner().recovery_ed25519_public_key)?;
        if self
            .inner
            .store
            .get_recovery_by_pub(&pub_key)
            .map_err(status_of)?
            .is_none()
        {
            return Err(Status::not_found("recovery"));
        }
        let nonce = lockin_crypto::random_bytes::<32>();
        let expires = self.now().saturating_add(CHALLENGE_MS);
        self.inner
            .store
            .put_recovery_challenge(&pub_key, &nonce, expires)
            .map_err(status_of)?;
        Ok(Response::new(GetRecoveryChallengeResponse {
            nonce: nonce.to_vec(),
            expires_at_unix_ms: expires,
        }))
    }

    async fn recover_account(
        &self,
        request: Request<RecoverAccountRequest>,
    ) -> Result<Response<RecoverAccountResponse>, Status> {
        self.admit(&request)?;
        let body = request.into_inner();
        let recovery_pub = super::key32(&body.recovery_ed25519_public_key)?;
        let ed = super::key32(&body.ed25519_public_key)?;
        let x = super::key32(&body.x25519_public_key)?;
        let now = self.now();
        let row = self
            .inner
            .store
            .get_recovery_by_pub(&recovery_pub)
            .map_err(status_of)?
            .ok_or_else(|| Status::not_found("recovery"))?;
        let nonce = self
            .inner
            .store
            .take_recovery_challenge(&recovery_pub, now)
            .map_err(status_of)?;
        super::proofs::require_nonce32(&nonce)?;
        let recovery_msg = super::proofs::recovery_challenge_message(&recovery_pub, &nonce);
        verify(&recovery_pub, &recovery_msg, &body.proof)
            .map_err(|_| Status::unauthenticated("proof"))?;
        let device_msg = super::proofs::recover_device_message(&nonce, &recovery_pub, &ed, &x);
        verify(&ed, &device_msg, &body.device_proof)
            .map_err(|_| Status::unauthenticated("device_proof"))?;

        let display_name = body.display_name.trim().to_owned();
        let device =
            if let Some(existing) = self.inner.store.device_by_key(&ed).map_err(status_of)? {
                if existing.account_id == row.account_id {
                    if !display_name.is_empty() {
                        let _ = self
                            .inner
                            .store
                            .set_display_name(&existing.device_id, &display_name);
                    }
                    self.inner
                        .store
                        .device(&existing.device_id)
                        .map_err(status_of)?
                } else {
                    self.inner
                        .store
                        .migrate_solo_device(
                            &existing.account_id,
                            &existing.device_id,
                            &row.account_id,
                            &display_name,
                        )
                        .map_err(status_of)?
                }
            } else {
                self.inner
                    .store
                    .insert_device(&row.account_id, body.platform, &ed, &x, &display_name, now)
                    .map_err(status_of)?
            };
        let (token, expires) = self
            .inner
            .store
            .issue_session(&device, now)
            .map_err(status_of)?;
        self.publish_change(
            &row.account_id,
            AccountChangeKind::DeviceList,
            "",
            0,
            &device.device_id,
        );
        Ok(Response::new(RecoverAccountResponse {
            device_id: device.device_id,
            account_id: row.account_id,
            session_token: token,
            session_expires_at_unix_ms: expires,
            wrapped_account_blob: row.wrapped_blob,
        }))
    }
}

impl App {
    fn link(
        &self,
        ip: &str,
        body: &LinkDeviceRequest,
    ) -> Result<Response<LinkDeviceResponse>, Status> {
        if self
            .inner
            .store
            .ip_locked(ip, self.now())
            .map_err(status_of)?
        {
            return Err(Status::failed_precondition("locked"));
        }
        let Some(code) = self.inner.store.link_code(&body.code).map_err(status_of)? else {
            self.inner.store.ip_fail(ip, self.now()).ok();
            return Err(Status::not_found("code"));
        };
        if self
            .inner
            .store
            .account_locked(&code.account_id, self.now())
            .map_err(status_of)?
        {
            return Err(Status::failed_precondition("locked"));
        }
        let ed = super::key32(&body.ed25519_public_key)?;
        let x = super::key32(&body.x25519_public_key)?;
        let proof_msg = super::proofs::link_device_message(&body.code, &ed, &x);
        verify(&ed, &proof_msg, &body.key_proof)
            .map_err(|_| Status::unauthenticated("key_proof"))?;
        let now = self.now();
        if let Some(existing) = self.inner.store.device_by_key(&ed).map_err(status_of)? {
            if existing.account_id != code.account_id {
                return Err(Status::already_exists("device"));
            }
            if !same_link(&code, &ed, now) {
                self.inner
                    .store
                    .bump_account_fail(&code.account_id, now)
                    .ok();
                return Err(Status::not_found("code"));
            }
            if !code.used {
                self.inner
                    .store
                    .consume_link_code(&body.code, &ed, now)
                    .map_err(|_| Status::not_found("code"))?;
            }
            return self.finish_link(ip, &code.account_id, existing);
        }
        if code.used || code.expires <= now {
            self.inner
                .store
                .bump_account_fail(&code.account_id, now)
                .ok();
            return Err(Status::not_found("code"));
        }
        self.inner
            .store
            .consume_link_code(&body.code, &ed, now)
            .map_err(|_| Status::not_found("code"))?;
        let device = self
            .inner
            .store
            .insert_device(
                &code.account_id,
                body.platform,
                &ed,
                &x,
                &body.display_name,
                now,
            )
            .map_err(status_of)?;
        self.publish_change(
            &code.account_id,
            AccountChangeKind::DeviceList,
            "",
            0,
            &device.device_id,
        );
        self.finish_link(ip, &code.account_id, device)
    }

    fn finish_link(
        &self,
        ip: &str,
        account_id: &str,
        device: DeviceRow,
    ) -> Result<Response<LinkDeviceResponse>, Status> {
        self.inner.store.clear_account_fail(account_id).ok();
        self.inner.store.ip_clear(ip).ok();
        let (token, expires) = self
            .inner
            .store
            .issue_session(&device, self.now())
            .map_err(status_of)?;
        Ok(Response::new(LinkDeviceResponse {
            device_id: device.device_id,
            session_token: token,
            session_expires_at_unix_ms: expires,
            account_id: device.account_id,
        }))
    }
}

fn same_link(code: &super::codes::LinkCode, ed: &[u8; 32], now: i64) -> bool {
    if code.expires <= now {
        return false;
    }
    if code.used {
        return code.used_by.as_deref() == Some(ed.as_slice());
    }
    true
}

fn relay_device(device: DeviceRow) -> RelayDevice {
    RelayDevice {
        device_id: device.device_id,
        platform: device.platform,
        ed25519_public_key: device.ed25519,
        x25519_public_key: device.x25519,
        last_seen_unix_ms: device.last_seen,
        display_name: device.display_name,
        current_key_epoch: device.current_key_epoch,
    }
}
