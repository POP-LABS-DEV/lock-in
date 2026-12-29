use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new("../../proto");
    let mut files = Vec::new();
    collect_protos(&root.join("lockin"), &mut files)?;
    files.sort();

    // The FFI build for Android links only the messages, so services are behind the grpc feature.
    let grpc = std::env::var_os("CARGO_FEATURE_GRPC").is_some();
    tonic_prost_build::configure()
        .build_server(grpc)
        .build_client(grpc)
        .include_file("lockin.rs")
        .compile_protos(&files, &[root.to_path_buf()])?;

    println!("cargo:rerun-if-changed={}", root.display());
    lint_effects(&root.join("lockin"))?;
    Ok(())
}

/// Guarded messages must put an effect on every field. A missing option fails the build.
fn lint_effects(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let guarded = [
        "Flow",
        "ResponseLadder",
        "ResponseStep",
        "ReflectAction",
        "WhyPromptAction",
        "DelayAction",
        "RedirectAction",
        "BlockAction",
        "DisplayFilterAction",
        "PingAction",
        "Gate",
        "GateList",
        "ScheduleGate",
        "QuotaGate",
        "SignalGate",
        "CooldownGate",
        "ProfileGate",
        "NightPlan",
        "RampStep",
        "PassBudget",
        "AlarmPlan",
        "AlarmRing",
        "AndroidProtections",
        "IosProtections",
        "LinuxProtections",
        "MacProtections",
        "SourceRoot",
        "NetworkProtections",
    ];
    let mut files = Vec::new();
    collect_protos(dir, &mut files)?;
    let mut missing = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path)?;
        missing.extend(unmarked_fields(&text, &guarded));
    }
    if !missing.is_empty() {
        return Err(format!(
            "guarded fields need (lockin.common.v1.effect): {}",
            missing.join(", ")
        )
        .into());
    }
    Ok(())
}

fn unmarked_fields(text: &str, guarded: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut message: Option<String> = None;
    let mut depth = 0i32;
    let mut enum_depth = 0i32;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with("//") || line.is_empty() {
            continue;
        }
        if enum_depth > 0 {
            let opens = i32::try_from(line.matches('{').count()).unwrap_or(0);
            let closes = i32::try_from(line.matches('}').count()).unwrap_or(0);
            depth += opens;
            depth -= closes;
            enum_depth += opens;
            enum_depth -= closes;
            if enum_depth <= 0 {
                enum_depth = 0;
            }
            continue;
        }
        if let Some(name) = message_name(line)
            && depth == 0
        {
            message = Some(name.to_owned());
        }
        if line.starts_with("enum ") {
            enum_depth = 1;
        }
        if line.contains('=')
            && !line.starts_with("option ")
            && !line.starts_with("extend ")
            && !line.starts_with("oneof ")
            && message
                .as_deref()
                .is_some_and(|name| guarded.contains(&name))
            && looks_like_field(line)
            && !line.contains("(lockin.common.v1.effect)")
        {
            out.push(format!(
                "{}.{}",
                message.as_deref().unwrap_or("?"),
                field_name(line)
            ));
        }
        depth += i32::try_from(line.matches('{').count()).unwrap_or(0);
        depth -= i32::try_from(line.matches('}').count()).unwrap_or(0);
        if depth <= 0 {
            depth = 0;
            message = None;
        }
    }
    out
}

fn message_name(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("message ")?;
    let name = rest.split([' ', '{']).next()?;
    if name.is_empty() { None } else { Some(name) }
}

fn looks_like_field(line: &str) -> bool {
    let Some((left, _)) = line.split_once('=') else {
        return false;
    };
    let mut parts = left.split_whitespace();
    let first = parts.next().unwrap_or("");
    if first == "reserved" || first == "extensions" || first == "rpc" {
        return false;
    }
    parts.next().is_some()
}

fn field_name(line: &str) -> &str {
    line.split('=')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .last()
        .unwrap_or("?")
}

fn collect_protos(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            collect_protos(&path, out)?;
        } else if path.extension().is_some_and(|ext| ext == "proto") {
            out.push(path);
        }
    }
    Ok(())
}
