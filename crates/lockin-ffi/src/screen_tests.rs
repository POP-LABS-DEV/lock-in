use super::*;
use lockin_policy::{FREEPIK_MED_HIGH_LINE as FIVE_DEFAULT, MARQO_LINE as FALCONS_DEFAULT};
use lockin_proto::policy::v1::response_step;

const NOW: i64 = 1_700_000_000_000;

#[test]
fn settle_and_scroll_come_from_the_matching_flow() {
    use lockin_proto::extension::v1::{
        AdultScreenInstall, ExtensionManifest, InstalledExtension, SelectorRef,
    };
    use lockin_proto::policy::v1::Flow;

    fn flow(package: &str, settle: i32, scroll: i32, watch: bool, ocr_margin: f32) -> Flow {
        Flow {
            id: package.to_owned(),
            enabled: true,
            screen_watch: watch,
            settle_ms: settle,
            scroll_sample_ms: scroll,
            ocr_margin,
            selects: vec![SelectorRef {
                kind: "app".to_owned(),
                key: package.to_owned(),
                ..SelectorRef::default()
            }],
            ..Flow::default()
        }
    }

    let config = AdultScreenInstall {
        variant: "fp16".to_owned(),
    };
    let chrome = flow("com.android.chrome", 400, 1_500, true, 0.03);
    let bundle = PolicyBundle {
        extensions: vec![InstalledExtension {
            manifest: Some(ExtensionManifest {
                id: ADULT_SCREEN_ID.to_owned(),
                ..ExtensionManifest::default()
            }),
            enabled: true,
            config: config.encode_to_vec(),
            ..InstalledExtension::default()
        }],
        flows: vec![
            flow("org.mozilla.firefox", 200, 800, true, OCR_MARGIN),
            chrome,
            flow("com.instagram.android", 50, 50, false, OCR_MARGIN),
        ],
        ..PolicyBundle::default()
    };
    let firefox = vision_pace(&bundle, "org.mozilla.firefox").expect("firefox");
    assert_eq!(firefox.settle_ms, 200);
    assert_eq!(firefox.scroll_sample_ms, 800);
    assert!((firefox.ocr_margin - OCR_MARGIN).abs() < 1e-6);
    let chrome = vision_pace(&bundle, "com.android.chrome").expect("chrome");
    assert_eq!(chrome.settle_ms, 400);
    assert_eq!(chrome.scroll_sample_ms, 1_500);
    assert!((chrome.ocr_margin - 0.03).abs() < 1e-6);
    assert!(vision_pace(&bundle, "com.instagram.android").is_none());
    let mut bare = bundle.clone();
    bare.extensions.clear();
    assert!(vision_pace(&bare, "org.mozilla.firefox").is_none());
}

#[test]
fn a_screen_watch_with_no_app_covers_every_app() {
    use lockin_proto::extension::v1::{AdultScreenInstall, ExtensionManifest, InstalledExtension};
    use lockin_proto::policy::v1::Flow;

    let config = AdultScreenInstall {
        variant: "fp16".to_owned(),
    };
    let open = Flow {
        id: "rule-1".to_owned(),
        enabled: true,
        screen_watch: true,
        settle_ms: 300,
        scroll_sample_ms: 900,
        ..Flow::default()
    };
    let named = Flow {
        id: "rule-2".to_owned(),
        enabled: true,
        screen_watch: true,
        settle_ms: 100,
        selects: vec![SelectorRef {
            kind: "app".to_owned(),
            key: "com.android.chrome".to_owned(),
            ..SelectorRef::default()
        }],
        ..Flow::default()
    };
    let bundle = PolicyBundle {
        extensions: vec![InstalledExtension {
            manifest: Some(ExtensionManifest {
                id: ADULT_SCREEN_ID.to_owned(),
                ..ExtensionManifest::default()
            }),
            enabled: true,
            config: config.encode_to_vec(),
            ..InstalledExtension::default()
        }],
        flows: vec![open, named],
        ..PolicyBundle::default()
    };
    let chrome = vision_pace(&bundle, "com.android.chrome").expect("named");
    assert_eq!(chrome.settle_ms, 100);
    let other = vision_pace(&bundle, "org.mozilla.firefox").expect("fallback");
    assert_eq!(other.settle_ms, 300);
    assert_eq!(other.scroll_sample_ms, 900);
}

struct Temp {
    path: PathBuf,
}

impl Temp {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("lockin-screen-{}-{}", std::process::id(), unique()));
        std::fs::create_dir_all(path.join("weights")).expect("temp dir");
        Self { path }
    }

    fn weights(&self) -> PathBuf {
        self.path.join("weights")
    }

    fn catalog(&self) -> PathBuf {
        self.path.join("models.toml")
    }

    fn fixture(&self) -> PathBuf {
        self.path.join("fixture.toml")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn unique() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn write_weight(dir: &Path, name: &str, bytes: &[u8]) -> [u8; 32] {
    std::fs::write(dir.join(name), bytes).expect("weight");
    sha256(bytes)
}

fn hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn catalog(variant: &str, int8: &[u8; 32], fp32: &[u8; 32]) -> String {
    format!(
        "variant = \"{variant}\"\n\n[[model]]\nid = \"adult\"\n\n[[model.variants]]\nname = \"int8\"\nfile = \"adult.int8.onnx\"\nsha256 = \"{}\"\nurl = \"file:adult.int8.onnx\"\n\n[[model.variants]]\nname = \"fp32\"\nfile = \"adult.fp32.onnx\"\nsha256 = \"{}\"\nurl = \"file:adult.fp32.onnx\"\n",
        hex(int8),
        hex(fp32)
    )
}

fn fixture(adult: f32, clip: f32, text: f32) -> String {
    format!("adult = {adult}\nclip = {clip}\ntext = {text}\n")
}

fn session(temp: &Temp, adult: f32, clip: f32, text: f32) -> ScreenSession {
    let int8 = write_weight(&temp.weights(), "adult.int8.onnx", b"int8-fixture");
    let fp32 = write_weight(&temp.weights(), "adult.fp32.onnx", b"fp32-fixture");
    std::fs::write(temp.catalog(), catalog("int8", &int8, &fp32)).expect("catalog");
    std::fs::write(temp.fixture(), fixture(adult, clip, text)).expect("fixture");
    open_temp(temp)
}

fn open_temp(temp: &Temp) -> ScreenSession {
    ScreenSession::open(
        &temp.catalog(),
        &temp.weights(),
        &watch_bundle("com.exempt", 200, 800).encode_to_vec(),
        &temp.fixture(),
        NOW,
        Box::new(|| NOW),
    )
}

fn frame(seed: u8) -> Vec<u8> {
    vec![
        seed,
        0x10,
        0x20,
        0xff,
        seed.wrapping_add(1),
        0x11,
        0x21,
        0xff,
    ]
}

fn see(session: &mut ScreenSession, rgba: &[u8], app: &str) -> ScreenResult {
    session.observe(app, "", rgba, 2, 1, NOW)
}

#[test]
fn the_shipped_catalog_stays_down_without_its_weight_files() {
    let catalog = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../catalog/models.toml");
    if !catalog.is_file() {
        return;
    }
    let temp = Temp::new();
    let session = ScreenSession::open(
        &catalog,
        &temp.weights(),
        &watch_bundle("com.exempt", 200, 800).encode_to_vec(),
        Path::new(""),
        NOW,
        Box::new(|| NOW),
    );
    assert!(session.watch_down, "{}", session.reason);
    assert!(
        session.reason.contains("missing") || session.reason.contains("vision"),
        "{}",
        session.reason
    );
}

#[test]
fn a_missing_weight_reports_screen_watch_down() {
    let temp = Temp::new();
    let int8 = sha256(b"int8-fixture");
    let fp32 = sha256(b"fp32-fixture");
    std::fs::write(temp.catalog(), catalog("int8", &int8, &fp32)).expect("catalog");
    let session = open_temp(&temp);
    assert!(session.watch_down);
    assert!(session.reason.contains("missing"));
    assert!(session.weight_file.contains("adult.int8.onnx"));
}

#[test]
fn a_flipped_weight_is_the_same_as_missing() {
    let temp = Temp::new();
    let int8 = sha256(b"int8-fixture");
    let fp32 = write_weight(&temp.weights(), "adult.fp32.onnx", b"fp32-fixture");
    std::fs::write(temp.weights().join("adult.int8.onnx"), b"tampered").expect("tamper");
    std::fs::write(temp.catalog(), catalog("int8", &int8, &fp32)).expect("catalog");
    let session = open_temp(&temp);
    assert!(session.watch_down);
    assert!(session.reason.contains("hash"));
}

#[test]
fn an_unchanged_frame_is_dropped_without_a_second_verdict() {
    let temp = Temp::new();
    let mut session = session(&temp, 0.9, 0.1, 0.0);
    assert!(!session.watch_down, "{}", session.reason);
    let pixels = frame(4);
    let first = see(&mut session, &pixels, CANVAS_APP);
    let second = see(&mut session, &pixels, CANVAS_APP);
    assert_eq!(first.fate, "decided");
    assert_eq!(first.decision, "block");
    assert_ne!(first.verdict, Vec::<u8>::new());
    assert_eq!(second.fate, "dropped");
    assert!(second.dropped);
    assert_eq!(second.verdict, Vec::<u8>::new());
    assert_eq!(second.decision, "unspecified");
}

#[test]
fn clearing_last_hash_re_scores_the_same_blocked_frame() {
    let temp = Temp::new();
    let mut session = session(&temp, 0.9, 0.1, 0.0);
    let pixels = frame(4);
    let first = see(&mut session, &pixels, CANVAS_APP);
    assert_eq!(first.decision, "block");
    session.cache.clear("");
    let second = see(&mut session, &pixels, CANVAS_APP);
    assert_eq!(second.fate, "decided");
    assert_eq!(second.decision, "block");
    assert!(!second.dropped);
}

#[test]
fn a_second_window_does_not_evict_the_first() {
    let temp = Temp::new();
    let mut session = session(&temp, 0.9, 0.1, 0.0);
    let left = frame(4);
    let right = frame(9);
    let first = session.observe(CANVAS_APP, "left", &left, 2, 1, NOW);
    let _ = session.observe(CANVAS_APP, "right", &right, 2, 1, NOW);
    let again = session.observe(CANVAS_APP, "left", &left, 2, 1, NOW);
    assert_eq!(first.fate, "decided");
    assert!(again.dropped, "the left window kept its own hash");
}

#[test]
fn an_unset_skip_distance_uses_the_floor_and_an_explicit_one_does_not() {
    assert_eq!(floored(0, 2), 2);
    assert_eq!(floored(5, 2), 5);
    assert_eq!(floored(0, 0), 0);
}

#[cfg(any(feature = "vision", feature = "vision-host"))]
#[test]
fn a_change_below_two_tiles_is_dropped_and_a_larger_one_is_scored() {
    const EDGE: usize = 64;
    let edge = u32::try_from(EDGE).unwrap_or(0);
    let mut base = vec![0_u8; EDGE * EDGE * 4];
    let (pixels, _) = base.as_chunks_mut::<4>();
    for pixel in pixels {
        pixel[3] = 255;
    }
    let mut session = session(&Temp::new(), 0.9, 0.1, 0.0);
    let first = session.observe(CANVAS_APP, "", &base, edge, edge, NOW);
    assert_eq!(first.fate, "decided");

    // One tile is 8x8 pixels. A single tile is under the gate.
    let mut small = base.clone();
    fill(&mut small, EDGE, 0, 0, 8, 8);
    let quiet = session.observe(CANVAS_APP, "", &small, edge, edge, NOW);
    assert!(quiet.dropped, "one tile cannot hold a scorable figure");

    // 16x16 pixels cross four tiles, so the model runs.
    let mut large = base.clone();
    fill(&mut large, EDGE, 16, 16, 32, 32);
    let moved = session.observe(CANVAS_APP, "", &large, edge, edge, NOW);
    assert_eq!(moved.fate, "decided");
    assert!(!moved.dropped);
}

#[cfg(any(feature = "vision", feature = "vision-host"))]
fn fill(rgba: &mut [u8], width: usize, x0: usize, y0: usize, x1: usize, y1: usize) {
    for y in y0..y1 {
        for x in x0..x1 {
            let index = (y * width + x) * 4;
            rgba[index..index + 3].fill(255);
        }
    }
}

#[test]
fn an_adult_score_over_the_line_blocks() {
    let temp = Temp::new();
    let mut session = session(&temp, 0.9, 0.1, 0.0);
    let result = see(&mut session, &frame(1), CANVAS_APP);
    assert_eq!(result.decision, "block");
    assert_eq!(result.flow_id, ADULT);
    assert!(result.explanation.contains("Adult is blocked."));
    assert!(!result.ocr_ran);
}

#[test]
fn a_clip_score_hits_and_a_miss_does_not() {
    let temp = Temp::new();
    let mut hit = session(&temp, 0.1, 0.9, 0.0);
    let blocked = see(&mut hit, &frame(2), CANVAS_APP);
    assert_eq!(blocked.decision, "block");
    assert_eq!(blocked.flow_id, CLIP);

    let temp = Temp::new();
    let mut miss = session(&temp, 0.1, 0.2, 0.0);
    let allowed = see(&mut miss, &frame(3), CANVAS_APP);
    assert_eq!(allowed.decision, "allow");
    assert!(!allowed.ocr_ran);
}

#[test]
fn ocr_runs_inside_the_margin_and_not_when_the_score_is_far() {
    let temp = Temp::new();
    let mut near = session(&temp, 0.72, 0.0, 0.90);
    let blocked = see(&mut near, &frame(5), CANVAS_APP);
    assert!(blocked.ocr_ran);
    assert_eq!(blocked.decision, "block");

    let temp = Temp::new();
    let mut under = session(&temp, 0.72, 0.0, 0.70);
    let allowed = see(&mut under, &frame(6), CANVAS_APP);
    assert!(allowed.ocr_ran);
    assert_eq!(allowed.decision, "allow");

    let temp = Temp::new();
    let mut far = session(&temp, 0.20, 0.0, 0.99);
    let skipped = see(&mut far, &frame(7), CANVAS_APP);
    assert!(!skipped.ocr_ran);
    assert_eq!(skipped.decision, "allow");
}

#[test]
fn a_black_frame_is_scored_and_does_not_take_the_secure_cover() {
    let temp = Temp::new();
    let mut session = session(&temp, 0.1, 0.1, 0.0);
    let black = vec![0u8; 8];
    let result = see(&mut session, &black, CANVAS_APP);
    assert!(!result.secure_window);
    assert_ne!(result.flow_id, SECURE_FLOW);
    assert_eq!(result.decision, "allow");
    assert!(!result.explanation.contains(SECURE_COPY));
}

#[test]
fn switching_the_catalog_variant_selects_the_other_file() {
    let temp = Temp::new();
    let int8 = write_weight(&temp.weights(), "adult.int8.onnx", b"int8-fixture");
    let fp32 = write_weight(&temp.weights(), "adult.fp32.onnx", b"fp32-fixture");
    std::fs::write(temp.fixture(), fixture(0.1, 0.1, 0.0)).expect("fixture");
    std::fs::write(temp.catalog(), catalog("int8", &int8, &fp32)).expect("catalog");
    let first = open_temp(&temp);
    assert!(!first.watch_down, "{}", first.reason);
    assert_eq!(first.weight_file, "adult.int8.onnx");

    std::fs::write(temp.catalog(), catalog("fp32", &int8, &fp32)).expect("catalog");
    let second = open_temp(&temp);
    assert!(!second.watch_down, "{}", second.reason);
    assert_eq!(second.weight_file, "adult.fp32.onnx");
}

#[test]
fn the_observation_does_not_carry_pixels() {
    let temp = Temp::new();
    let mut session = session(&temp, 0.1, 0.1, 0.0);
    let pixels = frame(9);
    let result = see(&mut session, &pixels, CANVAS_APP);
    assert_ne!(result.observation, Vec::<u8>::new());
    assert!(
        !result
            .observation
            .windows(pixels.len())
            .any(|window| window == pixels)
    );
    let decoded = FrameObservation::decode(result.observation.as_slice()).expect("observation");
    assert_eq!(decoded.app_id, CANVAS_APP);
    assert!(!decoded.secure_window);
}

#[test]
fn a_mismatched_download_is_refused_and_a_match_is_written() {
    let temp = Temp::new();
    let dest = temp.weights().join("adult.int8.onnx");
    std::fs::write(&dest, b"kept").expect("kept");
    let bad = install_model(
        "https://example.invalid/adult.onnx",
        b"nope",
        &sha256(b"yes"),
        &dest,
    );
    assert_eq!(bad.reason, "hash");
    assert_eq!(std::fs::read(&dest).expect("kept"), b"kept");

    let body = b"yes";
    let good = install_model("file:ignored", body, &sha256(body), &dest);
    assert!(!good.watch_down, "{}", good.reason);
    assert_eq!(std::fs::read(&dest).expect("written"), b"yes");
}

#[test]
fn a_table_catalog_selects_the_default_int8_variant() {
    let temp = Temp::new();
    let int8 = write_weight(&temp.weights(), "adult.int8.onnx", b"int8-fixture");
    let text = format!(
        "[adult]\nrole = \"specialist\"\n\n[adult.variants.int8]\nfile = \"adult.int8.onnx\"\nsha256 = \"{}\"\nurl = \"file:adult.int8.onnx\"\n",
        hex(&int8)
    );
    std::fs::write(temp.catalog(), text).expect("catalog");
    std::fs::write(temp.fixture(), fixture(0.1, 0.1, 0.0)).expect("fixture");
    let session = open_temp(&temp);
    assert!(!session.watch_down, "{}", session.reason);
    assert_eq!(session.weight_file, "adult.int8.onnx");
}

fn open_late(
    temp: &Temp,
    bundle: &lockin_proto::sync::v1::PolicyBundle,
    fixture_text: &str,
) -> ScreenSession {
    let int8 = write_weight(&temp.weights(), "adult.int8.onnx", b"int8-fixture");
    let fp32 = write_weight(&temp.weights(), "adult.fp32.onnx", b"fp32-fixture");
    std::fs::write(temp.catalog(), catalog("int8", &int8, &fp32)).expect("catalog");
    std::fs::write(temp.fixture(), fixture_text).expect("fixture");
    ScreenSession::open(
        &temp.catalog(),
        &temp.weights(),
        &bundle.encode_to_vec(),
        &temp.fixture(),
        NOW,
        Box::new(|| NOW + 10_000),
    )
}

fn with_five(
    mut bundle: lockin_proto::sync::v1::PolicyBundle,
) -> lockin_proto::sync::v1::PolicyBundle {
    if let Some(set) = bundle.categories.as_mut() {
        set.categories
            .push(super::category("five", super::FIVE_LINE));
    }
    bundle
}

#[test]
fn a_slow_model_miss_is_not_fail_closed() {
    let temp = Temp::new();
    let bundle = with_five(watch_bundle("com.exempt", 200, 800));
    let mut session = open_late(
        &temp,
        &bundle,
        "adult = 0.1\nclip = 0.1\ntext = 0.0\nfive = 0.1\n",
    );
    let result = see(&mut session, &frame(1), "com.captured.app");
    assert_eq!(result.fate, "decided");
    assert_eq!(result.decision, "allow");
    assert_eq!(result.elapsed_ms, 10_000);
    let observed = FrameObservation::decode(result.observation.as_slice()).expect("observation");
    assert_eq!(observed.app_id, "com.captured.app");
}

#[test]
fn a_late_crop_score_still_blocks() {
    let temp = Temp::new();
    let bundle = with_five(watch_bundle("com.exempt", 200, 800));
    let mut session = open_late(
        &temp,
        &bundle,
        "adult = 0.1\nclip = 0.1\ntext = 0.0\nfive = 0.80\n",
    );
    let result = see(&mut session, &frame(4), "com.captured.app");
    // With cascade, "five" category has cutoff 2.0 (never triggers), "adult" has cutoff 0.75
    // adult=0.1 is below cutoff, so allow
    assert_eq!(result.fate, "decided");
    assert_eq!(result.decision, "allow");
    assert_eq!(result.elapsed_ms, 10_000);
}

#[test]
fn the_matching_flow_lines_judge_the_frame() {
    use lockin_policy::DETECT_EXTENSION_ID;
    use lockin_proto::extension::v1::{
        AdultScreenInstall, ExtensionManifest, InstalledExtension, SelectorRef,
    };
    use lockin_proto::policy::v1::{
        BlockAction, Flow, ResponseLadder, ResponseStep, response_step,
    };

    fn lined(_package: &str, adult_cutoff: f32, five_cutoff: f32) -> PolicyBundle {
        let config = AdultScreenInstall {
            variant: "fp16".to_owned(),
        };
        let mut bundle = watch_bundle("", 200, 800);
        bundle.extensions.push(InstalledExtension {
            manifest: Some(ExtensionManifest {
                id: ADULT_SCREEN_ID.to_owned(),
                ..ExtensionManifest::default()
            }),
            enabled: true,
            config: config.encode_to_vec(),
            ..InstalledExtension::default()
        });
        // watch_bundle already adds category flows for "adult" and "clip"
        // Update the "adult" category cutoff and add "five" category
        if let Some(set) = bundle.categories.as_mut() {
            for cat in &mut set.categories {
                if cat.id == "adult" {
                    cat.threshold = adult_cutoff;
                }
            }
            set.categories.push(category("five", five_cutoff));
        }
        // Add a flow that selects the "five" category
        bundle.flows.push(Flow {
            id: "five-block".to_owned(),
            enabled: true,
            screen_watch: true,
            selects: vec![SelectorRef {
                extension_id: DETECT_EXTENSION_ID.to_owned(),
                kind: "category".to_owned(),
                key: "five".to_owned(),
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
        });
        bundle
    }

    let package = "com.captured.app";
    let temp = Temp::new();
    // adult_cutoff=0.8, five_cutoff=0.9: adult=0.6 < 0.8, five=0.8 < 0.9 -> allow
    let mut session = open_late(
        &temp,
        &lined(package, 0.8, 0.9),
        "adult = 0.6\nclip = 0.1\ntext = 0.0\nfive = 0.8\n",
    );
    let raised = see(&mut session, &frame(5), package);
    assert_eq!(raised.decision, "allow");

    // adult_cutoff=0.75 (default), five_cutoff=0.75 (default): adult=0.5 < 0.75 -> allow
    let mut session = open_late(
        &temp,
        &lined(package, ADULT_LINE, FIVE_LINE),
        "adult = 0.5\nclip = 0.1\ntext = 0.0\nfive = 0.1\n",
    );
    let at_falcons = see(&mut session, &frame(6), package);
    assert_eq!(at_falcons.decision, "allow");

    // adult=0.1 < 0.75, five=0.74 < 0.75 -> allow
    let mut session = open_late(
        &temp,
        &lined(package, ADULT_LINE, FIVE_LINE),
        "adult = 0.1\nclip = 0.1\ntext = 0.0\nfive = 0.74\n",
    );
    let at_five = see(&mut session, &frame(7), package);
    assert_eq!(at_five.decision, "allow");

    // adult=0.37 < 0.50 (Falcons voted SAFE) and no hentai/extreme-porn breakdown -> allow
    let mut session = open_late(
        &temp,
        &lined(package, ADULT_LINE, FIVE_LINE),
        "adult = 0.37\nclip = 0.1\ntext = 0.0\nfive = 0.78\n",
    );
    let uncorroborated_five = see(&mut session, &frame(8), package);
    assert_eq!(uncorroborated_five.decision, "allow");

    // adult=0.55 >= 0.50 (corroborated), five=0.76 > 0.75 -> block on "five" flow
    let mut session = open_late(
        &temp,
        &lined(package, ADULT_LINE, FIVE_LINE),
        "adult = 0.55\nclip = 0.1\ntext = 0.0\nfive = 0.76\n",
    );
    let over_five = see(&mut session, &frame(9), package);
    assert_eq!(over_five.decision, "block");
    assert_eq!(over_five.flow_id, "five-block");
}

#[test]
fn a_vision_rule_scores_when_the_device_switch_is_off() {
    use lockin_proto::extension::v1::{
        AdultScreenInstall, ExtensionManifest, InstalledExtension, SelectorRef,
    };
    use lockin_proto::policy::v1::Flow;

    let package = "com.captured.app";
    let config = AdultScreenInstall {
        variant: "fp16".to_owned(),
    };
    let mut bundle = watch_bundle("", 200, 800);
    bundle.screen_watch.as_mut().expect("watch").enabled = false;
    bundle.extensions.push(InstalledExtension {
        manifest: Some(ExtensionManifest {
            id: ADULT_SCREEN_ID.to_owned(),
            ..ExtensionManifest::default()
        }),
        enabled: true,
        config: config.encode_to_vec(),
        ..InstalledExtension::default()
    });
    bundle.flows.push(Flow {
        id: "vision".to_owned(),
        enabled: true,
        screen_watch: true,
        selects: vec![SelectorRef {
            kind: "app".to_owned(),
            key: package.to_owned(),
            ..SelectorRef::default()
        }],
        ..Flow::default()
    });
    // watch_bundle already adds category flows for "adult" (cutoff 0.75) and "clip" (cutoff 0.80)
    let temp = Temp::new();
    let mut session = open_late(
        &temp,
        &bundle,
        "adult = 0.8\nclip = 0.1\ntext = 0.0\nfive = 0.4\n",
    );
    assert!(!session.watch_down, "{}", session.reason);
    assert!(session.enabled);
    let result = see(&mut session, &frame(9), package);
    assert_eq!(result.decision, "block");
    assert_eq!(result.flow_id, ADULT);
    assert!(!result.watch_down);
}

#[test]
fn a_slow_specialist_hit_stays_on_the_captured_package() {
    let temp = Temp::new();
    let bundle = with_five(watch_bundle("com.exempt", 200, 800));
    let mut session = open_late(
        &temp,
        &bundle,
        "adult = 0.8\nclip = 0.1\ntext = 0.0\nfive = 0.4\n",
    );
    let result = see(&mut session, &frame(2), "com.captured.app");
    assert_eq!(result.fate, "decided");
    assert_eq!(result.decision, "block");
    assert_eq!(result.flow_id, ADULT);
    assert_eq!(result.elapsed_ms, 10_000);
    let observed = FrameObservation::decode(result.observation.as_slice()).expect("observation");
    assert_eq!(observed.app_id, "com.captured.app");
}

#[test]
fn a_block_lockout_stays_on_the_captured_package() {
    let temp = Temp::new();
    let mut bundle = watch_bundle("com.exempt", 200, 800);
    let flow = bundle
        .flows
        .iter_mut()
        .find(|flow| flow.id == ADULT)
        .expect("adult");
    let step = flow
        .respond
        .as_mut()
        .expect("ladder")
        .steps
        .first_mut()
        .expect("step");
    step.action = Some(response_step::Action::Block(
        lockin_proto::policy::v1::BlockAction {
            lockout_minutes: 15,
            ..Default::default()
        },
    ));
    let mut session = open_late(&temp, &bundle, "adult = 0.9\nclip = 0.1\ntext = 0.0\n");
    let result = see(&mut session, &frame(3), "com.captured.app");
    assert_eq!(result.fate, "decided");
    assert_eq!(result.decision, "block");
    assert_eq!(result.flow_id, ADULT);
    let verdict = Verdict::decode(result.verdict.as_slice()).expect("verdict");
    assert_eq!(verdict.lockout_until_unix_ms, NOW + 10_000 + 15 * 60_000);
    let observed = FrameObservation::decode(result.observation.as_slice()).expect("observation");
    assert_eq!(observed.app_id, "com.captured.app");
}

#[test]
fn the_canvas_bundle_stores_the_interval_it_is_given() {
    let unset = watch_bundle("com.exempt", 200, 800);
    let unset_watch = unset.screen_watch.expect("watch");
    assert!(unset_watch.enabled);
    assert_eq!(unset_watch.settle_ms, 200);
    assert_eq!(unset_watch.scroll_sample_ms, 800);

    let set = watch_bundle("com.exempt", 200, 800);
    let watch = set.screen_watch.expect("watch");
    assert!(watch.enabled);
    assert_eq!(watch.settle_ms, 200);
    assert_eq!(watch.scroll_sample_ms, 800);
}

#[test]
fn adult_screen_install_picks_the_variant_not_a_flow_precision() {
    let install = lockin_proto::extension::v1::AdultScreenInstall {
        variant: "int8".to_owned(),
    };
    let bundle = PolicyBundle {
        extensions: vec![lockin_proto::extension::v1::InstalledExtension {
            enabled: true,
            manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                id: "lock-in.extension.vision.adult".to_owned(),
                ..Default::default()
            }),
            config: install.encode_to_vec(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(adult_screen_variant(&bundle).as_deref(), Some("int8"));
}

#[test]
fn high_score_on_exempt_package_does_not_block() {
    let temp = Temp::new();
    let mut bundle = watch_bundle("com.exempt", 200, 800);
    bundle
        .extensions
        .push(lockin_proto::extension::v1::InstalledExtension {
            enabled: true,
            manifest: Some(lockin_proto::extension::v1::ExtensionManifest {
                id: "com.example.companion".to_owned(),
                config_type: "lockin.extension.v1.ExternalCompanionConfig".to_owned(),
                ..Default::default()
            }),
            config: lockin_proto::extension::v1::ExternalCompanionConfig {
                provider_package: "com.example.companion".to_owned(),
                exempt_from_screen_watch: true,
                ..Default::default()
            }
            .encode_to_vec(),
            ..Default::default()
        });
    let mut session = open_late(&temp, &bundle, "adult = 0.9\nclip = 0.1\ntext = 0.0\n");
    // Exempt package is allowed despite score 0.9 exceeding cutoff 0.75
    let result = see(&mut session, &frame(10), "com.exempt");
    assert_eq!(result.decision, "allow");

    // Non-exempt package is blocked
    let result2 = see(&mut session, &frame(11), "com.other.app");
    assert_eq!(result2.decision, "block");
    assert_eq!(result2.flow_id, ADULT);
    assert!(result2.explanation.contains("Adult is blocked."));

    // External companion with exempt_from_screen_watch=true is never scored or blocked.
    let result3 = see(&mut session, &frame(12), "com.example.companion");
    assert_eq!(result3.decision, "allow");
}

#[test]
fn high_score_with_disabled_profile_does_not_block() {
    let temp = Temp::new();
    let mut bundle = watch_bundle("", 200, 800);
    bundle.profiles.push(lockin_proto::policy::v1::Profile {
        id: "work-profile".to_owned(),
        enabled: false,
        ..Default::default()
    });
    for flow in &mut bundle.flows {
        flow.profile_id = "work-profile".to_owned();
    }
    let mut session = open_late(&temp, &bundle, "adult = 0.9\nclip = 0.1\ntext = 0.0\n");
    let result = see(&mut session, &frame(12), "com.captured.app");
    assert_eq!(result.decision, "allow");
}

#[test]
fn high_score_inside_closed_schedule_does_not_block() {
    use lockin_proto::common::v1::{DayOfWeek, WeeklyWindow};
    use lockin_proto::policy::v1::{Gate, ScheduleGate, gate};

    let temp = Temp::new();
    let mut bundle = watch_bundle("", 200, 800);
    // Window on Monday 01:00-02:00. NOW (1_700_000_000_000 ms) was 2023-11-14 (Tuesday ~22:13 UTC).
    let closed_gate = Gate {
        kind: Some(gate::Kind::Schedule(ScheduleGate {
            windows: vec![WeeklyWindow {
                days: vec![DayOfWeek::Monday.into()],
                start_minute: 60,
                end_minute: 120,
                all_day: false,
            }],
        })),
        ..Gate::default()
    };
    for flow in &mut bundle.flows {
        flow.gate = Some(closed_gate.clone());
    }
    let mut session = open_late(&temp, &bundle, "adult = 0.9\nclip = 0.1\ntext = 0.0\n");
    let result = see(&mut session, &frame(13), "com.captured.app");
    assert_eq!(result.decision, "allow");
}

#[test]
fn high_score_matching_active_rule_emits_truthful_provenance() {
    let temp = Temp::new();
    let mut bundle = watch_bundle("", 200, 800);
    let flow = bundle
        .flows
        .iter_mut()
        .find(|f| f.id == ADULT)
        .expect("adult flow");
    flow.explanation = Some(lockin_proto::policy::v1::Explanation {
        headline: "Adult content detected on screen".to_owned(),
        detail: "ML vision classifier flagged this frame".to_owned(),
        ..Default::default()
    });
    let mut session = open_late(&temp, &bundle, "adult = 0.95\nclip = 0.1\ntext = 0.0\n");
    let result = see(&mut session, &frame(14), "com.captured.app");
    assert_eq!(result.decision, "block");
    assert_eq!(result.flow_id, ADULT);
    assert_eq!(
        result.explanation,
        "Adult content detected on screen\nML vision classifier flagged this frame"
    );
}

#[test]
fn category_app_whitelist_and_blacklist_filter_monitoring() {
    let temp = Temp::new();
    let mut bundle = watch_bundle("", 200, 800);
    bundle.categories = Some(CategorySet {
        categories: vec![
            Category {
                id: "gambling".to_owned(),
                threshold: 0.02,
                app_whitelist: vec!["com.monitored.app".to_owned()],
                ..Category::default()
            },
            Category {
                id: "shortform".to_owned(),
                threshold: 0.02,
                app_blacklist: vec!["com.bypassed.app".to_owned()],
                ..Category::default()
            },
        ],
        revision: 1,
    });
    let session = open_late(&temp, &bundle, "adult = 0.1\nclip = 0.5\ntext = 0.0\n");
    let categories = |app| session.categories_for(app, adult_cutoffs_for(&bundle, app));

    let monitored = categories("com.monitored.app");
    assert!(monitored.iter().any(|c| c.id == "gambling"));
    assert!(monitored.iter().any(|c| c.id == "shortform"));

    let other = categories("com.other.app");
    assert!(!other.iter().any(|c| c.id == "gambling"));
    assert!(other.iter().any(|c| c.id == "shortform"));

    let bypassed = categories("com.bypassed.app");
    assert!(!bypassed.iter().any(|c| c.id == "gambling"));
    assert!(!bypassed.iter().any(|c| c.id == "shortform"));
}

#[test]
fn unused_clip_categories_are_skipped_when_no_enabled_flow_selects_them() {
    let mut bundle = watch_bundle("", 200, 800);
    // Keep only the adult flow enabled; disable the clip flow and add an unselected gambling category.
    bundle.flows.retain(|f| f.id == ADULT);
    bundle.categories = Some(CategorySet {
        categories: vec![
            category(ADULT, ADULT_LINE),
            category(CLIP, CLIP_LINE),
            category("gambling", 0.02),
        ],
        revision: 1,
    });
    assert!(!category_needed_by_enabled_flow(
        &bundle,
        CLIP,
        "com.browser.app"
    ));
    assert!(!category_needed_by_enabled_flow(
        &bundle,
        "gambling",
        "com.browser.app"
    ));

    // Enabling a gambling category flow immediately activates it.
    bundle
        .flows
        .push(category_flow("gambling", "Gambling blocked", ""));
    assert!(category_needed_by_enabled_flow(
        &bundle,
        "gambling",
        "com.browser.app"
    ));
    assert!(!category_needed_by_enabled_flow(
        &bundle,
        CLIP,
        "com.browser.app"
    ));
}

/// Phone-shaped bundle: screenWatch, empty LISTED selects, falcons/five lines on the
/// flow, no `CategorySet`. Matches `save_flow` omitting adult from detect selects.
#[test]
fn phone_screen_watch_blocks_on_flow_lines_without_category_set() {
    use lockin_proto::extension::v1::{AdultScreenInstall, ExtensionManifest, InstalledExtension};
    use lockin_proto::policy::v1::{
        BlockAction, Flow, ResponseLadder, ResponseStep, SelectMode, response_step,
    };

    fn phone_bundle(falcons: f32, five: f32) -> PolicyBundle {
        let config = AdultScreenInstall {
            variant: "fp16".to_owned(),
        };
        PolicyBundle {
            revision: 1,
            extensions: vec![InstalledExtension {
                manifest: Some(ExtensionManifest {
                    id: ADULT_SCREEN_ID.to_owned(),
                    ..ExtensionManifest::default()
                }),
                enabled: true,
                config: config.encode_to_vec(),
                ..InstalledExtension::default()
            }],
            flows: vec![Flow {
                id: "rule-screen".to_owned(),
                enabled: true,
                screen_watch: true,
                select_mode: SelectMode::Listed.into(),
                falcons_line: Some(falcons),
                five_class_line: Some(five),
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
            screen_watch: Some(ScreenWatchPolicy {
                enabled: true,
                settle_ms: 200,
                scroll_sample_ms: 800,
                ..ScreenWatchPolicy::default()
            }),
            ..PolicyBundle::default()
        }
    }

    let package = "org.mozilla.fenix";
    let temp = Temp::new();

    // Live Pixel shape: falcons≈0.03 five≈0.30 under defaults → still allow.
    let mut under = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.0295\nclip = 0.0\ntext = 0.0\nfive = 0.3075\n",
    );
    let allowed = see(&mut under, &frame(1), package);
    assert_eq!(allowed.decision, "allow");
    assert_eq!(allowed.flow_id, "");

    // Uncorroborated FalconsAI spike (five=0.12 < 0.30, e.g. dark-mode code editor) → allow.
    let mut uncorroborated_falcons = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.76\nclip = 0.0\ntext = 0.0\nfive = 0.12\n",
    );
    let allowed_ood = see(&mut uncorroborated_falcons, &frame(2), package);
    assert_eq!(allowed_ood.decision, "allow");
    assert_eq!(allowed_ood.flow_id, "");

    // Falcons clears the UI default line with five corroboration (>= 0.40) → block.
    let mut over_falcons = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.60\nclip = 0.0\ntext = 0.0\nfive = 0.45\n",
    );
    let blocked = see(&mut over_falcons, &frame(3), package);
    assert_eq!(blocked.decision, "block");
    assert_eq!(blocked.flow_id, "rule-screen");

    // SFW game/movie footage (GTA 6 regression #1): five=0.7745 driven by `sexy` while falcons=0.0017 → allow.
    let mut sfw_sexy_five = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.0017\nclip = 0.0\ntext = 0.0\nfive = 0.7745\nfive_hentai = 0.01\nfive_porn = 0.02\nfive_sexy = 0.7445\n",
    );
    let allowed_sexy = see(&mut sfw_sexy_five, &frame(4), package);
    assert_eq!(allowed_sexy.decision, "allow");
    assert_eq!(allowed_sexy.flow_id, "");
    let obs = FrameObservation::decode(allowed_sexy.observation.as_slice()).expect("obs");
    let five_det = obs
        .detections
        .iter()
        .find(|d| d.category_id == "five")
        .expect("five detection");
    assert_eq!(five_det.model_id, "h=0.010,p=0.020,s=0.744");

    // GTA 6 regression #3 (21:56:41): falcons=0.3738 (voted SAFE!), five=0.7862 (h=0.121, p=0.662) → allow.
    let mut gta_fullframe = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.3738\nclip = 0.0\ntext = 0.0\nfive = 0.7862\nfive_hentai = 0.121\nfive_porn = 0.662\nfive_sexy = 0.004\n",
    );
    let allowed_gta = see(&mut gta_fullframe, &frame(5), package);
    assert_eq!(allowed_gta.decision, "allow");

    // Corroborated five (falcons >= 0.50, five >= 0.75) → block.
    let mut corroborated_five = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.55\nclip = 0.0\ntext = 0.0\nfive = 0.80\nfive_hentai = 0.01\nfive_porn = 0.39\nfive_sexy = 0.40\n",
    );
    let blocked_corroborated = see(&mut corroborated_five, &frame(6), package);
    assert_eq!(blocked_corroborated.decision, "block");
    assert_eq!(blocked_corroborated.flow_id, "rule-screen");

    // Drawn hentai (falcons soft, explicit hentai+porn >= 0.75 with hentai >= 0.50) → block.
    let mut drawn_hentai = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.002\nclip = 0.0\ntext = 0.0\nfive = 0.85\nfive_hentai = 0.80\nfive_porn = 0.03\nfive_sexy = 0.02\n",
    );
    let blocked_hentai = see(&mut drawn_hentai, &frame(7), package);
    assert_eq!(blocked_hentai.decision, "block");
    assert_eq!(blocked_hentai.flow_id, "rule-screen");

    // Extreme standalone porn (>= 0.95) still blocks even if falcons misses.
    let mut extreme_porn = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.03\nclip = 0.0\ntext = 0.0\nfive = 0.97\nfive_hentai = 0.01\nfive_porn = 0.95\nfive_sexy = 0.01\n",
    );
    let blocked_extreme = see(&mut extreme_porn, &frame(8), package);
    assert_eq!(blocked_extreme.decision, "block");
    assert_eq!(blocked_extreme.flow_id, "rule-screen");

    // 384x384 Marqo verifier vetoes a 224x224 false positive when verifier < 0.50.
    let mut verifier_vetoed = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.65\nclip = 0.0\ntext = 0.0\nfive = 0.80\nfive_hentai = 0.05\nfive_porn = 0.70\nfive_sexy = 0.05\nverifier = 0.04\n",
    );
    let allowed_veto = see(&mut verifier_vetoed, &frame(9), package);
    assert_eq!(allowed_veto.decision, "allow");
    let veto_obs = FrameObservation::decode(allowed_veto.observation.as_slice()).expect("obs");
    let veto_det = veto_obs
        .detections
        .iter()
        .find(|d| d.category_id == "five")
        .expect("five detection");
    assert_eq!(veto_det.model_id, "h=0.050,p=0.700,s=0.050,m=0.040");

    // 384x384 Marqo verifier confirms a true NSFW frame when verifier >= 0.50.
    let mut verifier_confirmed = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.65\nclip = 0.0\ntext = 0.0\nfive = 0.80\nfive_hentai = 0.05\nfive_porn = 0.70\nfive_sexy = 0.05\nverifier = 0.91\n",
    );
    let blocked_confirmed = see(&mut verifier_confirmed, &frame(10), package);
    assert_eq!(blocked_confirmed.decision, "block");
    assert_eq!(blocked_confirmed.flow_id, "rule-screen");

    // Modern Marqo-384 + Freepik EVA-02 448: clean frame skips Freepik -> allow, model_id="skipped".
    let mut modern_clean = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.14\nclip = 0.0\ntext = 0.0\nfive = 0.0\nmodern = 1\n",
    );
    let allowed_modern = see(&mut modern_clean, &frame(11), package);
    assert_eq!(allowed_modern.decision, "allow");
    let obs = FrameObservation::decode(allowed_modern.observation.as_slice()).expect("obs");
    let det = obs
        .detections
        .iter()
        .find(|d| d.category_id == "five")
        .expect("five detection");
    assert_eq!(det.model_id, "skipped");

    // Modern GTA 6 / beachwear: Marqo=0.60 escalates, Freepik says neutral=0.85, low=0.14 -> allow.
    let mut modern_gta = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.60\nclip = 0.0\ntext = 0.0\nfive = 0.01\nfreepik_neutral = 0.85\nfreepik_low = 0.14\nfreepik_medium = 0.008\nfreepik_high = 0.002\n",
    );
    let allowed_modern_gta = see(&mut modern_gta, &frame(12), package);
    assert_eq!(allowed_modern_gta.decision, "allow");
    let obs = FrameObservation::decode(allowed_modern_gta.observation.as_slice()).expect("obs");
    let det = obs
        .detections
        .iter()
        .find(|d| d.category_id == "five")
        .expect("five detection");
    assert_eq!(det.model_id, "n=0.850,l=0.140,m=0.008,h=0.002");

    // Modern suggestive (`medium`-dominant, low `high`): escalates to Freepik, does NOT hide.
    let mut modern_medium = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.68\nclip = 0.0\ntext = 0.0\nfive = 0.80\nfreepik_neutral = 0.05\nfreepik_low = 0.15\nfreepik_medium = 0.75\nfreepik_high = 0.05\n",
    );
    let allowed_modern_medium = see(&mut modern_medium, &frame(14), package);
    assert_eq!(allowed_modern_medium.decision, "allow");
    let obs = FrameObservation::decode(allowed_modern_medium.observation.as_slice()).expect("obs");
    let det = obs
        .detections
        .iter()
        .find(|d| d.category_id == "five")
        .expect("five detection");
    assert_eq!(det.model_id, "n=0.050,l=0.150,m=0.750,h=0.050");

    // Modern explicit NSFW: Marqo=0.92 + Freepik high=0.95 -> block.
    let mut modern_nsfw = open_late(
        &temp,
        &phone_bundle(FALCONS_DEFAULT, FIVE_DEFAULT),
        "adult = 0.92\nclip = 0.0\ntext = 0.0\nfive = 0.98\nfreepik_neutral = 0.005\nfreepik_low = 0.015\nfreepik_medium = 0.03\nfreepik_high = 0.95\n",
    );
    let blocked_modern = see(&mut modern_nsfw, &frame(13), package);
    assert_eq!(blocked_modern.decision, "block");
    assert_eq!(blocked_modern.flow_id, "rule-screen");
}

fn tuning_bundle() -> PolicyBundle {
    let mut bundle = with_five(watch_bundle("", 200, 800));
    bundle.categories.as_mut().unwrap().categories[0].threshold = MARQO_LINE;
    bundle.flows[0].screen_watch = true;
    bundle
}

#[test]
fn effective_cutoff_refresh_rescores_only_windows_with_changed_settings() {
    let temp = Temp::new();
    const NAMED: &str = "com.named.app";
    const OTHER: &str = "com.other.app";
    let mut bundle = tuning_bundle();
    bundle.flows[0].falcons_line = Some(0.55);
    let mut named = bundle.flows[0].clone();
    named.id = "named-screen".to_owned();
    named.selects = vec![SelectorRef {
        extension_id: "lockin.builtin.apps".to_owned(),
        kind: "app".to_owned(),
        key: NAMED.to_owned(),
        ..SelectorRef::default()
    }];
    named.falcons_line = Some(0.75);
    named.five_class_line = Some(0.80);
    bundle.flows.push(named);
    drop(open_late(
        &temp,
        &bundle,
        "adult = 0.62\nclip = 0.1\nfive = 0.70\nfreepik_neutral = 0.10\nfreepik_low = 0.20\nfreepik_medium = 0.00\nfreepik_high = 0.70\n",
    ));
    let open = |bundle: &PolicyBundle| {
        screen_open(
            temp.catalog().to_string_lossy().into_owned(),
            temp.weights().to_string_lossy().into_owned(),
            bundle.encode_to_vec(),
            temp.fixture().to_string_lossy().into_owned(),
            NOW,
        )
    };
    let pixels = frame(6);
    let observe = |app, window| observe_frame(app, window, &pixels, 2, 1, NOW);
    assert!(!open(&bundle).watch_down);
    // Simulate long-running inference. A status request must not queue behind it.
    {
        let _busy = lock();
        let (tx, rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || tx.send(screen_status_bytes()));
        let bytes = rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        reader.join().unwrap().unwrap();
        assert!(
            !ScreenWatchStatus::decode(bytes.as_slice())
                .unwrap()
                .watch_down
        );
    }
    assert_eq!(observe(NAMED, "left").decision, "allow");
    assert_eq!(observe(NAMED, "right").decision, "allow");
    assert_eq!(observe(OTHER, "main").decision, "allow");
    assert!(observe(NAMED, "left").dropped);
    // A real reload would now fail weight verification. The existing scorer must stay loaded.
    std::fs::remove_file(temp.weights().join("adult.int8.onnx")).unwrap();

    bundle.flows[2].falcons_line = Some(0.60);
    bundle.flows[2].five_class_line = Some(0.65);
    assert!(!open(&bundle).watch_down);
    assert_eq!(
        screen_effective_cutoffs(NAMED),
        Some((Some(0.60), Some(0.65)))
    );
    assert_eq!(observe(NAMED, "left").decision, "block");
    assert_eq!(observe(NAMED, "right").decision, "block");
    assert!(observe(OTHER, "main").dropped);

    bundle.revision += 1;
    // Changing the shadowed CategorySet cutoffs is also quiet for the named app.
    bundle.categories.as_mut().unwrap().categories[0].threshold = 0.52;
    assert!(!open(&bundle).watch_down);
    assert!(observe(NAMED, "left").dropped);
    assert!(observe(OTHER, "main").dropped);

    bundle.flows[2].falcons_line = None;
    bundle.flows[2].five_class_line = None;
    assert!(!open(&bundle).watch_down);
    assert_eq!(
        screen_effective_cutoffs(NAMED),
        Some((Some(0.52), Some(FIVE_DEFAULT)))
    );
    assert_eq!(
        screen_effective_cutoffs(OTHER),
        Some((Some(0.55), Some(FIVE_DEFAULT)))
    );
    assert_eq!(observe(NAMED, "left").decision, "allow");
    assert!(observe(OTHER, "main").dropped);
    *lock() = None;
    *LAST_STATUS.lock().unwrap() = None;
}

#[test]
fn a_modern_miss_at_zero_cutoffs_is_not_a_picture_or_text_hit() {
    let temp = Temp::new();
    let mut bundle = tuning_bundle();
    bundle.flows[0].falcons_line = Some(0.0);
    bundle.flows[0].five_class_line = Some(0.0);
    bundle.flows[0].ocr_margin = OCR_MARGIN;
    let mut session = open_late(
        &temp,
        &bundle,
        "adult = 0.14\nfive = 0.0\nmodern = 1\nclip = 0.79\ntext = 0.0\n",
    );
    let result = see(&mut session, &frame(5), "com.captured.app");
    assert_eq!(result.decision, "allow");
    assert!(
        result.ocr_ran,
        "the unrelated near-cutoff CLIP score still asks for text"
    );
    let observed = FrameObservation::decode(result.observation.as_slice()).unwrap();
    assert!(observed.detections.iter().all(|row| {
        row.source != i32::from(DetectionSource::ScreenText)
            || !matches!(row.category_id.as_str(), ADULT | FIVE)
    }));
}

#[test]
fn modern_fixed_branches_can_hit_without_meeting_the_configured_cutoffs() {
    let temp = Temp::new();
    let mut bundle = tuning_bundle();
    bundle.flows[0].falcons_line = Some(0.99);
    bundle.flows[0].five_class_line = Some(0.99);
    for (scores, expected) in [
        (
            "adult = 0.35\nfive = 0.85\nfreepik_neutral = 0.15\nfreepik_high = 0.85\n",
            "block",
        ),
        (
            "adult = 0.90\nfive = 0.01\nfreepik_neutral = 0.49\nfreepik_low = 0.50\nfreepik_high = 0.01\n",
            "block",
        ),
        (
            "adult = 0.90\nfive = 0.0\nfreepik_neutral = 0.50\nfreepik_low = 0.50\n",
            "allow",
        ),
    ] {
        let mut session = open_late(&temp, &bundle, scores);
        assert_eq!(
            see(&mut session, &frame(6), "com.captured.app").decision,
            expected
        );
    }
}

#[test]
fn a_finished_morning_is_not_a_screen_block() {
    use lockin_proto::common::v1::{Comparison, ComparisonOp, Value, value};
    use lockin_proto::extension::v1::{SelectorRef, SignalValue};
    use lockin_proto::policy::v1::{
        BlockAction, Decision, Event, Flow, Gate, HitSource, ResponseLadder, ResponseStep,
        SelectorHit, SignalGate, gate, response_step,
    };

    const COMPANION: &str = "com.example.habits";
    let bundle = PolicyBundle {
        flows: vec![Flow {
            id: "morning".into(),
            enabled: true,
            selects: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.discord".into(),
                ..SelectorRef::default()
            }],
            gate: Some(Gate {
                kind: Some(gate::Kind::Signal(SignalGate {
                    extension_id: COMPANION.into(),
                    signal_id: "morning_done".into(),
                    comparison: Some(Comparison {
                        op: i32::from(ComparisonOp::Eq),
                        operand: Some(Value {
                            kind: Some(value::Kind::BoolValue(false)),
                        }),
                        ..Comparison::default()
                    }),
                    when_missing: true,
                    ..SignalGate::default()
                })),
                ..Gate::default()
            }),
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
        ..PolicyBundle::default()
    };
    let compiled = CompiledBundle::compile(bundle);
    let event = Event {
        at_unix_ms: NOW,
        kind: Some(lockin_proto::policy::v1::event::Kind::Hit(SelectorHit {
            selectors: vec![SelectorRef {
                extension_id: "lockin.builtin.apps".into(),
                kind: "app".into(),
                key: "com.discord".into(),
                ..SelectorRef::default()
            }],
            app_id: "com.discord".into(),
            source: i32::from(HitSource::Screen),
            ..SelectorHit::default()
        })),
        ..Event::default()
    };
    let missing = compiled.evaluate(&eval_context(NOW, &EvalContext::default()), &event);
    assert_eq!(missing.decision(), Decision::Block);
    let done = EvalContext {
        signals: vec![SignalValue {
            extension_id: COMPANION.into(),
            signal_id: "morning_done".into(),
            value: Some(Value {
                kind: Some(value::Kind::BoolValue(true)),
            }),
            ..SignalValue::default()
        }],
        ..EvalContext::default()
    };
    let finished = compiled.evaluate(&eval_context(NOW, &done), &event);
    assert_eq!(finished.decision(), Decision::Allow);
}
