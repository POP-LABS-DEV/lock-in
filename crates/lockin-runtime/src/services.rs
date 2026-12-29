//! Unified cross-platform service target catalog (`catalog/services.json`).
//!
//! Resolves a service name or alias (e.g. "youtube", "instagram", "discord", "steam") into its
//! combined Android packages, Linux desktop IDs, Mac bundle IDs, iOS bundle IDs, and web host
//! selectors so a rule authored on any platform enforces everywhere with zero drift.

use std::sync::OnceLock;

use lockin_proto::extension::v1::SelectorRef;
use serde::Deserialize;

const SERVICES_JSON: &str = include_str!("../../../catalog/services.json");
static BUNDLED_CATALOG: OnceLock<ServiceCatalog> = OnceLock::new();

#[derive(Debug, Clone, Deserialize)]
pub struct ServiceCatalog {
    pub revision: String,
    pub services: Vec<ServiceEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ServiceEntry {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub category: String,
    #[serde(default)]
    pub android_packages: Vec<String>,
    #[serde(default)]
    pub linux_apps: Vec<String>,
    #[serde(default)]
    pub macos_apps: Vec<String>,
    #[serde(default)]
    pub ios_bundle_ids: Vec<String>,
    #[serde(default)]
    pub web_hosts: Vec<String>,
    #[serde(default)]
    pub media_hosts: Vec<String>,
    #[serde(default)]
    pub libredirect_keys: Vec<String>,
    #[serde(default)]
    pub farside_types: Vec<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
}

impl ServiceCatalog {
    /// Returns the process-wide cached copy of the embedded `catalog/services.json`.
    #[must_use]
    pub fn global() -> &'static Self {
        BUNDLED_CATALOG.get_or_init(Self::bundled)
    }

    /// Parses the embedded canonical `catalog/services.json`.
    ///
    /// # Panics
    /// Panics only if the compiled-in `catalog/services.json` is malformed JSON.
    #[must_use]
    pub fn bundled() -> Self {
        serde_json::from_str(SERVICES_JSON).expect("catalog/services.json must be valid JSON")
    }

    /// Finds a service matching an Android package, Linux desktop `app_id`, Mac bundle id, or
    /// iOS bundle id (case-insensitive).
    #[must_use]
    pub fn find_by_app(&self, app_id: &str) -> Option<&ServiceEntry> {
        let q = app_id.trim();
        if q.is_empty() {
            return None;
        }
        self.services.iter().find(|entry| {
            entry
                .android_packages
                .iter()
                .any(|p| p.eq_ignore_ascii_case(q))
                || entry.linux_apps.iter().any(|a| a.eq_ignore_ascii_case(q))
                || entry.macos_apps.iter().any(|a| a.eq_ignore_ascii_case(q))
                || entry
                    .ios_bundle_ids
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(q))
        })
    }

    /// Finds a service by exact canonical ID (case-insensitive).
    #[must_use]
    pub fn find_by_id(&self, id: &str) -> Option<&ServiceEntry> {
        let q = id.trim();
        if q.is_empty() {
            return None;
        }
        self.services
            .iter()
            .find(|entry| entry.id.eq_ignore_ascii_case(q))
    }

    /// Returns all canonical service IDs in the catalog.
    #[must_use]
    pub fn all_service_ids(&self) -> Vec<&str> {
        self.services
            .iter()
            .map(|entry| entry.id.as_str())
            .collect()
    }

    /// Finds a service matching a web host (exact or subdomain of a catalog host).
    #[must_use]
    pub fn find_by_host(&self, host: &str) -> Option<&ServiceEntry> {
        let q = normalize_host_query(host)?;
        self.services
            .iter()
            .find(|entry| hosts_match_list(&q, &entry.web_hosts))
    }

    /// Finds a service matching a web host or a service-exclusive `media_host`.
    #[must_use]
    pub fn find_by_web_or_media_host(&self, host: &str) -> Option<&ServiceEntry> {
        let q = normalize_host_query(host)?;
        self.services.iter().find(|entry| {
            hosts_match_list(&q, &entry.web_hosts) || hosts_match_list(&q, &entry.media_hosts)
        })
    }

    /// Returns all `SelectorRef`s for Android, Linux, Mac, and iOS apps belonging to `service_id`.
    #[must_use]
    pub fn app_selectors_for_id(&self, service_id: &str) -> Vec<SelectorRef> {
        let Some(entry) = self.find_by_id(service_id) else {
            return Vec::new();
        };
        entry
            .android_packages
            .iter()
            .chain(entry.linux_apps.iter())
            .chain(entry.macos_apps.iter())
            .chain(entry.ios_bundle_ids.iter())
            .map(|key| SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: key.clone(),
                ..SelectorRef::default()
            })
            .collect()
    }

    /// Returns all `SelectorRef`s for canonical `web_hosts` belonging to `service_id`.
    #[must_use]
    pub fn web_host_selectors_for_id(&self, service_id: &str) -> Vec<SelectorRef> {
        let Some(entry) = self.find_by_id(service_id) else {
            return Vec::new();
        };
        entry
            .web_hosts
            .iter()
            .map(|h| SelectorRef {
                extension_id: "lockin.builtin.web".to_owned(),
                kind: "host".to_owned(),
                key: h.clone(),
                ..SelectorRef::default()
            })
            .collect()
    }

    /// Returns all network-blockable hosts (`web_hosts` + `media_hosts`) for a service entry.
    #[must_use]
    pub fn network_hosts_for(entry: &ServiceEntry) -> Vec<String> {
        let mut out: Vec<String> =
            Vec::with_capacity(entry.web_hosts.len() + entry.media_hosts.len());
        for host in entry.web_hosts.iter().chain(entry.media_hosts.iter()) {
            if !out
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(host))
            {
                out.push(host.clone());
            }
        }
        out
    }

    /// Expands an Android package, Linux `app_id`, Mac bundle id, or iOS bundle id into all
    /// sibling cross-platform app `SelectorRef`s for that service.
    #[must_use]
    pub fn app_alias_selectors(&self, app_id: &str) -> Vec<SelectorRef> {
        let Some(entry) = self.find_by_app(app_id) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(
            entry.android_packages.len()
                + entry.linux_apps.len()
                + entry.macos_apps.len()
                + entry.ios_bundle_ids.len(),
        );
        for key in entry
            .android_packages
            .iter()
            .chain(entry.linux_apps.iter())
            .chain(entry.macos_apps.iter())
            .chain(entry.ios_bundle_ids.iter())
        {
            if !key.eq_ignore_ascii_case(app_id) {
                out.push(SelectorRef {
                    extension_id: "lockin.builtin.apps".to_owned(),
                    kind: "app".to_owned(),
                    key: key.clone(),
                    ..SelectorRef::default()
                });
            }
        }
        out
    }

    /// Expands a web host into all sibling web host `SelectorRef`s for that service
    /// (e.g. `x.com` <-> `twitter.com`, `youtu.be` <-> `youtube.com`).
    #[must_use]
    pub fn host_alias_selectors(&self, host: &str) -> Vec<SelectorRef> {
        let Some(entry) = self.find_by_host(host) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(entry.web_hosts.len());
        for h in &entry.web_hosts {
            if !h.eq_ignore_ascii_case(host) {
                out.push(SelectorRef {
                    extension_id: "lockin.builtin.web".to_owned(),
                    kind: "host".to_owned(),
                    key: h.clone(),
                    ..SelectorRef::default()
                });
            }
        }
        out
    }

    /// Finds a service by exact ID, alias, label, Android package, Linux app ID, Mac bundle id,
    /// iOS bundle id, or web host.
    #[must_use]
    pub fn find(&self, query: &str) -> Option<&ServiceEntry> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return None;
        }
        self.services.iter().find(|entry| {
            entry.id.eq_ignore_ascii_case(&q)
                || entry.label.eq_ignore_ascii_case(&q)
                || entry.aliases.iter().any(|a| a.eq_ignore_ascii_case(&q))
                || entry
                    .android_packages
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&q))
                || entry.linux_apps.iter().any(|a| a.eq_ignore_ascii_case(&q))
                || entry.macos_apps.iter().any(|a| a.eq_ignore_ascii_case(&q))
                || entry
                    .ios_bundle_ids
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(&q))
                || entry.web_hosts.iter().any(|h| h.eq_ignore_ascii_case(&q))
        })
    }

    /// Expands a service entry into all cross-platform `SelectorRef`s (Android + Linux + Mac + iOS + Web).
    #[must_use]
    pub fn selectors_for(entry: &ServiceEntry) -> Vec<SelectorRef> {
        let mut out = Vec::new();
        for pkg in &entry.android_packages {
            out.push(SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: pkg.clone(),
                ..SelectorRef::default()
            });
        }
        for app in &entry.linux_apps {
            out.push(SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: app.clone(),
                ..SelectorRef::default()
            });
        }
        for app in entry.macos_apps.iter().chain(entry.ios_bundle_ids.iter()) {
            out.push(SelectorRef {
                extension_id: "lockin.builtin.apps".to_owned(),
                kind: "app".to_owned(),
                key: app.clone(),
                ..SelectorRef::default()
            });
        }
        for host in &entry.web_hosts {
            out.push(SelectorRef {
                extension_id: "lockin.builtin.web".to_owned(),
                kind: "host".to_owned(),
                key: host.clone(),
                ..SelectorRef::default()
            });
        }
        out
    }
}

fn normalize_host_query(host: &str) -> Option<String> {
    let q = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let q = q.strip_prefix("www.").unwrap_or(&q);
    if q.is_empty() {
        None
    } else {
        Some(q.to_owned())
    }
}

fn hosts_match_list(normalized_query: &str, candidates: &[String]) -> bool {
    candidates.iter().any(|h| {
        let h_norm = h.trim().trim_end_matches('.').to_ascii_lowercase();
        let h_norm = h_norm.strip_prefix("www.").unwrap_or(&h_norm);
        normalized_query == h_norm || normalized_query.ends_with(&format!(".{h_norm}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_catalog_resolves_youtube_and_discord_cross_platform() {
        let catalog = ServiceCatalog::bundled();
        let yt = catalog.find("yt").expect("youtube alias");
        let sels = ServiceCatalog::selectors_for(yt);
        assert!(
            sels.iter()
                .any(|s| s.kind == "app" && s.key == "com.google.android.youtube")
        );
        assert!(sels.iter().any(|s| s.kind == "app" && s.key == "freetube"));
        assert!(
            sels.iter()
                .any(|s| s.kind == "host" && s.key == "youtube.com")
        );
        assert!(
            sels.iter()
                .any(|s| s.kind == "app" && s.key == "com.google.ios.youtube")
        );

        let discord = catalog.find("com.discord").expect("discord package");
        let d_sels = ServiceCatalog::selectors_for(discord);
        assert!(
            d_sels
                .iter()
                .any(|s| s.kind == "app" && s.key == "com.discordapp.Discord")
        );
        assert!(
            d_sels
                .iter()
                .any(|s| s.kind == "host" && s.key == "discord.com")
        );
    }

    #[test]
    fn expands_linux_and_android_app_aliases_and_web_host_aliases() {
        let catalog = ServiceCatalog::global();
        let from_linux = catalog.app_alias_selectors("vesktop");
        assert!(
            from_linux
                .iter()
                .any(|s| s.kind == "app" && s.key == "com.discord")
        );
        assert!(
            from_linux
                .iter()
                .any(|s| s.kind == "app" && s.key == "discord")
        );

        let from_android = catalog.app_alias_selectors("com.discord");
        assert!(
            from_android
                .iter()
                .any(|s| s.kind == "app" && s.key == "vesktop")
        );
        assert!(
            from_android
                .iter()
                .any(|s| s.kind == "app" && s.key == "legcord")
        );

        let host_aliases = catalog.host_alias_selectors("www.x.com");
        assert!(
            host_aliases
                .iter()
                .any(|s| s.kind == "host" && s.key == "twitter.com")
        );
    }

    #[test]
    fn resolves_media_hosts_third_party_clients_and_alt_frontend_keys() {
        let catalog = ServiceCatalog::global();
        let yt = catalog.find_by_id("youtube").expect("youtube");
        assert!(yt.media_hosts.iter().any(|h| h == "googlevideo.com"));
        assert!(yt.web_hosts.iter().any(|h| h == "youtube-nocookie.com"));
        assert!(
            yt.android_packages
                .iter()
                .any(|p| p == "org.schabi.newpipe")
        );
        assert!(yt.linux_apps.iter().any(|a| a == "grayjay"));
        assert!(
            yt.ios_bundle_ids
                .iter()
                .any(|id| id == "com.google.ios.youtube")
        );
        assert_eq!(yt.macos_apps, Vec::<String>::new());
        assert!(yt.libredirect_keys.iter().any(|k| k == "invidious"));
        assert!(yt.farside_types.iter().any(|k| k == "piped"));

        let from_media = catalog
            .find_by_web_or_media_host("rr1.googlevideo.com")
            .expect("googlevideo resolves to youtube");
        assert_eq!(from_media.id, "youtube");
        assert!(catalog.find_by_host("rr1.googlevideo.com").is_none());

        let from_newpipe = catalog
            .find_by_app("org.schabi.newpipe")
            .expect("newpipe resolves to youtube");
        assert_eq!(from_newpipe.id, "youtube");
        assert!(
            catalog
                .app_selectors_for_id("youtube")
                .iter()
                .any(|s| s.key == "com.google.android.youtube")
        );
        assert!(
            catalog
                .web_host_selectors_for_id("youtube")
                .iter()
                .any(|s| s.key == "youtube.com")
        );
        let net_hosts = ServiceCatalog::network_hosts_for(yt);
        assert!(net_hosts.iter().any(|h| h == "youtube.com"));
        assert!(net_hosts.iter().any(|h| h == "googlevideo.com"));
    }
}
