use std::path::Path;
use std::process::ExitCode;

use lockin_vision::{
    AdultParts, FREEPIK_HIGH_LINE, MARQO_LINE, ModelCatalog, RawFrame, VisionSession,
    modern_reason_at, read_figure_image,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cutoffs {
    marqo: f32,
    freepik: f32,
}

const STANDARD: Cutoffs = Cutoffs {
    marqo: MARQO_LINE,
    freepik: FREEPIK_HIGH_LINE,
};

#[derive(Debug, PartialEq)]
struct Options<'a> {
    proposed: Cutoffs,
    variant: Option<&'a str>,
    images: Vec<&'a Path>,
}

pub(super) fn run(catalog_path: &Path, weights: &Path, args: &[String]) -> ExitCode {
    let options = match parse(args) {
        Ok(options) => options,
        Err(err) => {
            eprintln!("figure-probe: {err}");
            super::usage();
            return ExitCode::from(2);
        }
    };
    match compare(catalog_path, weights, &options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("figure-probe: {err}");
            ExitCode::from(1)
        }
    }
}

fn parse(args: &[String]) -> Result<Options<'_>, String> {
    let mut marqo = None;
    let mut freepik = None;
    let mut variant = None;
    let mut images = Vec::new();
    let mut paths_only = false;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--" if !paths_only => paths_only = true,
            "--marqo" | "--freepik" if !paths_only => {
                let slot = if arg == "--marqo" {
                    &mut marqo
                } else {
                    &mut freepik
                };
                if slot.is_some() {
                    return Err(format!("{arg} may be specified only once"));
                }
                *slot = Some(parse_cutoff(arg, args.next())?);
            }
            "--variant" if !paths_only => {
                if variant.is_some() {
                    return Err("--variant may be specified only once".to_owned());
                }
                let name = args
                    .next()
                    .ok_or("--variant requires int8, fp16, or fp32")?;
                if !matches!(name, "int8" | "fp16" | "fp32") {
                    return Err("--variant requires int8, fp16, or fp32".to_owned());
                }
                variant = Some(name);
            }
            _ if !paths_only && arg.starts_with('-') => {
                return Err(format!("unknown calibration option {arg:?}"));
            }
            _ => {
                let path = Path::new(arg);
                if !path.extension().is_some_and(|ext| {
                    ["png", "jpg", "jpeg"]
                        .iter()
                        .any(|choice| ext.eq_ignore_ascii_case(choice))
                }) {
                    return Err(format!("expected a PNG or JPEG screenshot, got {arg:?}"));
                }
                images.push(path);
            }
        }
    }
    if marqo.is_none() && freepik.is_none() {
        return Err("calibration requires --marqo or --freepik".to_owned());
    }
    if images.is_empty() {
        return Err("calibration requires at least one screenshot".to_owned());
    }
    Ok(Options {
        proposed: Cutoffs {
            marqo: marqo.unwrap_or(STANDARD.marqo),
            freepik: freepik.unwrap_or(STANDARD.freepik),
        },
        variant,
        images,
    })
}

fn parse_cutoff(flag: &str, value: Option<&str>) -> Result<f32, String> {
    value
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| (0.0..=1.0).contains(value))
        .ok_or_else(|| format!("{flag} requires a finite number from 0 to 1"))
}

fn compare(catalog_path: &Path, weights: &Path, options: &Options<'_>) -> Result<(), String> {
    for &path in &options.images {
        if !path.is_file() {
            return Err(format!("{}: not a local screenshot file", path.display()));
        }
    }
    let mut catalog = ModelCatalog::load(catalog_path).map_err(|err| err.to_string())?;
    if !catalog.is_modern_adult() {
        return Err("calibration requires a Marqo and Freepik catalog".to_owned());
    }
    if let Some(name) = options.variant {
        for id in ["marqo", "freepik"] {
            catalog
                .select_variant(id, name)
                .map_err(|err| err.to_string())?;
        }
    }
    let mut session = VisionSession::open(&catalog, weights).map_err(|err| err.to_string())?;
    let marqo = catalog
        .variant_file("marqo")
        .map_err(|err| err.to_string())?;
    let freepik = catalog
        .variant_file("freepik")
        .map_err(|err| err.to_string())?;
    println!(
        "weights marqo={marqo:?} freepik={freepik:?} figure={:?}",
        session.figure_file()
    );
    println!(
        "cutoffs default=[marqo={} freepik={}] proposed=[marqo={} freepik={}]",
        STANDARD.marqo, STANDARD.freepik, options.proposed.marqo, options.proposed.freepik
    );
    for &path in &options.images {
        let name = path.to_string_lossy();
        let (rgba, width, height) = read_figure_image(path).map_err(|err| err.to_string())?;
        let frame = RawFrame {
            rgba: &rgba,
            width,
            height,
        };
        let mut evaluate = |cutoffs| {
            score(&mut session, &frame, cutoffs).map_err(|err| format!("{name:?}: {err}"))
        };
        let baseline = evaluate(STANDARD)?;
        let proposed = evaluate(options.proposed)?;
        println!("image={name:?} size={width}x{height} default=[{baseline}] proposed=[{proposed}]");
    }
    Ok(())
}

fn score(
    session: &mut VisionSession,
    frame: &RawFrame<'_>,
    cutoffs: Cutoffs,
) -> Result<String, lockin_vision::VisionError> {
    let parts = session.score_adult_at(frame, cutoffs.marqo, cutoffs.freepik)?;
    Ok(report(parts, cutoffs, session.last_crop()))
}

fn report(parts: AdultParts, cutoffs: Cutoffs, selected_box: Option<(u32, u32)>) -> String {
    let reason = modern_reason_at(parts.falcons, parts.freepik, cutoffs.marqo, cutoffs.freepik);
    let decision = if reason.hides() { "yes" } else { "no" };
    let view = selected_box.map_or_else(
        || "full-frame".to_owned(),
        |(w, h)| format!("figure-{w}x{h}"),
    );
    let freepik = parts.freepik.map_or_else(
        || "freepik=not-run".to_owned(),
        |fp| {
            format!(
                "freepik=(neutral:{:.4},low:{:.4},medium:{:.4},high:{:.4},medium+high:{:.4})",
                fp.neutral,
                fp.low,
                fp.medium,
                fp.high,
                fp.medium + fp.high,
            )
        },
    );
    format!(
        "match={decision} reason={} selected={view} marqo={:.4} {freepik}",
        reason.name(),
        parts.falcons
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockin_vision::FreepikParts;

    fn arguments(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn one_cutoff_keeps_the_other_default_and_uses_the_catalog_variant() {
        let args = arguments(&["--marqo", "0.61", "local screenshot.png"]);
        let picked = parse(&args).unwrap();
        assert_eq!(
            picked,
            Options {
                proposed: Cutoffs {
                    marqo: "0.61".parse().unwrap(),
                    ..STANDARD
                },
                variant: None,
                images: vec![Path::new("local screenshot.png")],
            }
        );
    }

    #[test]
    fn accepts_boundary_cutoffs_variant_and_multiple_paths() {
        let args = arguments(&[
            "--freepik",
            "1",
            "--variant",
            "fp32",
            "--marqo",
            "0",
            "a.JPEG",
            "--",
            "-b.PNG",
        ]);
        let picked = parse(&args).unwrap();
        assert_eq!(
            picked,
            Options {
                proposed: Cutoffs {
                    marqo: 0.0,
                    freepik: 1.0,
                },
                variant: Some("fp32"),
                images: vec![Path::new("a.JPEG"), Path::new("-b.PNG")],
            }
        );
    }

    #[test]
    fn refuses_missing_or_ambiguous_arguments_and_out_of_range_cutoffs() {
        for args in [
            &["pic.png"][..],
            &["--marqo", "0.5"],
            &["--marqo"],
            &["--marqo", "0.5", "--marqo", "0.6", "pic.png"],
            &["--marqo", "0.5", "--variant", "fp8", "pic.png"],
            &[
                "--marqo",
                "0.5",
                "--variant",
                "fp16",
                "--variant",
                "int8",
                "pic.png",
            ],
            &["--unknown", "0.5", "pic.png"],
            &["--marqo", "0.5", "clip.mp4"],
        ] {
            assert!(parse(&arguments(args)).is_err(), "{args:?}");
        }
        for value in ["NaN", "inf", "-0.01", "1.01", "75%", ""] {
            assert!(
                parse(&arguments(&["--freepik", value, "pic.png"])).is_err(),
                "{value:?}"
            );
        }
    }

    #[test]
    fn reports_the_actual_match_branch_and_non_run_reason() {
        let clear = AdultParts::from_modern(0.1, None);
        assert_eq!(
            report(clear, STANDARD, None),
            "match=no reason=below-escalation selected=full-frame marqo=0.1000 freepik=not-run"
        );
        let candidate = AdultParts::from_modern(
            0.6,
            Some(FreepikParts {
                neutral: 0.1,
                low: 0.1,
                medium: 0.25,
                high: 0.55,
            }),
        );
        let default = report(candidate, STANDARD, Some((100, 200)));
        assert!(default.contains("match=yes reason=confirmed-high selected=figure-100x200"));
        assert!(default.contains("medium+high:0.8000"));
        let proposed = report(
            candidate,
            Cutoffs {
                freepik: 0.9,
                ..STANDARD
            },
            Some((100, 200)),
        );
        assert!(proposed.contains("match=no reason=no-match"));
    }
}
