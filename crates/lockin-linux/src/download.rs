//! Downloads remote URLs via `curl` writing to stdout so `lockind` creates the destination file.
//!
//! `AppArmor` 5.0's default `/usr/bin/curl` profile restricts `-o` writes to `$HOME` and `/tmp`,
//! causing `curl` exit 23 (`mknod` denied) when writing under `/var/lib/lockin/`. Streaming `curl`
//! stdout through an anonymous pipe lets `lockind` write the target path directly and keeps
//! retries clean by truncating the destination on each attempt.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy)]
pub struct DownloadOptions {
    pub retries: usize,
    pub retry_delay: Duration,
    pub connect_timeout_secs: u64,
    pub max_time_secs: u64,
}

/// Downloads `url` to `dest` by piping `curl`'s stdout into a file opened by this process.
///
/// # Errors
/// Returns an error string if the parent directory or file cannot be created, `curl` fails to
/// spawn or exits non-zero across all attempts, or copying the response body fails.
pub fn curl_to_file(url: &str, dest: &Path, opts: DownloadOptions) -> Result<(), String> {
    download_with_program("curl", url, dest, opts)
}

fn download_with_program(
    program: &str,
    url: &str,
    dest: &Path,
    opts: DownloadOptions,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }

    let connect_timeout = opts.connect_timeout_secs.to_string();
    let max_time = opts.max_time_secs.to_string();
    let attempts = opts.retries.saturating_add(1);
    let mut last_err = String::new();

    for attempt in 0..attempts {
        if attempt > 0 && !opts.retry_delay.is_zero() {
            thread::sleep(opts.retry_delay);
        }
        match run_once(program, url, dest, &connect_timeout, &max_time) {
            Ok(()) => return Ok(()),
            Err(err) => {
                let _ = fs::remove_file(dest);
                last_err = err;
            }
        }
    }

    Err(last_err)
}

fn spawn_program(
    program: &str,
    connect_timeout: &str,
    max_time: &str,
    url: &str,
) -> Result<std::process::Child, String> {
    const MAX_BUSY_RETRIES: usize = 5;
    for attempt in 0..=MAX_BUSY_RETRIES {
        match Command::new(program)
            .args([
                "-fsSL",
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--connect-timeout",
                connect_timeout,
                "--max-time",
                max_time,
                "--",
                url,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
        {
            Ok(child) => return Ok(child),
            Err(e)
                if e.kind() == io::ErrorKind::ExecutableFileBusy && attempt < MAX_BUSY_RETRIES =>
            {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(format!("failed to spawn {program}: {e}")),
        }
    }
    Err(format!("failed to spawn {program}: executable file busy"))
}

fn run_once(
    program: &str,
    url: &str,
    dest: &Path,
    connect_timeout: &str,
    max_time: &str,
) -> Result<(), String> {
    let mut child = spawn_program(program, connect_timeout, max_time, url)?;

    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{program} stdout pipe missing"));
    };

    let mut file = match File::create(dest) {
        Ok(file) => file,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("create {}: {err}", dest.display()));
        }
    };

    let copy_res = io::copy(&mut stdout, &mut file).and_then(|_| file.flush());
    drop(file);
    drop(stdout);

    if let Err(err) = copy_res {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("write {}: {err}", dest.display()));
    }

    let status = child
        .wait()
        .map_err(|e| format!("failed to wait on {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} exited {status}"))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(label: &str) -> Self {
            static NEXT_ID: AtomicU64 = AtomicU64::new(0);
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "lockin-download-test-{label}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, body).expect("write script");
        let mut perms = fs::metadata(&path).expect("metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).expect("chmod");
        path
    }

    #[test]
    fn streams_stdout_without_passing_dash_o() {
        let dir = TestDir::new("no-dash-o");
        let args_log = dir.path().join("args.txt");
        let script = write_script(
            dir.path(),
            "fake-curl",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\nprintf 'example.com\\n'\n",
                args_log.display()
            ),
        );
        let dest = dir.path().join("nested").join("list.body.tmp");

        download_with_program(
            script.to_str().expect("utf8 path"),
            "https://example.test/list.txt",
            &dest,
            DownloadOptions {
                retries: 0,
                retry_delay: Duration::ZERO,
                connect_timeout_secs: 15,
                max_time_secs: 90,
            },
        )
        .expect("download should succeed");

        assert_eq!(fs::read_to_string(&dest).expect("body"), "example.com\n");
        let args = fs::read_to_string(&args_log).expect("args");
        assert!(!args.lines().any(|arg| arg == "-o" || arg == "--output"));
        assert!(
            args.lines()
                .any(|arg| arg == "https://example.test/list.txt")
        );
    }

    #[test]
    fn retry_truncates_partial_body_and_succeeds() {
        let dir = TestDir::new("retry");
        let counter = dir.path().join("attempt.txt");
        let script = write_script(
            dir.path(),
            "flaky-curl",
            &format!(
                "#!/bin/sh\nif [ ! -f \"{0}\" ]; then\n  touch \"{0}\"\n  printf 'partial-junk'\n  exit 18\nfi\nprintf 'clean-body'\n",
                counter.display()
            ),
        );
        let dest = dir.path().join("flaky.body.tmp");

        download_with_program(
            script.to_str().expect("utf8 path"),
            "https://example.test/flaky",
            &dest,
            DownloadOptions {
                retries: 2,
                retry_delay: Duration::ZERO,
                connect_timeout_secs: 15,
                max_time_secs: 90,
            },
        )
        .expect("second attempt should succeed");

        assert_eq!(fs::read_to_string(&dest).expect("body"), "clean-body");
    }

    #[test]
    fn cleans_up_dest_when_all_attempts_fail() {
        let dir = TestDir::new("cleanup");
        let script = write_script(
            dir.path(),
            "failing-curl",
            "#!/bin/sh\nprintf 'partial'\nexit 22\n",
        );
        let dest = dir.path().join("fail.body.tmp");

        let err = download_with_program(
            script.to_str().expect("utf8 path"),
            "https://example.test/missing",
            &dest,
            DownloadOptions {
                retries: 1,
                retry_delay: Duration::ZERO,
                connect_timeout_secs: 15,
                max_time_secs: 90,
            },
        )
        .expect_err("download should fail");

        assert!(err.contains("exited"), "unexpected error: {err}");
        assert!(!dest.exists(), "partial file should be removed on failure");
    }
}
