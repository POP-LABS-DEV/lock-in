//! Carries out a [`WindowResponse`](super::respond::WindowResponse) on the desktop session.
//!
//! The overlay is a session process spoken to over stdin. Suspend closes the window and
//! sends `SIGTERM` so the app exits cleanly and closes its Wayland/PipeWire/D-Bus sockets,
//! rather than freezing it via `cgroup.freeze` or `SIGSTOP` (which stalls `SCM_RIGHTS`
//! receive queues and exhausts the kernel per-UID `unix_inflight` limit).

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

use lockin_proto::policy::v1::Verdict;
use lockin_proto::sync::v1::PolicyBundle;
use tokio::sync::Mutex;

use crate::companions::alarms::AlarmAudioPlayer;
use crate::window::ActiveWindow;
use crate::window::cgroup::{SuspendPlan, is_native_host_pid, plan_suspend, process_tree};
use crate::window::desktop_apps::open_link;
use crate::window::hyprland::{build_session_cmd, close_window_safe};
use crate::window::respond::{WindowEffect, WindowResponse, alarm_interval_ms, cover_copy};
use crate::window::session_env::GraphicalSession;

const CLOSE_COOLDOWN_MS: i64 = 1_000;
const TERMINATE_COOLDOWN_MS: i64 = 2_000;
const MEDIA_COOLDOWN_MS: i64 = 2_000;

/// Overlay process, alarm loop, termination cooldowns, and notification memory for one session.
pub struct WindowActions {
    state_dir: PathBuf,
    overlay: OverlayProc,
    alarm: AlarmAudioPlayer,
    alarm_flow: Option<String>,
    alarm_at_ms: i64,
    last_close: HashMap<String, i64>,
    last_terminate: HashMap<u32, (i64, u8)>,
    media_at: HashMap<String, i64>,
    notify_app: Option<String>,
    notified: HashSet<String>,
    pub last_app: Option<String>,
    overlay_warned: bool,
}

impl WindowActions {
    #[must_use]
    pub fn new(state_dir: PathBuf, alarm: AlarmAudioPlayer) -> Self {
        Self {
            state_dir,
            overlay: OverlayProc::default(),
            alarm,
            alarm_flow: None,
            alarm_at_ms: 0,
            last_close: HashMap::new(),
            last_terminate: HashMap::new(),
            media_at: HashMap::new(),
            notify_app: None,
            notified: HashSet::new(),
            last_app: None,
            overlay_warned: false,
        }
    }

    /// Hides the cover. Used when focus moves to a safe app or the session locks.
    pub fn hide_cover(&mut self) {
        self.overlay.hide();
    }

    /// Runs `response` for `win`. Close and suspend each use per-target cooldowns.
    #[allow(clippy::too_many_arguments)]
    pub async fn apply(
        &mut self,
        session: &GraphicalSession,
        bundle: &PolicyBundle,
        win: &ActiveWindow,
        verdict: &Verdict,
        response: &WindowResponse,
        now_unix_ms: i64,
        capture_guard: &Arc<Mutex<()>>,
    ) {
        if response.stop_media {
            self.pause_media(
                session,
                &win.app_id,
                response.abandon_audio_focus,
                now_unix_ms,
            );
        }
        self.ring(session, verdict, response, now_unix_ms);
        match &response.effect {
            WindowEffect::Notify { title, body } => {
                self.notify_once(session, &win.app_id, &verdict.flow_id, title, body);
            }
            WindowEffect::Unavailable => {
                self.notify_once(
                    session,
                    &win.app_id,
                    &verdict.flow_id,
                    "Lock-In",
                    "That app is not on this computer.",
                );
            }
            WindowEffect::Cover { countdown_seconds } => {
                let (headline, detail) = cover_copy(verdict);
                self.show_cover(
                    session,
                    bundle,
                    win,
                    verdict,
                    &headline,
                    &detail,
                    *countdown_seconds,
                );
            }
            _ => self.overlay.hide(),
        }
        match &response.effect {
            WindowEffect::Launch { desktop_id } => launch_desktop(session, desktop_id),
            WindowEffect::OpenUrl { url } => open_link(Some(session), &win.app_id, url, false),
            _ => {}
        }
        let should_close = matches!(
            response.effect,
            WindowEffect::Close
                | WindowEffect::Suspend
                | WindowEffect::Launch { .. }
                | WindowEffect::OpenUrl { .. }
                | WindowEffect::Unavailable
        );
        if should_close {
            self.close_address(
                session,
                &win.app_id,
                &verdict.flow_id,
                &win.address,
                capture_guard,
                now_unix_ms,
            )
            .await;
        }
        if matches!(response.effect, WindowEffect::Suspend) {
            self.suspend_app(win, now_unix_ms);
        }
    }

    /// Drops the overlay and the alarm when the graphical session goes away.
    pub fn session_ended(&mut self) {
        self.overlay.stop();
        if self.alarm_flow.take().is_some() {
            self.alarm.stop();
        }
    }

    /// Stops the overlay and alarm on daemon shutdown.
    pub fn shutdown(&mut self) {
        if self.alarm_flow.take().is_some() {
            self.alarm.stop();
        }
        self.overlay.stop();
    }

    #[allow(clippy::too_many_arguments)]
    fn show_cover(
        &mut self,
        session: &GraphicalSession,
        bundle: &PolicyBundle,
        win: &ActiveWindow,
        verdict: &Verdict,
        headline: &str,
        detail: &str,
        countdown_seconds: i32,
    ) {
        let rule_title = bundle
            .flows
            .iter()
            .find(|f| f.id == verdict.flow_id && !f.title.trim().is_empty())
            .map_or("", |f| f.title.trim());
        let block_screen = bundle
            .settings
            .as_ref()
            .and_then(|s| s.block_screen.as_ref());
        let cover_line = block_screen
            .map(|bs| bs.message.trim())
            .filter(|m| !m.is_empty())
            .or_else(|| {
                verdict
                    .intention
                    .as_ref()
                    .map(|i| i.instead.trim())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("");
        let show_clock = block_screen.is_none_or(|bs| bs.show_clock);
        let strict = verdict.step.as_ref().is_some_and(|step| {
            matches!(
                &step.action,
                Some(lockin_proto::policy::v1::response_step::Action::Block(b))
                    if b.lockout_rest_of_day
            )
        });
        let tone = if strict {
            "danger"
        } else if countdown_seconds > 0 {
            "info"
        } else {
            "accent"
        };
        let night = verdict.flow_id.starts_with("night:") && verdict.ends_at_unix_ms > 0;
        let cause = if night {
            "Night Contract"
        } else if strict {
            "Locked for today"
        } else if countdown_seconds > 0 {
            "Pause"
        } else {
            "Blocked"
        };
        let target = clean_app_label(&win.app_id);

        let line = serde_json::json!({
            "action": "show",
            "headline": headline,
            "detail": detail,
            "countdown_seconds": countdown_seconds,
            "allow_ask_buddy": !night,
            "night": night,
            "dismiss": false,
            "target": target,
            "rule_title": rule_title,
            "flow_id": verdict.flow_id,
            "cause": cause,
            "tone": tone,
            "cover_line": cover_line,
            "show_clock": show_clock,
            "window_address": win.address,
        })
        .to_string();
        if !self.overlay.write_line(session, &line) && !self.overlay_warned {
            self.overlay_warned = true;
            tracing::warn!("lockin-overlay is not running, so a cover cannot be shown");
        }
    }

    fn ring(
        &mut self,
        session: &GraphicalSession,
        verdict: &Verdict,
        response: &WindowResponse,
        now_unix_ms: i64,
    ) {
        let WindowEffect::Alarm {
            sound_id,
            interval_ms,
            title,
            body,
        } = &response.effect
        else {
            if self.alarm_flow.take().is_some() {
                self.alarm.stop();
            }
            return;
        };
        let interval = alarm_interval_ms(*interval_ms);
        let same = self.alarm_flow.as_deref() == Some(verdict.flow_id.as_str());
        if same && now_unix_ms.saturating_sub(self.alarm_at_ms) < interval {
            return;
        }
        self.alarm
            .play(&self.state_dir, Some(session), sound_id, 100);
        if !same {
            AlarmAudioPlayer::notify_ring(Some(session), title, body);
        }
        self.alarm_flow = Some(verdict.flow_id.clone());
        self.alarm_at_ms = now_unix_ms;
    }

    fn notify_once(
        &mut self,
        session: &GraphicalSession,
        app_id: &str,
        flow_id: &str,
        title: &str,
        body: &str,
    ) {
        if self.notify_app.as_deref() != Some(app_id) {
            self.notified.clear();
            self.notify_app = Some(app_id.to_owned());
        }
        let key = format!("{app_id}\u{0}{flow_id}");
        if !self.notified.insert(key) {
            return;
        }
        let title = one_line(title);
        let body = one_line(body);
        let _ = build_session_cmd(
            session,
            "notify-send",
            &["-u", "normal", "-a", "Lock-In", &title, &body],
        )
        .spawn();
    }

    fn pause_media(
        &mut self,
        session: &GraphicalSession,
        app_id: &str,
        all_players: bool,
        now_unix_ms: i64,
    ) {
        if self
            .media_at
            .get(app_id)
            .is_some_and(|then| now_unix_ms.saturating_sub(*then) < MEDIA_COOLDOWN_MS)
        {
            return;
        }
        self.media_at.insert(app_id.to_owned(), now_unix_ms);
        if all_players {
            let _ = build_session_cmd(session, "playerctl", &["--all-players", "pause"]).status();
            return;
        }
        for name in player_names(app_id) {
            let _ = build_session_cmd(session, "playerctl", &["--player", &name, "pause"]).status();
        }
    }

    async fn close_address(
        &mut self,
        session: &GraphicalSession,
        app_id: &str,
        flow_id: &str,
        address: &str,
        capture_guard: &Arc<Mutex<()>>,
        now_unix_ms: i64,
    ) {
        if self
            .last_close
            .get(address)
            .is_some_and(|then| now_unix_ms.saturating_sub(*then) < CLOSE_COOLDOWN_MS)
        {
            return;
        }
        self.last_close
            .retain(|_, then| now_unix_ms.saturating_sub(*then) < 30_000);
        self.last_close.insert(address.to_owned(), now_unix_ms);
        let closed = close_window_safe(session, address, capture_guard).await;
        tracing::info!(
            app = %app_id,
            flow = %flow_id,
            address = %address,
            closed,
            "window close enforced"
        );
    }

    fn suspend_app(&mut self, win: &ActiveWindow, now_unix_ms: i64) {
        let Some(pid) = win.pid else {
            tracing::warn!(app_id = %win.app_id, "suspend has no pid, so only window close ran");
            return;
        };
        if let Some(&(then, _)) = self.last_terminate.get(&pid)
            && now_unix_ms.saturating_sub(then) < TERMINATE_COOLDOWN_MS
        {
            return;
        }
        self.last_terminate
            .retain(|_, (then, _)| now_unix_ms.saturating_sub(*then) < 60_000);
        let prior_attempts = self.last_terminate.get(&pid).map_or(0, |&(_, n)| n);

        let rows = proc_parents();
        let tree: Vec<u32> = process_tree(pid, &rows)
            .into_iter()
            .filter(|&p| p >= 100 && !is_native_host_pid(p))
            .collect();
        match plan_suspend(&win.app_id, pid, &tree) {
            SuspendPlan::Refuse => {}
            SuspendPlan::TerminatePids(pids) => {
                let targets = select_terminate_targets(pid, &pids, prior_attempts);
                if targets.is_empty() {
                    return;
                }
                self.last_terminate
                    .insert(pid, (now_unix_ms, prior_attempts.saturating_add(1)));
                signal_pids(&targets, "-TERM");
                tracing::info!(
                    app = %win.app_id,
                    pid,
                    targets = targets.len(),
                    attempt = prior_attempts.saturating_add(1),
                    "app terminate enforced for suspend"
                );
            }
        }
    }
}

/// First attempt signals only `root_pid` so browsers/Electron apps flush session state
/// and tear down child workers cleanly. Retries signal the full filtered process tree.
#[must_use]
fn select_terminate_targets(root_pid: u32, tree: &[u32], prior_attempts: u8) -> Vec<u32> {
    if prior_attempts == 0 {
        if root_pid >= 100 && tree.contains(&root_pid) {
            vec![root_pid]
        } else {
            tree.iter().copied().filter(|&p| p >= 100).collect()
        }
    } else {
        tree.iter().copied().filter(|&p| p >= 100).collect()
    }
}

impl Drop for WindowActions {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// `playerctl` names for `app_id`. Browsers follow the player they usually publish.
#[must_use]
pub fn player_names(app_id: &str) -> Vec<String> {
    let id = app_id.to_ascii_lowercase();
    let mut names = Vec::new();
    if id.contains("spotify") {
        push_player(&mut names, "spotify");
    }
    if id.contains("mpv") {
        push_player(&mut names, "mpv");
    }
    if id.contains("vlc") {
        push_player(&mut names, "vlc");
    }
    if id.contains("zen") || id.contains("firefox") || id.contains("librewolf") {
        push_player(&mut names, "firefox");
        push_player(&mut names, "zen");
    }
    if id.contains("chrom") || id.contains("brave") || id.contains("edge") || id.contains("vivaldi")
    {
        push_player(&mut names, "chromium");
    }
    if names.is_empty() {
        let token = id.rsplit('.').next().unwrap_or(id.as_str());
        if token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
            && !token.is_empty()
        {
            push_player(&mut names, token);
        }
    }
    names
}

fn push_player(names: &mut Vec<String>, name: &str) {
    if !names.iter().any(|existing| existing == name) {
        names.push(name.to_owned());
    }
}

fn launch_desktop(session: &GraphicalSession, desktop_id: &str) {
    let id = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    if id.is_empty()
        || id.len() > 200
        || id == "."
        || id == ".."
        || id.contains("..")
        || !id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
    {
        return;
    }
    let _ = build_session_cmd(session, "gtk-launch", &[id]).spawn();
}

fn one_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    flat.chars().take(180).collect()
}

fn clean_app_label(app_id: &str) -> String {
    let trimmed = app_id.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let tail = trimmed.rsplit('.').next().unwrap_or(trimmed);
    let mut chars = tail.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn proc_parents() -> Vec<(u32, u32)> {
    let mut rows = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return rows;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        let Ok(status) = std::fs::read_to_string(entry.path().join("status")) else {
            continue;
        };
        let Some(parent) = status.lines().find_map(|line| {
            line.strip_prefix("PPid:")
                .and_then(|rest| rest.trim().parse::<u32>().ok())
        }) else {
            continue;
        };
        rows.push((pid, parent));
    }
    rows
}

fn signal_pids(pids: &[u32], signal: &str) {
    for pid in pids {
        if *pid < 100 {
            continue;
        }
        let _ = Command::new("kill")
            .args([signal, &pid.to_string()])
            .status();
    }
}

#[derive(Default)]
struct OverlayProc {
    child: Option<Child>,
    stdin: Option<std::process::ChildStdin>,
    last_line: Option<String>,
}

impl OverlayProc {
    fn write_line(&mut self, session: &GraphicalSession, line: &str) -> bool {
        if self.last_line.as_deref() == Some(line) && self.child.is_some() {
            return true;
        }
        if !self.ensure(session) {
            return false;
        }
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        if writeln!(stdin, "{line}").is_ok() && stdin.flush().is_ok() {
            self.last_line = Some(line.to_owned());
            true
        } else {
            self.stop();
            false
        }
    }

    fn hide(&mut self) {
        if self.child.is_none() {
            return;
        }
        let line = "{\"action\":\"hide\"}";
        if self.last_line.as_deref() == Some(line) {
            return;
        }
        if let Some(stdin) = self.stdin.as_mut()
            && writeln!(stdin, "{line}").is_ok()
            && stdin.flush().is_ok()
        {
            self.last_line = Some(line.to_owned());
        }
    }

    fn ensure(&mut self, session: &GraphicalSession) -> bool {
        if let Some(child) = self.child.as_mut()
            && child.try_wait().ok().flatten().is_none()
        {
            return self.stdin.is_some();
        }
        self.stop();
        let Some(bin) = overlay_binary(session) else {
            return false;
        };
        let mut cmd = build_session_cmd(session, &bin.to_string_lossy(), &[]);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let Ok(mut child) = cmd.spawn() else {
            return false;
        };
        self.stdin = child.stdin.take();
        self.child = Some(child);
        self.last_line = None;
        self.stdin.is_some()
    }

    fn stop(&mut self) {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.last_line = None;
    }
}

impl Drop for OverlayProc {
    fn drop(&mut self) {
        self.stop();
    }
}

fn overlay_binary(session: &GraphicalSession) -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("/usr/lib/lockin/lockin-overlay"),
        PathBuf::from("/usr/bin/lockin-overlay"),
        session.home.join(".local/bin/lockin-overlay"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::{player_names, select_terminate_targets};

    #[test]
    fn zen_pauses_the_browser_player() {
        let names = player_names("app.zen_browser.zen");
        assert!(names.iter().any(|name| name == "firefox"));
        assert!(names.iter().any(|name| name == "zen"));
        assert_eq!(player_names("spotify"), vec!["spotify".to_owned()]);
    }

    #[test]
    fn terminate_targets_root_first_then_full_tree_on_retry() {
        let tree = vec![1200, 1201, 1202];
        assert_eq!(select_terminate_targets(1200, &tree, 0), vec![1200]);
        assert_eq!(
            select_terminate_targets(1200, &tree, 1),
            vec![1200, 1201, 1202]
        );
        assert_eq!(select_terminate_targets(50, &[50, 200], 0), vec![200]);
    }
}
