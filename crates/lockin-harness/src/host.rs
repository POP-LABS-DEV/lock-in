use std::collections::HashSet;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use fs2::FileExt;

use crate::error::HarnessError;
use crate::serial::validate_serial;

/// Env ctl.sh checks so a nested `flock` does not deadlock on the lock this process holds.
pub const LOCK_HELD_ENV: &str = "LOCKIN_HARNESS_LOCK_HELD";

const LOCK_WAIT: Duration = Duration::from_secs(600);

static CTL_MUTATION: Mutex<()> = Mutex::new(());

/// `held` is true while [`HarnessLock`] is alive. ctl.sh skips its own flock in that case.
#[must_use]
pub fn lock_held_assignment(held: bool) -> Option<(&'static str, &'static str)> {
    held.then_some((LOCK_HELD_ENV, "1"))
}

#[must_use]
pub fn harness_lock_path() -> PathBuf {
    let base = env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    base.join("lockin-harness.lock")
}

pub(crate) struct CmdOut {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CmdOut {
    fn from_output(output: Output) -> Self {
        Self {
            status: status_code(output.status),
            stdout: output.stdout,
            stderr: output.stderr,
        }
    }

    pub(crate) fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub(crate) fn combined_text(&self) -> String {
        format!(
            "{}{}",
            String::from_utf8_lossy(&self.stdout),
            String::from_utf8_lossy(&self.stderr)
        )
    }
}

fn status_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

/// Emulator control. `SHARD` is set for shard-scoped commands and left unset for
/// `up-many` / `down-all`. The flag form is not passed: ctl.sh takes the command as argv[1].
#[derive(Clone)]
pub(crate) struct Ctl {
    root: std::path::PathBuf,
    script: std::path::PathBuf,
    lock_held: bool,
}

impl Ctl {
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            script: root.join("harness/emulator/ctl.sh"),
            lock_held: false,
        }
    }

    /// ctl.sh children must see [`LOCK_HELD_ENV`] or they flock the same file and deadlock.
    pub(crate) fn holding_lock(root: &Path) -> Self {
        let mut ctl = Self::new(root);
        ctl.lock_held = true;
        ctl
    }

    pub(crate) fn call(&self, shard: Option<u32>, args: &[&str]) -> Result<CmdOut, HarnessError> {
        let _mutation = mutation_guard(args);
        if !self.script.is_file() {
            return Err(HarnessError::Run(format!(
                "missing emulator ctl {}",
                self.script.display()
            )));
        }
        let mut cmd = Command::new(&self.script);
        cmd.current_dir(&self.root).stdin(Stdio::null());
        if let Some(shard) = shard {
            cmd.env("SHARD", shard.to_string());
        }
        if let Some((key, value)) = lock_held_assignment(self.lock_held) {
            cmd.env(key, value);
        }
        cmd.args(args);
        let output = cmd
            .output()
            .map_err(|err| HarnessError::Run(format!("ctl {}: {err}", args.join(" "))))?;
        Ok(CmdOut::from_output(output))
    }

    pub(crate) fn serial(&self, shard: u32) -> Result<String, HarnessError> {
        let out = self.call(Some(shard), &["serial"])?;
        if out.status != 0 {
            return Err(HarnessError::Run(format!(
                "ctl serial shard {shard} failed: {}",
                out.combined_text()
            )));
        }
        let text = out.stdout_text();
        let serial = text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_string();
        let expected = crate::serial::serial_for_shard(shard);
        if serial != expected {
            return Err(HarnessError::Preflight(format!(
                "shard {shard} reported serial {serial}, expected {expected}"
            )));
        }
        Ok(serial)
    }
}

/// Exclusive lock for `provision`, `run`, and `failing`. Drop releases it.
pub(crate) struct HarnessLock {
    file: File,
    owns_lock: bool,
}

impl HarnessLock {
    pub(crate) fn acquire() -> Result<Self, HarnessError> {
        Self::acquire_at(&harness_lock_path(), LOCK_WAIT)
    }

    fn acquire_at(path: &Path, timeout: Duration) -> Result<Self, HarnessError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| HarnessError::Run(format!("create {}: {err}", parent.display())))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(|err| HarnessError::Run(format!("open {}: {err}", path.display())))?;
        // Same rule as ctl.sh: a parent that already holds the flock sets this so we
        // do not take it again (deadlock) or drop it between provision and run.
        if env::var(LOCK_HELD_ENV).ok().as_deref() == Some("1") {
            return Ok(Self {
                file,
                owns_lock: false,
            });
        }
        wait_for_lock(&file, timeout).map_err(|err| {
            HarnessError::Run(format!(
                "timed out waiting for harness lock {}: {err}",
                path.display()
            ))
        })?;
        Ok(Self {
            file,
            owns_lock: true,
        })
    }
}

impl Drop for HarnessLock {
    fn drop(&mut self) {
        if self.owns_lock {
            let _ = self.file.unlock();
        }
    }
}

fn wait_for_lock(file: &File, timeout: Duration) -> io::Result<()> {
    let start = Instant::now();
    let mut announced = false;
    loop {
        match file.try_lock_exclusive() {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if timeout.is_zero() || start.elapsed() >= timeout {
                    return Err(err);
                }
                if !announced {
                    eprintln!(
                        "lockin-harness: waiting up to {}s for another harness operation to finish",
                        timeout.as_secs()
                    );
                    announced = true;
                }
                thread::sleep(Duration::from_millis(200));
            }
            Err(err) => return Err(err),
        }
    }
}

fn is_mutating_ctl(args: &[&str]) -> bool {
    matches!(
        args.first().copied(),
        Some("up" | "up-many" | "down" | "down-all" | "snapshot-save" | "snapshot-load")
    )
}

fn mutation_guard(args: &[&str]) -> Option<MutexGuard<'static, ()>> {
    if !is_mutating_ctl(args) {
        return None;
    }
    Some(
        CTL_MUTATION
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

pub(crate) fn ensure(out: &CmdOut, action: &str) -> Result<(), HarnessError> {
    if out.status == 0 {
        Ok(())
    } else {
        Err(HarnessError::Run(format!(
            "{action} failed: {}",
            out.combined_text()
        )))
    }
}

/// adb is always `adb -s <serial>`. Arguments are argv, never a shell string.
#[derive(Clone)]
pub(crate) struct Adb {
    serial: String,
    allowed: HashSet<String>,
}

impl Adb {
    pub(crate) fn new(serial: &str, allowed: &HashSet<String>) -> Result<Self, HarnessError> {
        validate_serial(serial, allowed).map_err(HarnessError::Preflight)?;
        Ok(Self {
            serial: serial.trim().to_string(),
            allowed: allowed.clone(),
        })
    }

    pub(crate) fn call(&self, args: &[&str]) -> Result<CmdOut, HarnessError> {
        self.guard(args)?;
        let mut cmd = self.command(args);
        let output = cmd
            .output()
            .map_err(|err| HarnessError::Run(format!("adb {}: {err}", args.join(" "))))?;
        Ok(CmdOut::from_output(output))
    }

    pub(crate) fn spawn(
        &self,
        args: &[&str],
        stdout: impl Into<Stdio>,
        stderr: impl Into<Stdio>,
    ) -> Result<Child, HarnessError> {
        self.guard(args)?;
        let mut cmd = self.command(args);
        cmd.stdout(stdout).stderr(stderr);
        cmd.spawn()
            .map_err(|err| HarnessError::Run(format!("adb {}: {err}", args.join(" "))))
    }

    fn guard(&self, args: &[&str]) -> Result<(), HarnessError> {
        validate_serial(&self.serial, &self.allowed).map_err(HarnessError::Preflight)?;
        if args.iter().any(|arg| *arg == "-s" || *arg == "--serial") {
            return Err(HarnessError::Preflight(
                "refusing adb arguments that retarget the serial".to_string(),
            ));
        }
        Ok(())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new("adb");
        // ctl.sh owns this server. The default server may already list a handset,
        // and ANDROID_SERIAL would select it when a command forgot `-s`.
        let port = env::var("ANDROID_ADB_SERVER_PORT").unwrap_or_else(|_| "15037".to_string());
        cmd.env("ANDROID_ADB_SERVER_PORT", port);
        cmd.env_remove("ANDROID_SERIAL");
        if let Some(key) = harness_vendor_key() {
            cmd.env("ADB_VENDOR_KEYS", key);
        }
        cmd.stdin(Stdio::null())
            .arg("-s")
            .arg(&self.serial)
            .args(args);
        cmd
    }
}

fn harness_vendor_key() -> Option<std::path::PathBuf> {
    let mut dir = env::current_dir().ok()?;
    loop {
        let key = dir.join("harness/emulator/.keys/adbkey");
        if key.is_file() {
            return Some(key);
        }
        if !dir.pop() {
            return None;
        }
    }
}

pub(crate) fn stop_child(child: &mut Child) {
    let pid = child.id().to_string();
    // SIGINT lets adb flush. SIGKILL drops the last logcat lines, including LOCKIN_OUTCOME.
    let _ = Command::new("kill").args(["-INT", &pid]).status();
    thread::sleep(Duration::from_millis(200));
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub(crate) fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{HarnessLock, lock_held_assignment};

    #[test]
    fn lock_held_env_handoff() {
        assert_eq!(
            lock_held_assignment(true),
            Some(("LOCKIN_HARNESS_LOCK_HELD", "1"))
        );
        assert_eq!(lock_held_assignment(false), None);
    }

    #[test]
    fn exclusive_lock_is_released_on_drop() {
        let path = std::env::temp_dir().join(format!(
            "lockin-harness-{}-{}.lock",
            std::process::id(),
            "exclusive"
        ));
        let held = HarnessLock::acquire_at(&path, Duration::ZERO).unwrap();
        assert!(HarnessLock::acquire_at(&path, Duration::ZERO).is_err());
        drop(held);
        let again = HarnessLock::acquire_at(&path, Duration::ZERO).unwrap();
        drop(again);
        let _ = std::fs::remove_file(&path);
    }
}
