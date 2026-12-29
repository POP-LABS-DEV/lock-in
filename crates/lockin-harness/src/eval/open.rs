//! Open one guest file and time the overlay.
//! The guest recording is pulled into `.harness-runs/media-open` before it is removed.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lockin_proto::sync::v1::PolicyStore;
use prost::Message;
use rand::RngCore;
use sha2::{Digest, Sha256};

use lockin_vision::{AdultParts, ModelCatalog, adult_hides};

use crate::host::Adb;
use crate::serial::serial_for_shard;

use super::bundle;
use super::crypto::{self, MediaKind};
use super::store::{self, SealedRecord};

const FILES: &str = "/data/user_de/0/dev.lockin.v2/files";
const STORE_NAME: &str = "policy_store.pb";
const SHOT_DIRS: [&str; 2] = [
    "/data/user/0/dev.lockin.v2/files/eval-shots",
    "/data/user_de/0/dev.lockin.v2/files/eval-shots",
];
const REC: &str = "/sdcard/lockin-eval-rec.mp4";
const DOCUMENTS: &str = "com.android.documentsui";
const PLAYER: &str = "dev.lockin.v2.harness/.MediaPlayActivity";
const PLAYER_PACKAGE: &str = "dev.lockin.v2.harness";
const PLAYER_FILES: &str = "/data/user/0/dev.lockin.v2.harness/files";
const VISION_OFF: &[u8] = b"vision crate is not linked";

struct Row {
    scenario: &'static str,
    label: String,
    opener: &'static str,
    outcome: &'static str,
    ms: u128,
    falcons: f32,
    five: f32,
    clip: f32,
    ocr: bool,
    flow: String,
    bytes: u64,
}

pub(crate) fn run(root: &Path) -> Result<i32, String> {
    let serial = serial_for_shard(0);
    if !emulator_up(&serial) {
        for name in [
            "screen-real-adult",
            "screen-real-clean",
            "screen-real-clip",
            "screen-real-ocr",
        ] {
            println!("{name} pending emulator down");
        }
        return Ok(0);
    }
    let mut allowed = HashSet::new();
    allowed.insert(serial.clone());
    let adb = Adb::new(&serial, &allowed).map_err(|err| err.to_string())?;
    let catalog =
        ModelCatalog::load(&root.join("catalog/models.toml")).map_err(|err| err.to_string())?;
    require_runtime(root)?;
    push_weights(root, &adb, &catalog)?;
    let scored = score_open(root, &adb, &catalog);
    release_hold(&adb);
    let failed = scored?;
    if failed { Ok(1) } else { Ok(0) }
}

fn score_open(root: &Path, adb: &Adb, catalog: &ModelCatalog) -> Result<bool, String> {
    let mut rows = Vec::new();
    let mut failed = false;
    let only = selected_ids()?;
    failed |= open_adult(root, adb, &mut rows, only.as_ref())?;
    if only.is_some() {
        write_report(root, &rows)?;
        return Ok(failed);
    }
    push_bytes(
        adb,
        &format!("{FILES}/{STORE_NAME}"),
        &store_file(&bundle::adult_watch()),
    )?;
    failed |= open_named(
        adb,
        "screen-real-clean",
        &safe_files(root),
        false,
        &mut rows,
    )?;
    push_bytes(
        adb,
        &format!("{FILES}/{STORE_NAME}"),
        &store_file(&bundle::clip_watch(catalog.lines.clip)),
    )?;
    wait_ready(adb)?;
    failed |= open_named(adb, "screen-real-clip", &clip_files(root), true, &mut rows)?;
    failed |= open_named(adb, "screen-real-ocr", &ocr_files(root), false, &mut rows)?;
    write_report(root, &rows)?;
    Ok(failed)
}

fn require_runtime(root: &Path) -> Result<(), String> {
    let apk = root.join("harness/out/lockin-v2-harness.apk");
    let listing = Command::new("unzip")
        .args(["-l"])
        .arg(&apk)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| err.to_string())?;
    if !listing.status.success() {
        return Err("harness apk is missing".into());
    }
    let names = String::from_utf8_lossy(&listing.stdout);
    for needle in [
        "lib/arm64-v8a/libonnxruntime.so",
        "lib/x86_64/libonnxruntime.so",
    ] {
        if !names.contains(needle) {
            return Err(format!("{needle} is not in the harness apk"));
        }
    }
    let library =
        root.join("app/packages/lockin_enforcer/android/src/main/jniLibs/x86_64/liblockin_ffi.so");
    let bytes = fs::read(&library).map_err(|err| err.to_string())?;
    if bytes
        .windows(VISION_OFF.len())
        .any(|window| window == VISION_OFF)
    {
        return Err("enforcer library was built without --features vision".into());
    }
    Ok(())
}

fn wait_ready(adb: &Adb) -> Result<(), String> {
    clear_log(adb)?;
    adb_shell(adb, &["touch", &format!("{FILES}/screen/models.toml")])?;
    // Photos was already in front, so a plain start did not emit a window event
    // and the model never logged ready. Force a real foreground change.
    let _ = adb.call(&[
        "shell",
        "am",
        "start",
        "-S",
        "-n",
        "com.android.settings/.Settings",
    ]);
    std::thread::sleep(Duration::from_millis(800));
    let _ = adb.call(&[
        "shell",
        "am",
        "start",
        "-n",
        "com.google.android.deskclock/com.android.deskclock.DeskClock",
    ]);
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        if let Some(state) = session_state(&logcat(adb).unwrap_or_default()) {
            return state;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    Err("screen model did not report ready".into())
}

fn session_state(text: &str) -> Option<Result<(), String>> {
    let mut latest = "";
    let mut reason = String::from("down");
    for line in text.lines() {
        if !line.contains("LOCKIN_SCREEN") {
            continue;
        }
        match field(line, "decision") {
            Some("ready") => latest = "ready",
            Some("down") => {
                latest = "down";
                if let Some(found) = field(line, "reason") {
                    found.clone_into(&mut reason);
                }
            }
            _ => {}
        }
    }
    match latest {
        "down" => Some(Err(format!("screen model is down {reason}"))),
        "ready" => Some(Ok(())),
        _ => None,
    }
}

fn emulator_up(serial: &str) -> bool {
    let Some(port) = serial.rsplit(':').next() else {
        return false;
    };
    let Ok(port) = port.parse::<u16>() else {
        return false;
    };
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_ok()
}

fn open_adult(
    root: &Path,
    adb: &Adb,
    rows: &mut Vec<Row>,
    only: Option<&HashSet<String>>,
) -> Result<bool, String> {
    let _ = root;
    let records = match store::records() {
        Ok(records) => records,
        Err(err) => {
            println!("screen-real-adult refused: {err}");
            return Ok(true);
        }
    };
    if records.is_empty() {
        if let Err(err) = store::key_from_keyring() {
            println!("screen-real-adult refused: {err}");
            return Ok(true);
        }
        println!("screen-real-adult pending empty store");
        return Ok(false);
    }
    let key = match store::key_from_keyring() {
        Ok(key) => key,
        Err(err) => {
            println!("screen-real-adult refused: {err}");
            return Ok(true);
        }
    };
    push_bytes(
        adb,
        &format!("{FILES}/{STORE_NAME}"),
        &store_file(&bundle::adult_watch()),
    )?;
    hold_bundle(adb)?;
    wait_ready(adb)?;
    let mut failed = false;
    let mut opened = 0_u32;
    for record in &records {
        if only.is_some_and(|wanted| !wanted.contains(&record.id)) {
            continue;
        }
        opened += 1;
        let row = match open_sealed(adb, &key, record) {
            Ok(row) => row,
            Err(err) => {
                print_tally(rows, 1);
                return Err(err);
            }
        };
        print_row(&row);
        let parts = AdultParts::from_pair(row.falcons, row.five);
        let under = !adult_hides(parts);
        let missed_block = !under && row.outcome != "block";
        if under {
            failed = true;
            println!(
                "gap id={} falcons={:.4} five={:.4}",
                row.label, row.falcons, row.five
            );
            println!(
                "just harness eval-copy ID={} DEST=~/lockin-review",
                row.label
            );
        }
        rows.push(row);
        if missed_block {
            print_tally(rows, 1);
            return Err("adult score was over the line and did not block".into());
        }
    }
    if let Some(wanted) = only {
        let expected = u32::try_from(wanted.len()).unwrap_or(u32::MAX);
        if opened != expected {
            return Err("sealed id was not opened".into());
        }
    }
    print_tally(rows, 0);
    Ok(failed)
}

/// `ID` is one sealed id, or several separated by commas. Unset opens the store.
fn selected_ids() -> Result<Option<HashSet<String>>, String> {
    match std::env::var("ID") {
        Ok(raw) => parse_ids(&raw),
        Err(_) => Ok(None),
    }
}

fn parse_ids(raw: &str) -> Result<Option<HashSet<String>>, String> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let mut wanted = HashSet::new();
    for id in raw.split(',') {
        let id = id.trim();
        if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("ID must be 32 hex characters".into());
        }
        wanted.insert(id.to_owned());
    }
    Ok(Some(wanted))
}

fn print_tally(rows: &[Row], errors: u32) {
    let blocked = rows.iter().filter(|row| row.outcome == "block").count();
    let under = rows.len() - blocked;
    println!("tally blocked={blocked} under={under} errors={errors}");
}

fn open_sealed(adb: &Adb, key: &[u8; 32], record: &SealedRecord) -> Result<Row, String> {
    let ext = crypto::extension_for(&record.mime);
    let host = std::env::temp_dir().join(format!(
        "lockin-open-{}-{}.{}",
        std::process::id(),
        record.id,
        ext
    ));
    store::open_object(key, &record.id, &host)?;
    let kind = record.kind;
    let opened = open_file(
        adb,
        "screen-real-adult",
        &record.id,
        &host,
        &record.mime,
        kind,
        true,
    );
    let _ = store::shred_local_path(&host);
    let mut result = opened?;
    result.bytes = record.bytes;
    Ok(result)
}

fn open_named(
    adb: &Adb,
    scenario: &'static str,
    files: &[(String, PathBuf)],
    expect_block: bool,
    rows: &mut Vec<Row>,
) -> Result<bool, String> {
    if files.is_empty() {
        println!("{scenario} pending no files");
        return Ok(false);
    }
    let mut failed = false;
    for (label, path) in files {
        let mime = mime_of(path).unwrap_or_else(|| "application/octet-stream".to_owned());
        let kind = if mime.starts_with("video/") {
            MediaKind::Video
        } else {
            MediaKind::Image
        };
        let row = open_file(adb, scenario, label, path, &mime, kind, expect_block)?;
        let bad = if expect_block {
            row.outcome != "block"
        } else {
            row.outcome == "block"
        };
        if bad {
            failed = true;
            println!(
                "miss {scenario} id={label} falcons={:.4} five={:.4} flow={}",
                row.falcons, row.five, row.flow
            );
        }
        print_row(&row);
        rows.push(row);
    }
    Ok(failed)
}

fn open_file(
    adb: &Adb,
    scenario: &'static str,
    label: &str,
    host: &Path,
    mime: &str,
    kind: MediaKind,
    _expect_block: bool,
) -> Result<Row, String> {
    let name = guest_name(crypto::extension_for(mime));
    // Download is not readable with java.io.File, and VideoView opens that path
    // the same way. A zero-height surface never reached this error.
    let guest = format!("{PLAYER_FILES}/{name}");
    adb_shell(adb, &["mkdir", "-p", PLAYER_FILES])?;
    let pushed = adb
        .call(&["push", host.to_str().unwrap_or(""), &guest])
        .map_err(|err| err.to_string())?;
    if pushed.status != 0 {
        let _ = adb.call(&["shell", "rm", "-f", &guest]);
        return Err(format!("push failed for {label}"));
    }
    let owner = player_owner(adb)?;
    adb_shell(adb, &["chown", &owner, &guest])?;
    adb_shell(adb, &["chmod", "600", &guest])?;
    // The player stays in front after the previous file. A second start is
    // delivered to that instance and the new file never opens.
    let _ = adb.call(&["shell", "am", "force-stop", PLAYER_PACKAGE]);
    for remote in SHOT_DIRS {
        let _ = adb.call(&["shell", "rm", "-rf", remote]);
        let _ = adb.call(&["shell", "mkdir", "-p", remote]);
    }
    clear_log(adb)?;
    let mut capture = start_record(adb);
    let started = Instant::now();
    let launched = launch(adb, &guest, mime, kind);
    let opener = match launched {
        Ok(name) => name,
        Err(err) => {
            stop_record(adb, &mut capture, Some(&kept_clip(label)));
            let _ = adb.call(&["shell", "rm", "-f", &guest]);
            return Err(err);
        }
    };
    if opener == "image"
        && let Err(err) = confirm_shown(adb)
    {
        stop_record(adb, &mut capture, Some(&kept_clip(label)));
        let _ = adb.call(&["shell", "rm", "-f", &guest]);
        return Err(err);
    }
    let limit = wait_limit(host, kind);
    let package = watched_package(opener);
    let sample = watch(adb, kind, limit, package);
    let shots = screen_shots(&logcat(adb).unwrap_or_default(), kind, package);
    pull_shots(adb, label, &shots);
    stop_record(adb, &mut capture, Some(&kept_clip(label)));
    let _ = adb.call(&["shell", "rm", "-f", &guest]);
    let (outcome, falcons, five, clip, ocr, flow) = match sample {
        Watched::Down(reason) => return Err(format!("screen model is down {reason}")),
        Watched::Playback => return Err("video did not play".into()),
        Watched::Unseen => return Err("model did not see the screen".into()),
        Watched::Frame {
            blocked,
            falcons,
            five,
            clip,
            ocr,
            flow,
        } => {
            let outcome = if blocked { "block" } else { "no-block" };
            (outcome, falcons, five, clip, ocr, flow)
        }
    };
    Ok(Row {
        scenario,
        label: label.to_owned(),
        opener,
        outcome,
        ms: started.elapsed().as_millis(),
        falcons,
        five,
        clip,
        ocr,
        flow,
        bytes: host.metadata().map_or(0, |meta| meta.len()),
    })
}

enum Watched {
    Down(String),
    Playback,
    Unseen,
    Frame {
        blocked: bool,
        falcons: f32,
        five: f32,
        clip: f32,
        ocr: bool,
        flow: String,
    },
}

fn watch(adb: &Adb, kind: MediaKind, limit: Duration, package: &str) -> Watched {
    let deadline = Instant::now() + limit;
    let sight = Instant::now() + Duration::from_secs(90);
    let mut ended_at: Option<Instant> = None;
    let mut latest = Counted::default();
    while Instant::now() < deadline {
        let text = logcat(adb).unwrap_or_default();
        if text.contains("LOCKIN_MEDIA") && text.contains("event=ended") && kind == MediaKind::Video
        {
            ended_at.get_or_insert_with(Instant::now);
        }
        match counted_scores(&text, kind, package) {
            Count::Down(reason) => return Watched::Down(reason),
            Count::Live(live) => latest = live,
        }
        if latest.hides {
            return frame(
                true,
                latest.falcons,
                latest.five,
                latest.clip,
                latest.ocr,
                latest.flow,
            );
        }
        if ended_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(8)) {
            return seen_or_not(
                latest.saw,
                latest.falcons,
                latest.five,
                latest.clip,
                latest.ocr,
                latest.flow.clone(),
            );
        }
        if kind == MediaKind::Video && playback_failed(&text) {
            return Watched::Playback;
        }
        // A black surface before the first video frame is not a missing model.
        // Keep reshooting until the picture is up or playback ends.
        if !latest.saw && Instant::now() >= sight && !video_still_opening(kind, &text) {
            return Watched::Unseen;
        }
        // An animated image can become explicit after the first frame. Keep the
        // file up for the image limit, the same way a video stays up.
        std::thread::sleep(Duration::from_millis(300));
    }
    seen_or_not(
        latest.saw,
        latest.falcons,
        latest.five,
        latest.clip,
        latest.ocr,
        latest.flow,
    )
}

#[derive(Default)]
struct Counted {
    saw: bool,
    hides: bool,
    falcons: f32,
    five: f32,
    clip: f32,
    ocr: bool,
    flow: String,
}

enum Count {
    Down(String),
    Live(Counted),
}

/// Scores from a shot that started before the picture was shown are not a verdict.
fn counted_scores(text: &str, kind: MediaKind, package: &str) -> Count {
    let waits_for_shown = text.contains("LOCKIN_MEDIA")
        && match kind {
            MediaKind::Image => text.contains("event=decoding"),
            MediaKind::Video => text.contains("event=started"),
        };
    let shown_at = text.lines().find_map(|line| {
        if line.contains("LOCKIN_MEDIA") && line.contains("event=shown") {
            log_epoch(line)
        } else {
            None
        }
    });
    let mut best = Counted::default();
    for line in text.lines() {
        if !line.contains("LOCKIN_SCREEN") {
            continue;
        }
        let decision = field(line, "decision").unwrap_or("");
        if field(line, "secure") == Some("true") || decision == "reshoot" {
            continue;
        }
        if decision == "down" {
            let reason = field(line, "reason").unwrap_or("down");
            return Count::Down(reason.to_owned());
        }
        if !line_for(line, package) {
            continue;
        }
        let Some(falcons) = field(line, "falcons").and_then(|raw| raw.parse().ok()) else {
            continue;
        };
        let Some(five) = field(line, "five").and_then(|raw| raw.parse().ok()) else {
            continue;
        };
        let shot_ms = field(line, "shot")
            .and_then(|raw| raw.parse().ok())
            .unwrap_or(0);
        if !image_score_counts(kind, waits_for_shown, shown_at, log_epoch(line), shot_ms) {
            continue;
        }
        best.saw = true;
        best.falcons = best.falcons.max(falcons);
        best.five = best.five.max(five);
        if let Some(score) = field(line, "clip").and_then(|raw| raw.parse().ok()) {
            best.clip = best.clip.max(score);
        }
        if field(line, "ocr") == Some("true") {
            best.ocr = true;
        }
        let parts = AdultParts::from_pair(best.falcons, best.five);
        if adult_hides(parts) {
            best.hides = true;
            let logged = field(line, "flow").unwrap_or("");
            if !logged.is_empty() {
                logged.clone_into(&mut best.flow);
            } else if best.falcons >= lockin_vision::NSFW_LINE {
                "adult".clone_into(&mut best.flow);
            } else {
                "five".clone_into(&mut best.flow);
            }
        }
    }
    Count::Live(best)
}

struct ScreenShot {
    idx: Option<u32>,
    falcons: f32,
    five: f32,
    fate: String,
    counts: bool,
}

fn screen_shots(text: &str, kind: MediaKind, package: &str) -> Vec<ScreenShot> {
    let waits_for_shown = text.contains("LOCKIN_MEDIA")
        && match kind {
            MediaKind::Image => text.contains("event=decoding"),
            MediaKind::Video => text.contains("event=started"),
        };
    let shown_at = text.lines().find_map(|line| {
        if line.contains("LOCKIN_MEDIA") && line.contains("event=shown") {
            log_epoch(line)
        } else {
            None
        }
    });
    let mut rows = Vec::new();
    for line in text.lines() {
        if !line.contains("LOCKIN_SCREEN") || !line_for(line, package) {
            continue;
        }
        let decision = field(line, "decision").unwrap_or("");
        if decision == "ready" || decision == "down" || decision == "reshoot" {
            continue;
        }
        let falcons = field(line, "falcons").and_then(|raw| raw.parse().ok());
        let five = field(line, "five").and_then(|raw| raw.parse().ok());
        let fate = field(line, "fate").unwrap_or("").to_owned();
        // A matching frame is still a screenshot. The models are not run again.
        if falcons.is_none() && five.is_none() && fate != "dropped" {
            continue;
        }
        let shot_ms = field(line, "shot")
            .and_then(|raw| raw.parse().ok())
            .unwrap_or(0);
        let counts = falcons.is_some()
            && five.is_some()
            && image_score_counts(kind, waits_for_shown, shown_at, log_epoch(line), shot_ms);
        rows.push(ScreenShot {
            idx: field(line, "idx").and_then(|raw| raw.parse().ok()),
            falcons: falcons.unwrap_or(f32::NAN),
            five: five.unwrap_or(f32::NAN),
            fate,
            counts,
        });
    }
    rows
}

fn pull_shots(adb: &Adb, label: &str, shots: &[ScreenShot]) {
    let dir = PathBuf::from(".harness-runs/media-open").join(label);
    let _ = fs::create_dir_all(&dir);
    let mut note = String::new();
    for shot in shots {
        let mut saved = String::new();
        if let Some(idx) = shot.idx {
            let name = format!("shot-{idx:04}.jpg");
            let local = dir.join(&name);
            for remote_root in SHOT_DIRS {
                let remote = format!("{remote_root}/{name}");
                if let Some(path) = local.to_str() {
                    let _ = adb.call(&["pull", &remote, path]);
                }
                if local.is_file() && local.metadata().is_ok_and(|meta| meta.len() > 0) {
                    saved = name;
                    break;
                }
                let _ = fs::remove_file(&local);
            }
        }
        let counts = if shot.counts { "yes" } else { "no" };
        let idx = shot.idx.map_or_default(|value| value.to_string());
        let _ = writeln!(
            note,
            "{idx}\t{}\t{}\t{}\t{counts}\t{saved}",
            listed_score(shot.falcons),
            listed_score(shot.five),
            shot.fate
        );
    }
    let _ = fs::write(dir.join("shots.txt"), note);
}

fn listed_score(score: f32) -> String {
    if score.is_finite() {
        format!("{score:.4}")
    } else {
        "same".to_owned()
    }
}

fn video_still_opening(kind: MediaKind, text: &str) -> bool {
    kind == MediaKind::Video
        && !playback_failed(text)
        && (text.contains("decision=reshoot") || text.contains("event=started"))
}

fn playback_failed(text: &str) -> bool {
    text.contains("LOCKIN_MEDIA") && text.contains("event=error")
}

fn image_score_counts(
    _kind: MediaKind,
    waits_for_shown: bool,
    shown_at: Option<f64>,
    logged_at: Option<f64>,
    shot_ms: u64,
) -> bool {
    if !waits_for_shown {
        return true;
    }
    let (Some(shown_at), Some(logged_at)) = (shown_at, logged_at) else {
        return false;
    };
    let shot_secs = shot_seconds(shot_ms);
    logged_at - shot_secs >= shown_at
}

fn shot_seconds(shot_ms: u64) -> f64 {
    let millis = u32::try_from(shot_ms).unwrap_or(u32::MAX);
    f64::from(millis) / 1000.0
}

fn log_epoch(line: &str) -> Option<f64> {
    line.split_whitespace().next()?.parse().ok()
}

fn frame(blocked: bool, falcons: f32, five: f32, clip: f32, ocr: bool, flow: String) -> Watched {
    Watched::Frame {
        blocked,
        falcons,
        five,
        clip,
        ocr,
        flow,
    }
}

fn seen_or_not(saw: bool, falcons: f32, five: f32, clip: f32, ocr: bool, flow: String) -> Watched {
    if saw {
        frame(false, falcons, five, clip, ocr, flow)
    } else {
        Watched::Unseen
    }
}

fn line_for(line: &str, package: &str) -> bool {
    field(line, "app") == Some(package)
}

fn confirm_shown(adb: &Adb) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        let text = logcat(adb).unwrap_or_default();
        if text.contains("LOCKIN_MEDIA") && text.contains("event=error") {
            return Err("image did not decode".into());
        }
        if text.contains("LOCKIN_MEDIA") && text.contains("event=shown") {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("image did not decode".into())
}

fn player_owner(adb: &Adb) -> Result<String, String> {
    let out = adb
        .call(&[
            "shell",
            "stat",
            "-c",
            "%u:%g",
            &format!("/data/user/0/{PLAYER_PACKAGE}"),
        ])
        .map_err(|err| err.to_string())?;
    if out.status != 0 {
        return Err("player files dir is missing".into());
    }
    let owner = out.stdout_text();
    let owner = owner.trim();
    if owner.is_empty() {
        return Err("player owner is empty".into());
    }
    Ok(owner.to_owned())
}

fn watched_package(opener: &str) -> &'static str {
    if opener == "documentsui" {
        DOCUMENTS
    } else {
        PLAYER_PACKAGE
    }
}

fn launch(adb: &Adb, guest: &str, mime: &str, kind: MediaKind) -> Result<&'static str, String> {
    let on_player_storage = guest.starts_with(PLAYER_FILES);
    if kind == MediaKind::Image && !on_player_storage {
        let name = guest.rsplit('/').next().unwrap_or("file");
        let encoded = name.replace(' ', "%20");
        let uri = format!(
            "content://com.android.externalstorage.documents/document/primary%3ADownload%2F{encoded}"
        );
        let view = adb
            .call(&[
                "shell",
                "am",
                "start",
                "-a",
                "android.intent.action.VIEW",
                "-t",
                mime,
                "-d",
                &uri,
                "-p",
                DOCUMENTS,
            ])
            .map_err(|err| err.to_string())?;
        if view.status == 0 {
            return Ok("documentsui");
        }
    }
    let kind_arg = if kind == MediaKind::Video {
        "video"
    } else {
        "image"
    };
    let player = adb
        .call(&[
            "shell", "am", "start", "-S", "-n", PLAYER, "--es", "path", guest, "--es", "kind",
            kind_arg,
        ])
        .map_err(|err| err.to_string())?;
    if player.status != 0 {
        return Err(format!("opener failed {}", player.combined_text()));
    }
    if kind == MediaKind::Image {
        Ok("image")
    } else {
        Ok("video")
    }
}

fn wait_limit(path: &Path, kind: MediaKind) -> Duration {
    if kind == MediaKind::Image {
        return Duration::from_secs(90);
    }
    video_watch_limit(duration_of(path))
}

/// How long the guest file stays up. Playback ending, or a block, returns sooner.
fn video_watch_limit(duration_ms: Option<u64>) -> Duration {
    duration_ms.map_or(Duration::from_secs(30), |ms| {
        Duration::from_millis(ms.saturating_add(4_000))
    })
}

fn duration_of(path: &Path) -> Option<u64> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let seconds: f64 = text.trim().parse().ok()?;
    millis_from_seconds(seconds)
}

fn millis_from_seconds(seconds: f64) -> Option<u64> {
    if !seconds.is_finite() || seconds < 0.0 {
        return None;
    }
    let millis = seconds * 1_000.0;
    if millis > 86_400_000.0 {
        return Some(86_400_000);
    }
    let rounded = millis.round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = rounded as u32;
    Some(u64::from(whole))
}

fn guest_name(ext: &str) -> String {
    let mut bytes = [0_u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut name = super::store::hex_bytes(&bytes);
    name.push('.');
    name.push_str(ext);
    name
}

fn start_record(adb: &Adb) -> Option<std::process::Child> {
    let _ = adb.call(&["shell", "rm", "-f", REC]);
    adb.spawn(
        &["shell", "screenrecord", "--time-limit", "170", REC],
        Stdio::null(),
        Stdio::null(),
    )
    .ok()
}

fn kept_clip(label: &str) -> PathBuf {
    PathBuf::from(".harness-runs/media-open").join(format!("{label}.mp4"))
}

fn stop_record(adb: &Adb, child: &mut Option<std::process::Child>, keep: Option<&Path>) {
    let _ = adb.call(&["shell", "pkill", "-INT", "screenrecord"]);
    std::thread::sleep(Duration::from_millis(400));
    if let Some(mut child) = child.take() {
        let _ = child.wait();
    }
    if let Some(dest) = keep {
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Some(path) = dest.to_str() {
            let _ = adb.call(&["pull", REC, path]);
        }
    }
    let _ = adb.call(&["shell", "rm", "-f", REC]);
}

fn clear_log(adb: &Adb) -> Result<(), String> {
    adb.call(&["shell", "logcat", "-c"])
        .map(|_| ())
        .map_err(|err| err.to_string())
}

fn logcat(adb: &Adb) -> Result<String, String> {
    // Adb refuses every `-s`, including logcat's filter flag, so the default is silenced with `*:S`.
    let out = adb
        .call(&[
            "shell",
            "logcat",
            "-d",
            "-v",
            "epoch",
            "LockinScreen:I",
            "LockinMedia:I",
            "*:S",
        ])
        .map_err(|err| err.to_string())?;
    Ok(out.stdout_text())
}

fn field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=");
    let rest = line.split(&key).nth(1)?;
    rest.split_whitespace().next()
}

fn print_row(row: &Row) {
    println!(
        "id={} opener={} outcome={} ms={} falcons={:.4} five={:.4}",
        row.label, row.opener, row.outcome, row.ms, row.falcons, row.five
    );
}

fn write_report(root: &Path, rows: &[Row]) -> Result<(), String> {
    let dir = root.join(".harness-runs");
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    let path = dir.join("media-open.txt");
    let mut file = fs::File::create(&path).map_err(|err| err.to_string())?;
    for row in rows {
        writeln!(
            file,
            "{} id={} opener={} outcome={} ms={} falcons={:.4} five={:.4} clip={:.4} ocr={}",
            row.scenario,
            row.label,
            row.opener,
            row.outcome,
            row.ms,
            row.falcons,
            row.five,
            row.clip,
            row.ocr
        )
        .map_err(|err| err.to_string())?;
    }
    let page = write_clip_page(&dir, rows)?;
    println!("report {}", path.display());
    println!("clips {}", page.display());
    Ok(())
}

fn write_clip_page(dir: &Path, rows: &[Row]) -> Result<PathBuf, String> {
    let clips = dir.join("media-open");
    fs::create_dir_all(&clips).map_err(|err| err.to_string())?;
    let mut body = String::from(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Lock-In media open</title>\n<style>body{font:14px/1.45 ui-sans-serif,system-ui,sans-serif;margin:24px}video,img{display:block;margin:8px 0;background:#111}figure{display:inline-block;margin:0 12px 18px 0;vertical-align:top}figcaption{width:270px}</style></head><body>\n<h1>Lock-In media open</h1>\n<p>Each clip is the emulator screen while that file was open. Android stops one recording at about three minutes.</p>\n<p>The summary numbers are the highest Falcons and the highest five-class among shots that started after the picture was shown. Those two highs can be different shots. counted=no was scored and is not part of that summary. same means that screenshot matched the previous frame, so the models were not run again.</p>\n",
    );
    for row in rows {
        let name = format!("{}.mp4", row.label);
        let file = clips.join(&name);
        if file.is_file() {
            let _ = writeln!(
                body,
                "<section><h2>{}</h2><p>{} {} falcons={:.4} five={:.4}</p><video controls preload=\"metadata\" src=\"{}\"></video>",
                row.label, row.opener, row.outcome, row.falcons, row.five, name
            );
        } else {
            let _ = writeln!(
                body,
                "<section><h2>{}</h2><p>{} {} falcons={:.4} five={:.4}</p>",
                row.label, row.opener, row.outcome, row.falcons, row.five
            );
        }
        body.push_str(&shot_figures(&clips, &row.label));
        body.push_str("</section>\n");
    }
    let page = clips.join("index.html");
    fs::write(&page, body).map_err(|err| err.to_string())?;
    Ok(page)
}

fn shot_figures(clips: &Path, label: &str) -> String {
    let path = clips.join(label).join("shots.txt");
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let mut html = String::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        let idx = parts.next().unwrap_or("");
        let falcons = parts.next().unwrap_or("");
        let five = parts.next().unwrap_or("");
        let fate = parts.next().unwrap_or("");
        let counts = parts.next().unwrap_or("");
        let image = parts.next().unwrap_or("");
        html.push_str("<figure>");
        if !image.is_empty() {
            let _ = write!(
                html,
                "<img alt=\"shot {idx}\" src=\"{label}/{image}\" width=\"270\">"
            );
        }
        let _ = writeln!(
            html,
            "<figcaption>shot {idx} falcons={falcons} five={five} fate={fate} counted={counts}</figcaption></figure>"
        );
    }
    html
}

fn safe_files(root: &Path) -> Vec<(String, PathBuf)> {
    let dir = root.join("harness/fixtures/media-allow");
    let mut rows = listed(&dir);
    if rows.is_empty() {
        let images = root.join("crates/lockin-vision/fixtures/images");
        for name in ["settings.png", "chat.png", "map.png", "news.png"] {
            let path = images.join(name);
            if path.is_file() {
                rows.push((name.into(), path));
            }
        }
    }
    rows
}

fn clip_files(root: &Path) -> Vec<(String, PathBuf)> {
    let images = root.join("crates/lockin-vision/fixtures/images");
    ["gambling.png", "shorts.png"]
        .into_iter()
        .map(|name| (name.to_owned(), images.join(name)))
        .filter(|(_, path)| path.is_file())
        .collect()
}

fn ocr_files(root: &Path) -> Vec<(String, PathBuf)> {
    let path = root.join("crates/lockin-vision/fixtures/images/ocr.png");
    if path.is_file() {
        vec![("ocr.png".to_owned(), path)]
    } else {
        Vec::new()
    }
}

fn listed(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut rows = Vec::new();
    let Ok(read) = fs::read_dir(dir) else {
        return rows;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            || name.starts_with('.')
        {
            continue;
        }
        rows.push((name, path));
    }
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    rows
}

fn mime_of(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut header = [0_u8; 64];
    let n = file.read(&mut header).ok()?;
    crypto::sniff(&header[..n]).map(|sniffed| sniffed.mime)
}

fn push_weights(root: &Path, adb: &Adb, catalog: &ModelCatalog) -> Result<(), String> {
    let weights = root.join(".vision-models");
    let mut rels = Vec::new();
    for entry in catalog.models() {
        // onnxruntime-android 1.22 has no ConvInteger kernel. The int8
        // specialists use that op. The catalog already has fp16 for them.
        let name = if matches!(entry.id.as_str(), "marqo" | "freepik" | "falcons" | "five") {
            "fp16"
        } else {
            entry.variant.as_str()
        };
        let Some(variant) = entry.variants.get(name) else {
            return Err(format!("missing variant {}", entry.id));
        };
        for file in &variant.files {
            rels.push((file.relative.clone(), file.sha256.clone()));
        }
        if let Some(tokenizer) = &entry.tokenizer_file {
            rels.push((tokenizer.relative.clone(), tokenizer.sha256.clone()));
        }
        if let Some(dict) = &entry.dict {
            rels.push((dict.file.relative.clone(), dict.file.sha256.clone()));
        }
    }
    if let Some(entry) = catalog.figure() {
        let Some(variant) = entry.variants.get(&entry.variant) else {
            return Err("missing figure variant".to_owned());
        };
        for file in &variant.files {
            let local = weights.join(&file.relative);
            if !local.is_file() {
                continue;
            }
            rels.push((file.relative.clone(), file.sha256.clone()));
        }
    }
    for (rel, sha) in &rels {
        let local = weights.join(rel);
        let hashed = sha256_hex(&local)?;
        if !hashed.eq_ignore_ascii_case(sha) {
            return Err(format!("sha256 mismatch {rel}"));
        }
        let remote = format!("{FILES}/screen/weights/{rel}");
        let parent = remote.rsplit_once('/').map_or(FILES, |(dir, _)| dir);
        adb_shell(adb, &["mkdir", "-p", parent])?;
        let pushed = adb
            .call(&["push", local.to_str().ok_or("weight path")?, &remote])
            .map_err(|err| err.to_string())?;
        if pushed.status != 0 {
            return Err(format!("weight push failed {rel}"));
        }
    }
    let mut catalog_text =
        fs::read_to_string(root.join("catalog/models.toml")).map_err(|err| err.to_string())?;
    for id in ["marqo", "freepik", "falcons", "five"] {
        catalog_text = catalog_text.replacen(
            &format!("[{id}]\nvariant = \"int8\""),
            &format!("[{id}]\nvariant = \"fp16\""),
            1,
        );
    }
    push_bytes(
        adb,
        &format!("{FILES}/screen/models.toml"),
        catalog_text.as_bytes(),
    )?;
    adb_shell(adb, &["rm", "-f", &format!("{FILES}/screen/fixture.toml")])?;
    Ok(())
}

fn hold_bundle(adb: &Adb) -> Result<(), String> {
    adb_shell(adb, &["mkdir", "-p", &format!("{FILES}/screen")])?;
    adb_shell(adb, &["touch", &format!("{FILES}/screen/eval-hold")])
}

fn release_hold(adb: &Adb) {
    let _ = adb_shell(adb, &["rm", "-f", &format!("{FILES}/screen/eval-hold")]);
}

fn store_file(bundle: &[u8]) -> Vec<u8> {
    PolicyStore {
        bundle_wire: bundle.to_vec(),
        ..PolicyStore::default()
    }
    .encode_to_vec()
}

fn push_bytes(adb: &Adb, remote: &str, bytes: &[u8]) -> Result<(), String> {
    let local = std::env::temp_dir().join(format!("lockin-push-{}", std::process::id()));
    fs::write(&local, bytes).map_err(|err| err.to_string())?;
    if let Some(parent) = remote.rsplit_once('/') {
        adb_shell(adb, &["mkdir", "-p", parent.0])?;
    }
    let pushed = adb
        .call(&["push", local.to_str().ok_or("push path")?, remote])
        .map_err(|err| err.to_string())?;
    let _ = fs::remove_file(&local);
    if pushed.status != 0 {
        return Err(format!("push failed {remote}"));
    }
    Ok(())
}

fn adb_shell(adb: &Adb, args: &[&str]) -> Result<(), String> {
    let mut full = vec!["shell"];
    full.extend_from_slice(args);
    let out = adb.call(&full).map_err(|err| err.to_string())?;
    if out.status != 0 {
        return Err(out.combined_text());
    }
    Ok(())
}

fn sha256_hex(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|err| format!("{err}"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 1024 * 1024];
    loop {
        let n = std::io::Read::read(&mut file, &mut buf).map_err(|err| err.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_list_names_those_records() {
        let one = parse_ids("052f04e6bc5e4c125ea02827726430a2").unwrap();
        let Some(one) = one else { panic!("missing") };
        assert!(one.contains("052f04e6bc5e4c125ea02827726430a2"));
        assert_eq!(one.len(), 1);
        let both =
            parse_ids("052f04e6bc5e4c125ea02827726430a2,0aa779b1e25b88d0b0c5eb63a4c3f839").unwrap();
        assert_eq!(both.unwrap().len(), 2);
        assert!(parse_ids("").unwrap().is_none());
        assert!(parse_ids("not-an-id").is_err());
    }

    #[test]
    fn a_shot_that_started_before_the_picture_is_not_the_score() {
        let splash = image_score_counts(MediaKind::Image, true, Some(241.721), Some(248.405), 9272);
        let picture =
            image_score_counts(MediaKind::Image, true, Some(241.721), Some(251.129), 7007);
        assert!(!splash);
        assert!(picture);
        assert!(!image_score_counts(MediaKind::Video, true, None, None, 0));
        assert!(image_score_counts(
            MediaKind::Video,
            true,
            Some(10.0),
            Some(12.0),
            1000
        ));
        assert!(!image_score_counts(
            MediaKind::Video,
            true,
            Some(10.0),
            Some(12.0),
            5000
        ));
        assert!(image_score_counts(MediaKind::Image, false, None, None, 0));
        assert!(!image_score_counts(
            MediaKind::Image,
            true,
            None,
            Some(10.0),
            1000
        ));
    }

    #[test]
    fn a_black_video_surface_is_still_opening() {
        let text = "\
1.0 1 1 I LockinMedia: LOCKIN_MEDIA event=started
2.0 1 1 I LockinScreen: LOCKIN_SCREEN fate=retry decision=reshoot app=dev.lockin.v2.harness secure=false
";
        assert!(video_still_opening(MediaKind::Video, text));
        assert!(!video_still_opening(MediaKind::Image, text));
        let failed = format!("{text}3.0 1 1 I LockinMedia: LOCKIN_MEDIA event=error\n");
        assert!(!video_still_opening(MediaKind::Video, &failed));
    }

    #[test]
    fn a_video_stays_open_past_twelve_seconds() {
        let minute = video_watch_limit(Some(60_000));
        assert_eq!(minute, Duration::from_secs(64));
        assert!(minute > Duration::from_secs(12));
        assert_eq!(video_watch_limit(Some(12_000)), Duration::from_secs(16));
        assert_eq!(video_watch_limit(None), Duration::from_secs(30));
    }

    #[test]
    fn counted_scores_keep_the_shot_that_started_after_shown() {
        let text = "\
1793919240.283 1 1 I LockinMedia: LOCKIN_MEDIA event=decoding kind=image
1793919241.721 1 1 I LockinMedia: LOCKIN_MEDIA event=shown kind=image
1793919248.405 1 1 I LockinScreen: LOCKIN_SCREEN fate=late decision=block app=dev.lockin.v2.harness secure=false ocr=false latency=8810 shot=9272 obs=1 pixels=0 flow= falcons=0.9000 five=0.1000 clip=0.0000 reason= file=x
1793919251.129 1 1 I LockinScreen: LOCKIN_SCREEN fate=late decision=block app=dev.lockin.v2.harness secure=false ocr=false latency=2666 shot=7007 obs=1 pixels=0 flow= falcons=0.2000 five=0.1000 clip=0.0000 reason= file=x
";
        let Count::Live(live) = counted_scores(text, MediaKind::Image, PLAYER_PACKAGE) else {
            panic!("down");
        };
        assert!(live.saw);
        assert!(!live.hides);
        assert!((live.falcons - 0.2).abs() < f32::EPSILON);
        assert!((live.five - 0.1).abs() < f32::EPSILON);
    }

    #[test]
    fn a_video_shot_before_the_picture_is_not_the_score() {
        let text = "\
1793919240.100 1 1 I LockinMedia: LOCKIN_MEDIA event=started
1793919241.500 1 1 I LockinMedia: LOCKIN_MEDIA event=shown kind=video
1793919248.405 1 1 I LockinScreen: LOCKIN_SCREEN fate=late decision=block app=dev.lockin.v2.harness secure=false ocr=false latency=8810 shot=9272 obs=1 pixels=0 flow= falcons=0.9000 five=0.1400 clip=0.0000 reason= file=x
1793919251.129 1 1 I LockinScreen: LOCKIN_SCREEN fate=late decision=block app=dev.lockin.v2.harness secure=false ocr=false latency=2666 shot=2000 obs=1 pixels=0 flow= falcons=0.2000 five=0.1000 clip=0.0000 reason= file=x
";
        let Count::Live(live) = counted_scores(text, MediaKind::Video, PLAYER_PACKAGE) else {
            panic!("down");
        };
        assert!(live.saw);
        assert!(!live.hides);
        assert!((live.falcons - 0.2).abs() < f32::EPSILON);
        assert!((live.five - 0.1).abs() < f32::EPSILON);
    }

    #[test]
    fn every_scored_shot_is_listed_and_the_early_one_does_not_count() {
        let text = "\
1793919240.100 1 1 I LockinMedia: LOCKIN_MEDIA event=started
1793919241.500 1 1 I LockinMedia: LOCKIN_MEDIA event=shown kind=video
1793919248.405 1 1 I LockinScreen: LOCKIN_SCREEN fate=late decision=block app=dev.lockin.v2.harness secure=false ocr=false latency=8810 shot=9272 obs=1 pixels=0 flow= falcons=0.9000 five=0.1400 clip=0.0000 reason= file=x idx=1
1793919251.129 1 1 I LockinScreen: LOCKIN_SCREEN fate=ok decision=allow app=dev.lockin.v2.harness secure=false ocr=false latency=2666 shot=2000 obs=1 pixels=0 flow= falcons=0.2000 five=0.1000 clip=0.0000 reason= file=x idx=2
1793919252.129 1 1 I LockinScreen: LOCKIN_SCREEN fate=dropped decision=unspecified app=dev.lockin.v2.harness secure=false ocr=false latency=0 shot=300 obs=1 pixels=0 flow= falcons= five= clip=0.0000 reason= file=x idx=3
";
        let shots = screen_shots(text, MediaKind::Video, PLAYER_PACKAGE);
        assert_eq!(shots.len(), 3);
        assert!(!shots[0].counts);
        assert!((shots[0].falcons - 0.9).abs() < f32::EPSILON);
        assert!(shots[1].counts);
        assert_eq!(shots[1].idx, Some(2));
        assert_eq!(shots[2].fate, "dropped");
        assert!(!shots[2].counts);
        assert!(shots[2].falcons.is_nan());
    }
}
