//! Persistent `domain-profiles.pb` store for extension-detected alternative frontends.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use lockin_proto::detect::v1::{ClassificationState, DomainProfile, DomainProfileFile};
use lockin_runtime::alt_frontends::normalize_public_dns_host;
use lockin_runtime::services::ServiceCatalog;
use prost::Message;

use crate::{CoreError, decode_error};

const PROFILES_FILE: &str = "domain-profiles.pb";
const MAX_CACHED_DIRS: usize = 16;

type CacheStamp = (Option<SystemTime>, u64);

fn cache() -> &'static Mutex<HashMap<PathBuf, (CacheStamp, DomainProfileFile)>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (CacheStamp, DomainProfileFile)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Records an extension-detected alternative frontend host for `service_id` into
/// `<files_dir>/domain-profiles.pb`.
///
/// Returns `true` if a new host mapping was added or changed. Invalid hosts, `SKIP` hosts,
/// localhost/IPs, unknown service IDs, and canonical hosts of `service_id` return `Ok(false)`.
///
/// # Errors
/// Returns [`CoreError::Store`] or [`CoreError::Decode`] if `domain-profiles.pb` cannot be read or written.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
pub fn record_frontend_detection(
    files_dir: String,
    host: String,
    service_id: String,
    frontend: String,
    now_unix_ms: i64,
) -> Result<bool, CoreError> {
    let Some(normalized) = normalize_public_dns_host(&host) else {
        return Ok(false);
    };
    if crate::lists::skipped(&normalized) {
        return Ok(false);
    }
    let catalog = ServiceCatalog::global();
    let Some(service) = catalog.find_by_id(&service_id) else {
        return Ok(false);
    };
    if catalog
        .find_by_web_or_media_host(&normalized)
        .is_some_and(|existing| existing.id == service.id)
    {
        return Ok(false);
    }

    let dir = Path::new(&files_dir);
    let mut file = read_profiles(dir)?;
    let canonical_service_id = service.id.clone();
    let frontend_clean = frontend.trim().to_ascii_lowercase();

    if let Some(existing) = file
        .profiles
        .iter_mut()
        .find(|p| p.host.eq_ignore_ascii_case(&normalized))
    {
        if existing.service_id == canonical_service_id
            && existing.detected_frontend == frontend_clean
        {
            return Ok(false);
        }
        existing.service_id = canonical_service_id;
        existing.detected_frontend = frontend_clean;
        existing.state = i32::from(ClassificationState::Settled);
        existing.updated_at_unix_ms = now_unix_ms;
    } else {
        file.profiles.push(DomainProfile {
            host: normalized,
            service_id: canonical_service_id,
            detected_frontend: frontend_clean,
            state: i32::from(ClassificationState::Settled),
            updated_at_unix_ms: now_unix_ms,
            ..DomainProfile::default()
        });
    }

    write_profiles(dir, &file)?;
    Ok(true)
}

/// Returns the latched `service_id` for `host` (exact or subdomain match), if any.
#[must_use]
pub(crate) fn latched_service_for_host(dir: &Path, host: &str) -> Option<String> {
    let normalized = normalize_public_dns_host(host)?;
    let file = cached_profiles(dir);
    file.profiles
        .iter()
        .find(|p| {
            !p.service_id.is_empty()
                && !p.host.is_empty()
                && (normalized == p.host || normalized.ends_with(&format!(".{}", p.host)))
        })
        .map(|p| p.service_id.clone())
}

/// Returns all latched hostnames for `service_id`.
#[must_use]
pub(crate) fn latched_hosts_for_service(dir: &Path, service_id: &str) -> Vec<String> {
    let file = cached_profiles(dir);
    file.profiles
        .iter()
        .filter(|p| p.service_id.eq_ignore_ascii_case(service_id) && !p.host.is_empty())
        .map(|p| p.host.clone())
        .collect()
}

fn cached_profiles(dir: &Path) -> DomainProfileFile {
    let path = dir.join(PROFILES_FILE);
    let Ok(meta) = std::fs::metadata(&path) else {
        return DomainProfileFile::default();
    };
    let stamp: CacheStamp = (meta.modified().ok(), meta.len());
    {
        let guard = cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((cached_stamp, cached_file)) = guard.get(dir)
            && *cached_stamp == stamp
        {
            return cached_file.clone();
        }
    }
    let loaded = read_profiles(dir).unwrap_or_default();
    let mut guard = cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if guard.len() >= MAX_CACHED_DIRS {
        guard.clear();
    }
    guard.insert(dir.to_path_buf(), (stamp, loaded.clone()));
    loaded
}

pub(crate) fn read_profiles(dir: &Path) -> Result<DomainProfileFile, CoreError> {
    match std::fs::read(dir.join(PROFILES_FILE)) {
        Ok(bytes) => DomainProfileFile::decode(bytes.as_slice())
            .map_err(|error| decode_error("DomainProfileFile", &error)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(DomainProfileFile::default()),
        Err(err) => Err(CoreError::Store {
            reason: err.to_string(),
        }),
    }
}

fn write_profiles(dir: &Path, file: &DomainProfileFile) -> Result<(), CoreError> {
    std::fs::create_dir_all(dir).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    let path = dir.join(PROFILES_FILE);
    let tmp = dir.join(format!("{PROFILES_FILE}.tmp"));
    std::fs::write(&tmp, file.encode_to_vec()).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    std::fs::rename(&tmp, &path).map_err(|err| CoreError::Store {
        reason: err.to_string(),
    })?;
    cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "lockin-domain-profiles-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn latches_valid_alt_host_and_rejects_invalid_and_canonical_hosts() {
        let dir = temp_dir("latch");
        let dir_str = dir.to_string_lossy().into_owned();

        assert!(
            record_frontend_detection(
                dir_str.clone(),
                "custom-inv.example.org".to_owned(),
                "youtube".to_owned(),
                "invidious".to_owned(),
                1000,
            )
            .expect("latch")
        );
        // Repeating same latch is a no-op.
        assert!(
            !record_frontend_detection(
                dir_str.clone(),
                "custom-inv.example.org".to_owned(),
                "youtube".to_owned(),
                "invidious".to_owned(),
                2000,
            )
            .expect("idempotent")
        );
        // Subdomain resolves to same latched service.
        assert_eq!(
            latched_service_for_host(&dir, "sub.custom-inv.example.org").as_deref(),
            Some("youtube")
        );
        assert_eq!(
            latched_hosts_for_service(&dir, "youtube"),
            vec!["custom-inv.example.org".to_owned()]
        );

        // Reject canonical, localhost, IP, SKIP, and unknown service.
        assert!(
            !record_frontend_detection(
                dir_str.clone(),
                "youtube.com".to_owned(),
                "youtube".to_owned(),
                "invidious".to_owned(),
                3000,
            )
            .expect("canonical ignored")
        );
        assert!(
            !record_frontend_detection(
                dir_str.clone(),
                "127.0.0.1".to_owned(),
                "youtube".to_owned(),
                "invidious".to_owned(),
                3000,
            )
            .expect("ip ignored")
        );
        assert!(
            !record_frontend_detection(
                dir_str.clone(),
                "github.com".to_owned(),
                "youtube".to_owned(),
                "invidious".to_owned(),
                3000,
            )
            .expect("skip ignored")
        );
        assert!(
            !record_frontend_detection(
                dir_str,
                "other.example.org".to_owned(),
                "not-a-service".to_owned(),
                "invidious".to_owned(),
                3000,
            )
            .expect("unknown service ignored")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
