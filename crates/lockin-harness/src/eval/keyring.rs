//! Session keyring. The passphrase is not written to a file and not passed as argv.

use std::io::{self, IsTerminal, Read, Write};
use std::process::{Command, Stdio};

use zeroize::Zeroizing;

const DESCRIPTION: &str = "lockin-eval-passphrase";

pub(crate) fn read_passphrase() -> Result<Zeroizing<String>, String> {
    let phrase = if io::stdin().is_terminal() {
        let entered =
            rpassword::prompt_password("eval passphrase: ").map_err(|err| err.to_string())?;
        Zeroizing::new(entered)
    } else {
        let mut raw = String::new();
        io::stdin()
            .read_to_string(&mut raw)
            .map_err(|err| err.to_string())?;
        if raw.ends_with('\n') {
            raw.pop();
            if raw.ends_with('\r') {
                raw.pop();
            }
        }
        Zeroizing::new(raw)
    };
    if phrase.is_empty() {
        return Err("empty passphrase".to_owned());
    }
    Ok(phrase)
}

pub(crate) fn store_passphrase(phrase: &str) -> Result<(), String> {
    let mut child = Command::new("keyctl")
        .args(["padd", "user", DESCRIPTION, "@s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("keyctl padd: {err}"))?;
    {
        let stdin = child.stdin.as_mut().ok_or("keyctl stdin")?;
        stdin
            .write_all(phrase.as_bytes())
            .map_err(|err| err.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|err| format!("keyctl padd: {err}"))?;
    if !output.status.success() {
        return Err("keyctl padd refused".to_owned());
    }
    Ok(())
}

pub(crate) fn load_passphrase() -> Result<Zeroizing<String>, String> {
    let listed = Command::new("keyctl")
        .args(["request", "user", DESCRIPTION, "@s"])
        .output()
        .map_err(|err| format!("keyctl request: {err}"))?;
    if !listed.status.success() {
        return Err("keyring entry missing".to_owned());
    }
    let id = String::from_utf8_lossy(&listed.stdout);
    let id = id.trim();
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("keyring id".to_owned());
    }
    let piped = Command::new("keyctl")
        .args(["pipe", id])
        .output()
        .map_err(|err| format!("keyctl pipe: {err}"))?;
    if !piped.status.success() {
        return Err("keyring entry missing".to_owned());
    }
    let phrase = String::from_utf8(piped.stdout).map_err(|_| "keyring encoding".to_owned())?;
    if phrase.is_empty() {
        return Err("keyring entry missing".to_owned());
    }
    Ok(Zeroizing::new(phrase))
}
