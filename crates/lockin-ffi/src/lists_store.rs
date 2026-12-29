//! Site-list index writes, heading files, retain, and delete.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use lockin_proto::builtin::v1::WebConfig;
use prost::Message;

use crate::CoreError;
use crate::bundle_edit::load_bundle;
use crate::list_source;

fn touch_index(path: &Path) {
    let Ok(file) = std::fs::File::options().write(true).open(path) else {
        return;
    };
    let _ = file.set_modified(std::time::SystemTime::now());
}

pub(super) fn finish_list(dir: &Path, id: &str, hosts: &[String]) -> Result<Vec<u8>, CoreError> {
    let path = super::list_path(dir, &format!("{id}.idx"));
    let hash = lockin_netcore::hash_host_sequence(hosts.iter().map(String::as_bytes));
    if lockin_netcore::HostIndex::map(&path).is_some_and(|index| index.content_hash() == hash) {
        clear_err(dir, id);
        // The bytes did not change, but a freshness check uses mtime. Leaving the
        // old stamp makes the host re-download the list on every pass.
        touch_index(&path);
        return bundle_bytes(dir);
    }
    write_idx(dir, &format!("{id}.idx"), hosts).map_err(|_| super::store("write_index"))?;
    clear_err(dir, id);
    bundle_bytes(dir)
}

pub(super) fn finish_fmhy(
    dir: &Path,
    page: &str,
    parsed: &BTreeMap<String, (String, Vec<String>)>,
) -> Result<Vec<u8>, CoreError> {
    let mut keep = HashSet::new();
    for (id, (_title, hosts)) in parsed {
        write_idx(dir, &format!("fmhy-{page}-{id}.idx"), hosts)
            .map_err(|_| super::store("write_index"))?;
        keep.insert(id.clone());
    }
    write_heads(dir, page, parsed)?;
    drop_stale_fmhy(dir, page, &keep);
    write_idx(dir, "fmhy.idx", &union_hosts(dir)).map_err(|_| super::store("write_index"))?;
    clear_err(dir, "fmhy");
    bundle_bytes(dir)
}

/// Deletes the index for one list extension. Other lists stay.
pub(crate) fn delete_list_files(dir: &Path, extension_id: &str) {
    let Some(slug) = list_source::slug_of(extension_id) else {
        return;
    };
    let folder = dir.join(super::LIST_DIR);
    if slug == list_source::MEDIA_SLUG {
        let _ = std::fs::remove_file(folder.join("fmhy.idx"));
        let _ = std::fs::remove_file(folder.join("fmhy.err"));
        // fmhy.body.tmp is the single-page body an older build wrote.
        let _ = std::fs::remove_file(folder.join("fmhy.body.tmp"));
        let Ok(entries) = std::fs::read_dir(&folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("fmhy-") && is_fmhy_file(&name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        return;
    }
    let _ = std::fs::remove_file(folder.join(format!("{slug}.idx")));
    let _ = std::fs::remove_file(folder.join(format!("{slug}.body.tmp")));
    let _ = std::fs::remove_file(folder.join(format!("{slug}.err")));
}

pub(super) fn write_err(dir: &Path, id: &str, reason: &str) {
    let _ = write_note(dir, &format!("{id}.err"), reason.as_bytes());
}

fn clear_err(dir: &Path, id: &str) {
    let _ = std::fs::remove_file(super::list_path(dir, &format!("{id}.err")));
}

fn write_note(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let folder = dir.join(super::LIST_DIR);
    std::fs::create_dir_all(&folder)?;
    std::fs::write(folder.join(name), bytes)
}

pub(super) fn bundle_bytes(dir: &Path) -> Result<Vec<u8>, CoreError> {
    Ok(load_bundle(dir)?.encode_to_vec())
}

fn drop_stale_fmhy(dir: &Path, page: &str, keep: &HashSet<String>) {
    let prefix = format!("fmhy-{page}-");
    let Ok(entries) = std::fs::read_dir(dir.join(super::LIST_DIR)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".idx"))
        else {
            continue;
        };
        if !keep.contains(id) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Every host in every heading index on disk, so the union does not depend on which page synced
/// last or on whether the phone restarted between pages.
fn union_hosts(dir: &Path) -> Vec<String> {
    let mut hosts = BTreeSet::new();
    for (page, _) in list_source::FMHY_PAGES {
        for (heading, _) in read_heads(dir, page) {
            if let Some(index) = lockin_netcore::HostIndex::map(&super::list_path(
                dir,
                &format!("fmhy-{page}-{heading}.idx"),
            )) {
                hosts.extend(index.host_list());
            }
        }
    }
    hosts.into_iter().collect()
}

/// Writes `site-lists/fmhy-<page>.heads`, one `<heading>` tab `<title>` line per sub-list.
///
/// The titles are only in the markdown, so they are kept here for [`media_headings`].
fn write_heads(
    dir: &Path,
    page: &str,
    parsed: &BTreeMap<String, (String, Vec<String>)>,
) -> Result<(), CoreError> {
    let mut text = String::new();
    for (id, (title, _hosts)) in parsed {
        text.push_str(id);
        text.push('\t');
        text.push_str(title);
        text.push('\n');
    }
    write_note(dir, &format!("fmhy-{page}.heads"), text.as_bytes())
        .map_err(|_| super::store("write_index"))
}

/// Heading ids and titles of one page from its last successful sync.
pub(super) fn read_heads(dir: &Path, page: &str) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(super::list_path(dir, &format!("fmhy-{page}.heads")))
    else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let (id, title) = line.split_once('\t')?;
            Some((id.to_owned(), title.to_owned()))
        })
        .collect()
}

fn write_idx(dir: &Path, name: &str, hosts: &[String]) -> std::io::Result<()> {
    let folder = dir.join(super::LIST_DIR);
    std::fs::create_dir_all(&folder)?;
    let tmp = folder.join(format!("{name}.tmp"));
    std::fs::write(&tmp, lockin_netcore::encode_hosts(hosts))?;
    std::fs::rename(tmp, folder.join(name))
}

pub(crate) fn retain_indexes(dir: &Path, _config: &WebConfig) {
    let Ok(bundle) = load_bundle(dir) else {
        return;
    };
    let mut keep = HashSet::new();
    let mut keep_fmhy_parts = false;
    for row in &bundle.extensions {
        if !row.enabled {
            continue;
        }
        let Some(id) = row.manifest.as_ref().map(|manifest| manifest.id.as_str()) else {
            continue;
        };
        let Some(slug) = list_source::slug_of(id) else {
            continue;
        };
        if slug == list_source::MEDIA_SLUG {
            keep.insert("fmhy.idx".to_owned());
            keep_fmhy_parts = true;
        } else {
            keep.insert(format!("{slug}.idx"));
        }
    }
    let Ok(entries) = std::fs::read_dir(dir.join(super::LIST_DIR)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_idx(&name) || name.starts_with("alt-") {
            continue;
        }
        if keep_fmhy_parts && name.starts_with("fmhy-") {
            continue;
        }
        if !keep.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn is_idx(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("idx"))
}

/// True for a per-page FMHY file: a heading index, a body, or the heading list.
fn is_fmhy_file(name: &str) -> bool {
    name.ends_with(".idx") || name.ends_with(".body.tmp") || name.ends_with(".heads")
}
