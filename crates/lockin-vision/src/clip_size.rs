//! Pick a `SigLIP` 2 size from this machine's memory.
//!
//! Light is the small `int8` pair, standard is the default `fp16` pair, and strong
//! is the larger `fp16` pair. Fixture catalogs that only list `int8` are left alone.

use crate::catalog::ModelCatalog;

const LIGHT_BELOW: u64 = 6 * 1024 * 1024 * 1024;
const STRONG_AT: u64 = 14 * 1024 * 1024 * 1024;

/// Catalog variant name for a memory size in bytes.
#[must_use]
pub fn clip_variant_for_bytes(mem_bytes: u64) -> &'static str {
    if mem_bytes > 0 && mem_bytes < LIGHT_BELOW {
        "light"
    } else if mem_bytes >= STRONG_AT {
        "strong"
    } else {
        "standard"
    }
}

/// Catalog variant name for this host. Unreadable memory keeps `standard`.
#[must_use]
pub fn clip_variant_for_host() -> &'static str {
    clip_variant_for_bytes(mem_total_bytes().unwrap_or(0))
}

/// When the catalog offers light, standard, and strong, select the host size.
pub fn apply_host_clip_variant(catalog: &mut ModelCatalog) {
    let Ok(vision) = catalog.get("clip_vision") else {
        return;
    };
    if !vision.variants.contains_key("light")
        || !vision.variants.contains_key("standard")
        || !vision.variants.contains_key("strong")
    {
        return;
    }
    let name = clip_variant_for_host();
    let _ = catalog.select_variant("clip_vision", name);
    let _ = catalog.select_variant("clip_text", name);
}

fn mem_total_bytes() -> Option<u64> {
    linux_mem_total_bytes().or_else(darwin_mem_total_bytes)
}

fn linux_mem_total_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kib = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    kib.checked_mul(1024)
}

fn darwin_mem_total_bytes() -> Option<u64> {
    #[cfg(target_vendor = "apple")]
    {
        let output = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8(output.stdout).ok()?;
        text.trim().parse::<u64>().ok()
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_host_clip_variant, clip_variant_for_bytes, clip_variant_for_host};
    use crate::catalog::ModelCatalog;
    use std::path::Path;

    #[test]
    fn memory_picks_light_standard_or_strong() {
        assert_eq!(clip_variant_for_bytes(4 * 1024 * 1024 * 1024), "light");
        assert_eq!(clip_variant_for_bytes(8 * 1024 * 1024 * 1024), "standard");
        assert_eq!(clip_variant_for_bytes(16 * 1024 * 1024 * 1024), "strong");
        assert_eq!(clip_variant_for_bytes(0), "standard");
    }

    #[test]
    fn shipped_catalog_selects_the_host_size_and_input() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/models.toml");
        let mut catalog = ModelCatalog::load(&path).expect("catalog");
        apply_host_clip_variant(&mut catalog);
        let want = clip_variant_for_host();
        let vision = catalog.get("clip_vision").expect("clip_vision");
        let text = catalog.get("clip_text").expect("clip_text");
        assert_eq!(vision.variant, want);
        assert_eq!(text.variant, want);
        let size = vision.prep.expect("prep").size;
        let expect = match want {
            "light" => 256,
            "strong" => 384,
            _ => 224,
        };
        assert_eq!(size, expect);
        assert!(
            catalog
                .variant_file("clip_vision")
                .expect("vision file")
                .contains(want)
        );
    }

    #[test]
    fn fixture_catalog_keeps_its_int8_clip() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/catalog.toml");
        let mut catalog = ModelCatalog::load(&path).expect("fixture catalog");
        apply_host_clip_variant(&mut catalog);
        assert_eq!(catalog.get("clip_vision").expect("clip").variant, "int8");
    }
}
