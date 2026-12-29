//! Launcher icons for XDG applications, sized for the phone/desktop app sync.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

const READ_CAP: u64 = 4 * 1024 * 1024;
const ICON_MAX: usize = 12 * 1024;
const SIZES: [&str; 14] = [
    "48x48",
    "32x32",
    "64x64",
    "96x96",
    "128x128",
    "256x256",
    "192x192",
    "512x512",
    "24x24",
    "22x22",
    "16x16",
    "48x48@2x",
    "64x64@2x",
    "1024x1024",
];

fn push_unique_dir(dirs: &mut Vec<PathBuf>, dir: PathBuf) {
    if !dir.as_os_str().is_empty() && !dirs.contains(&dir) {
        dirs.push(dir);
    }
}

/// Icon search roots for one home directory.
pub(crate) struct IconIndex {
    bases: Vec<PathBuf>,
    pixmaps: Vec<PathBuf>,
    themes: Vec<String>,
    preferred: Vec<String>,
}

impl IconIndex {
    /// Searches the user's icon dirs, Flatpak exports, Snap, pixmaps, `$XDG_DATA_DIRS`, and system dirs.
    pub(crate) fn discover(home: Option<&Path>) -> Self {
        let mut bases = Vec::new();
        let mut pixmaps = Vec::new();
        if let Some(home) = home {
            push_unique_dir(&mut bases, home.join(".icons"));
            push_unique_dir(&mut bases, home.join(".local/share/icons"));
            push_unique_dir(
                &mut bases,
                home.join(".local/share/flatpak/exports/share/icons"),
            );
            push_unique_dir(&mut pixmaps, home.join(".local/share/pixmaps"));
        }
        push_unique_dir(&mut bases, PathBuf::from("/usr/local/share/icons"));
        push_unique_dir(&mut bases, PathBuf::from("/usr/share/icons"));
        push_unique_dir(
            &mut bases,
            PathBuf::from("/var/lib/flatpak/exports/share/icons"),
        );
        push_unique_dir(&mut bases, PathBuf::from("/var/lib/snapd/desktop/icons"));
        if let Ok(xdg) = std::env::var("XDG_DATA_DIRS") {
            for raw in xdg.split(':') {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let root = PathBuf::from(trimmed);
                push_unique_dir(&mut bases, root.join("icons"));
                push_unique_dir(&mut pixmaps, root.join("pixmaps"));
            }
        }
        push_unique_dir(&mut pixmaps, PathBuf::from("/usr/share/pixmaps"));
        let current = gtk_icon_theme(home);
        let preferred = theme_inherits(&bases, current.as_deref());
        let themes = list_themes(&bases, &preferred);
        Self {
            bases,
            pixmaps,
            themes,
            preferred,
        }
    }

    /// No filesystem roots. Tests that only parse `.desktop` text use this.
    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self {
            bases: Vec::new(),
            pixmaps: Vec::new(),
            themes: Vec::new(),
            preferred: Vec::new(),
        }
    }

    /// PNG bytes for `name`, or empty when nothing drawable was found.
    pub(crate) fn load(&self, name: &str) -> Vec<u8> {
        let name = name.trim();
        if name.is_empty() {
            return Vec::new();
        }
        if let Some(bytes) = Self::load_direct(name) {
            return bytes;
        }
        let stem = name
            .strip_suffix(".png")
            .or_else(|| name.strip_suffix(".svg"))
            .unwrap_or(name);
        for theme in &self.preferred {
            if let Some(bytes) = self.find_png(theme, stem) {
                return bytes;
            }
            if let Some(bytes) = self.find_svg(theme, stem) {
                return bytes;
            }
        }
        if let Some(bytes) = self.find_png("hicolor", stem) {
            return bytes;
        }
        if let Some(bytes) = self.find_pixmap(stem) {
            return bytes;
        }
        if let Some(bytes) = self.find_root_icon(stem) {
            return bytes;
        }
        if let Some(bytes) = self.find_svg("hicolor", stem) {
            return bytes;
        }
        for theme in &self.themes {
            if self.preferred.contains(theme) {
                continue;
            }
            if let Some(bytes) = self.find_png(theme, stem) {
                return bytes;
            }
        }
        for theme in &self.themes {
            if self.preferred.contains(theme) {
                continue;
            }
            if let Some(bytes) = self.find_svg(theme, stem) {
                return bytes;
            }
        }
        self.find_alt(stem).unwrap_or_default()
    }

    fn find_root_icon(&self, stem: &str) -> Option<Vec<u8>> {
        let png_name = format!("{stem}.png");
        let svg_name = format!("{stem}.svg");
        for base in &self.bases {
            if let Some(bytes) = load_icon_file(&base.join(&png_name), false) {
                return Some(bytes);
            }
            if let Some(bytes) = load_icon_file(&base.join(&svg_name), true) {
                return Some(bytes);
            }
        }
        None
    }

    fn load_direct(name: &str) -> Option<Vec<u8>> {
        let path = Path::new(name);
        if !path.is_absolute() {
            return None;
        }
        let svg = path.extension().and_then(|ext| ext.to_str()) == Some("svg");
        load_icon_file(path, svg)
    }

    fn find_png(&self, theme: &str, stem: &str) -> Option<Vec<u8>> {
        let file = format!("{stem}.png");
        for size in SIZES {
            for base in &self.bases {
                let path = base.join(theme).join(size).join("apps").join(&file);
                if let Some(bytes) = load_icon_file(&path, false) {
                    return Some(bytes);
                }
            }
        }
        None
    }

    fn find_pixmap(&self, stem: &str) -> Option<Vec<u8>> {
        for dir in &self.pixmaps {
            let png = dir.join(format!("{stem}.png"));
            if let Some(bytes) = load_icon_file(&png, false) {
                return Some(bytes);
            }
            let svg = dir.join(format!("{stem}.svg"));
            if let Some(bytes) = load_icon_file(&svg, true) {
                return Some(bytes);
            }
        }
        None
    }

    fn find_svg(&self, theme: &str, stem: &str) -> Option<Vec<u8>> {
        let file = format!("{stem}.svg");
        for base in &self.bases {
            let path = base.join(theme).join("scalable").join("apps").join(&file);
            if let Some(bytes) = load_icon_file(&path, true) {
                return Some(bytes);
            }
        }
        None
    }

    /// Themes that put the context before the size (`apps/scalable`, `categories/32`)
    /// and freedesktop contexts other than `apps`.
    ///
    /// The ranked theme list is tried before hicolor, so the current theme wins.
    /// This runs only after the standard `size/apps` lookup misses.
    fn find_alt(&self, stem: &str) -> Option<Vec<u8>> {
        let svg_name = format!("{stem}.svg");
        let symbolic_svg = format!("{stem}-symbolic.svg");
        let png_name = format!("{stem}.png");
        let places: [(&str, bool); 21] = [
            ("apps/scalable", true),
            ("apps/128", true),
            ("apps/64", true),
            ("apps/48", true),
            ("apps/256", true),
            ("apps/512", true),
            ("apps/32", true),
            ("apps/24", true),
            ("apps/22", true),
            ("devices/scalable", true),
            ("categories/32", true),
            ("categories/scalable", true),
            ("places/scalable", true),
            ("actions/24", true),
            ("actions/32", true),
            ("scalable/devices", true),
            ("scalable/categories", true),
            ("scalable/places", true),
            ("48x48/devices", false),
            ("48x48/categories", false),
            ("48x48/places", false),
        ];
        let mut themes: Vec<&str> = self.themes.iter().map(String::as_str).collect();
        themes.push("hicolor");
        for theme in themes {
            for (dir, svg_first) in places {
                let order: [(&str, bool); 3] = if svg_first {
                    [(&svg_name, true), (&png_name, false), (&symbolic_svg, true)]
                } else {
                    [(&png_name, false), (&svg_name, true), (&symbolic_svg, true)]
                };
                for (file, svg) in order {
                    if let Some(bytes) = self.find_file(theme, dir, file, svg) {
                        return Some(bytes);
                    }
                }
            }
        }
        None
    }

    fn find_file(&self, theme: &str, dir: &str, file: &str, svg: bool) -> Option<Vec<u8>> {
        for base in &self.bases {
            let path = base.join(theme).join(dir).join(file);
            if let Some(bytes) = load_icon_file(&path, svg) {
                return Some(bytes);
            }
        }
        None
    }
}

fn gtk_icon_theme(home: Option<&Path>) -> Option<String> {
    let home = home?;
    for rel in [
        ".config/gtk-4.0/settings.ini",
        ".config/gtk-3.0/settings.ini",
    ] {
        let Ok(text) = fs::read_to_string(home.join(rel)) else {
            continue;
        };
        for raw in text.lines() {
            let Some((key, value)) = raw.split_once('=') else {
                continue;
            };
            if key.trim() != "gtk-icon-theme-name" {
                continue;
            }
            let theme = value.trim().trim_matches('"');
            if !theme.is_empty() {
                return Some(theme.to_owned());
            }
        }
    }
    None
}

fn theme_inherits(bases: &[PathBuf], current: Option<&str>) -> Vec<String> {
    let Some(first) = current.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    let mut queue = vec![first.to_owned()];
    let mut seen = Vec::new();
    let mut i = 0;
    while i < queue.len() && seen.len() < 12 {
        let theme = queue[i].clone();
        i += 1;
        if seen.contains(&theme) || theme == "hicolor" {
            continue;
        }
        seen.push(theme.clone());
        for base in bases {
            let Ok(text) = fs::read_to_string(base.join(&theme).join("index.theme")) else {
                continue;
            };
            for parent in parse_inherits(&text) {
                if !seen.contains(&parent) && !queue.contains(&parent) {
                    queue.push(parent);
                }
            }
            break;
        }
    }
    seen
}

fn parse_inherits(text: &str) -> Vec<String> {
    let mut in_section = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line == "[Icon Theme]";
            continue;
        }
        if !in_section {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == "Inherits" {
            return v
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
        }
    }
    Vec::new()
}

fn list_themes(bases: &[PathBuf], preferred: &[String]) -> Vec<String> {
    let mut names = BTreeSet::new();
    for base in bases {
        let Ok(entries) = fs::read_dir(base) else {
            continue;
        };
        for entry in entries.flatten() {
            if !fs::metadata(entry.path()).is_ok_and(|meta| meta.is_dir()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "hicolor" || name == "default" || name.starts_with('.') {
                continue;
            }
            names.insert(name);
        }
    }
    let mut themes: Vec<String> = names.into_iter().collect();
    themes.sort_by(|left, right| {
        theme_rank(left, preferred)
            .cmp(&theme_rank(right, preferred))
            .then(left.cmp(right))
    });
    themes
}

fn theme_rank(name: &str, preferred: &[String]) -> u8 {
    if let Some(pos) = preferred.iter().position(|t| t == name) {
        return u8::try_from(pos).unwrap_or(10);
    }
    match name {
        "Adwaita" | "breeze" | "Papirus" => 20,
        _ if !name.contains('-') => 30,
        _ => 40,
    }
}

thread_local! {
    static RASTERS: Cell<u32> = const { Cell::new(0) };
}

struct CachedIcon {
    mtime: u64,
    len: u64,
    png: Vec<u8>,
}

fn icon_cache() -> &'static Mutex<HashMap<PathBuf, CachedIcon>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedIcon>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// PNG bytes for one icon file. A repeated path with the same mtime and length
/// is not parsed again. `usvg` warns on ordinary theme SVGs, so parsing is quiet.
fn load_icon_file(path: &Path, svg: bool) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > READ_CAP {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|modified| modified.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|age| age.as_secs())?;
    let len = meta.len();
    let mut cache = icon_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cached) = cache.get(path)
        && cached.mtime == mtime
        && cached.len == len
    {
        return (!cached.png.is_empty()).then(|| cached.png.clone());
    }
    let bytes = fs::read(path).ok()?;
    let previous = log::max_level();
    log::set_max_level(log::LevelFilter::Error);
    let fitted = if svg {
        raster_svg(&bytes)
    } else {
        fit_png(&bytes)
    };
    log::set_max_level(previous);
    cache.insert(
        path.to_path_buf(),
        CachedIcon {
            mtime,
            len,
            png: fitted.clone(),
        },
    );
    (!fitted.is_empty()).then_some(fitted)
}

fn raster_svg(bytes: &[u8]) -> Vec<u8> {
    RASTERS.with(|count| count.set(count.get().saturating_add(1)));
    let Ok(tree) = resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default()) else {
        return Vec::new();
    };
    let size = tree.size();
    let width = size.width();
    let height = size.height();
    if width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let scale = (48.0 / width).min(48.0 / height);
    let tx = (48.0 - width * scale) / 2.0;
    let ty = (48.0 - height * scale) / 2.0;
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(48, 48) else {
        return Vec::new();
    };
    let transform = resvg::tiny_skia::Transform::from_translate(tx, ty).pre_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let Ok(png) = pixmap.encode_png() else {
        return Vec::new();
    };
    fit_png(&png)
}

/// Keeps a PNG that already fits, or redraws a smaller one.
fn fit_png(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() <= ICON_MAX && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return bytes.to_vec();
    }
    let Ok(image) = image::load_from_memory(bytes) else {
        return Vec::new();
    };
    for edge in [48_u32, 32, 24] {
        let scaled = image.thumbnail(edge, edge);
        let mut out = Vec::new();
        if scaled
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .is_ok()
            && out.len() <= ICON_MAX
        {
            return out;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(path: &Path, image: image::RgbaImage) {
        image::DynamicImage::ImageRgba8(image)
            .save(path)
            .expect("write png");
    }

    #[test]
    fn loads_a_user_png_and_rasterizes_svg() {
        let home = tempfile::tempdir().expect("temp");
        let png_dir = home.path().join(".local/share/icons/hicolor/48x48/apps");
        fs::create_dir_all(&png_dir).expect("png dir");
        let svg_dir = home.path().join(".local/share/icons/hicolor/scalable/apps");
        fs::create_dir_all(&svg_dir).expect("svg dir");

        write_png(
            &png_dir.join("lockin-demo.png"),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([0x58, 0x65, 0xF2, 0xFF])),
        );
        fs::write(
            svg_dir.join("lockin-demo-svg.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="rgb(88,101,242)"/></svg>"#,
        )
        .expect("write svg");

        let index = IconIndex::discover(Some(home.path()));
        let png = index.load("lockin-demo");
        assert!(png.starts_with(b"\x89PNG"), "png icon");
        assert!(png.len() <= ICON_MAX);
        let svg = index.load("lockin-demo-svg");
        assert!(svg.starts_with(b"\x89PNG"), "svg became png");
        assert!(svg.len() <= ICON_MAX);
        assert_eq!(index.load("lockin-missing"), Vec::<u8>::new());
        let before = RASTERS.with(Cell::get);
        assert_eq!(index.load("lockin-demo-svg"), svg);
        assert_eq!(RASTERS.with(Cell::get), before);
    }

    #[test]
    fn loads_large_hicolor_pngs_and_context_first_themes() {
        let home = tempfile::tempdir().expect("temp");
        let big = home.path().join(".local/share/icons/hicolor/512x512/apps");
        let mid = home.path().join(".local/share/icons/hicolor/48x48/apps");
        let themed = home.path().join(".local/share/icons/Fancy/apps/scalable");
        let category = home.path().join(".local/share/icons/Fancy/categories/32");
        fs::create_dir_all(&big).expect("512 dir");
        fs::create_dir_all(&mid).expect("48 dir");
        fs::create_dir_all(&themed).expect("theme dir");
        fs::create_dir_all(&category).expect("category dir");

        write_png(
            &mid.join("both.png"),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255])),
        );
        write_png(
            &big.join("both.png"),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255])),
        );
        write_png(
            &big.join("wide.png"),
            image::RgbaImage::from_pixel(8, 8, image::Rgba([4, 5, 6, 255])),
        );
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="rgb(88,101,242)"/></svg>"#;
        fs::write(themed.join("tool.svg"), svg).expect("theme svg");
        fs::write(category.join("printer.svg"), svg).expect("category svg");

        let index = IconIndex::discover(Some(home.path()));
        let preferred = fs::read(mid.join("both.png")).expect("read 48");
        assert_eq!(index.load("both"), preferred);
        let wide = index.load("wide");
        assert!(wide.starts_with(b"\x89PNG"));
        assert!(wide.len() <= ICON_MAX);
        assert!(index.load("tool").starts_with(b"\x89PNG"));
        assert!(index.load("printer").starts_with(b"\x89PNG"));
    }

    #[test]
    fn shrinks_a_large_png() {
        let mut image = image::RgbaImage::new(96, 96);
        for (index, pixel) in image.pixels_mut().enumerate() {
            let byte = u8::try_from(index % 251).unwrap_or(1);
            *pixel = image::Rgba([byte, byte.wrapping_mul(3), byte.wrapping_mul(7), 255]);
        }
        let dynamic = image::DynamicImage::ImageRgba8(image);
        let mut raw = Vec::new();
        dynamic
            .write_to(&mut Cursor::new(&mut raw), image::ImageFormat::Png)
            .expect("encode");
        assert!(
            raw.len() > ICON_MAX,
            "fixture should exceed the cap, got {}",
            raw.len()
        );
        let fitted = fit_png(&raw);
        assert!(fitted.starts_with(b"\x89PNG"));
        assert!(fitted.len() <= ICON_MAX);
    }

    #[test]
    fn follows_symlinks_legacy_dot_icons_inherits_and_large_png() {
        let home = tempfile::tempdir().expect("temp");
        let real_theme = home.path().join(".icons/ChildTheme/apps/128");
        fs::create_dir_all(&real_theme).expect("child");
        let parent_dir = home
            .path()
            .join(".local/share/icons/ParentTheme/48x48/apps");
        fs::create_dir_all(&parent_dir).expect("parent");
        fs::write(
            home.path().join(".icons/ChildTheme/index.theme"),
            "[Icon Theme]\nName=ChildTheme\nInherits=ParentTheme,hicolor\n",
        )
        .expect("index.theme");

        let config_gtk4 = home.path().join(".config/gtk-4.0");
        fs::create_dir_all(&config_gtk4).expect("gtk dir");
        fs::write(
            config_gtk4.join("settings.ini"),
            "[Settings]\ngtk-icon-theme-name=LinkedTheme\n",
        )
        .expect("settings");

        #[cfg(unix)]
        std::os::unix::fs::symlink(
            home.path().join(".icons/ChildTheme"),
            home.path().join(".icons/LinkedTheme"),
        )
        .expect("symlink");

        let mut big_img = image::RgbaImage::new(512, 512);
        for (i, px) in big_img.pixels_mut().enumerate() {
            let x = i % 512;
            let y = i / 512;
            let v = u8::try_from((x.wrapping_mul(37) ^ y.wrapping_mul(91) ^ i) % 256).unwrap_or(0);
            *px = image::Rgba([v, v.wrapping_mul(5), v.wrapping_mul(11), 255]);
        }
        let big_png_path = home
            .path()
            .join(".local/share/icons/ParentTheme/48x48/apps/big-app.png");
        image::DynamicImage::ImageRgba8(big_img)
            .save(&big_png_path)
            .expect("encode big");
        assert!(
            fs::metadata(&big_png_path).expect("meta").len() > 256 * 1024,
            "fixture should exceed previous 256 KiB cap"
        );
        write_png(
            &parent_dir.join("inherited-app.png"),
            image::RgbaImage::from_pixel(16, 16, image::Rgba([10, 20, 30, 255])),
        );
        fs::write(
            real_theme.join("child-app.svg"),
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48"><rect width="48" height="48" fill="rgb(10,120,200)"/></svg>"#,
        )
        .expect("svg");

        let index = IconIndex::discover(Some(home.path()));
        assert!(index.load("child-app").starts_with(b"\x89PNG"));
        assert!(index.load("inherited-app").starts_with(b"\x89PNG"));
        let big_loaded = index.load("big-app");
        assert!(big_loaded.starts_with(b"\x89PNG"));
        assert!(big_loaded.len() <= ICON_MAX);
    }
}
