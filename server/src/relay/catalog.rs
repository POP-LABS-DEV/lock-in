use std::io::Read;
use std::net::IpAddr;
use std::time::Duration;

use lockin_proto::relay::v1::catalog_service_server::CatalogService;
use lockin_proto::relay::v1::*;
use tonic::{Request, Response, Status};

use super::App;

const MAX_FAVICON_BYTES: usize = 64 * 1024;
const MAX_FAVICON_CACHE: usize = 1024;
const FAVICON_HIT_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const FAVICON_MISS_TTL_MS: i64 = 60 * 60 * 1000;
const NSFW_TLDS: &[&str] = &["xxx", "porn", "sex", "adult", "cams", "sexy"];
const EXPLICIT_TOKENS: &[&str] = &[
    "porn",
    "hentai",
    "xvideos",
    "xnxx",
    "xhamster",
    "redtube",
    "youporn",
    "chaturbate",
    "onlyfans",
    "rule34",
    "nhentai",
    "e621",
    "brazzers",
    "bangbros",
    "spankbang",
    "stripchat",
    "bongacams",
    "myfreecams",
    "cam4",
    "eporner",
    "tnaflix",
    "erome",
    "hanime",
    "nsfw",
    "fapello",
    "coomer",
    "kemono",
    "missav",
    "fansly",
    "manyvids",
];

#[tonic::async_trait]
impl CatalogService for App {
    async fn get_app_catalog(
        &self,
        request: Request<GetAppCatalogRequest>,
    ) -> Result<Response<GetAppCatalogResponse>, Status> {
        self.admit(&request)?;
        let (catalog, signature) = self.inner.store.catalog("apps").unwrap_or_default();
        Ok(Response::new(GetAppCatalogResponse { catalog, signature }))
    }

    async fn get_extension_capabilities(
        &self,
        request: Request<GetExtensionCapabilitiesRequest>,
    ) -> Result<Response<GetExtensionCapabilitiesResponse>, Status> {
        self.admit(&request)?;
        let (catalog, signature) = self.inner.store.catalog("extensions").unwrap_or_default();
        Ok(Response::new(GetExtensionCapabilitiesResponse {
            catalog,
            signature,
        }))
    }

    async fn get_site_favicon(
        &self,
        request: Request<GetSiteFaviconRequest>,
    ) -> Result<Response<GetSiteFaviconResponse>, Status> {
        self.admit(&request)?;
        let host = normalize_public_host(&request.get_ref().host)
            .ok_or_else(|| Status::invalid_argument("invalid host"))?;
        if is_blocked_favicon_host(&host) {
            return Err(Status::permission_denied("blocked_host"));
        }
        let now = self.inner.clock.now_ms();
        if let Ok(cache) = self.inner.favicons.lock()
            && let Some((fetched_ms, bytes, content_type)) = cache.get(&host)
        {
            let ttl = if bytes.is_empty() {
                FAVICON_MISS_TTL_MS
            } else {
                FAVICON_HIT_TTL_MS
            };
            if now.saturating_sub(*fetched_ms) < ttl {
                return Ok(Response::new(GetSiteFaviconResponse {
                    icon: bytes.clone(),
                    content_type: content_type.clone(),
                }));
            }
        }
        self.admit_favicon(&request)?;
        let permit = self
            .inner
            .favicon_sem
            .acquire()
            .await
            .map_err(|_| Status::unavailable("favicon"))?;
        let host_for_fetch = host.clone();
        let fetched = tokio::task::spawn_blocking(move || fetch_ddg_favicon(&host_for_fetch))
            .await
            .unwrap_or_default();
        drop(permit);
        let (icon, content_type) = fetched.unwrap_or_default();
        if let Ok(mut cache) = self.inner.favicons.lock() {
            if cache.len() >= MAX_FAVICON_CACHE
                && !cache.contains_key(&host)
                && let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, (fetched_ms, _, _))| *fetched_ms)
                    .map(|(key, _)| key.clone())
            {
                cache.remove(&oldest);
            }
            cache.insert(host, (now, icon.clone(), content_type.clone()));
        }
        Ok(Response::new(GetSiteFaviconResponse { icon, content_type }))
    }
}

fn normalize_public_host(raw: &str) -> Option<String> {
    let mut text = raw.trim().to_ascii_lowercase();
    if text.is_empty() || text.len() > 253 {
        return None;
    }
    while let Some(stripped) = text.strip_prefix("www.") {
        text = stripped.to_owned();
    }
    text = text.trim_end_matches('.').to_owned();
    if text.is_empty()
        || text.len() > 253
        || !text.contains('.')
        || text.contains('*')
        || text.parse::<IpAddr>().is_ok()
    {
        return None;
    }
    let labels: Vec<&str> = text.split('.').collect();
    let tld = *labels.last()?;
    if text == "localhost" || matches!(tld, "localhost" | "local" | "internal" | "arpa" | "onion") {
        return None;
    }
    for label in labels {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
    }
    Some(text)
}

fn is_blocked_favicon_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    if let Some(tld) = labels.last()
        && NSFW_TLDS.contains(tld)
    {
        return true;
    }
    for label in labels {
        if matches!(
            label,
            "xxx" | "sex" | "adult" | "boobs" | "nude" | "nudes" | "milf" | "cams" | "erotica"
        ) {
            return true;
        }
        if EXPLICIT_TOKENS.iter().any(|needle| label.contains(needle)) {
            return true;
        }
    }
    false
}

fn fetch_ddg_favicon(host: &str) -> Option<(Vec<u8>, String)> {
    let url = format!("https://icons.duckduckgo.com/ip3/{host}.ico");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(4))
        .timeout_read(Duration::from_secs(5))
        .redirects(0)
        .build();
    let resp = agent.get(&url).call().ok()?;
    if resp.status() != 200 {
        return None;
    }
    let mut buf = Vec::new();
    resp.into_reader()
        .take((MAX_FAVICON_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .ok()?;
    if buf.is_empty() || buf.len() > MAX_FAVICON_BYTES {
        return None;
    }
    let content_type = detect_image_mime(&buf)?;
    Some((buf, content_type.to_owned()))
}

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("image/png");
    }
    if bytes.len() >= 4
        && bytes[0] == 0x00
        && bytes[1] == 0x00
        && bytes[2] == 0x01
        && bytes[3] == 0x00
    {
        return Some("image/x-icon");
    }
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_host_validation_rejects_ips_wildcards_and_local_hosts() {
        assert_eq!(
            normalize_public_host("WWW.Chess.com."),
            Some("chess.com".to_owned())
        );
        assert_eq!(normalize_public_host("127.0.0.1"), None);
        assert_eq!(normalize_public_host("*.example.com"), None);
        assert_eq!(normalize_public_host("router.local"), None);
        assert_eq!(normalize_public_host("bad/path.com"), None);
        assert_eq!(normalize_public_host("hidden.onion"), None);
    }

    #[test]
    fn blocked_favicon_host_catches_explicit_domains_without_false_positives() {
        assert!(is_blocked_favicon_host("pornhub.com"));
        assert!(is_blocked_favicon_host("site.xxx"));
        assert!(is_blocked_favicon_host("rule34.paheal.net"));
        assert!(!is_blocked_favicon_host("essex.ac.uk"));
        assert!(!is_blocked_favicon_host("instagram.com"));
        assert!(!is_blocked_favicon_host("chess.com"));
    }

    #[test]
    fn detect_image_mime_recognizes_png_and_ico() {
        assert_eq!(
            detect_image_mime(b"\x89PNG\r\n\x1a\nrest"),
            Some("image/png")
        );
        assert_eq!(detect_image_mime(&[0, 0, 1, 0, 1, 0]), Some("image/x-icon"));
        assert_eq!(detect_image_mime(b"<html>not an image</html>"), None);
    }
}
