//! Browser native-messaging hub for Mac bundle ids.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lockin_proto::browser::v1::{
    BrowserRegistration, BrowserRegistrations, BrowserStatus, BrowserWelcome, CapabilityReport,
    ExtensionToHost, HostToExtension, PageCheckResult, PolicyPush, extension_to_host,
    host_to_extension,
};
use lockin_proto::common::v1::Platform;
use lockin_proto::policy::v1::{EvalContext, Event, HitSource, SelectorHit, event as event_kind};
use prost::Message;
use tokio::sync::mpsc;

const REGISTRATIONS_FILE: &str = "browser-registrations.pb";
const HEARTBEAT_SECONDS: i32 = 15;

/// Maps a parent browser executable to a Mac bundle id.
#[must_use]
pub fn resolve_browser_app_id(exe_path: &str, _cgroup: &str, reported_app_id: &str) -> String {
    let lower = exe_path.to_ascii_lowercase();
    let checks: &[(&str, &str)] = &[
        ("firefox", "org.mozilla.firefox"),
        ("google chrome", "com.google.chrome"),
        ("chrome", "com.google.chrome"),
        ("chromium", "org.chromium.chromium"),
        ("brave", "com.brave.browser"),
        ("microsoft edge", "com.microsoft.edgemac"),
        ("safari", "com.apple.safari"),
    ];
    for (needle, app_id) in checks {
        if lower.contains(needle) {
            return (*app_id).to_owned();
        }
    }
    if !reported_app_id.trim().is_empty() {
        return reported_app_id.trim().to_ascii_lowercase();
    }
    Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(exe_path)
        .to_ascii_lowercase()
}

/// Active browser native-host session registry.
#[derive(Clone, Default)]
pub struct BrowserHub {
    inner: Arc<Mutex<BrowserHubInner>>,
}

#[derive(Default)]
struct BrowserHubInner {
    state_dir: PathBuf,
    registrations: HashMap<String, BrowserRegistration>,
    capabilities: HashMap<String, CapabilityReport>,
    senders: HashMap<String, mpsc::Sender<HostToExtension>>,
    latched_dirty: bool,
}

impl BrowserHub {
    /// Load registrations from the state directory.
    #[must_use]
    pub fn open(state_dir: &Path) -> Self {
        let mut inner = BrowserHubInner {
            state_dir: state_dir.to_path_buf(),
            ..BrowserHubInner::default()
        };
        if let Ok(bytes) = fs::read(state_dir.join(REGISTRATIONS_FILE))
            && let Ok(list) = BrowserRegistrations::decode(bytes.as_slice())
        {
            for reg in list.browsers {
                inner.registrations.insert(reg.app_id.clone(), reg);
            }
        }
        Self {
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    fn state_dir(&self) -> PathBuf {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .state_dir
            .clone()
    }

    /// Remember the native-host push channel.
    pub fn register_sender(&self, app_id: &str, tx: mpsc::Sender<HostToExtension>) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.senders.insert(app_id.to_owned(), tx);
    }

    /// Drop the push channel.
    pub fn unregister_sender(&self, app_id: &str, tx: &mpsc::Sender<HostToExtension>) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard
            .senders
            .get(app_id)
            .is_some_and(|cur| cur.same_channel(tx))
        {
            guard.senders.remove(app_id);
        }
    }

    /// Encoded registrations.
    #[must_use]
    pub fn registrations_bytes(&self, now_unix_ms: i64) -> Vec<u8> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for reg in guard.registrations.values_mut() {
            if now_unix_ms.saturating_sub(reg.last_heartbeat_unix_ms)
                > i64::from(HEARTBEAT_SECONDS) * 2_000
            {
                reg.status = i32::from(BrowserStatus::Stale);
            }
        }
        BrowserRegistrations {
            browsers: guard.registrations.values().cloned().collect(),
        }
        .encode_to_vec()
    }

    /// Encoded capability report.
    #[must_use]
    pub fn capabilities_bytes(&self, app_id: &str) -> Vec<u8> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .capabilities
            .get(app_id)
            .map(Message::encode_to_vec)
            .unwrap_or_default()
    }

    /// Ask the extension to re-report. Best-effort.
    pub fn request_capability(&self, app_id: &str) {
        let tx = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .senders
            .get(app_id)
            .cloned();
        if let Some(tx) = tx {
            let _ = tx.try_send(HostToExtension {
                request_id: String::new(),
                kind: Some(host_to_extension::Kind::LockState(
                    lockin_proto::browser::v1::LockStatePush {
                        locked: true,
                        level_id: String::new(),
                    },
                )),
            });
        }
    }

    /// Night recheck broadcast.
    pub fn broadcast_night_recheck(&self) {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for tx in guard.senders.values() {
            let _ = tx.try_send(HostToExtension {
                request_id: String::new(),
                kind: Some(host_to_extension::Kind::NightRecheck(
                    lockin_proto::browser::v1::NightRecheck {},
                )),
            });
        }
    }

    /// True when a page check changed domain profiles.
    #[must_use]
    pub fn take_latched_dirty(&self) -> bool {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let dirty = guard.latched_dirty;
        guard.latched_dirty = false;
        dirty
    }

    /// Push policy to connected extensions.
    pub async fn broadcast_policy(&self, bundle_bytes: &[u8]) {
        let bundle = lockin_proto::sync::v1::PolicyBundle::decode(bundle_bytes).unwrap_or_default();
        let push = PolicyPush {
            revision: bundle.revision,
            flows: bundle.flows.clone(),
            locked: lockin_ffi::flows::protection_active(bundle.commitment.as_ref()),
            force_safe_search: bundle.web.as_ref().is_some_and(|w| w.force_safe_search),
            youtube_restricted_mode: bundle
                .web
                .as_ref()
                .is_some_and(|w| w.youtube_restricted_mode),
            require_private_browsing: bundle
                .web
                .as_ref()
                .is_some_and(|w| w.require_private_browsing),
            page_actions: lockin_ffi::browser_packs::project_page_actions(
                &bundle,
                crate::ipc::DaemonState::now_unix_ms(),
            ),
            service_hosts: lockin_ffi::alt_frontends::policy_push_service_hosts(
                &self.state_dir(),
                &bundle,
            ),
            web_app_packs: lockin_ffi::browser_packs::project_web_app_packs(&bundle),
        };
        crate::browser::install::write_safari_projection(
            &self.state_dir(),
            bundle_bytes,
            crate::ipc::DaemonState::now_unix_ms(),
        );
        let senders: Vec<mpsc::Sender<HostToExtension>> = {
            let guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.senders.values().cloned().collect()
        };
        for tx in senders {
            let _ = tx
                .send(HostToExtension {
                    request_id: String::new(),
                    kind: Some(host_to_extension::Kind::PolicyPush(push.clone())),
                })
                .await;
        }
    }

    /// Handle one extension message.
    #[must_use]
    pub fn handle_message(
        &self,
        resolved_app_id: &str,
        device_id: &str,
        bundle_bytes: &[u8],
        msg: ExtensionToHost,
        now_unix_ms: i64,
        _night_cover: bool,
    ) -> Option<HostToExtension> {
        let req_id = msg.request_id.clone();
        match msg.kind? {
            extension_to_host::Kind::Hello(hello) => {
                let app_id = if resolved_app_id.is_empty() {
                    hello.app_id
                } else {
                    resolved_app_id.to_owned()
                };
                self.touch(&app_id, &hello.extension_version, now_unix_ms);
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::Welcome(BrowserWelcome {
                        device_id: device_id.to_owned(),
                        heartbeat_seconds: HEARTBEAT_SECONDS,
                    })),
                })
            }
            extension_to_host::Kind::Heartbeat(_) => {
                self.touch(resolved_app_id, "", now_unix_ms);
                None
            }
            extension_to_host::Kind::PolicyPull(_) => {
                let bundle =
                    lockin_proto::sync::v1::PolicyBundle::decode(bundle_bytes).unwrap_or_default();
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::PolicyPush(PolicyPush {
                        revision: bundle.revision,
                        flows: bundle.flows.clone(),
                        locked: lockin_ffi::flows::protection_active(bundle.commitment.as_ref()),
                        force_safe_search: bundle.web.as_ref().is_some_and(|w| w.force_safe_search),
                        youtube_restricted_mode: bundle
                            .web
                            .as_ref()
                            .is_some_and(|w| w.youtube_restricted_mode),
                        require_private_browsing: bundle
                            .web
                            .as_ref()
                            .is_some_and(|w| w.require_private_browsing),
                        page_actions: lockin_ffi::browser_packs::project_page_actions(
                            &bundle,
                            now_unix_ms,
                        ),
                        service_hosts: lockin_ffi::alt_frontends::policy_push_service_hosts(
                            &self.state_dir(),
                            &bundle,
                        ),
                        web_app_packs: lockin_ffi::browser_packs::project_web_app_packs(&bundle),
                    })),
                })
            }
            extension_to_host::Kind::PageCheck(check) => {
                let verdict = evaluate_page(
                    &self.state_dir(),
                    bundle_bytes,
                    device_id,
                    resolved_app_id,
                    &check.url,
                    now_unix_ms,
                );
                Some(HostToExtension {
                    request_id: req_id,
                    kind: Some(host_to_extension::Kind::PageCheckResult(PageCheckResult {
                        verdict: Some(verdict),
                    })),
                })
            }
            extension_to_host::Kind::CapabilityReport(report) => {
                self.touch(resolved_app_id, &report.extension_version, now_unix_ms);
                self.inner
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .capabilities
                    .insert(resolved_app_id.to_owned(), report);
                None
            }
            _ => None,
        }
    }

    fn touch(&self, app_id: &str, version: &str, now: i64) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let reg = guard
            .registrations
            .entry(app_id.to_owned())
            .or_insert_with(|| BrowserRegistration {
                app_id: app_id.to_owned(),
                ..BrowserRegistration::default()
            });
        if !version.is_empty() {
            reg.extension_version = version.to_owned();
        }
        reg.last_heartbeat_unix_ms = now;
        reg.status = i32::from(BrowserStatus::Connected);
        let payload = BrowserRegistrations {
            browsers: guard.registrations.values().cloned().collect(),
        }
        .encode_to_vec();
        let _ = fs::write(guard.state_dir.join(REGISTRATIONS_FILE), payload);
    }
}

fn evaluate_page(
    state_dir: &Path,
    bundle_bytes: &[u8],
    device_id: &str,
    app_id: &str,
    url: &str,
    now: i64,
) -> lockin_proto::policy::v1::Verdict {
    let host = host_from_url(url);
    let ctx = EvalContext {
        now_unix_ms: now,
        trusted_unix_ms: now,
        device_id: device_id.to_owned(),
        platform: i32::from(Platform::Macos),
        ..EvalContext::default()
    };
    let event = Event {
        at_unix_ms: now,
        event_id: format!("mac-page-{now}"),
        policy_revision: 0,
        state_revision: 0,
        kind: Some(event_kind::Kind::Hit(SelectorHit {
            source: i32::from(HitSource::Browser),
            app_id: app_id.to_owned(),
            selectors: vec![lockin_proto::extension::v1::SelectorRef {
                extension_id: "lockin.builtin.web".to_owned(),
                kind: "host".to_owned(),
                key: host,
                ..Default::default()
            }],
            ..SelectorHit::default()
        })),
    };
    lockin_ffi::browser_page_check(
        state_dir.to_string_lossy().into_owned(),
        bundle_bytes.to_vec(),
        ctx.encode_to_vec(),
        event.encode_to_vec(),
    )
    .ok()
    .and_then(|b| lockin_proto::policy::v1::Verdict::decode(b.as_slice()).ok())
    .unwrap_or_default()
}

/// Parse a URL host: strip `userinfo@`, `:port`, `?`, `#`, lowercase, trim trailing `.`.
#[must_use]
pub fn host_from_url(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let rest = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let rest = rest.rsplit('@').next().unwrap_or(rest);
    let host = if let Some(stripped) = rest.strip_prefix('[') {
        stripped.split(']').next().unwrap_or(stripped)
    } else {
        rest.split(':').next().unwrap_or(rest)
    };
    host.trim().trim_end_matches('.').to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_url_hosts_without_userinfo_or_port() {
        assert_eq!(
            host_from_url("https://user:pass@Example.COM:443/path?q=1#frag"),
            "example.com"
        );
        assert_eq!(host_from_url("http://evil.example./"), "evil.example");
        assert_eq!(host_from_url("https://[2001:db8::1]:443/"), "2001:db8::1");
    }

    #[test]
    fn resolves_mac_browser_bundle_ids() {
        assert_eq!(
            resolve_browser_app_id(
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                "",
                ""
            ),
            "com.google.chrome"
        );
        assert_eq!(
            resolve_browser_app_id("/Applications/Firefox.app/Contents/MacOS/firefox", "", ""),
            "org.mozilla.firefox"
        );
        assert_eq!(
            resolve_browser_app_id("/Applications/Safari.app/Contents/MacOS/Safari", "", ""),
            "com.apple.safari"
        );
    }
}
