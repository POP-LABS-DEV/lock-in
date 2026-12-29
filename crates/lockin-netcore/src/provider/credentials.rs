//! Credential, token, and cryptographic key rotation manager for VPN providers.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use boringtun::x25519::{PublicKey, StaticSecret};
use lockin_proto::network::v1::{ProviderCredentials, VpnProvider};
use ring::rand::{SecureRandom, SystemRandom};

use super::ProviderError;

/// Default `WireGuard` key age before rotation is recommended (30 days).
pub const DEFAULT_MAX_KEY_AGE_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// Default window before expiration to request credential renewal (24 hours).
pub const DEFAULT_RENEWAL_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// Details of a newly rotated X25519 cryptographic key pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RotatedKeyPair {
    /// 32-byte raw X25519 private key.
    pub private_key: [u8; 32],
    /// Standard Base64 encoded private key string.
    pub private_key_base64: String,
    /// 32-byte raw X25519 public key.
    pub public_key: [u8; 32],
    /// Standard Base64 encoded public key string suitable for provider API registration.
    pub public_key_base64: String,
    /// Unix timestamp in milliseconds when rotation was performed.
    pub rotated_at_unix_ms: i64,
}

/// Generates a fresh RFC 7748 compliant X25519 key pair with secure entropy and clamping.
///
/// # Errors
/// Returns [`ProviderError::CryptoError`] if secure random generation fails.
pub fn generate_x25519_keypair(now_ms: i64) -> Result<RotatedKeyPair, ProviderError> {
    let rng = SystemRandom::new();
    let mut secret = [0u8; 32];
    rng.fill(&mut secret)
        .map_err(|_| ProviderError::CryptoError("entropy generation failed".to_string()))?;

    // RFC 7748 clamping
    secret[0] &= 0xf8;
    secret[31] &= 0x7f;
    secret[31] |= 0x40;

    let static_secret = StaticSecret::from(secret);
    let pubkey = PublicKey::from(&static_secret);
    let pubkey_bytes = pubkey.to_bytes();

    let private_key_base64 = BASE64.encode(secret);
    let public_key_base64 = BASE64.encode(pubkey_bytes);

    Ok(RotatedKeyPair {
        private_key: secret,
        private_key_base64,
        public_key: pubkey_bytes,
        public_key_base64,
        rotated_at_unix_ms: now_ms,
    })
}

/// Health and lifecycle status of a credential.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialHealthStatus {
    /// Credential is valid and healthy.
    Healthy,
    /// Credential is within the renewal window before expiration.
    ExpiringSoon {
        /// Milliseconds until expiration.
        remaining_ms: i64,
    },
    /// Credential has passed its expiration time.
    Expired {
        /// Milliseconds since it expired.
        expired_by_ms: i64,
    },
    /// `WireGuard` private key has exceeded the maximum age policy.
    KeyRotationDue {
        /// Milliseconds since key was last rotated.
        age_ms: i64,
    },
}

/// Evaluation report for a provider's credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialHealthReport {
    /// VPN provider.
    pub provider: VpnProvider,
    /// Current health status.
    pub status: CredentialHealthStatus,
    /// Expiration timestamp in unix milliseconds, if set.
    pub expires_at_unix_ms: i64,
    /// Last rotation timestamp in unix milliseconds, if set.
    pub rotated_at_unix_ms: i64,
}

/// Helper extension methods for [`ProviderCredentials`].
pub trait ProviderCredentialsExt {
    /// Returns true if credentials have expired relative to `now_ms`.
    fn is_expired(&self, now_ms: i64) -> bool;

    /// Returns true if credentials are within the renewal window.
    fn needs_renewal(&self, now_ms: i64, renewal_window_ms: i64) -> bool;

    /// Returns true if `WireGuard` key rotation is due.
    fn needs_key_rotation(&self, now_ms: i64, max_key_age_ms: i64) -> bool;

    /// Rotates the `WireGuard` private key, stamping `rotated_at_unix_ms` and updating `private_key`.
    ///
    /// Returns the generated [`RotatedKeyPair`] containing public keys for provider registration.
    ///
    /// # Errors
    /// Returns [`ProviderError::CryptoError`] if key generation fails.
    fn rotate_wireguard_key(&mut self, now_ms: i64) -> Result<RotatedKeyPair, ProviderError>;

    /// Updates `OpenVPN` credentials and expiration.
    fn update_openvpn_credentials(
        &mut self,
        username: impl Into<String>,
        password: impl Into<String>,
        certificate: Option<Vec<u8>>,
        expires_at_unix_ms: i64,
    );

    /// Updates API authentication token and expiration.
    fn update_auth_token(&mut self, token: impl Into<String>, expires_at_unix_ms: i64);

    /// Evaluates health status.
    fn evaluate_health(
        &self,
        now_ms: i64,
        renewal_window_ms: i64,
        max_key_age_ms: i64,
    ) -> CredentialHealthStatus;
}

impl ProviderCredentialsExt for ProviderCredentials {
    fn is_expired(&self, now_ms: i64) -> bool {
        self.expires_at_unix_ms > 0 && now_ms >= self.expires_at_unix_ms
    }

    fn needs_renewal(&self, now_ms: i64, renewal_window_ms: i64) -> bool {
        if self.expires_at_unix_ms <= 0 {
            return false;
        }
        now_ms + renewal_window_ms >= self.expires_at_unix_ms
    }

    fn needs_key_rotation(&self, now_ms: i64, max_key_age_ms: i64) -> bool {
        if self.private_key.is_empty() {
            return true;
        }
        if self.rotated_at_unix_ms <= 0 {
            return true;
        }
        now_ms >= self.rotated_at_unix_ms + max_key_age_ms
    }

    fn rotate_wireguard_key(&mut self, now_ms: i64) -> Result<RotatedKeyPair, ProviderError> {
        let pair = generate_x25519_keypair(now_ms)?;
        self.private_key = pair.private_key.to_vec();
        self.rotated_at_unix_ms = now_ms;
        Ok(pair)
    }

    fn update_openvpn_credentials(
        &mut self,
        username: impl Into<String>,
        password: impl Into<String>,
        certificate: Option<Vec<u8>>,
        expires_at_unix_ms: i64,
    ) {
        self.username = username.into();
        self.password = password.into();
        if let Some(cert) = certificate {
            self.certificate = cert;
        }
        self.expires_at_unix_ms = expires_at_unix_ms;
    }

    fn update_auth_token(&mut self, token: impl Into<String>, expires_at_unix_ms: i64) {
        self.auth_token = token.into();
        self.expires_at_unix_ms = expires_at_unix_ms;
    }

    fn evaluate_health(
        &self,
        now_ms: i64,
        renewal_window_ms: i64,
        max_key_age_ms: i64,
    ) -> CredentialHealthStatus {
        if self.is_expired(now_ms) {
            return CredentialHealthStatus::Expired {
                expired_by_ms: now_ms.saturating_sub(self.expires_at_unix_ms),
            };
        }

        if self.needs_renewal(now_ms, renewal_window_ms) {
            return CredentialHealthStatus::ExpiringSoon {
                remaining_ms: self.expires_at_unix_ms.saturating_sub(now_ms),
            };
        }

        if self.needs_key_rotation(now_ms, max_key_age_ms) {
            let age_ms = if self.rotated_at_unix_ms > 0 {
                now_ms.saturating_sub(self.rotated_at_unix_ms)
            } else {
                i64::MAX
            };
            return CredentialHealthStatus::KeyRotationDue { age_ms };
        }

        CredentialHealthStatus::Healthy
    }
}

/// Centralized manager for commercial VPN credentials, expiration tracking, and key rotations.
#[derive(Debug, Default, Clone)]
pub struct CredentialManager {
    credentials: HashMap<i32, ProviderCredentials>,
    renewal_window_ms: i64,
    max_key_age_ms: i64,
}

impl CredentialManager {
    /// Creates a new credential manager with default intervals.
    #[must_use]
    pub fn new() -> Self {
        Self {
            credentials: HashMap::new(),
            renewal_window_ms: DEFAULT_RENEWAL_WINDOW_MS,
            max_key_age_ms: DEFAULT_MAX_KEY_AGE_MS,
        }
    }

    /// Creates a new credential manager with custom policy intervals.
    #[must_use]
    pub fn with_policy(renewal_window_ms: i64, max_key_age_ms: i64) -> Self {
        Self {
            credentials: HashMap::new(),
            renewal_window_ms,
            max_key_age_ms,
        }
    }

    /// Stores or updates credentials for a provider.
    pub fn set_credentials(&mut self, creds: ProviderCredentials) {
        self.credentials.insert(creds.provider, creds);
    }

    /// Gets credentials for a provider.
    #[must_use]
    pub fn get_credentials(&self, provider: VpnProvider) -> Option<&ProviderCredentials> {
        self.credentials.get(&i32::from(provider))
    }

    /// Gets mutable credentials for a provider.
    pub fn get_credentials_mut(
        &mut self,
        provider: VpnProvider,
    ) -> Option<&mut ProviderCredentials> {
        self.credentials.get_mut(&i32::from(provider))
    }

    /// Rotates the `WireGuard` key for the specified provider.
    ///
    /// # Errors
    /// Returns [`ProviderError::MissingField`] if provider credentials are not found,
    /// or [`ProviderError::CryptoError`] if key generation fails.
    pub fn rotate_wireguard_key(
        &mut self,
        provider: VpnProvider,
        now_ms: i64,
    ) -> Result<RotatedKeyPair, ProviderError> {
        let creds = self
            .get_credentials_mut(provider)
            .ok_or(ProviderError::MissingField(
                "provider credentials not found",
            ))?;

        creds.rotate_wireguard_key(now_ms)
    }

    /// Audits all registered provider credentials and returns their health statuses.
    #[must_use]
    pub fn audit_all(&self, now_ms: i64) -> Vec<CredentialHealthReport> {
        let mut reports = Vec::with_capacity(self.credentials.len());
        for creds in self.credentials.values() {
            let provider = match VpnProvider::try_from(creds.provider) {
                Ok(p) => p,
                Err(_) => VpnProvider::Unspecified,
            };
            let status = creds.evaluate_health(now_ms, self.renewal_window_ms, self.max_key_age_ms);
            reports.push(CredentialHealthReport {
                provider,
                status,
                expires_at_unix_ms: creds.expires_at_unix_ms,
                rotated_at_unix_ms: creds.rotated_at_unix_ms,
            });
        }
        reports
    }
}
