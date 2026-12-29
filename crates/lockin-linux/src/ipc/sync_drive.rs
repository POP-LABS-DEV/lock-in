//! Pulls shared account state on a one-minute timer, and immediately when the
//! relay says another device wrote something.

use std::sync::Arc;
use std::time::Duration;

use lockin_proto::common::v1::Platform;
use lockin_sync::engine::SyncEngine;
use tokio::sync::{mpsc, watch};

use super::DaemonState;

const DEVICE_SYNC_EVERY: Duration = Duration::from_secs(60);
const SYNC_COALESCE: Duration = Duration::from_millis(400);

/// Starts the sync tasks. They stop when [shutdown] becomes true.
pub fn spawn(state: DaemonState, mut shutdown: watch::Receiver<bool>) {
    let engine = SyncEngine::new(&state.paths.state_dir, Platform::Linux, "Linux");
    let (poke_tx, mut poke_rx) = mpsc::channel::<()>(1);
    let watch_shutdown = shutdown.clone();
    tracing::info!("watching the relay so another device can wake a sync");
    tokio::spawn(async move {
        let (kind_tx, mut kind_rx) = mpsc::channel(32);
        let watch = engine.run_watch_loop(kind_tx, watch_shutdown);
        tokio::pin!(watch);
        loop {
            tokio::select! {
                () = &mut watch => break,
                kind = kind_rx.recv() => {
                    if kind.is_none() {
                        break;
                    }
                    // One queued poke is enough. A burst of blobs becomes one sync.
                    let _ = poke_tx.try_send(());
                }
            }
        }
    });

    let state = Arc::new(state);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(DEVICE_SYNC_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut watch_alive = true;
        loop {
            let from_watch = tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                    false
                }
                _ = tick.tick() => false,
                received = poke_rx.recv(), if watch_alive => {
                    if received.is_none() {
                        // The watch task ended. Keep the minute poll.
                        watch_alive = false;
                        false
                    } else {
                        true
                    }
                }
            };
            if *shutdown.borrow() {
                break;
            }
            // A burst of blob notices should become one pull. The minute tick
            // already waited, so it syncs immediately.
            if from_watch {
                tokio::select! {
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            break;
                        }
                    }
                    () = tokio::time::sleep(SYNC_COALESCE) => {}
                }
                while poke_rx.try_recv().is_ok() {}
                if *shutdown.borrow() {
                    break;
                }
            }
            let _ = state.sync_once(false).await;
        }
    });
}
