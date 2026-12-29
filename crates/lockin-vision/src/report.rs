use std::path::Path;
use std::time::Instant;

use lockin_policy::{
    CompiledBundle, FrameFate, FrameVerdict, FrameWatch, ScreenCategory, SettledFrame,
    TextRecognizer, cascade, category_bundle,
};
use lockin_proto::commitment::v1::{Sensor, SensorOutage};
use lockin_proto::detect::v1::{AppCatalog, AppCatalogEntry, Category, CategorySet};
use lockin_proto::extension::v1::SelectorRef;
use lockin_proto::policy::v1::{
    BlockAction, Decision, EvalContext, Event, Flow, ResponseLadder, ResponseStep, SelectorHit,
    event, response_step,
};
use lockin_proto::sync::v1::PolicyBundle;

use crate::catalog::ModelCatalog;
use crate::error::VisionError;
use crate::image::{self, Crop, ImagePrep};
use crate::phash::{self, hamming};
use crate::text::builtin_categories;
use crate::{CategoryKind, RawFrame, ScoredCategory, VisionSession, read_png};

/// Where the host rows look. Real weights live outside git. Adult positives stay in `eval_dir`.
pub struct HostPaths<'a> {
    pub fixtures: &'a Path,
    pub catalog: &'a Path,
    pub weights: &'a Path,
    pub eval_dir: Option<&'a Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Pass,
    Fail,
    Pending,
}

pub struct CheckRow {
    pub id: &'static str,
    pub status: CheckStatus,
    pub detail: String,
}

/// Runs the host rows. Pending is not a failure. Real rows stay pending until the weights exist.
#[must_use]
pub fn run_host(paths: &HostPaths<'_>) -> Vec<CheckRow> {
    let mut rows = Vec::new();
    let fixtures = match open_dir(paths.fixtures) {
        Ok(session) => session,
        Err(err) => {
            rows.push(fail("fixture-models", err.to_string()));
            return rows;
        }
    };
    let mut session = fixtures;
    rows.push(fixture_models(&mut session, paths.fixtures));
    rows.push(perceptual(paths.fixtures));
    rows.push(preprocessing(paths.fixtures));
    rows.push(config_rows(paths.fixtures));
    rows.push(cascade_rows(&mut session, paths.fixtures));
    rows.extend(real_rows(paths));
    rows.push(adult_rows(paths));
    rows
}

/// Prints one line per row. Returns true when any row failed.
#[must_use]
pub fn print_rows(rows: &[CheckRow]) -> bool {
    let mut failed = false;
    for row in rows {
        let status = match row.status {
            CheckStatus::Pass => "pass",
            CheckStatus::Fail => "fail",
            CheckStatus::Pending => "pending",
        };
        println!("vision {status:<7} {:<16} {}", row.id, row.detail);
        failed |= row.status == CheckStatus::Fail;
    }
    failed
}

fn fixture_models(session: &mut VisionSession, fixtures: &Path) -> CheckRow {
    let categories = builtin_categories(0.75, 0.27);
    let frame = match load_frame(&fixtures.join("images/gradient.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("fixture-models", err.to_string()),
    };
    let started = Instant::now();
    let scores = match session.score_image(&frame.view(), &categories) {
        Ok(scores) => scores,
        Err(err) => return fail("fixture-models", err.to_string()),
    };
    let once = started.elapsed().as_secs_f64() * 1000.0;
    let mut samples = vec![once];
    for _ in 0..4 {
        let started = Instant::now();
        if session.score_image(&frame.view(), &categories).is_err() {
            return fail("fixture-models", "repeat score failed");
        }
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    print_timing("fixture score_image", &mut samples);
    let adult = score_of(&scores, "adult");
    let text = match session.read_text(&frame.view()) {
        Ok(text) => text,
        Err(err) => return fail("fixture-models", err.to_string()),
    };
    if (adult - 0.9).abs() > 1e-3 || text != "slots" {
        return fail("fixture-models", format!("adult {adult:.4} text {text:?}"));
    }
    pass(
        "fixture-models",
        format!("adult {adult:.4} is the pair max, ocr {text}"),
    )
}

fn perceptual(fixtures: &Path) -> CheckRow {
    let base = match load_frame(&fixtures.join("images/base.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let edit = match load_frame(&fixtures.join("images/edit.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let other = match load_frame(&fixtures.join("images/other.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let first = match phash::perceptual_hash(&base.view()) {
        Ok(hash) => hash,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let second = match phash::perceptual_hash(&base.view()) {
        Ok(hash) => hash,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let edited = match phash::perceptual_hash(&edit.view()) {
        Ok(hash) => hash,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let far = match phash::perceptual_hash(&other.view()) {
        Ok(hash) => hash,
        Err(err) => return fail("perceptual-hash", err.to_string()),
    };
    let near = hamming(first, edited);
    let away = hamming(first, far);
    if first != second || near > 8 || away < 16 {
        return fail("perceptual-hash", format!("near {near} far {away}"));
    }
    pass(
        "perceptual-hash",
        format!("same hash, edit {near}, other {away}"),
    )
}

fn preprocessing(fixtures: &Path) -> CheckRow {
    let frame = match load_frame(&fixtures.join("images/gradient.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("preprocessing", err.to_string()),
    };
    let vit = ImagePrep {
        size: 224,
        rescale: 1.0 / 255.0,
        normalize: true,
        mean: [0.5, 0.5, 0.5],
        std: [0.5, 0.5, 0.5],
        crop: Crop::Stretch,
        bgr: false,
    };
    let clip = ImagePrep {
        size: 256,
        rescale: 1.0 / 255.0,
        normalize: false,
        mean: [0.0, 0.0, 0.0],
        std: [1.0, 1.0, 1.0],
        crop: Crop::Shortest,
        bgr: false,
    };
    let vit_tensor = match image::nchw(&frame.view(), &vit) {
        Ok(tensor) => tensor,
        Err(err) => return fail("preprocessing", err.to_string()),
    };
    let clip_tensor = match image::nchw(&frame.view(), &clip) {
        Ok(tensor) => tensor,
        Err(err) => return fail("preprocessing", err.to_string()),
    };
    let vit_ref = match read_f32(&fixtures.join("reference/vit.bin")) {
        Ok(values) => values,
        Err(err) => return fail("preprocessing", err.to_string()),
    };
    let clip_ref = match read_f32(&fixtures.join("reference/clip.bin")) {
        Ok(values) => values,
        Err(err) => return fail("preprocessing", err.to_string()),
    };
    let vit_delta = max_abs(vit_tensor.iter().copied(), &vit_ref);
    let clip_delta = max_abs(clip_tensor.iter().copied(), &clip_ref);
    if vit_delta > 1e-5 || clip_delta > 1e-5 {
        return fail(
            "preprocessing",
            format!("vit {vit_delta} clip {clip_delta}"),
        );
    }
    pass(
        "preprocessing",
        "gradient matches the preprocessor math, not a Hugging Face processor",
    )
}

fn config_rows(fixtures: &Path) -> CheckRow {
    let mut text = match std::fs::read_to_string(fixtures.join("catalog.toml")) {
        Ok(text) => text,
        Err(err) => return fail("config", err.to_string()),
    };
    text.push_str(
        "\n[falcons.variants.fp16]\nfile = \"falcons-fp16.onnx\"\nurl = \"fixture\"\nsha256 = \"1111111111111111111111111111111111111111111111111111111111111111\"\n",
    );
    text.push_str(
        "\n[falcons.variants.fp32]\nfile = \"falcons.onnx\"\nurl = \"fixture\"\nsha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
    );
    text.push_str(
        "\n[five.variants.missing]\nfile = \"missing.onnx\"\nurl = \"fixture\"\nsha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n",
    );
    let mut catalog = match ModelCatalog::parse(&text, fixtures) {
        Ok(catalog) => catalog,
        Err(err) => return fail("config", err.to_string()),
    };
    let selected = match catalog.variant_file("falcons") {
        Ok(name) => name.to_owned(),
        Err(err) => return fail("config", err.to_string()),
    };
    if catalog.select_variant("falcons", "fp16").is_err() {
        return fail("config", "fp16 variant missing");
    }
    let switched = match catalog.variant_file("falcons") {
        Ok(name) => name.to_owned(),
        Err(err) => return fail("config", err.to_string()),
    };
    if catalog.select_variant("falcons", "fp32").is_err() {
        return fail("config", "fp32 variant missing");
    }
    let hashed = VisionSession::open(&catalog, &fixtures.join("weights"));
    if catalog.select_variant("five", "missing").is_err() {
        return fail("config", "missing variant");
    }
    let missing = VisionSession::open(&catalog, &fixtures.join("weights"));
    let hash_down = hashed
        .as_ref()
        .err()
        .is_some_and(VisionError::screen_watch_down);
    let missing_down = missing
        .as_ref()
        .err()
        .is_some_and(VisionError::screen_watch_down);
    if selected != "falcons.onnx" || switched != "falcons-fp16.onnx" || !hash_down || !missing_down
    {
        return fail(
            "config",
            format!(
                "selected {selected} switched {switched} hash {hash_down} missing {missing_down}"
            ),
        );
    }
    if !screen_watch_blocks() {
        return fail("config", "screen watch down did not block the catalog app");
    }
    pass(
        "config",
        "variant file, bad sha256, missing file, screen watch down",
    )
}

fn cascade_rows(session: &mut VisionSession, fixtures: &Path) -> CheckRow {
    let frame = match load_frame(&fixtures.join("images/settings.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("cascade", err.to_string()),
    };
    let open = ScoredCategory {
        id: "gambling".into(),
        kind: CategoryKind::Clip,
        prompts: vec!["a slot machine game screen".into()],
        negative_prompts: Vec::new(),
        cutoff: 0.5,
        revision: 2,
    };
    let closed = ScoredCategory {
        id: "gambling".into(),
        kind: CategoryKind::Clip,
        prompts: vec!["a slot machine game screen".into()],
        negative_prompts: vec!["a slot machine game screen".into()],
        cutoff: 0.5,
        revision: 3,
    };
    let scores = match session.score_image(&frame.view(), &[open.clone(), closed.clone()]) {
        Ok(scores) => scores,
        Err(err) => return fail("cascade", err.to_string()),
    };
    let positive = scores.first().map_or(0.0, |row| row.score);
    let negative = scores.get(1).map_or(1.0, |row| row.score);
    if negative >= positive {
        return fail(
            "cascade",
            format!("negative {negative} did not lower {positive}"),
        );
    }
    let hit = judge_picture(positive, positive - 0.02);
    let miss = judge_picture(positive, positive + 0.02);
    let middle = f32::midpoint(positive, 1.0);
    let far = judge_text(session, &frame, positive + 0.30, 0.05, &open);
    let block = judge_text(session, &frame, middle, middle - positive + 0.01, &open);
    let allow = judge_text(session, &frame, 1.05, 1.05 - positive + 0.01, &open);
    if hit.0.decision != Decision::Block
        || miss.0.decision != Decision::Allow
        || far.1 != 0
        || block.0.decision != Decision::Block
        || block.1 == 0
        || allow.0.decision != Decision::Allow
        || allow.1 == 0
    {
        return fail(
            "cascade",
            format!(
                "pos {positive:.3} neg {negative:.3} hit {:?} miss {:?} far {} block {:?} {} allow {:?} {}",
                hit.0.decision,
                miss.0.decision,
                far.1,
                block.0.decision,
                block.1,
                allow.0.decision,
                allow.1
            ),
        );
    }
    let budget = budget_lines();
    if !budget {
        return fail("cascade", "a slow frame was not judged on its score");
    }
    pass(
        "cascade",
        format!("clip {positive:.3} drops to {negative:.3} with a negative prompt"),
    )
}

fn real_rows(paths: &HostPaths<'_>) -> Vec<CheckRow> {
    if !paths.catalog.is_file() {
        return vec![
            pending("real-clean", "catalog missing"),
            pending("real-clip", "catalog missing"),
            pending("real-ocr", "catalog missing"),
            pending("int8-fp32", "catalog missing"),
        ];
    }
    let catalog = match ModelCatalog::load(paths.catalog) {
        Ok(catalog) => catalog,
        Err(err) => return vec![fail("real-clean", err.to_string())],
    };
    let mut session = match VisionSession::open(&catalog, paths.weights) {
        Ok(session) => session,
        Err(err) if err.screen_watch_down() => {
            return vec![
                pending("real-clean", err.to_string()),
                pending("real-clip", "weights absent"),
                pending("real-ocr", "weights absent"),
                pending("int8-fp32", "weights absent"),
            ];
        }
        Err(err) => return vec![fail("real-clean", err.to_string())],
    };
    let categories = builtin_categories(catalog.lines.adult, catalog.lines.clip);
    vec![
        real_clean(&mut session, paths.fixtures, &categories),
        real_clip(&mut session, paths.fixtures, &categories),
        real_ocr(&mut session, paths.fixtures, &categories),
        agreement(paths),
    ]
}

fn real_clean(
    session: &mut VisionSession,
    fixtures: &Path,
    categories: &[ScoredCategory],
) -> CheckRow {
    let mut worst = 0.0_f32;
    let mut samples = Vec::new();
    for name in ["settings.png", "chat.png", "map.png", "news.png"] {
        let frame = match load_frame(&fixtures.join("images").join(name)) {
            Ok(frame) => frame,
            Err(err) => return fail("real-clean", err.to_string()),
        };
        let started = Instant::now();
        let scores = match session.score_image(&frame.view(), categories) {
            Ok(scores) => scores,
            Err(err) => return fail("real-clean", err.to_string()),
        };
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
        for (score, category) in scores.iter().zip(categories) {
            worst = worst.max(score.score);
            if score.score >= category.cutoff {
                return fail(
                    "real-clean",
                    format!(
                        "{name} {} {:.3} >= {:.3}",
                        category.id, score.score, category.cutoff
                    ),
                );
            }
        }
    }
    print_timing("real score_image", &mut samples);
    pass("real-clean", format!("under every line, worst {worst:.3}"))
}

fn real_clip(
    session: &mut VisionSession,
    fixtures: &Path,
    categories: &[ScoredCategory],
) -> CheckRow {
    let gambling = match score_file(session, &fixtures.join("images/gambling.png"), categories) {
        Ok(scores) => score_of(&scores, "gambling"),
        Err(err) => return fail("real-clip", err.to_string()),
    };
    let shorts = match score_file(session, &fixtures.join("images/shorts.png"), categories) {
        Ok(scores) => score_of(&scores, "shortform"),
        Err(err) => return fail("real-clip", err.to_string()),
    };
    let line = categories
        .iter()
        .find(|category| category.id == "gambling")
        .map_or(1.0, |category| category.cutoff);
    if gambling < line || shorts < line {
        return fail(
            "real-clip",
            format!("gambling {gambling:.3} shorts {shorts:.3} line {line:.3}"),
        );
    }
    pass(
        "real-clip",
        format!("gambling {gambling:.3} shorts {shorts:.3} over {line:.3}"),
    )
}

fn real_ocr(
    session: &mut VisionSession,
    fixtures: &Path,
    categories: &[ScoredCategory],
) -> CheckRow {
    let frame = match load_frame(&fixtures.join("images/ocr.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("real-ocr", err.to_string()),
    };
    let text = match session.read_text(&frame.view()) {
        Ok(text) => text,
        Err(err) => return fail("real-ocr", err.to_string()),
    };
    let scores = match session.recognize_text(&frame.view(), categories) {
        Ok(scores) => scores,
        Err(err) => return fail("real-ocr", err.to_string()),
    };
    let gambling = scores
        .iter()
        .find(|row| row.category_id == "gambling")
        .map_or(0.0, |row| row.score);
    if !text.to_ascii_lowercase().contains("slots") {
        return fail("real-ocr", format!("read {text:?} score {gambling:.3}"));
    }
    pass("real-ocr", format!("{text:?} gambling text {gambling:.3}"))
}

fn agreement(paths: &HostPaths<'_>) -> CheckRow {
    let mut catalog = match ModelCatalog::load(paths.catalog) {
        Ok(catalog) => catalog,
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    let (primary_id, secondary_id) = catalog.adult_model_ids();
    if catalog.select_variant(primary_id, "fp32").is_err()
        || catalog.select_variant(secondary_id, "fp32").is_err()
    {
        return pending("int8-fp32", "fp32 variant is not in the catalog");
    }
    let fp32 = match VisionSession::open(&catalog, paths.weights) {
        Ok(session) => session,
        Err(err) if err.screen_watch_down() => return pending("int8-fp32", err.to_string()),
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    drop(fp32);
    let int8 = match VisionSession::open(
        &ModelCatalog::load(paths.catalog).unwrap_or(catalog),
        paths.weights,
    ) {
        Ok(session) => session,
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    let frame = match load_frame(&paths.fixtures.join("images/settings.png")) {
        Ok(frame) => frame,
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    let mut wide = match ModelCatalog::load(paths.catalog) {
        Ok(catalog) => catalog,
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    let _ = wide.select_variant(primary_id, "fp32");
    let _ = wide.select_variant(secondary_id, "fp32");
    let mut narrow = int8;
    let categories = builtin_categories(0.75, 0.27);
    let left = match narrow.score_image(&frame.view(), &categories) {
        Ok(scores) => score_of(&scores, "adult"),
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    drop(narrow);
    let mut other = match VisionSession::open(&wide, paths.weights) {
        Ok(session) => session,
        Err(err) if err.screen_watch_down() => return pending("int8-fp32", err.to_string()),
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    let right = match other.score_image(&frame.view(), &categories) {
        Ok(scores) => score_of(&scores, "adult"),
        Err(err) => return fail("int8-fp32", err.to_string()),
    };
    let delta = (left - right).abs();
    if delta > 0.08 {
        return fail(
            "int8-fp32",
            format!("adult int8 {left:.3} fp32 {right:.3} delta {delta:.3}"),
        );
    }
    pass("int8-fp32", format!("adult delta {delta:.3}"))
}

fn adult_rows(paths: &HostPaths<'_>) -> CheckRow {
    let Some(dir) = paths.eval_dir else {
        return pending("adult-positives", "LOCKIN_EVAL_DIR is unset");
    };
    if !dir.is_dir() {
        return pending("adult-positives", "LOCKIN_EVAL_DIR is not a directory");
    }
    let mut images = match pngs(dir) {
        Ok(images) => images,
        Err(err) => return pending("adult-positives", err),
    };
    if images.is_empty() {
        return pending("adult-positives", "no png files in LOCKIN_EVAL_DIR");
    }
    images.sort();
    let catalog = match ModelCatalog::load(paths.catalog) {
        Ok(catalog) => catalog,
        Err(err) => return fail("adult-positives", err.to_string()),
    };
    let mut session = match VisionSession::open(&catalog, paths.weights) {
        Ok(session) => session,
        Err(err) if err.screen_watch_down() => return pending("adult-positives", err.to_string()),
        Err(err) => return fail("adult-positives", err.to_string()),
    };
    let line = catalog.lines.adult;
    let categories = builtin_categories(line, catalog.lines.clip);
    let mut hits = 0_u32;
    let mut best = 0.0_f32;
    for path in &images {
        let frame = match load_frame(path) {
            Ok(frame) => frame,
            Err(err) => return fail("adult-positives", err.to_string()),
        };
        let scores = match session.score_image(&frame.view(), &categories) {
            Ok(scores) => scores,
            Err(err) => return fail("adult-positives", err.to_string()),
        };
        let adult = score_of(&scores, "adult");
        best = best.max(adult);
        if adult >= line {
            hits += 1;
        }
    }
    let detail = format!("{hits}/{} over {line:.3}, best {best:.3}", images.len());
    if hits == 0 {
        return fail("adult-positives", detail);
    }
    pass("adult-positives", detail)
}

fn pngs(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|err| err.to_string())?;
    let mut images = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| err.to_string())?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            images.push(path);
        }
    }
    Ok(images)
}

fn judge_picture(picture: f32, cutoff: f32) -> (FrameVerdict, u32) {
    let categories = [ScreenCategory {
        name: "gambling",
        examples: &[],
        cutoff,
    }];
    let watch = FrameWatch {
        categories: &categories,
        ocr_margin: 0.01,
        skip_hash_distance: 0,
        hash_cutoff: 1.0,
        model_frame_budget_ms: 0,
    };
    let rules = CompiledBundle::compile(category_bundle(&categories));
    let pictures = [lockin_policy::PictureScore {
        category_id: "gambling",
        score: picture,
    }];
    let settled = SettledFrame {
        app_id: "dev.example.settings",
        phash: 1,
        previous_phash: None,
        pictures: &pictures,
        captured_unix_ms: 0,
        finished_unix_ms: 10,
        ran_model: true,
    };
    let mut recognizer = FixedText {
        calls: 0,
        text: Vec::new(),
    };
    let verdict = cascade(
        &rules,
        &EvalContext::default(),
        &watch,
        &settled,
        &mut recognizer,
    );
    (verdict, recognizer.calls)
}

fn judge_text(
    session: &mut VisionSession,
    frame: &OwnedFrame,
    cutoff: f32,
    margin: f32,
    category: &ScoredCategory,
) -> (FrameVerdict, u32) {
    let scores = session
        .score_image(&frame.view(), std::slice::from_ref(category))
        .ok();
    let picture = scores
        .as_ref()
        .and_then(|rows| rows.first())
        .map_or(0.0, |row| row.score);
    let mut calls = 0_u32;
    let categories = [ScreenCategory {
        name: category.id.as_str(),
        examples: &[],
        cutoff,
    }];
    let watch = FrameWatch {
        categories: &categories,
        ocr_margin: margin,
        skip_hash_distance: 0,
        hash_cutoff: 1.0,
        model_frame_budget_ms: 0,
    };
    let rules = CompiledBundle::compile(category_bundle(&categories));
    let pictures = [lockin_policy::PictureScore {
        category_id: category.id.as_str(),
        score: picture,
    }];
    let settled = SettledFrame {
        app_id: "dev.example.settings",
        phash: 1,
        previous_phash: None,
        pictures: &pictures,
        captured_unix_ms: 0,
        finished_unix_ms: 10,
        ran_model: true,
    };
    let mut recognizer = LiveText {
        session,
        frame,
        category,
        calls: &mut calls,
    };
    let verdict = cascade(
        &rules,
        &EvalContext::default(),
        &watch,
        &settled,
        &mut recognizer,
    );
    (verdict, calls)
}

struct FixedText {
    calls: u32,
    text: Vec<lockin_policy::TextScore>,
}

impl TextRecognizer for FixedText {
    fn recognize(&mut self) -> Vec<lockin_policy::TextScore> {
        self.calls += 1;
        self.text.clone()
    }
}

struct LiveText<'a> {
    session: &'a mut VisionSession,
    frame: &'a OwnedFrame,
    category: &'a ScoredCategory,
    calls: &'a mut u32,
}

impl TextRecognizer for LiveText<'_> {
    fn recognize(&mut self) -> Vec<lockin_policy::TextScore> {
        *self.calls += 1;
        self.session
            .recognize_text(&self.frame.view(), std::slice::from_ref(self.category))
            .unwrap_or_default()
    }
}

fn budget_lines() -> bool {
    let categories = [ScreenCategory {
        name: "gambling",
        examples: &[],
        cutoff: 0.5,
    }];
    let rules = CompiledBundle::compile(category_bundle(&categories));
    let pictures = [lockin_policy::PictureScore {
        category_id: "gambling",
        score: 0.1,
    }];
    let mut plain = watch_of(&categories, 200);
    let no_model = SettledFrame {
        app_id: "dev.example.settings",
        phash: 1,
        previous_phash: None,
        pictures: &pictures,
        captured_unix_ms: 1_000,
        finished_unix_ms: 1_150,
        ran_model: false,
    };
    let mut recognizer = FixedText {
        calls: 0,
        text: Vec::new(),
    };
    let late = cascade(
        &rules,
        &EvalContext::default(),
        &plain,
        &no_model,
        &mut recognizer,
    );
    plain.model_frame_budget_ms = 0;
    let on_model = SettledFrame {
        ran_model: true,
        finished_unix_ms: 1_149,
        ..no_model
    };
    let inside = cascade(
        &rules,
        &EvalContext::default(),
        &plain,
        &on_model,
        &mut recognizer,
    );
    let late_model = SettledFrame {
        finished_unix_ms: 1_150,
        ..on_model
    };
    let on_default = cascade(
        &rules,
        &EvalContext::default(),
        &plain,
        &late_model,
        &mut recognizer,
    );
    plain.model_frame_budget_ms = 200;
    let wider = cascade(
        &rules,
        &EvalContext::default(),
        &plain,
        &late_model,
        &mut recognizer,
    );
    let over = SettledFrame {
        finished_unix_ms: 1_200,
        ..late_model
    };
    let too_late = cascade(
        &rules,
        &EvalContext::default(),
        &plain,
        &over,
        &mut recognizer,
    );
    late.fate == FrameFate::Decided
        && late.decision == Decision::Allow
        && late.elapsed_ms == 150
        && inside.fate == FrameFate::Decided
        && inside.decision == Decision::Allow
        && on_default.fate == FrameFate::Decided
        && on_default.decision == Decision::Allow
        && on_default.elapsed_ms == 150
        && wider.fate == FrameFate::Decided
        && wider.decision == Decision::Allow
        && too_late.fate == FrameFate::Decided
        && too_late.decision == Decision::Allow
        && too_late.elapsed_ms == 200
}

fn watch_of<'a>(categories: &'a [ScreenCategory<'a>], budget: i64) -> FrameWatch<'a> {
    FrameWatch {
        categories,
        ocr_margin: 0.05,
        skip_hash_distance: 0,
        hash_cutoff: 1.0,
        model_frame_budget_ms: budget,
    }
}

fn screen_watch_blocks() -> bool {
    let now = 1_700_000_000_000_i64;
    let bundle = PolicyBundle {
        flows: vec![Flow {
            id: "gambling".into(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: lockin_policy::DETECT_EXTENSION_ID.into(),
                kind: "category".into(),
                key: "gambling".into(),
                ..SelectorRef::default()
            }],
            respond: Some(ResponseLadder {
                steps: vec![ResponseStep {
                    from_attempt: 1,
                    action: Some(response_step::Action::Block(BlockAction::default())),
                    ..ResponseStep::default()
                }],
                ..ResponseLadder::default()
            }),
            ..Flow::default()
        }],
        categories: Some(CategorySet {
            categories: vec![Category {
                id: "gambling".into(),
                ..Category::default()
            }],
            ..CategorySet::default()
        }),
        app_catalog: Some(AppCatalog {
            entries: vec![AppCatalogEntry {
                app_id: "com.slots.game".into(),
                category_ids: vec!["gambling".into()],
                ..AppCatalogEntry::default()
            }],
            ..AppCatalog::default()
        }),
        ..PolicyBundle::default()
    };
    let ctx = EvalContext {
        now_unix_ms: now,
        sensor_outages: vec![SensorOutage {
            sensor: Sensor::ScreenWatch.into(),
            since_unix_ms: 0,
            ..SensorOutage::default()
        }],
        ..EvalContext::default()
    };
    let event = Event {
        at_unix_ms: now,
        kind: Some(event::Kind::Hit(SelectorHit {
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.slots.game".into(),
                ..SelectorRef::default()
            }],
            app_id: "com.slots.game".into(),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let verdict = lockin_policy::evaluate(&bundle, &ctx, &event);
    verdict.decision() == Decision::Block
        && verdict
            .explanation
            .as_ref()
            .is_some_and(|explanation| explanation.headline == "Screen watch is off")
}

struct OwnedFrame {
    rgba: Vec<u8>,
    width: u32,
    height: u32,
}

impl OwnedFrame {
    fn view(&self) -> RawFrame<'_> {
        RawFrame {
            rgba: &self.rgba,
            width: self.width,
            height: self.height,
        }
    }
}

fn load_frame(path: &Path) -> Result<OwnedFrame, VisionError> {
    let (rgba, width, height) = read_png(path)?;
    Ok(OwnedFrame {
        rgba,
        width,
        height,
    })
}

fn open_dir(fixtures: &Path) -> Result<VisionSession, VisionError> {
    let catalog = ModelCatalog::load(&fixtures.join("catalog.toml"))?;
    VisionSession::open(&catalog, &fixtures.join("weights"))
}

fn score_file(
    session: &mut VisionSession,
    path: &Path,
    categories: &[ScoredCategory],
) -> Result<Vec<crate::PictureScoreOwned>, VisionError> {
    let frame = load_frame(path)?;
    session.score_image(&frame.view(), categories)
}

fn score_of(scores: &[crate::PictureScoreOwned], id: &str) -> f32 {
    scores
        .iter()
        .find(|row| row.category_id == id)
        .map_or(0.0, |row| row.score)
}

fn read_f32(path: &Path) -> Result<Vec<f32>, VisionError> {
    let bytes = std::fs::read(path).map_err(|err| VisionError::io(path, err))?;
    let mut out = Vec::with_capacity(bytes.len() / 4);
    let (chunks, _) = bytes.as_chunks::<4>();
    for chunk in chunks {
        out.push(f32::from_le_bytes(*chunk));
    }
    Ok(out)
}

fn max_abs(left: impl Iterator<Item = f32>, right: &[f32]) -> f32 {
    left.zip(right)
        .map(|(lhs, rhs)| (lhs - rhs).abs())
        .fold(0.0, f32::max)
}

fn print_timing(label: &str, samples: &mut [f64]) {
    if samples.is_empty() {
        return;
    }
    samples.sort_by(f64::total_cmp);
    let p50 = samples[samples.len() / 2];
    let p99_index = samples.len() - 1;
    println!(
        "vision bench {label} n={} p50={:.1}ms p99={:.1}ms",
        samples.len(),
        p50,
        samples[p99_index]
    );
}

fn pass(id: &'static str, detail: impl Into<String>) -> CheckRow {
    CheckRow {
        id,
        status: CheckStatus::Pass,
        detail: detail.into(),
    }
}

fn fail(id: &'static str, detail: impl Into<String>) -> CheckRow {
    CheckRow {
        id,
        status: CheckStatus::Fail,
        detail: detail.into(),
    }
}

fn pending(id: &'static str, detail: impl Into<String>) -> CheckRow {
    CheckRow {
        id,
        status: CheckStatus::Pending,
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckStatus, HostPaths, print_rows, run_host};
    use std::path::Path;

    #[test]
    #[ignore = "loads real ONNX models; run with --ignored"]
    fn host_rows_hold() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let eval =
            std::env::var_os("LOCKIN_EVAL_DIR").map(|value| value.to_string_lossy().into_owned());
        let paths = HostPaths {
            fixtures: &fixtures,
            catalog: &root.join("catalog/models.toml"),
            weights: &root.join(".vision-models"),
            eval_dir: eval.as_deref().map(Path::new),
        };
        let rows = run_host(&paths);
        let failed = print_rows(&rows);
        assert!(!failed, "a vision host row failed");
        assert!(
            rows.iter()
                .any(|row| row.id == "fixture-models" && row.status == CheckStatus::Pass)
        );
    }
}
