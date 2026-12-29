use lockin_proto::commitment::v1::{Grant, NetworkProtections, grant_scope};
use lockin_proto::network::v1::{TunnelSignature, UpstreamTunnel};

use crate::canonical::verify_config;
use crate::error::{Error, Result};
use crate::live::LiveTunnel;
use crate::session::Session;
use crate::wgquick::parse_wg_quick;

impl Session {
    #[must_use]
    pub fn list(&self) -> Vec<UpstreamTunnel> {
        self.tunnels.values().cloned().collect()
    }

    /// Imports one wg-quick config after the signature verifies.
    ///
    /// # Errors
    ///
    /// [`Error::BadConfig`] for an empty id or text that is not wg-quick.
    /// [`Error::DuplicateTunnel`] when `id` is already stored.
    /// [`Error::BadSignature`] when the signature does not verify.
    /// [`Error::MissingGrant`], [`Error::GrantMismatch`], and [`Error::GrantWindow`]
    /// when guarding upstreams and the grant does not cover this id now.
    pub fn import_wg_quick(
        &mut self,
        id: &str,
        display_name: &str,
        text: &str,
        signature: TunnelSignature,
        now_unix_ms: i64,
        grant: Option<&Grant>,
    ) -> Result<()> {
        if id.is_empty() {
            return Err(Error::BadConfig);
        }
        if self.tunnels.contains_key(id) {
            return Err(Error::DuplicateTunnel);
        }
        let config = parse_wg_quick(text)?;
        verify_config(&self.device_key, &config, &signature)?;
        authorize(self.protections, grant, id, now_unix_ms)?;
        self.tunnels.insert(
            id.to_owned(),
            UpstreamTunnel {
                id: id.to_owned(),
                display_name: display_name.to_owned(),
                wireguard: Some(config.into()),
                imported_at_unix_ms: now_unix_ms,
                signature: Some(signature),
                openvpn: None,
                tor: None,
            },
        );
        Ok(())
    }

    /// Imports one `OpenVPN` configuration profile.
    ///
    /// # Errors
    ///
    /// [`Error::BadConfig`] for an empty id.
    /// [`Error::DuplicateTunnel`] when `id` is already stored.
    pub fn import_openvpn(
        &mut self,
        id: &str,
        display_name: &str,
        raw_ovpn: &str,
        now_unix_ms: i64,
    ) -> Result<()> {
        if id.is_empty() {
            return Err(Error::BadConfig);
        }
        if self.tunnels.contains_key(id) {
            return Err(Error::DuplicateTunnel);
        }
        let (raw_ovpn, auth_user, auth_password) =
            crate::openvpn::config::take_lockin_auth(raw_ovpn);
        let config = lockin_proto::network::v1::OpenVpnConfig {
            raw_ovpn,
            auth_user,
            auth_password,
            ..Default::default()
        };
        self.tunnels.insert(
            id.to_owned(),
            UpstreamTunnel {
                id: id.to_owned(),
                display_name: display_name.to_owned(),
                wireguard: None,
                imported_at_unix_ms: now_unix_ms,
                signature: None,
                openvpn: Some(config),
                tor: None,
            },
        );
        Ok(())
    }

    /// Imports one Tor profile for storage. Activate when the Arti runtime is Ready.
    ///
    /// # Errors
    ///
    /// [`Error::BadConfig`] for an empty id.
    /// [`Error::DuplicateTunnel`] when `id` is already stored.
    pub fn import_tor(&mut self, id: &str, display_name: &str, now_unix_ms: i64) -> Result<()> {
        if id.is_empty() {
            return Err(Error::BadConfig);
        }
        if self.tunnels.contains_key(id) {
            return Err(Error::DuplicateTunnel);
        }
        let config = lockin_proto::network::v1::TorConfig {
            strict_fail_closed: true,
            ..Default::default()
        };
        self.tunnels.insert(
            id.to_owned(),
            UpstreamTunnel {
                id: id.to_owned(),
                display_name: display_name.to_owned(),
                wireguard: None,
                imported_at_unix_ms: now_unix_ms,
                signature: None,
                openvpn: None,
                tor: Some(config),
            },
        );
        Ok(())
    }

    /// Removes one tunnel. Deleting the active one clears the upstream and leaves filtering on.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `id` is not stored.
    /// [`Error::MissingGrant`], [`Error::GrantMismatch`], and [`Error::GrantWindow`]
    /// when guarding upstreams and the grant does not cover this id now.
    pub fn delete(&mut self, id: &str, now_unix_ms: i64, grant: Option<&Grant>) -> Result<()> {
        if !self.tunnels.contains_key(id) {
            return Err(Error::UnknownTunnel);
        }
        authorize(self.protections, grant, id, now_unix_ms)?;
        if self.live.as_ref().is_some_and(|live| live.id == id) {
            self.live = None;
            self.policy.active_upstream_id.clear();
        }
        if self.tor_active_id.as_deref() == Some(id) {
            self.tor_active_id = None;
            self.policy.active_upstream_id.clear();
        }
        if self.openvpn_active_id.as_deref() == Some(id) {
            self.openvpn_active_id = None;
            self.policy.active_upstream_id.clear();
        }
        self.tunnels.remove(id);
        Ok(())
    }

    /// Changes the display name. The signed config is unchanged.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `id` is not stored.
    pub fn set_display_name(&mut self, id: &str, display_name: &str) -> Result<()> {
        let tunnel = self.tunnels.get_mut(id).ok_or(Error::UnknownTunnel)?;
        display_name.clone_into(&mut tunnel.display_name);
        Ok(())
    }

    /// Updates the `WireGuard` config of an existing tunnel. The id stays stable.
    ///
    /// Verifies the new config and signature. With `guard_upstreams` a matching
    /// [`UpstreamChangeGrant`] is required. If the tunnel is currently live, it is
    /// reopened with the new config before the stored tunnel is committed, so a
    /// failure leaves the old tunnel intact.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `id` is not stored.
    /// [`Error::BadConfig`] when `text` is not a valid wg-quick config.
    /// [`Error::BadSignature`] when the signature does not verify.
    /// [`Error::MissingGrant`], [`Error::GrantMismatch`], and [`Error::GrantWindow`]
    /// when guarding upstreams and the grant does not cover this id now.
    pub fn update_wg_quick(
        &mut self,
        id: &str,
        display_name: &str,
        text: &str,
        signature: TunnelSignature,
        now_unix_ms: i64,
        grant: Option<&Grant>,
    ) -> Result<()> {
        let _ = self.tunnels.get(id).ok_or(Error::UnknownTunnel)?;
        let config = parse_wg_quick(text)?;
        verify_config(&self.device_key, &config, &signature)?;
        authorize(self.protections, grant, id, now_unix_ms)?;

        let was_active = self.live.as_ref().is_some_and(|live| live.id == id);
        if was_active {
            let (live, next) = LiveTunnel::open(id, &config, now_unix_ms, self.next_index)?;
            self.next_index = next;
            self.live = Some(live);
        }

        if let Some(tunnel) = self.tunnels.get_mut(id) {
            display_name.clone_into(&mut tunnel.display_name);
            tunnel.wireguard = Some(config.into());
            tunnel.signature = Some(signature);
        }
        Ok(())
    }

    /// Switches the live peer encapsulator. The packet filter and resolver keep their policy.
    ///
    /// Selecting a stored tunnel, or dropping to no upstream, is not a protection
    /// change, so `guard_upstreams` does not apply. Import, update, and delete
    /// still require a grant. Filtering stays on with no upstream.
    ///
    /// Tor profiles activate only when the Arti runtime reports Ready. Hop-chain Tor stays refused.
    /// `OpenVPN` profiles activate when the runtime can start a session.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `id` is not stored. The previous active id stays.
    /// [`Error::TorUnavailable`] when Tor is not Ready (or asks for pluggable transports).
    /// [`Error::BadConfig`] when the stored tunnel has no `WireGuard`/`OpenVPN` config.
    /// [`Error::BadSignature`] when the stored signature no longer verifies.
    pub fn activate(&mut self, id: &str, now_unix_ms: i64, _grant: Option<&Grant>) -> Result<()> {
        let stored = self.tunnels.get(id).cloned().ok_or(Error::UnknownTunnel)?;
        if stored.tor.is_some() {
            let tor = self.tor_runtime_mut();
            if tor.refuses_pluggable_transport() || !tor.is_ready() {
                return Err(Error::TorUnavailable);
            }
            self.live = None;
            self.openvpn_active_id = None;
            self.tor_active_id = Some(id.to_owned());
            id.clone_into(&mut self.policy.active_upstream_id);
            self.policy_changed();
            return Ok(());
        }
        if stored.openvpn.is_some() {
            return self.start_stored_openvpn(id);
        }
        let config = stored.wireguard.as_ref().ok_or(Error::BadConfig)?;
        let signature = stored.signature.as_ref().ok_or(Error::BadSignature)?;
        verify_config(&self.device_key, config, signature)?;
        let (live, next) = LiveTunnel::open(id, config, now_unix_ms, self.next_index)?;
        self.next_index = next;
        self.tor_active_id = None;
        self.openvpn_active_id = None;
        self.live = Some(live);
        id.clone_into(&mut self.policy.active_upstream_id);
        self.policy_changed();
        Ok(())
    }

    /// Drops the active upstream. Filtering stays on, and allowed packets go straight out.
    ///
    /// This is a selection, the same as switching servers. `guard_upstreams` does
    /// not apply. `now_unix_ms` and `grant` are ignored.
    ///
    /// # Errors
    ///
    /// This selection does not fail. Clearing an upstream that is already gone
    /// is also success.
    pub fn deactivate(&mut self, _now_unix_ms: i64, _grant: Option<&Grant>) -> Result<()> {
        let active =
            self.tor_active_id.is_some() || self.openvpn_active_id.is_some() || self.live.is_some();
        if !active {
            return Ok(());
        }
        self.live = None;
        self.tor_active_id = None;
        self.openvpn_active_id = None;
        self.policy.active_upstream_id.clear();
        self.policy_changed();
        Ok(())
    }

    /// Imports a tunnel that was already saved. A stored id is left as it is.
    ///
    /// This does not ask for a grant. A user import still goes through
    /// [`Self::import_wg_quick`].
    ///
    /// # Errors
    ///
    /// [`Error::BadConfig`] for an empty id or text that is not wg-quick.
    /// [`Error::BadSignature`] when the signature does not verify.
    pub fn reload_wg_quick(
        &mut self,
        id: &str,
        display_name: &str,
        text: &str,
        signature: TunnelSignature,
        now_unix_ms: i64,
    ) -> Result<()> {
        if self.tunnels.contains_key(id) {
            return Ok(());
        }
        if id.is_empty() {
            return Err(Error::BadConfig);
        }
        let config = parse_wg_quick(text)?;
        verify_config(&self.device_key, &config, &signature)?;
        self.tunnels.insert(
            id.to_owned(),
            UpstreamTunnel {
                id: id.to_owned(),
                display_name: display_name.to_owned(),
                wireguard: Some(config.into()),
                imported_at_unix_ms: now_unix_ms,
                signature: Some(signature),
                openvpn: None,
                tor: None,
            },
        );
        Ok(())
    }

    /// Activates a tunnel that was already the saved choice. No grant is required.
    ///
    /// A switch to a different id from the user still goes through [`Self::activate`].
    ///
    /// # Errors
    ///
    /// [`Error::UnknownTunnel`] when `id` is not stored.
    /// [`Error::BadConfig`] when the stored tunnel has no `WireGuard` config,
    /// or an `OpenVPN` profile requires `auth-user-pass` and the stored secret is empty.
    /// [`Error::BadSignature`] when the stored signature no longer verifies.
    pub fn reload_active(&mut self, id: &str, now_unix_ms: i64) -> Result<()> {
        let stored = self.tunnels.get(id).cloned().ok_or(Error::UnknownTunnel)?;
        if stored.openvpn.is_some() {
            return self.start_stored_openvpn(id);
        }
        let config = stored.wireguard.as_ref().ok_or(Error::BadConfig)?;
        let signature = stored.signature.as_ref().ok_or(Error::BadSignature)?;
        verify_config(&self.device_key, config, signature)?;
        let (live, next) = LiveTunnel::open(id, config, now_unix_ms, self.next_index)?;
        self.next_index = next;
        self.live = Some(live);
        id.clone_into(&mut self.policy.active_upstream_id);
        self.policy_changed();
        Ok(())
    }
}

impl Session {
    /// Starts a stored `OpenVPN` profile. `auth-user-pass` with an empty secret fails closed.
    fn start_stored_openvpn(&mut self, id: &str) -> Result<()> {
        let stored = self.tunnels.get(id).cloned().ok_or(Error::UnknownTunnel)?;
        let ovpn_config = stored.openvpn.ok_or(Error::BadConfig)?;
        let mut parsed = crate::openvpn::config::parse_ovpn(&ovpn_config.raw_ovpn)
            .map_err(|_| Error::BadConfig)?;
        if parsed.auth_user_pass
            && (ovpn_config.auth_user.is_empty() || ovpn_config.auth_password.is_empty())
        {
            return Err(Error::BadConfig);
        }
        if !ovpn_config.auth_user.is_empty() && !ovpn_config.auth_password.is_empty() {
            parsed.set_user_pass(ovpn_config.auth_user, ovpn_config.auth_password);
        }
        let openvpn = self.openvpn_runtime_mut();
        openvpn.set_config(parsed);
        openvpn.start_session().map_err(|_| Error::BadConfig)?;
        self.live = None;
        self.tor_active_id = None;
        self.openvpn_active_id = Some(id.to_owned());
        id.clone_into(&mut self.policy.active_upstream_id);
        self.policy_changed();
        Ok(())
    }
}

fn authorize(
    protections: NetworkProtections,
    grant: Option<&Grant>,
    upstream_id: &str,
    now_unix_ms: i64,
) -> Result<()> {
    if !protections.guard_upstreams {
        return Ok(());
    }
    let grant = grant.ok_or(Error::MissingGrant)?;
    let matches = grant
        .scope
        .as_ref()
        .and_then(|scope| scope.kind.as_ref())
        .is_some_and(|kind| match kind {
            grant_scope::Kind::UpstreamChange(change) => change.upstream_id == upstream_id,
            _ => false,
        });
    if !matches {
        return Err(Error::GrantMismatch);
    }
    if now_unix_ms < grant.starts_at_unix_ms || now_unix_ms >= grant.ends_at_unix_ms {
        return Err(Error::GrantWindow);
    }
    Ok(())
}
