//! Open a developer-sealed blocked-request log.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use lockin_crypto::{blocked_log_secret, open_blocked_log};
use lockin_proto::network::v1::BlockedRequests;
use prost::Message;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let sealed = PathBuf::from(args.next().ok_or_else(|| {
        "usage: lockin-blocked-log <blocked-requests.sealed> [blocked-log.key]".to_owned()
    })?);
    let key_path = args.next().map_or_else(default_key, PathBuf::from);
    let secret = blocked_log_secret(
        &fs::read(&key_path)
            .map_err(|error| format!("cannot read {}: {error}", key_path.display()))?,
    )
    .map_err(|_| format!("{} is not a blocked-log key", key_path.display()))?;
    let blob =
        fs::read(&sealed).map_err(|error| format!("cannot read {}: {error}", sealed.display()))?;
    let plain = open_blocked_log(&secret, &blob)
        .map_err(|_| "this key cannot open that blocked log".to_owned())?;
    let log = BlockedRequests::decode(plain.as_slice())
        .map_err(|_| "the opened log is not a blocked-request snapshot".to_owned())?;
    if log.entries.is_empty() {
        println!("no blocked requests");
        return Ok(());
    }
    for entry in log.entries {
        let host = if entry.host.is_empty() {
            format!("{}:{}", entry.destination_ip, entry.destination_port)
        } else {
            entry.host
        };
        let kind = if entry.is_dns { "DNS" } else { "flow" };
        println!(
            "{kind}  {host}  {}  {}  hits={}  uid={}",
            entry.app_id, entry.reason, entry.hit_count, entry.uid
        );
    }
    Ok(())
}

fn default_key() -> PathBuf {
    let home = env::var_os("HOME").map_or_default(PathBuf::from);
    home.join(".config/lockin/blocked-log.key")
}
