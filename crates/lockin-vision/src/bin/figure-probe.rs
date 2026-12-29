//! Score saved pictures with the catalog figure detector and the two specialists.
//!
//! A video is sampled every 5 seconds of recording time. The frame kept for time `t`
//! is the one still on screen: the greatest timestamp that is less than or equal to `t`.
//! That is the host probe only. It does not change the phone sample interval.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use lockin_vision::{FigureBox, ModelCatalog, adult_hides, score_figure_jpegs};

#[path = "figure-probe/calibration.rs"]
mod calibration;

const SAMPLE_STEP_SECS: f64 = 5.0;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(catalog_path) = args.next() else {
        usage();
        return ExitCode::from(2);
    };
    let Some(weights) = args.next() else {
        usage();
        return ExitCode::from(2);
    };
    let rest: Vec<String> = args.collect();
    if rest.is_empty() {
        usage();
        return ExitCode::from(2);
    }
    if rest[0] == "--calibrate" {
        return calibration::run(Path::new(&catalog_path), Path::new(&weights), &rest[1..]);
    }
    let mut catalog = match ModelCatalog::load(Path::new(&catalog_path)) {
        Ok(catalog) => catalog,
        Err(err) => {
            eprintln!("figure-probe: {err}");
            return ExitCode::from(1);
        }
    };
    if rest[0] == "--video" {
        return score_video(&mut catalog, Path::new(&weights), &rest[1..]);
    }
    score_dirs(&catalog, Path::new(&weights), &rest)
}

fn usage() {
    eprintln!(concat!(
        "usage: figure-probe <catalog.toml> <weights-dir> <shot-dir>...\n",
        "       figure-probe <catalog.toml> <weights-dir> --video <id> <recording.mp4> [--list]\n",
        "       figure-probe <catalog.toml> <weights-dir> --calibrate [--marqo <0..1>] ",
        "[--freepik <0..1>] [--variant <fp16|fp32>] [--] <screenshot>...\n",
        "       Calibration needs at least one proposed cutoff. Screenshots may be PNG or JPEG.\n",
        "       The shipped catalog also accepts legacy int8, which uses the same file as fp16."
    ));
}

fn score_dirs(catalog: &ModelCatalog, weights: &Path, dirs: &[String]) -> ExitCode {
    let mut owned = Vec::new();
    for dir in dirs {
        match pictures(Path::new(dir)) {
            Ok(rows) => owned.extend(rows),
            Err(err) => {
                eprintln!("figure-probe: {err}");
                return ExitCode::from(1);
            }
        }
    }
    let shots: Vec<(&str, &str, &Path)> = owned
        .iter()
        .map(|(id, shot, path)| (id.as_str(), shot.as_str(), path.as_path()))
        .collect();
    match score_figure_jpegs(catalog, weights, &shots) {
        Ok(rows) => {
            for row in &rows {
                println!("{}", shot_line(&row.id, &row.shot, "", "", row));
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("figure-probe: {err}");
            ExitCode::from(1)
        }
    }
}

fn score_video(catalog: &mut ModelCatalog, weights: &Path, args: &[String]) -> ExitCode {
    let Some(id) = args.first() else {
        usage();
        return ExitCode::from(2);
    };
    let Some(video) = args.get(1) else {
        usage();
        return ExitCode::from(2);
    };
    let list_only = args.get(2).is_some_and(|flag| flag == "--list");
    if args.len() > 3 || (args.len() == 3 && !list_only) {
        usage();
        return ExitCode::from(2);
    }
    if !safe_id(id) {
        eprintln!("figure-probe: id must be ASCII alphanumeric, '_' or '-'");
        return ExitCode::from(2);
    }
    let video = Path::new(video);
    let plan = match sample_video(video) {
        Ok(plan) => plan,
        Err(err) => {
            eprintln!("figure-probe: {err}");
            return ExitCode::from(1);
        }
    };
    eprintln!(
        "video={} native={}x{} duration={:.3} samples={} step={}",
        video.display(),
        plan.width,
        plan.height,
        plan.duration,
        plan.samples.len(),
        SAMPLE_STEP_SECS,
    );
    for sample in &plan.samples {
        eprintln!(
            "sample mark={:.3} index={} stamp={:.6}",
            sample.mark, sample.index, sample.stamp
        );
    }
    if list_only {
        return ExitCode::SUCCESS;
    }
    let (primary_id, secondary_id) = catalog.adult_model_ids();
    if let Err(err) = catalog.select_variant(primary_id, "fp16") {
        eprintln!("figure-probe: {err}");
        return ExitCode::from(1);
    }
    if let Err(err) = catalog.select_variant(secondary_id, "fp16") {
        eprintln!("figure-probe: {err}");
        return ExitCode::from(1);
    }
    match catalog.variant_file(primary_id) {
        Ok(file) => eprintln!("{primary_id}={file}"),
        Err(err) => {
            eprintln!("figure-probe: {err}");
            return ExitCode::from(1);
        }
    }
    match catalog.variant_file(secondary_id) {
        Ok(file) => eprintln!("{secondary_id}={file}"),
        Err(err) => {
            eprintln!("figure-probe: {err}");
            return ExitCode::from(1);
        }
    }
    let extracted = match extract_samples(video, id, &plan) {
        Ok(extracted) => extracted,
        Err(err) => {
            eprintln!("figure-probe: {err}");
            return ExitCode::from(1);
        }
    };
    let shots: Vec<(&str, &str, &Path)> = extracted
        .files
        .iter()
        .map(|file| (id.as_str(), file.name.as_str(), file.path.as_path()))
        .collect();
    let rows = match score_figure_jpegs(catalog, weights, &shots) {
        Ok(rows) => rows,
        Err(err) => {
            eprintln!("figure-probe: {err}");
            return ExitCode::from(1);
        }
    };
    for (sample, row) in plan.samples.iter().zip(rows.iter()) {
        println!(
            "{}",
            shot_line(
                &row.id,
                &row.shot,
                &format!("{:.3}", sample.mark),
                &format!("{:.3}", sample.stamp),
                row,
            )
        );
    }
    drop(extracted);
    ExitCode::SUCCESS
}

fn shot_line(
    id: &str,
    shot: &str,
    mark: &str,
    stamp: &str,
    row: &lockin_vision::FigureShot,
) -> String {
    format!(
        "id={id} shot={shot} mark={mark} frame={stamp} native={}x{} boxes={} full_falcons={} full_five={} crops={} hide={} det_max={:.4}",
        row.width,
        row.height,
        row.boxes.len(),
        num(row.full_falcons),
        num(row.full_five),
        crops(&row.boxes),
        if frame_hides(row) { "yes" } else { "no" },
        row.det_max,
    )
}

struct VideoPlan {
    width: u32,
    height: u32,
    duration: f64,
    samples: Vec<ScreenSample>,
}

struct ScreenSample {
    mark: f64,
    index: usize,
    stamp: f64,
}

struct Extracted {
    dir: PathBuf,
    files: Vec<ShotFile>,
}

struct ShotFile {
    name: String,
    path: PathBuf,
}

impl Drop for Extracted {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sample_video(video: &Path) -> Result<VideoPlan, String> {
    let (width, height) = video_size(video)?;
    let duration = duration_secs(video)?;
    let stamps = frame_stamps(video)?;
    let samples = screen_samples(&stamps, duration, SAMPLE_STEP_SECS);
    if samples.is_empty() {
        return Err(format!("no sample in {}", video.display()));
    }
    Ok(VideoPlan {
        width,
        height,
        duration,
        samples,
    })
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn extract_samples(video: &Path, id: &str, plan: &VideoPlan) -> Result<Extracted, String> {
    if !safe_id(id) {
        return Err("id must be ASCII alphanumeric, '_' or '-'".into());
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "lockin-figure-probe-{id}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    match write_samples(video, plan, &dir) {
        Ok(files) => Ok(Extracted { dir, files }),
        Err(err) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(err)
        }
    }
}

fn write_samples(video: &Path, plan: &VideoPlan, dir: &Path) -> Result<Vec<ShotFile>, String> {
    let mut indices = Vec::new();
    for sample in &plan.samples {
        if !indices.contains(&sample.index) {
            indices.push(sample.index);
        }
    }
    let args = ffmpeg_select_args(video, &indices, &dir.join("n%03d.png"));
    if args
        .iter()
        .any(|arg| arg == "-ss" || arg.starts_with("-ss"))
    {
        return Err("extractor must not seek with -ss".into());
    }
    let status = Command::new("ffmpeg")
        .args(&args)
        .status()
        .map_err(|err| format!("ffmpeg: {err}"))?;
    if !status.success() {
        return Err(format!("ffmpeg exit {status}"));
    }
    let mut files = Vec::with_capacity(plan.samples.len());
    for (ordinal, sample) in plan.samples.iter().enumerate() {
        let source_at = indices
            .iter()
            .position(|index| *index == sample.index)
            .ok_or_else(|| format!("missing frame {}", sample.index))?;
        let source = dir.join(format!("n{source_at:03}.png"));
        let name = format!(
            "s{ordinal:03}-mark{:.3}-frame{:.3}.png",
            sample.mark, sample.stamp
        );
        let path = dir.join(&name);
        std::fs::copy(&source, &path).map_err(|err| format!("{}: {err}", path.display()))?;
        let (width, height) = video_size(&path)?;
        if width != plan.width || height != plan.height {
            return Err(format!(
                "{} is {width}x{height}, recording is {}x{}",
                path.display(),
                plan.width,
                plan.height
            ));
        }
        files.push(ShotFile { name, path });
    }
    Ok(files)
}

fn ffmpeg_select_args(video: &Path, indices: &[usize], pattern: &Path) -> Vec<String> {
    let mut args = vec![
        "-v".to_owned(),
        "error".to_owned(),
        "-y".to_owned(),
        "-i".to_owned(),
        video.display().to_string(),
        "-fps_mode".to_owned(),
        "passthrough".to_owned(),
        "-vf".to_owned(),
        select_graph(indices),
        "-start_number".to_owned(),
        "0".to_owned(),
        pattern.display().to_string(),
    ];
    args.retain(|arg| arg != "-ss" && !arg.starts_with("-ss"));
    args
}

fn select_graph(indices: &[usize]) -> String {
    let expr = indices
        .iter()
        .map(|index| format!("eq(n\\,{index})"))
        .collect::<Vec<_>>()
        .join("+");
    format!("select={expr}")
}

/// Sample marks at `0, step, 2*step, ...` while the mark is still before `duration`.
fn sample_marks(duration: f64, step: f64) -> Vec<f64> {
    let mut marks = Vec::new();
    if !(duration.is_finite() && step.is_finite() && duration > 0.0 && step > 0.0) {
        return marks;
    }
    let mut n = 0.0;
    loop {
        let mark = n * step;
        if !mark.is_finite() || mark >= duration {
            break;
        }
        marks.push(mark);
        n += 1.0;
        if n > 100_000.0 {
            break;
        }
    }
    marks
}

/// Frame still on screen at `t`: greatest timestamp that is `<= t`.
fn on_screen(stamps: &[f64], t: f64) -> Option<usize> {
    stamps
        .iter()
        .enumerate()
        .filter(|(_, stamp)| stamp.is_finite() && **stamp <= t)
        .max_by(|left, right| {
            left.1
                .partial_cmp(right.1)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(index, _)| index)
}

fn screen_samples(stamps: &[f64], duration: f64, step: f64) -> Vec<ScreenSample> {
    sample_marks(duration, step)
        .into_iter()
        .filter_map(|mark| {
            let index = on_screen(stamps, mark)?;
            Some(ScreenSample {
                mark,
                index,
                stamp: stamps[index],
            })
        })
        .collect()
}

fn frame_stamps(video: &Path) -> Result<Vec<f64>, String> {
    let text = ffprobe(
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_frames",
            "-show_entries",
            "frame=best_effort_timestamp_time",
            "-of",
            "csv=p=0",
        ],
        video,
    )?;
    let mut stamps = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let stamp: f64 = line
            .parse()
            .map_err(|_| format!("bad frame timestamp {line}"))?;
        stamps.push(stamp);
    }
    if stamps.is_empty() {
        return Err(format!("no frames in {}", video.display()));
    }
    Ok(stamps)
}

fn duration_secs(video: &Path) -> Result<f64, String> {
    let text = ffprobe(
        &[
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "csv=p=0",
        ],
        video,
    )?;
    text.trim()
        .parse()
        .map_err(|_| format!("bad duration {}", text.trim()))
}

fn video_size(path: &Path) -> Result<(u32, u32), String> {
    let text = ffprobe(
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0",
        ],
        path,
    )?;
    let mut parts = text.trim().split(',');
    let width: u32 = parts
        .next()
        .unwrap_or("")
        .trim()
        .parse()
        .map_err(|_| format!("bad size {}", text.trim()))?;
    let height: u32 = parts
        .next()
        .unwrap_or("")
        .trim()
        .parse()
        .map_err(|_| format!("bad size {}", text.trim()))?;
    if width == 0 || height == 0 {
        return Err(format!("empty picture {}", path.display()));
    }
    Ok((width, height))
}

fn ffprobe(args: &[&str], path: &Path) -> Result<String, String> {
    let output = Command::new("ffprobe")
        .args(args)
        .arg("--")
        .arg(path)
        .output()
        .map_err(|err| format!("ffprobe: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "ffprobe failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn pictures(dir: &Path) -> Result<Vec<(String, String, PathBuf)>, String> {
    let id = dir
        .file_name()
        .ok_or_else(|| format!("no name for {}", dir.display()))?
        .to_string_lossy()
        .into_owned();
    let read = std::fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut rows = Vec::new();
    for entry in read {
        let entry = entry.map_err(|err| err.to_string())?;
        let path = entry.path();
        let Some(ext) = path.extension() else {
            continue;
        };
        if !ext.eq_ignore_ascii_case("jpg")
            && !ext.eq_ignore_ascii_case("jpeg")
            && !ext.eq_ignore_ascii_case("png")
        {
            continue;
        }
        rows.push((
            id.clone(),
            entry.file_name().to_string_lossy().into_owned(),
            path,
        ));
    }
    if rows.is_empty() {
        return Err(format!("no jpeg in {}", dir.display()));
    }
    rows.sort_by(|left, right| left.1.cmp(&right.1));
    Ok(rows)
}

fn num(value: f32) -> String {
    if value.is_nan() {
        "-".to_owned()
    } else {
        format!("{value:.4}")
    }
}

fn crops(boxes: &[FigureBox]) -> String {
    if boxes.is_empty() {
        return "-".to_owned();
    }
    boxes
        .iter()
        .map(|found| {
            format!(
                "{:.4}/{:.4}(h={:.3},p={:.3},s={:.3})",
                found.falcons, found.five, found.five_hentai, found.five_porn, found.five_sexy
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn frame_hides(row: &lockin_vision::FigureShot) -> bool {
    adult_hides(row.full_parts) || row.boxes.iter().any(|found| adult_hides(found.parts()))
}

#[cfg(test)]
mod tests {
    use super::{ffmpeg_select_args, on_screen, safe_id, sample_marks, screen_samples};

    #[test]
    fn samples_are_every_five_seconds_before_the_end() {
        let marks = sample_marks(171.068_389, 5.0);
        assert_eq!(marks.len(), 35);
        assert_eq!(marks[0], 0.0);
        assert_eq!(marks[24], 120.0);
        assert_eq!(*marks.last().unwrap(), 170.0);
        assert!(marks.iter().all(|mark| *mark < 171.068_389));
    }

    #[test]
    fn the_frame_at_120_is_the_one_still_on_screen() {
        let stamps = [113.361_267, 118.581_333, 124.908_978];
        let index = on_screen(&stamps, 120.0).unwrap();
        assert_eq!(index, 1);
        assert!((stamps[index] - 118.581_333).abs() < 1e-6);
        let seek_forward = stamps.iter().position(|stamp| *stamp >= 120.0).unwrap();
        assert_eq!(seek_forward, 2);
        assert!((stamps[seek_forward] - 124.908_978).abs() < 1e-6);
    }

    #[test]
    fn a_five_second_grid_keeps_that_frame_for_120() {
        let stamps = [0.0, 113.361_267, 118.581_333, 124.908_978, 165.450_789];
        let samples = screen_samples(&stamps, 171.068_389, 5.0);
        let at_120 = samples
            .iter()
            .find(|sample| (sample.mark - 120.0).abs() < 1e-6)
            .unwrap();
        assert_eq!(at_120.index, 2);
        assert!((at_120.stamp - 118.581_333).abs() < 1e-6);
        assert_eq!(samples.len(), 35);
    }

    #[test]
    fn ids_reject_path_separators() {
        assert!(safe_id("clip_01"));
        assert!(safe_id("a-b"));
        assert!(!safe_id(""));
        assert!(!safe_id("../etc"));
        assert!(!safe_id("a/b"));
        assert!(!safe_id("a\\b"));
    }

    #[test]
    fn the_extractor_does_not_seek() {
        let video = std::path::Path::new("clip.mp4");
        let pattern = std::path::Path::new("/tmp/n%03d.png");
        let args = ffmpeg_select_args(video, &[51], pattern);
        assert!(
            args.iter()
                .all(|arg| arg != "-ss" && !arg.starts_with("-ss"))
        );
        assert!(args.iter().any(|arg| arg.contains("eq(n\\,51)")));
        assert!(args.iter().any(|arg| arg == "-fps_mode"));
    }
}
