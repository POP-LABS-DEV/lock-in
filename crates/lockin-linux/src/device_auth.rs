//! Desktop device-lock confirmation.
//!
//! Android asks for the phone screen lock. Linux asks polkit to authenticate the
//! Lock-In window's user (`auth_self`), which runs the session PAM stack (face,
//! then the account password). The check does not grant root.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use crate::hardening::sudoers::valid_username;
use crate::window::session_env::GraphicalSession;

/// Polkit action installed at `/usr/share/polkit-1/actions/dev.lockin.v2.authenticate.policy`.
pub const ACTION_ID: &str = "dev.lockin.v2.authenticate";

const CONFIRM_TIMEOUT_SECS: &str = "120";

/// Asks the desktop session to confirm the person at the keyboard.
///
/// Returns false when the session is missing, the caller is not that user, the
/// dialog is dismissed, or polkit cannot show a prompt.
#[must_use]
pub fn confirm_device_lock(
    session: Option<&GraphicalSession>,
    caller_user: u32,
    caller_process: Option<u32>,
) -> bool {
    let Some(session) = session else {
        tracing::warn!("device lock: no desktop session");
        return false;
    };
    if caller_user == 0 || caller_user != session.uid {
        tracing::warn!(
            caller_user,
            session_user = session.uid,
            "device lock: caller is not the desktop user"
        );
        return false;
    }
    let caller_owner = caller_process.and_then(proc_owner);
    let leader = session_leader(session);
    let Some(process) = select_subject_process(
        session.uid,
        caller_process,
        caller_owner,
        proc_owner_of_self().unwrap_or(u32::MAX),
        leader.map(|(process, _)| process),
        leader.map(|(_, owner)| owner),
    ) else {
        tracing::warn!("device lock: no user process to confirm");
        return false;
    };
    let Some(owner) = proc_owner(process) else {
        tracing::warn!(process, "device lock: subject process disappeared");
        return false;
    };
    if owner != session.uid {
        tracing::warn!(
            process,
            owner,
            "device lock: subject is not the desktop user"
        );
        return false;
    }
    let Some(start_ticks) = proc_start_ticks(process) else {
        tracing::warn!(process, "device lock: could not read process start time");
        return false;
    };
    tracing::info!(process, owner, "device lock: asking the session to confirm");
    match polkit_confirm(process, owner, start_ticks) {
        PolkitOutcome::Granted => true,
        PolkitOutcome::Denied => false,
        // Some compositors (e.g. Hyprland without a logind-bound polkit agent)
        // return an instant unanswered challenge. Fall back to a direct
        // `/usr/bin/sudo -k -v` terminal prompt (no shell interpolation).
        PolkitOutcome::NoAgent => confirm_in_terminal(session),
    }
}

/// Picks the process polkit should challenge. Never a root process.
#[must_use]
pub fn select_subject_process(
    session_user: u32,
    caller_process: Option<u32>,
    caller_owner: Option<u32>,
    daemon_user: u32,
    leader_process: Option<u32>,
    leader_owner: Option<u32>,
) -> Option<u32> {
    if session_user == 0 {
        return None;
    }
    if let (Some(process), Some(owner)) = (caller_process, caller_owner)
        && owner == session_user
        && process > 1
    {
        return Some(process);
    }
    if daemon_user == 0
        && let (Some(process), Some(owner)) = (leader_process, leader_owner)
        && owner == session_user
        && process > 1
    {
        return Some(process);
    }
    None
}

/// `busctl` CheckAuthorization result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolkitDecision {
    pub granted: bool,
    pub challenge: bool,
}

/// Reads `is_authorized` and `is_challenge` from `busctl` output.
#[must_use]
pub fn polkit_decision(stdout: &str) -> PolkitDecision {
    let mut parts = stdout.split_whitespace();
    let Some(head) = parts.next() else {
        return PolkitDecision {
            granted: false,
            challenge: false,
        };
    };
    let granted = if head.starts_with('(') {
        parts.next() == Some("true")
    } else {
        head == "true"
    };
    let challenge = parts.next() == Some("true");
    PolkitDecision { granted, challenge }
}

/// True when `busctl` reported `is_authorized = true`.
#[must_use]
pub fn authorization_granted(stdout: &str) -> bool {
    polkit_decision(stdout).granted
}

#[must_use]
pub fn start_ticks_from_stat(stat: &str) -> Option<u64> {
    let after = stat.rfind(')')?;
    let rest = stat.get(after + 1..)?.trim_start();
    // Field 22 (starttime) is the 20th field after comm.
    rest.split_whitespace().nth(19)?.parse().ok()
}

#[must_use]
pub fn uid_from_status(text: &str) -> Option<u32> {
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("Uid:") else {
            continue;
        };
        return rest.split_whitespace().next()?.parse().ok();
    }
    None
}

enum PolkitOutcome {
    Granted,
    Denied,
    NoAgent,
}

fn polkit_confirm(process: u32, owner: u32, start_ticks: u64) -> PolkitOutcome {
    let process_s = process.to_string();
    let owner_s = owner.to_string();
    let ticks_s = start_ticks.to_string();
    let started = Instant::now();
    let output = Command::new("/usr/bin/timeout")
        .args([
            "--foreground",
            CONFIRM_TIMEOUT_SECS,
            "/usr/bin/busctl",
            "--system",
            "call",
            "org.freedesktop.PolicyKit1",
            "/org/freedesktop/PolicyKit1/Authority",
            "org.freedesktop.PolicyKit1.Authority",
            "CheckAuthorization",
            "(sa{sv})sa{ss}us",
            "unix-process",
            "3",
            "pid",
            "u",
            &process_s,
            "start-time",
            "t",
            &ticks_s,
            "uid",
            "i",
            &owner_s,
            ACTION_ID,
            "0",
            "1",
            "",
        ])
        .output();
    let output = match output {
        Ok(output) => output,
        Err(err) => {
            tracing::warn!(%err, "device lock: could not run polkit");
            return PolkitOutcome::NoAgent;
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        tracing::warn!(
            status = output.status.code(),
            stdout = stdout.trim(),
            stderr = stderr.trim(),
            "device lock: polkit confirmation failed"
        );
        return if output.status.code() == Some(124) {
            PolkitOutcome::Denied
        } else {
            PolkitOutcome::NoAgent
        };
    }
    let decision = polkit_decision(&stdout);
    if decision.granted {
        tracing::info!("device lock confirmed");
        return PolkitOutcome::Granted;
    }
    if decision.challenge && started.elapsed() < Duration::from_millis(1000) {
        tracing::info!("device lock: polkit returned a challenge without a dialog");
        return PolkitOutcome::NoAgent;
    }
    tracing::info!(stdout = stdout.trim(), "device lock was not confirmed");
    PolkitOutcome::Denied
}

fn confirm_in_terminal(session: &GraphicalSession) -> bool {
    let Some(bin) = [
        "/usr/bin/ghostty",
        "/usr/bin/kitty",
        "/usr/bin/alacritty",
        "/usr/bin/foot",
        "/usr/bin/xterm",
    ]
    .into_iter()
    .find(|path| Path::new(path).is_file()) else {
        tracing::warn!("device lock: no terminal for a password prompt");
        return false;
    };
    let title_args: &[&str] = if bin.ends_with("ghostty") {
        &["--title=Confirm it is you for Lock-In"]
    } else {
        &["-T", "Confirm it is you for Lock-In"]
    };
    let mut args = vec![
        "--foreground".to_owned(),
        CONFIRM_TIMEOUT_SECS.to_owned(),
        bin.to_owned(),
    ];
    args.extend(title_args.iter().map(|s| (*s).to_owned()));
    args.extend(
        ["-e", "/usr/bin/sudo", "-k", "-v"]
            .into_iter()
            .map(str::to_owned),
    );
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if session.wayland_display.is_none() {
        tracing::warn!("device lock: no Wayland display, the confirmation window cannot open");
    }
    tracing::info!(bin, "device lock: opening a confirmation window");
    let output =
        crate::window::hyprland::build_session_cmd(session, "/usr/bin/timeout", &refs).output();
    match output {
        Ok(output) if output.status.success() => {
            tracing::info!("device lock confirmed");
            true
        }
        Ok(output) => {
            tracing::warn!(
                status = output.status.code(),
                "device lock: confirmation window did not confirm"
            );
            false
        }
        Err(err) => {
            tracing::warn!(%err, "device lock: could not open a confirmation window");
            false
        }
    }
}

fn proc_owner(process: u32) -> Option<u32> {
    let text = fs::read_to_string(format!("/proc/{process}/status")).ok()?;
    uid_from_status(&text)
}

fn proc_owner_of_self() -> Option<u32> {
    let text = fs::read_to_string("/proc/self/status").ok()?;
    uid_from_status(&text)
}

fn proc_start_ticks(process: u32) -> Option<u64> {
    let text = fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
    start_ticks_from_stat(&text)
}

fn session_leader(session: &GraphicalSession) -> Option<(u32, u32)> {
    if !valid_username(&session.username) {
        return None;
    }
    let shown = Command::new("/usr/bin/loginctl")
        .args(["show-user", &session.username, "-p", "Display", "--value"])
        .output()
        .ok()?;
    if !shown.status.success() {
        return None;
    }
    let session_id = String::from_utf8(shown.stdout).ok()?;
    let session_id = session_id.trim();
    if !valid_session_id(session_id) {
        return None;
    }
    let leader = Command::new("/usr/bin/loginctl")
        .args(["show-session", session_id, "-p", "Leader", "--value"])
        .output()
        .ok()?;
    if !leader.status.success() {
        return None;
    }
    let process = String::from_utf8(leader.stdout)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()?;
    let owner = proc_owner(process)?;
    Some((process, owner))
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::{
        authorization_granted, polkit_decision, select_subject_process, start_ticks_from_stat,
        uid_from_status,
    };

    #[test]
    fn granted_reads_the_first_busctl_bool() {
        assert!(authorization_granted("(bba{ss}) true false 0"));
        assert!(!authorization_granted(
            "(bba{ss}) false true 1 \"polkit.result\" \"auth_self\""
        ));
        assert!(authorization_granted("true"));
        assert!(!authorization_granted(""));
        assert!(!authorization_granted("(bba{ss})"));
        let unanswered = polkit_decision("(bba{ss}) false true 1 \"polkit.result\" \"auth_self\"");
        assert!(!unanswered.granted);
        assert!(unanswered.challenge);
    }

    #[test]
    fn start_time_is_field_22_after_a_comm_with_spaces() {
        let stat = "1234 (lockin (app)) S 1 1 1 0 -1 0 0 0 0 0 0 0 0 20 0 1 0 0 99999 0 0";
        assert_eq!(start_ticks_from_stat(stat), Some(99_999));
        assert_eq!(start_ticks_from_stat("no-paren"), None);
    }

    #[test]
    fn status_uid_is_the_real_uid() {
        let text = "Name:\tlockin\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\n";
        assert_eq!(uid_from_status(text), Some(1000));
        assert_eq!(uid_from_status("Name:\tlockin\n"), None);
    }

    #[test]
    fn subject_is_the_lockin_window_never_root() {
        assert_eq!(
            select_subject_process(1000, Some(50), Some(1000), 0, Some(9), Some(1000)),
            Some(50)
        );
        assert_eq!(
            select_subject_process(1000, Some(1), Some(0), 0, Some(9), Some(1000)),
            Some(9)
        );
        assert_eq!(
            select_subject_process(1000, None, None, 0, Some(9), Some(1000)),
            Some(9)
        );
        assert_eq!(
            select_subject_process(1000, None, None, 1000, Some(9), Some(1000)),
            None
        );
        assert_eq!(
            select_subject_process(0, Some(50), Some(1000), 0, Some(9), Some(1000)),
            None
        );
        assert_eq!(
            select_subject_process(1000, Some(50), Some(0), 0, Some(1), Some(0)),
            None
        );
    }

    #[test]
    fn policy_asks_the_session_user_not_an_admin() {
        let text = include_str!("../packaging/dev.lockin.v2.authenticate.policy");
        assert!(text.contains("id=\"dev.lockin.v2.authenticate\""));
        assert!(text.contains("<allow_any>no</allow_any>"));
        assert!(text.contains("<allow_inactive>no</allow_inactive>"));
        assert!(text.contains("<allow_active>auth_self</allow_active>"));
        assert!(!text.contains("auth_admin"));
        assert!(!text.contains("auth_self_keep"));
        assert!(!text.contains("<allow_active>yes</allow_active>"));
    }
}
