//! Screen recordings for a scenario attempt.
//!
//! Android finalizes `screenrecord` at 180 seconds, so a long bypass is several clips.
//! The watcher restarts before that cut. Each clip is pulled into the attempt directory.

use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::host::Adb;

const SEGMENT_SECS: &str = "170";
const POLL: Duration = Duration::from_millis(200);
const FINALIZE: Duration = Duration::from_millis(400);
const DEAD_START: Duration = Duration::from_secs(2);

pub(crate) struct Recording {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Recording {
    pub(crate) fn start(adb: Adb, shard: u32, dir: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let join = thread::spawn(move || record_until_stopped(&adb, shard, &dir, &flag));
        Self {
            stop,
            join: Some(join),
        }
    }

    pub(crate) fn finish(mut self) {
        self.signal_and_join();
    }

    fn signal_and_join(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.signal_and_join();
    }
}

fn record_until_stopped(adb: &Adb, shard: u32, dir: &Path, stop: &AtomicBool) {
    let mut segment = 1_u32;
    while !stop.load(Ordering::SeqCst) {
        let remote = format!("/sdcard/lockin-harness-shard{shard}-{segment}.mp4");
        let Ok(child) = adb.spawn(
            &[
                "shell",
                "screenrecord",
                "--time-limit",
                SEGMENT_SECS,
                &remote,
            ],
            Stdio::null(),
            Stdio::null(),
        ) else {
            return;
        };
        let started = std::time::Instant::now();
        let halted = watch_segment(adb, child, stop, &remote, dir, segment);
        if halted || started.elapsed() < DEAD_START {
            return;
        }
        segment = segment.saturating_add(1);
    }
}

/// True when the attempt ended and no further clip should start.
fn watch_segment(
    adb: &Adb,
    mut child: Child,
    stop: &AtomicBool,
    remote: &str,
    dir: &Path,
    segment: u32,
) -> bool {
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                pull_segment(adb, remote, dir, segment);
                return stop.load(Ordering::SeqCst);
            }
            Ok(None) if stop.load(Ordering::SeqCst) => {
                let _ = adb.call(&["shell", "pkill", "-INT", "screenrecord"]);
                thread::sleep(FINALIZE);
                let _ = child.wait();
                pull_segment(adb, remote, dir, segment);
                return true;
            }
            Ok(None) => thread::sleep(POLL),
            Err(_) => return true,
        }
    }
}

fn pull_segment(adb: &Adb, remote: &str, dir: &Path, segment: u32) {
    let dest = dir.join(format!("screenrecord-{segment:03}.mp4"));
    let Some(dest) = dest.to_str() else {
        return;
    };
    let _ = adb.call(&["pull", remote, dest]);
    let _ = adb.call(&["shell", "rm", "-f", remote]);
}
