//! Android-only bridge from Rust `tracing` events to logcat.

#[cfg(target_os = "android")]
pub(crate) fn init() {
    use std::sync::OnceLock;
    use tracing_subscriber::prelude::*;

    static INITIALIZED: OnceLock<()> = OnceLock::new();
    INITIALIZED.get_or_init(|| {
        let layer =
            tracing_android::layer("LOCKIN_RUST").expect("LOCKIN_RUST is a valid Android log tag");
        let subscriber = tracing_subscriber::registry()
            .with(tracing_subscriber::filter::LevelFilter::INFO)
            .with(layer);
        // Another host subscriber may already own the process-wide registry.
        let _ = subscriber.try_init();
    });
}

#[cfg(not(target_os = "android"))]
pub(crate) fn init() {}
