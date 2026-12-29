//! Blind relay. It checks signatures and counters and stores ciphertext.

mod catalog;
mod codes;
mod device;
mod emergency;
mod guard;
mod health;
mod mail;
mod pairing;
mod proofs;
mod share;
mod store;
mod sync;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use lockin_crypto::{RelayKey, hex_decode_32, write_secret};
use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{Request, Status, transport::Server};
use tonic_web::GrpcWebLayer;

use store::Store;

const EXTENSIONS: &str = include_str!("../../../catalog/extension-capabilities.json");

type FaviconEntry = (i64, Vec<u8>, String);
type FaviconCache = Mutex<HashMap<String, FaviconEntry>>;

pub struct App {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    clock: Arc<dyn Clock>,
    signer: RelayKey,
    attest: Box<dyn ReportSource>,
    admin: Option<[u8; 32]>,
    tls_spki: Vec<u8>,
    limits: Limits,
    hits: Mutex<HashMap<String, (i64, u32)>>,
    /// Per-account live change notification channels for `SyncService.WatchAccount`.
    watchers: Mutex<
        HashMap<
            String,
            tokio::sync::broadcast::Sender<lockin_proto::relay::v1::WatchAccountResponse>,
        >,
    >,
    /// Bounded cache for proxied safe website favicons: `host -> (fetched_ms, bytes, content_type)`.
    favicons: FaviconCache,
    /// Caps concurrent outbound favicon fetches.
    favicon_sem: tokio::sync::Semaphore,
    /// Per-device `WatchAccount` cancellation. `remove_device` flips the flag.
    cancels: Mutex<HashMap<String, tokio::sync::watch::Sender<bool>>>,
    /// Last wall-clock timestamp when `purge_expired` ran.
    last_purge_ms: AtomicI64,
    /// Dev only. When set, the device whose ed25519 public key (hex) is in this
    /// file gets the reusable invite code `000000`.
    test_buddy_pin: Option<std::path::PathBuf>,
}

pub struct Limits {
    pub per_10s: u32,
    pub envelope: usize,
    pub self_blob: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_10s: 100,
            envelope: 256 * 1024,
            self_blob: 4 * 1024 * 1024,
        }
    }
}

impl Limits {
    #[must_use]
    pub fn unlimited() -> Self {
        Self {
            per_10s: 0,
            envelope: 4 * 1024 * 1024,
            self_blob: 4 * 1024 * 1024,
        }
    }
}

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> i64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| {
                i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
            })
    }
}

pub trait ReportSource: Send + Sync {
    fn report(&self, report_data: &[u8; 64]) -> Vec<u8>;
}

pub struct Off;

impl ReportSource for Off {
    fn report(&self, _report_data: &[u8; 64]) -> Vec<u8> {
        Vec::new()
    }
}

pub struct FakeReport {
    pub measurement: [u8; 48],
}

/// Bytes from disk. They are not bound to the caller's nonce, so a client that
/// checks `report_data` still fails closed unless the file is a matching fake report.
pub struct FileReport {
    pub bytes: Vec<u8>,
}

macro_rules! relay_router {
    ($app:expr) => {{
        use lockin_proto::relay::v1::catalog_service_server::CatalogServiceServer;
        use lockin_proto::relay::v1::device_service_server::DeviceServiceServer;
        use lockin_proto::relay::v1::emergency_service_server::EmergencyServiceServer;
        use lockin_proto::relay::v1::pairing_service_server::PairingServiceServer;
        use lockin_proto::relay::v1::relay_service_server::RelayServiceServer;
        use lockin_proto::relay::v1::share_service_server::ShareServiceServer;
        use lockin_proto::relay::v1::sync_service_server::SyncServiceServer;
        const MAX: usize = 8 * 1024 * 1024;
        Server::builder()
            .accept_http1(true)
            .layer(GrpcWebLayer::new())
            .add_service(RelayServiceServer::new($app.clone()).max_decoding_message_size(MAX))
            .add_service(DeviceServiceServer::new($app.clone()).max_decoding_message_size(MAX))
            .add_service(PairingServiceServer::new($app.clone()).max_decoding_message_size(MAX))
            .add_service(SyncServiceServer::new($app.clone()).max_decoding_message_size(MAX))
            .add_service(ShareServiceServer::new($app.clone()).max_decoding_message_size(MAX))
            .add_service(EmergencyServiceServer::new($app.clone()).max_decoding_message_size(MAX))
            .add_service(CatalogServiceServer::new($app).max_decoding_message_size(MAX))
    }};
}

impl ReportSource for FileReport {
    fn report(&self, _report_data: &[u8; 64]) -> Vec<u8> {
        self.bytes.clone()
    }
}

impl ReportSource for FakeReport {
    fn report(&self, report_data: &[u8; 64]) -> Vec<u8> {
        lockin_crypto::fake_report(&self.measurement, report_data)
    }
}

pub struct Open {
    pub dir: std::path::PathBuf,
    pub clock: Arc<dyn Clock>,
    pub attest: Box<dyn ReportSource>,
    pub admin: Option<[u8; 32]>,
    pub limits: Limits,
    /// Opt-in dev fixture. Never enable on a real deployment.
    pub test_buddy: bool,
}

impl App {
    /// # Errors
    ///
    /// Returns a string when the state directory cannot be created.
    pub fn open(open: Open) -> Result<Self, String> {
        fs_create(&open.dir)?;
        let signer = load_signer(&open.dir)?;
        let field_key = load_field_key(&open.dir)?;
        let tls_spki = load_spki(&open.dir, &signer)?;
        let store = Store::open(&open.dir.join("relay.sqlite"), field_key)
            .map_err(|err| err.to_string())?;
        if store.catalog("extensions").is_err() {
            store
                .put_catalog("extensions", EXTENSIONS.as_bytes(), &[])
                .map_err(|err| err.to_string())?;
        }
        if let Ok(body) = std::fs::read(open.dir.join("apps.bin")) {
            let signature = std::fs::read(open.dir.join("apps.sig")).unwrap_or_default();
            store
                .put_catalog("apps", &body, &signature)
                .map_err(|err| err.to_string())?;
        }
        Ok(Self {
            inner: Arc::new(Inner {
                store,
                clock: open.clock,
                signer,
                attest: open.attest,
                admin: open.admin,
                tls_spki,
                limits: open.limits,
                hits: Mutex::new(HashMap::new()),
                watchers: Mutex::new(HashMap::new()),
                favicons: Mutex::new(HashMap::new()),
                favicon_sem: tokio::sync::Semaphore::new(4),
                cancels: Mutex::new(HashMap::new()),
                last_purge_ms: AtomicI64::new(0),
                test_buddy_pin: open
                    .test_buddy
                    .then(|| open.dir.join("test-buddy").join("ed25519.pub")),
            }),
        })
    }

    #[must_use]
    pub fn signing_public(&self) -> [u8; 32] {
        self.inner.signer.public_key()
    }

    /// # Errors
    ///
    /// Returns the bind error.
    pub async fn spawn(self) -> Result<SocketAddr, std::io::Error> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = self.serve_listener(listener).await;
        });
        Ok(addr)
    }

    /// # Errors
    ///
    /// Returns the server error.
    pub async fn listen(self, addr: SocketAddr) -> Result<(), tonic::transport::Error> {
        relay_router!(self)
            .serve_with_shutdown(addr, async {
                let _ = tokio::signal::ctrl_c().await;
            })
            .await
    }

    async fn serve_listener(self, listener: TcpListener) -> Result<(), tonic::transport::Error> {
        relay_router!(self)
            .serve_with_incoming(TcpListenerStream::new(listener))
            .await
    }
}

impl Clone for App {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

fn fs_create(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|err| err.to_string())
}

fn load_signer(dir: &Path) -> Result<RelayKey, String> {
    let path = dir.join("relay.ed25519");
    let key = if path.exists() {
        RelayKey::load(&path).map_err(|err| err.to_string())?
    } else {
        let key = RelayKey::generate();
        key.store(&path).map_err(|err| err.to_string())?;
        key
    };
    let pub_path = dir.join("relay.ed25519.pub");
    let _ = std::fs::write(&pub_path, lockin_crypto::hex_encode(&key.public_key()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&pub_path, std::fs::Permissions::from_mode(0o640));
    }
    Ok(key)
}

fn load_field_key(dir: &Path) -> Result<[u8; 32], String> {
    if let Ok(creds) = std::env::var("CREDENTIALS_DIRECTORY") {
        let path = Path::new(&creds).join("db.key");
        if let Ok(key) = std::fs::read(&path) {
            return key.try_into().map_err(|_| "db key".to_owned());
        }
    }
    let path = dir.join("db.key");
    if let Ok(key) = std::fs::read(&path) {
        return key.try_into().map_err(|_| "db key".to_owned());
    }
    let key = lockin_crypto::random_bytes::<32>();
    write_secret(&path, &key).map_err(|err| err.to_string())?;
    Ok(key)
}

fn load_spki(dir: &Path, signer: &RelayKey) -> Result<Vec<u8>, String> {
    let path = dir.join("tls.spki");
    if let Ok(bytes) = std::fs::read(&path) {
        return Ok(bytes);
    }
    let bytes = signer.public_key().to_vec();
    write_secret(&path, &bytes).map_err(|err| err.to_string())?;
    Ok(bytes)
}

impl App {
    fn now(&self) -> i64 {
        self.inner.clock.now_ms()
    }

    pub(crate) fn subscribe_account(
        &self,
        account_id: &str,
    ) -> tokio::sync::broadcast::Receiver<lockin_proto::relay::v1::WatchAccountResponse> {
        let mut watchers = self
            .inner
            .watchers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        watchers.retain(|_, tx| tx.receiver_count() > 0);
        let tx = watchers
            .entry(account_id.to_owned())
            .or_insert_with(|| tokio::sync::broadcast::channel(64).0);
        tx.subscribe()
    }

    pub(crate) fn watch_cancel(&self, device_id: &str) -> tokio::sync::watch::Receiver<bool> {
        let mut cancels = self
            .inner
            .cancels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cancels.retain(|_, tx| tx.receiver_count() > 0);
        cancels
            .entry(device_id.to_owned())
            .or_insert_with(|| tokio::sync::watch::channel(false).0)
            .subscribe()
    }

    pub(crate) fn revoke_watch(&self, device_id: &str) {
        let mut cancels = self
            .inner
            .cancels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(tx) = cancels.remove(device_id) {
            let _ = tx.send(true);
        }
    }

    pub(crate) fn publish_change(
        &self,
        account_id: &str,
        kind: lockin_proto::relay::v1::AccountChangeKind,
        namespace: &str,
        version: i64,
        from_device_id: &str,
    ) {
        let tx = {
            let watchers = self
                .inner
                .watchers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            watchers.get(account_id).cloned()
        };
        if let Some(tx) = tx {
            let _ = tx.send(lockin_proto::relay::v1::WatchAccountResponse {
                kind: i32::from(kind),
                namespace: namespace.to_owned(),
                version,
                from_device_id: from_device_id.to_owned(),
                at_unix_ms: self.now(),
            });
            if tx.receiver_count() == 0 {
                let mut watchers = self
                    .inner
                    .watchers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if watchers
                    .get(account_id)
                    .is_some_and(|live| live.receiver_count() == 0)
                {
                    watchers.remove(account_id);
                }
            }
        }
    }

    fn admit<T>(&self, request: &Request<T>) -> Result<(), Status> {
        let now = self.now();
        let last = self.inner.last_purge_ms.load(Ordering::Relaxed);
        if now.saturating_sub(last) >= 30_000
            && self
                .inner
                .last_purge_ms
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            self.inner.store.purge_expired(now);
        }
        let limit = self.inner.limits.per_10s;
        if limit == 0 {
            return Ok(());
        }
        let key = client_ip(request);
        let mut hits = self
            .inner
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        hits.retain(|_, (start, _)| now.saturating_sub(*start) <= 10_000);
        let entry = hits.entry(key).or_insert((now, 0));
        if now.saturating_sub(entry.0) > 10_000 {
            *entry = (now, 1);
            return Ok(());
        }
        entry.1 = entry.1.saturating_add(1);
        if entry.1 > limit {
            Err(Status::resource_exhausted("rate"))
        } else {
            Ok(())
        }
    }

    pub(crate) fn admit_favicon<T>(&self, request: &Request<T>) -> Result<(), Status> {
        if self.inner.limits.per_10s == 0 {
            return Ok(());
        }
        let key = format!("favicon:{}", client_ip(request));
        let now = self.now();
        let mut hits = self
            .inner
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        hits.retain(|_, (start, _)| now.saturating_sub(*start) <= 10_000);
        let entry = hits.entry(key).or_insert((now, 0));
        if now.saturating_sub(entry.0) > 10_000 {
            *entry = (now, 1);
            return Ok(());
        }
        entry.1 = entry.1.saturating_add(1);
        if entry.1 > 20 {
            Err(Status::resource_exhausted("rate"))
        } else {
            Ok(())
        }
    }

    fn caller<T>(&self, request: &Request<T>) -> Result<store::DeviceRow, Status> {
        self.admit(request)?;
        let header = request
            .metadata()
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or_else(|| Status::unauthenticated("session"))?;
        self.inner
            .store
            .session(header, self.now())
            .map_err(|_| Status::unauthenticated("session"))
    }
}

#[allow(clippy::needless_pass_by_value)]
pub(crate) fn status_of(err: store::StoreError) -> Status {
    match err {
        store::StoreError::Missing => Status::not_found("missing"),
        store::StoreError::Conflict => Status::aborted("conflict"),
        store::StoreError::Locked => Status::failed_precondition("locked"),
        store::StoreError::Denied => Status::permission_denied("denied"),
        store::StoreError::Db(_) => Status::internal("store"),
    }
}

pub(crate) fn key32(bytes: &[u8]) -> Result<[u8; 32], Status> {
    bytes
        .try_into()
        .map_err(|_| Status::invalid_argument("key"))
}

pub(crate) fn client_ip<T>(request: &Request<T>) -> String {
    let remote = request.remote_addr();
    if remote.is_some_and(|addr| trusted_proxy(addr.ip())) {
        if let Some(ip) = header_ip(request, "cf-connecting-ip") {
            return ip.to_canonical().to_string();
        }
        if let Some(value) = request
            .metadata()
            .get("x-forwarded-for")
            .and_then(|raw| raw.to_str().ok())
        {
            for part in value.rsplit(',') {
                if let Ok(ip) = part.trim().parse::<IpAddr>() {
                    let canon = ip.to_canonical();
                    if !trusted_proxy(canon) {
                        return canon.to_string();
                    }
                }
            }
            if let Some(last) = value
                .rsplit(',')
                .find_map(|part| part.trim().parse::<IpAddr>().ok())
            {
                return last.to_canonical().to_string();
            }
        }
    }
    remote.map_or_else(
        || "local".to_owned(),
        |addr| addr.ip().to_canonical().to_string(),
    )
}

fn header_ip<T>(request: &Request<T>, name: &str) -> Option<IpAddr> {
    request
        .metadata()
        .get(name)
        .and_then(|raw| raw.to_str().ok())
        .and_then(|text| text.trim().parse().ok())
}

fn trusted_proxy(ip: IpAddr) -> bool {
    let canon = ip.to_canonical();
    if canon.is_loopback() {
        return true;
    }
    std::env::var("LOCKIN_TRUSTED_PROXIES").is_ok_and(|text| {
        text.split(',')
            .filter_map(|part| part.trim().parse::<IpAddr>().ok())
            .any(|proxy| proxy.to_canonical() == canon)
    })
}

#[must_use]
pub fn admin_from_env() -> Option<[u8; 32]> {
    std::env::var("LOCKIN_ADMIN_PUBKEY")
        .ok()
        .and_then(|text| hex_decode_32(&text).ok())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn the_relay_manifest_does_not_enable_full_crypto() {
        let text = include_str!("../../Cargo.toml");
        let normal = text.split("[dev-dependencies]").next().unwrap_or(text);
        assert!(!normal.contains("\"full\""));
    }

    #[test]
    fn relay_sources_do_not_open_user_plaintext() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/relay");
        let banned = [
            concat!("open", "_sealed"),
            concat!("split", "_secret"),
            concat!("combine", "_secret"),
            concat!("lockin_proto::", "policy"),
            concat!("lockin_proto::", "buddy"),
            concat!("lockin_proto::", "sync"),
            concat!("lockin_proto::", "activity"),
            concat!("lockin_proto::", "commitment"),
        ];
        for entry in std::fs::read_dir(&root).expect("relay dir") {
            let path = entry.expect("entry").path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("read");
            for word in banned {
                assert!(!text.contains(word), "{} names {word}", path.display());
            }
        }
    }
}
