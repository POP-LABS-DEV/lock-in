//! JSON crypto helper for the phone tests.
//!
//! One process, one JSON object per line. Private keys stay in this process.

use std::io::{self, BufRead, Write};

use lockin_crypto::Helper;

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut helper = Helper::new();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let response = helper.line(&line);
        if writeln!(stdout, "{response}").is_err() || stdout.flush().is_err() {
            break;
        }
    }
}
