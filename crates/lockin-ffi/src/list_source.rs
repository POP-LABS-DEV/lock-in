//! Where a phone list extension downloads from, and which address-bar id a browser
//! companion reads. Host bytes are not stored here.
//!
//! Linux, unrecognized, and unsupported companions have an enable setting and no
//! phone address bar. This file does not classify an unknown app or sink DNS by uid.

pub const LIST_PREFIX: &str = "lock-in.extension.list.";

/// Selector key for the FMHY download. Index files stay named `fmhy`.
pub const MEDIA_SLUG: &str = "media";

const ALT: &str = "https://blocklistproject.github.io/Lists/alt-version";
const FMHY_URL: &str = "https://raw.githubusercontent.com/fmhy/edit/main/docs/video.md";

/// The FMHY pages the phone downloads. Each one is its own body file and its own headings.
/// The first entry is the URL the union selector resolves to.
pub const FMHY_PAGES: &[(&str, &str)] = &[
    ("video", FMHY_URL),
    (
        "torrenting",
        "https://raw.githubusercontent.com/fmhy/edit/main/docs/torrenting.md",
    ),
];

/// Blocklist Project lists that are still in Available Lists. One extension each.
pub const BLOCKLISTS: &[(&str, &str)] = &[
    ("abuse", "Abuse"),
    ("ads", "Ads"),
    ("porn", "Adult"),
    ("crypto", "Crypto"),
    ("drugs", "Drugs"),
    ("facebook", "Facebook"),
    ("fraud", "Fraud"),
    ("gambling", "Gambling"),
    ("malware", "Malware"),
    ("phishing", "Phishing"),
    ("piracy", "Piracy"),
    ("ransomware", "Ransomware"),
    ("redirect", "Redirect"),
    ("scam", "Scam"),
    ("tiktok", "TikTok"),
    ("torrent", "Torrent"),
    ("tracking", "Tracking"),
    ("twitter", "Twitter"),
    ("basic", "Basic"),
    ("smart-tv", "Smart TV"),
    ("vaping", "Vaping"),
    ("whatsapp", "WhatsApp"),
];

/// Curated site collection extensions backed by specific sections of FMHY pages.
/// Each entry maps `(slug, page_slug, &[heading_slugs])`.
pub const SITE_COLLECTIONS: &[(&str, &str, &[&str])] = &[
    (
        "streaming-sites",
        "video",
        &[
            "stream-aggregators",
            "p-stream-forks",
            "dedicated-server",
            "multi-server",
            "stream-lounges",
            "free-w-ads",
            "video-streaming",
            "specialty-streaming",
        ],
    ),
    (
        "anime-sites",
        "video",
        &["anime-streaming", "anime-downloading"],
    ),
    ("cartoon-sites", "video", &["cartoon-streaming"]),
    (
        "tv-drama-sites",
        "video",
        &[
            "tv-streaming",
            "drama-streaming",
            "classics-public-domain",
            "film-archives",
        ],
    ),
    (
        "live-tv-sports",
        "video",
        &[
            "live-tv",
            "live-sports",
            "sports-replays",
            "iptv-tools",
            "iptv-players",
        ],
    ),
    (
        "torrent-sites",
        "torrenting",
        &[
            "torrent-sites",
            "aggregators",
            "torrent-clients",
            "qbittorrent-tools",
            "remote-torrenting",
            "private-trackers",
            "helpful-sites-apps",
        ],
    ),
    (
        "download-sites",
        "video",
        &[
            "download-sites",
            "telegram-channels",
            "specialty-downloading",
            "educational-downloading",
        ],
    ),
];

/// Supplemental hosts merged into curated site collections (and matched at runtime against stale
/// `.idx` files before re-sync) when upstream FMHY omits an active official mirror.
pub const COLLECTION_EXTRA_HOSTS: &[(&str, &[&str])] = &[("anime-sites", &["miruro.tv"])];

/// Supplemental hosts configured for a curated site collection slug.
#[must_use]
pub(crate) fn collection_extra_hosts(slug: &str) -> &'static [&'static str] {
    COLLECTION_EXTRA_HOSTS
        .iter()
        .find(|(id, _)| *id == slug)
        .map_or(&[], |(_, hosts)| *hosts)
}

/// True when `host` equals or is a subdomain of a supplemental host for `slug`.
#[must_use]
pub(crate) fn is_collection_extra_host(slug: &str, host: &str) -> bool {
    let host = host.trim().trim_end_matches('.');
    collection_extra_hosts(slug)
        .iter()
        .any(|extra| crate::lists::host_pattern_matches(extra, host))
}

/// 23 members of the Firefox browser family.
#[allow(dead_code)]
pub const FIREFOX_PACKAGES: &[&str] = &[
    "org.mozilla.firefox",
    "org.mozilla.firefox_beta",
    "org.mozilla.fenix",
    "org.mozilla.fenix.debug",
    "org.mozilla.fenix.nightly",
    "org.mozilla.fennec",
    "org.mozilla.fennec_aurora",
    "org.mozilla.fennec_fdroid",
    "org.mozilla.focus",
    "org.mozilla.focus.beta",
    "org.mozilla.focus.debug",
    "org.mozilla.focus.nightly",
    "org.mozilla.klar",
    "org.mozilla.reference.browser",
    "org.mozilla.reference.browser.debug",
    "org.torproject.torbrowser",
    "org.torproject.torbrowser_alpha",
    "org.gnu.icecat",
    "us.spotco.fennec_dos",
    "io.github.forkmaintainers.iceraven",
    "com.iode.firefox",
    "com.cookiejarapps.android.smartcookieweb",
    "com.qwant.liberty",
];

pub use lockin_phone_ui::{URL_BARS, view_matches};

/// `lock-in.extension.list.<slug>` when that slug is a published list, the FMHY union, or one
/// FMHY heading such as `media.video.anime-streaming`.
#[must_use]
pub fn slug_of(extension_id: &str) -> Option<&str> {
    let slug = extension_id.strip_prefix(LIST_PREFIX)?;
    if slug == MEDIA_SLUG
        || BLOCKLISTS.iter().any(|(id, _)| *id == slug)
        || SITE_COLLECTIONS.iter().any(|(id, _, _)| *id == slug)
    {
        return Some(slug);
    }
    fmhy_part(slug).map(|_| slug)
}

/// The page and heading of an FMHY sub-list, such as `("video", "anime-streaming")`.
///
/// `None` for the union, a Block List Project list, or an unknown page or heading.
#[must_use]
pub fn fmhy_part(slug: &str) -> Option<(&'static str, &str)> {
    let rest = slug.strip_prefix("media.")?;
    let (page, heading) = rest.split_once('.')?;
    let (known, _) = FMHY_PAGES.iter().find(|(id, _)| *id == page)?;
    crate::lists::file_id(heading)?;
    Some((known, heading))
}

/// One FMHY page the phone downloads, so the fetch side never hardcodes a URL.
#[derive(uniffi::Record)]
pub struct MediaPage {
    pub page: String,
    pub url: String,
}

/// The FMHY pages, in the order they are listed. See [`FMHY_PAGES`].
#[uniffi::export]
#[must_use]
pub fn fmhy_pages() -> Vec<MediaPage> {
    FMHY_PAGES
        .iter()
        .map(|(page, url)| MediaPage {
            page: (*page).to_owned(),
            url: (*url).to_owned(),
        })
        .collect()
}

/// HTTPS body for one FMHY page. `None` when the page is not published.
#[must_use]
pub fn fmhy_page_url(page: &str) -> Option<&'static str> {
    FMHY_PAGES
        .iter()
        .find(|(id, _)| *id == page)
        .map(|(_, url)| *url)
}

/// HTTPS body for one list extension. Empty when the id is not a list.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
#[must_use]
pub fn site_list_url(extension_id: String) -> String {
    source_url(&extension_id).unwrap_or_default()
}

#[must_use]
pub fn source_url(extension_id: &str) -> Option<String> {
    let slug = slug_of(extension_id)?;
    if let Some((page, _)) = fmhy_part(slug) {
        return fmhy_page_url(page).map(str::to_owned);
    }
    if let Some((_, page, _)) = SITE_COLLECTIONS.iter().find(|(id, _, _)| *id == slug) {
        return fmhy_page_url(page).map(str::to_owned);
    }
    if slug == MEDIA_SLUG {
        Some(FMHY_URL.to_owned())
    } else {
        Some(format!("{ALT}/{slug}-nl.txt"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_phone_ui::MOZILLA_PACKAGES;

    #[test]
    fn every_published_list_has_a_no_ip_url_and_the_dropped_files_do_not() {
        assert_eq!(BLOCKLISTS.len(), 22);
        assert!(
            source_url("lock-in.extension.list.ads")
                .unwrap()
                .ends_with("/ads-nl.txt")
        );
        assert!(
            source_url("lock-in.extension.list.smart-tv")
                .unwrap()
                .ends_with("/smart-tv-nl.txt")
        );
        assert!(
            source_url("lock-in.extension.list.porn")
                .unwrap()
                .contains("porn-nl.txt")
        );
        assert_eq!(
            source_url("lock-in.extension.list.media").as_deref(),
            Some(FMHY_URL)
        );
        assert!(source_url("lock-in.extension.list.adobe").is_none());
        assert!(source_url("lock-in.extension.list.fortnite").is_none());
        assert!(source_url("lock-in.extension.list.youtube").is_none());
        assert!(source_url("lock-in.extension.list.everything").is_none());
        assert_eq!(site_list_url("lockin.user.browser.firefox".to_owned()), "");
    }

    #[test]
    fn a_fmhy_heading_resolves_to_its_own_page() {
        assert_eq!(
            source_url("lock-in.extension.list.media.video.anime-streaming").as_deref(),
            Some(FMHY_URL)
        );
        assert_eq!(
            source_url("lock-in.extension.list.media.torrenting.torrent-sites").as_deref(),
            Some("https://raw.githubusercontent.com/fmhy/edit/main/docs/torrenting.md")
        );
        assert_eq!(
            fmhy_part("media.video.anime-streaming"),
            Some(("video", "anime-streaming"))
        );
        assert_eq!(
            fmhy_part("media.torrenting.torrent-sites"),
            Some(("torrenting", "torrent-sites"))
        );
        // The same heading name on both pages stays two sub-lists.
        assert_ne!(
            fmhy_part("media.video.torrent-sites"),
            fmhy_part("media.torrenting.torrent-sites")
        );
        assert_eq!(fmhy_part("media"), None);
        assert_eq!(fmhy_part("media.video"), None);
        assert_eq!(fmhy_part("media.video.Anime"), None);
        assert_eq!(fmhy_part("media.video.anime_streaming"), None);
        assert_eq!(fmhy_part("media.games.anime-streaming"), None);
        assert_eq!(fmhy_part("media.video.anime-streaming.extra"), None);
        assert!(slug_of("lock-in.extension.list.media.video.anime-streaming").is_some());
        assert!(slug_of("lock-in.extension.list.media.video.Anime").is_none());
    }

    #[test]
    fn the_catalog_lists_each_source_and_no_extra_list_extension() {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/extensions.json");
        let text = std::fs::read_to_string(path).expect("catalog");
        let mut found = Vec::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find("\"id\": \"lock-in.extension.list.") {
            let after = &rest[start + "\"id\": \"".len()..];
            let end = after.find('"').expect("end");
            found.push(after[..end].to_owned());
            rest = &after[end..];
        }
        found.sort();
        let mut expected: Vec<String> = BLOCKLISTS
            .iter()
            .map(|(id, _)| format!("lock-in.extension.list.{id}"))
            .collect();
        expected.extend(
            SITE_COLLECTIONS
                .iter()
                .map(|(id, _, _)| format!("lock-in.extension.list.{id}")),
        );
        expected.sort();
        assert_eq!(found.len(), 29);
        assert_eq!(found, expected);
        for id in [
            "lockin.user.browser.firefox",
            "lock-in.extension.browser.chromium",
            "lock-in.extension.browser.samsung",
            "lock-in.extension.browser.opera",
            "lock-in.extension.browser.opera-touch",
            "lock-in.extension.browser.duckduckgo",
            "lock-in.extension.browser.jelly",
            "lock-in.extension.browser.linux",
        ] {
            assert!(text.contains(id), "{id}");
        }
        assert!(!text.contains("lockin.user.site-lists"));
        assert!(!text.contains("lockin.user.free-media"));
        assert!(!text.contains("lock-in.extension.list.media"));
        assert!(!text.contains("FMHY"));
    }

    #[test]
    fn site_collections_resolve_to_their_page_urls() {
        assert_eq!(SITE_COLLECTIONS.len(), 7);
        for (slug, page, headings) in SITE_COLLECTIONS {
            assert!(!headings.is_empty(), "{slug}");
            let ext_id = format!("lock-in.extension.list.{slug}");
            assert_eq!(slug_of(&ext_id), Some(*slug));
            assert_eq!(
                source_url(&ext_id).as_deref(),
                fmhy_page_url(page),
                "{slug}"
            );
        }
        assert_eq!(
            source_url("lock-in.extension.list.torrent-sites").as_deref(),
            Some("https://raw.githubusercontent.com/fmhy/edit/main/docs/torrenting.md")
        );
        assert_eq!(
            source_url("lock-in.extension.list.anime-sites").as_deref(),
            Some(FMHY_URL)
        );
    }

    #[test]
    fn an_address_bar_matches_its_resource_name_and_not_a_shorter_one() {
        assert!(view_matches(
            "org.mozilla.firefox:id/mozac_browser_toolbar_url_view",
            "mozac_browser_toolbar_url_view"
        ));
        assert!(view_matches("com.android.chrome:id/url_bar", ":id/url_bar"));
        assert!(view_matches("org.lineageos.jelly:id/url_bar", "url_bar"));
        assert!(!view_matches("org.lineageos.jelly:id/url_bar", "url"));
        assert!(view_matches("org.lineageos.jelly:id/url", "url"));
        assert!(!view_matches("org.lineageos.jelly:id/search_bar", "search"));
    }

    #[test]
    fn firefox_class_matches_all_twenty_three_members_and_view_identifiers() {
        assert_eq!(FIREFOX_PACKAGES.len(), 23);
        assert_eq!(MOZILLA_PACKAGES.len(), 19);

        // Every member matches mozac_browser_toolbar_url_view
        for pkg in FIREFOX_PACKAGES {
            let view_id = format!("{pkg}:id/mozac_browser_toolbar_url_view");
            assert!(
                view_matches(&view_id, "mozac_browser_toolbar_url_view"),
                "failed for {pkg}"
            );
        }

        // Mozilla builds match the 5 extra toolbar view IDs
        for pkg in MOZILLA_PACKAGES {
            assert!(view_matches(
                &format!("{pkg}:id/mozac_browser_toolbar_title_view"),
                "mozac_browser_toolbar_title_view"
            ));
            assert!(view_matches(
                &format!("{pkg}:id/mozac_browser_toolbar_origin_view"),
                "mozac_browser_toolbar_origin_view"
            ));
            assert!(view_matches(
                &format!("{pkg}:id/mozac_browser_toolbar_edit_url_view"),
                "mozac_browser_toolbar_edit_url_view"
            ));
            assert!(view_matches(
                &format!("{pkg}:id/toolbar_text"),
                "toolbar_text"
            ));
            assert!(view_matches(
                &format!("{pkg}:id/url_bar_title"),
                "url_bar_title"
            ));
        }

        // Qwant Liberty also matches url_bar_title
        assert!(view_matches(
            "com.qwant.liberty:id/url_bar_title",
            "url_bar_title"
        ));

        // Compose view ID
        assert!(view_matches("ADDRESSBAR_URL_BOX", "ADDRESSBAR_URL_BOX"));

        // Generic toolbar_text or url_bar_title on non-Mozilla app is rejected
        assert!(!view_matches(
            "com.example.unrelated:id/toolbar_text",
            "toolbar_text"
        ));
        assert!(!view_matches(
            "com.example.unrelated:id/url_bar_title",
            "url_bar_title"
        ));
    }
}
