//! Download the catalog variant into a gitignored directory and check sha256.
//! `ALL=1` fetches every listed variant. A url of `fixture` is skipped.

use std::path::Path;
use std::process::{Command, ExitCode};

use sha2::{Digest, Sha256};

use lockin_vision::{ModelCatalog, ModelEntry};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(catalog_path) = args.next() else {
        eprintln!("usage: fetch-models <catalog.toml> <weights-dir>");
        return ExitCode::from(2);
    };
    let Some(dest) = args.next() else {
        eprintln!("usage: fetch-models <catalog.toml> <weights-dir>");
        return ExitCode::from(2);
    };
    let catalog = match ModelCatalog::load(Path::new(&catalog_path)) {
        Ok(catalog) => catalog,
        Err(err) => {
            eprintln!("fetch-models: {err}");
            return ExitCode::from(1);
        }
    };
    let all = std::env::var_os("ALL").is_some();
    if let Err(err) = fetch(&catalog, Path::new(&dest), all) {
        eprintln!("fetch-models: {err}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn fetch(catalog: &ModelCatalog, dest: &Path, all: bool) -> Result<(), String> {
    for entry in catalog.models() {
        fetch_entry(entry, dest, all)?;
    }
    if let Some(figure) = catalog.figure() {
        fetch_entry(figure, dest, all)?;
    }
    println!("fetch-models: ok");
    Ok(())
}

fn fetch_entry(entry: &ModelEntry, dest: &Path, all: bool) -> Result<(), String> {
    let variants: Vec<_> = if all {
        entry.variants.values().collect()
    } else {
        let selected = entry
            .variants
            .get(&entry.variant)
            .ok_or_else(|| format!("{} has no selected variant", entry.id))?;
        vec![selected]
    };
    for variant in variants {
        for file in &variant.files {
            if file.url == "fixture" || file.url.is_empty() {
                continue;
            }
            let path = dest.join(&file.relative);
            bring(&path, &file.url, &file.sha256)?;
        }
    }
    if let Some(file) = &entry.tokenizer_file
        && !file.url.is_empty()
    {
        bring(&dest.join(&file.relative), &file.url, &file.sha256)?;
    }
    if let Some(dict) = &entry.dict
        && dict.yaml_list
        && !dict.file.url.is_empty()
    {
        let yml = dest.join(format!("{}.yml", entry.id));
        let yml_tmp = tmp_path(&yml)?;
        download(&yml_tmp, &dict.file.url)?;
        std::fs::rename(&yml_tmp, &yml).map_err(|err| err.to_string())?;
        let text = std::fs::read_to_string(&yml).map_err(|err| err.to_string())?;
        let extracted = yaml_list(&text);
        let path = dest.join(&dict.file.relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let tmp = tmp_path(&path)?;
        std::fs::write(&tmp, extracted).map_err(|err| err.to_string())?;
        if let Err(err) = check(&tmp, &dict.file.sha256) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }
        std::fs::rename(&tmp, &path).map_err(|err| err.to_string())?;
        let _ = std::fs::remove_file(&yml);
    }
    Ok(())
}

fn bring(path: &Path, url: &str, sha: &str) -> Result<(), String> {
    if regular_file(path) && hash(path).ok().as_deref() == Some(sha) {
        println!("ok {}", path.display());
        return Ok(());
    }
    let tmp = tmp_path(path)?;
    download(&tmp, url)?;
    if let Err(err) = check(&tmp, sha) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    std::fs::rename(&tmp, path).map_err(|err| err.to_string())?;
    Ok(())
}

fn download(path: &Path, url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("refusing non-https url {url}"));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let status = Command::new("curl")
        .args([
            "-fL",
            "--retry",
            "5",
            "--retry-all-errors",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "-o",
        ])
        .arg(path)
        .args(["--", url])
        .status()
        .map_err(|err| err.to_string())?;
    if status.success() {
        Ok(())
    } else {
        let _ = std::fs::remove_file(path);
        Err(format!("curl exited {status} for {url}"))
    }
}

fn tmp_path(path: &Path) -> Result<std::path::PathBuf, String> {
    let name = path
        .file_name()
        .ok_or_else(|| format!("no file name for {}", path.display()))?;
    let mut tmp_name = name.to_os_string();
    tmp_name.push(".tmp");
    Ok(path.with_file_name(tmp_name))
}

fn regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
}

fn check(path: &Path, expected: &str) -> Result<(), String> {
    let actual = hash(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        println!("ok {}", path.display());
        Ok(())
    } else {
        Err(format!(
            "{} sha256 {actual} wanted {expected}",
            path.display()
        ))
    }
}

fn hash(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
    let digest = sha256(&bytes);
    Ok(digest)
}

fn sha256(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn yaml_list(text: &str) -> String {
    let mut lines = Vec::new();
    let mut on = false;
    for raw in text.lines() {
        if raw.starts_with("  character_dict:") {
            on = true;
            continue;
        }
        if !on {
            continue;
        }
        if let Some(item) = raw.strip_prefix("  - ") {
            let mut item = item.trim().to_owned();
            if item.len() >= 2 {
                let mut chars = item.chars();
                let first = chars.next();
                let last = item.chars().next_back();
                if matches!(
                    (first, last),
                    (Some('\''), Some('\'')) | (Some('"'), Some('"'))
                ) {
                    item = item[1..item.len() - 1].replace("''", "'");
                }
            }
            lines.push(item);
        } else if (!raw.is_empty() && !raw.starts_with(' '))
            || (raw.starts_with("  ") && !raw.starts_with("  -"))
        {
            break;
        }
    }
    let mut body = lines.join("\n");
    body.push('\n');
    body
}
