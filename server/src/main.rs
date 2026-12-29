use std::path::PathBuf;
use std::sync::Arc;

use lockin_relay::relay::{App, FakeReport, FileReport, Off, Open, SystemClock, admin_from_env};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let dir = state_dir();
    let test_buddy = std::env::var("LOCKIN_TEST_BUDDY")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
    if test_buddy {
        tracing::warn!(
            dir = %dir.display(),
            "LOCKIN_TEST_BUDDY is on: the device pinned in <state>/test-buddy/ed25519.pub gets reusable invite code 000000. Never enable this on a real deployment."
        );
    }
    let app = App::open(Open {
        dir: dir.clone(),
        clock: Arc::new(SystemClock),
        attest: report_source()?,
        admin: admin_from_env(),
        limits: lockin_relay::relay::Limits::default(),
        test_buddy,
    })?;
    let addr = std::env::var("LOCKIN_RELAY_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8790".to_owned())
        .parse()?;
    tracing::info!(%addr, dir = %dir.display(), public = %lockin_crypto::hex_encode(&app.signing_public()), "relay listening");
    app.listen(addr).await?;
    Ok(())
}

fn state_dir() -> PathBuf {
    std::env::var("LOCKIN_STATE_DIR").map_or_else(|_| PathBuf::from(".lockin-state"), PathBuf::from)
}

fn report_source() -> Result<Box<dyn lockin_relay::relay::ReportSource>, String> {
    match std::env::var("LOCKIN_ATTEST")
        .unwrap_or_else(|_| "off".to_owned())
        .as_str()
    {
        "" | "off" => Ok(Box::new(Off)),
        "fake" => {
            let measurement = std::env::var("LOCKIN_ATTEST_MEASUREMENT")
                .ok()
                .and_then(|text| lockin_crypto::hex_decode_48(text.trim()).ok())
                .unwrap_or([0u8; 48]);
            Ok(Box::new(FakeReport { measurement }))
        }
        "file" => {
            let path =
                std::env::var("LOCKIN_ATTEST_FILE").map_err(|_| "LOCKIN_ATTEST_FILE".to_owned())?;
            let bytes = std::fs::read(path).map_err(|err| err.to_string())?;
            Ok(Box::new(FileReport { bytes }))
        }
        _ => Err("LOCKIN_ATTEST".to_owned()),
    }
}
