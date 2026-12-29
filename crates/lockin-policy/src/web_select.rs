//! Match path refinements on the built-in web host selector.

use lockin_proto::extension::v1::SelectorRef;

const WEB_EXTENSION: &str = "lockin.builtin.web";
const HOST_KIND: &str = "host";

/// Extracts `(host, optional_path)` from a `host` selector.
///
/// An explicit `params["path"]` takes precedence over an inline `/path` suffix in `key`.
pub(crate) fn split_host_and_path(selector: &SelectorRef) -> (&str, Option<&str>) {
    let (host, inline_path) = match selector.key.find('/') {
        Some(idx) => (&selector.key[..idx], Some(&selector.key[idx..])),
        None => (selector.key.as_str(), None),
    };
    let path = selector
        .params
        .get("path")
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .or(inline_path);
    (host, path)
}

/// Web host selectors carry optional `path` and `allow_paths` refinements.
/// Browser hits carry the requested path in the host selector's params or inline in `key`.
pub(super) fn matches_web_refinement(
    wanted: &SelectorRef,
    hit: &SelectorRef,
    exception: bool,
) -> bool {
    if wanted.extension_id != WEB_EXTENSION || wanted.kind != HOST_KIND {
        return true;
    }
    let (_, hit_path) = split_host_and_path(hit);
    let path = hit_path.unwrap_or_default();
    let (_, wanted_path) = split_host_and_path(wanted);
    if let Some(prefix) = wanted_path
        && !path_matches_prefix(path, prefix)
    {
        return false;
    }
    let allowed_paths = wanted
        .params
        .get("allow_paths")
        .into_iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .filter(|prefix| !prefix.is_empty())
        .collect::<Vec<_>>();
    let path_is_allowed = allowed_paths
        .iter()
        .any(|prefix| path_matches_prefix(path, prefix));
    if exception {
        allowed_paths.is_empty() || path_is_allowed
    } else {
        !path_is_allowed
    }
}

fn path_matches_prefix(path: &str, prefix: &str) -> bool {
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    let prefix = if prefix.starts_with('/') {
        prefix.to_owned()
    } else {
        format!("/{prefix}")
    };
    let prefix = prefix.trim_end_matches('/');
    path == prefix || path.starts_with(&format!("{prefix}/"))
}
