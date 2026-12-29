//! CLI for generating Ed25519 release signing keys and signing/verifying `release.json`.
//!
//! Usage:
//!   lockin-release-sign keygen --out <private-key-path> [--pubkey-out <pubkey-path>]
//!   lockin-release-sign sign (--key <path> | --key-env <ENV>) --in <manifest> --out <sig>
//!   lockin-release-sign verify (--pubkey <hex> | --pubkey-file <path>) --in <manifest> --sig <sig>

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use lockin_crypto::{
    generate_release_keypair, hex_encode, parse_seed_hex, pubkey_from_seed, sign_release_manifest,
    verify_release_manifest, write_secret,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("lockin-release-sign: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = env::args().skip(1);
    let Some(cmd) = args.next() else {
        return Err(usage());
    };
    let rest: Vec<String> = args.collect();
    match cmd.as_str() {
        "keygen" => cmd_keygen(&rest),
        "sign" => cmd_sign(&rest),
        "verify" => cmd_verify(&rest),
        "pubkey" => cmd_pubkey(&rest),
        _ => Err(usage()),
    }
}

fn usage() -> String {
    "usage:\n  lockin-release-sign keygen --out <key-path> [--pubkey-out <pubkey-path>] [--force]\n  lockin-release-sign pubkey (--key <path> | --key-env <ENV>)\n  lockin-release-sign sign (--key <path> | --key-env <ENV>) --in <manifest> --out <sig>\n  lockin-release-sign verify (--pubkey <hex> | --pubkey-file <path>) --in <manifest> --sig <sig>"
        .to_owned()
}

fn flag_value(args: &[String], flag: &str) -> Result<Option<String>, String> {
    let mut idx = 0;
    while idx < args.len() {
        if args[idx] == flag {
            let val = args
                .get(idx + 1)
                .ok_or_else(|| format!("missing value for {flag}"))?;
            return Ok(Some(val.clone()));
        }
        idx += 1;
    }
    Ok(None)
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn load_seed(args: &[String]) -> Result<[u8; 32], String> {
    if let Some(path) = flag_value(args, "--key")? {
        let text = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read key file {path}: {e}"))?;
        return parse_seed_hex(&text).map_err(|e| e.to_string());
    }
    if let Some(var) = flag_value(args, "--key-env")? {
        let val = env::var(&var).map_err(|_| format!("env var {var} is not set"))?;
        return parse_seed_hex(&val).map_err(|e| e.to_string());
    }
    Err("provide either --key <path> or --key-env <ENV>".to_owned())
}

fn cmd_keygen(args: &[String]) -> Result<(), String> {
    let out = flag_value(args, "--out")?.ok_or_else(|| "missing --out <key-path>".to_owned())?;
    let out_path = PathBuf::from(&out);
    if out_path.exists() && !has_flag(args, "--force") {
        return Err(format!(
            "refusing to overwrite existing key at {out} (pass --force to replace)"
        ));
    }
    let (seed, pubkey) = generate_release_keypair();
    let seed_hex = format!("{}\n", hex_encode(&seed));
    write_secret(&out_path, seed_hex.as_bytes())
        .map_err(|e| format!("failed to write key {out}: {e}"))?;
    let pub_hex = hex_encode(&pubkey);
    if let Some(pub_out) = flag_value(args, "--pubkey-out")? {
        let pub_path = PathBuf::from(&pub_out);
        if let Some(parent) = pub_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = format!(
            "# Ed25519 public key (64 hex chars) used by Lock-In to verify release.json.sig.\n{pub_hex}\n"
        );
        fs::write(&pub_path, body).map_err(|e| format!("failed to write pubkey {pub_out}: {e}"))?;
    }
    println!("{pub_hex}");
    Ok(())
}

fn cmd_pubkey(args: &[String]) -> Result<(), String> {
    let seed = load_seed(args)?;
    println!("{}", hex_encode(&pubkey_from_seed(&seed)));
    Ok(())
}

fn cmd_sign(args: &[String]) -> Result<(), String> {
    let seed = load_seed(args)?;
    let input = flag_value(args, "--in")?.ok_or_else(|| "missing --in <manifest>".to_owned())?;
    let output = flag_value(args, "--out")?.ok_or_else(|| "missing --out <sig>".to_owned())?;
    let manifest = fs::read(&input).map_err(|e| format!("failed to read {input}: {e}"))?;
    let sig = sign_release_manifest(&seed, &manifest);
    let sig_hex = format!("{}\n", hex_encode(&sig));
    fs::write(&output, sig_hex).map_err(|e| format!("failed to write {output}: {e}"))?;
    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<(), String> {
    let pubkey = if let Some(raw) = flag_value(args, "--pubkey")? {
        raw
    } else if let Some(path) = flag_value(args, "--pubkey-file")? {
        fs::read_to_string(&path).map_err(|e| format!("failed to read {path}: {e}"))?
    } else {
        return Err("provide either --pubkey <hex> or --pubkey-file <path>".to_owned());
    };
    let input = flag_value(args, "--in")?.ok_or_else(|| "missing --in <manifest>".to_owned())?;
    let sig_path = flag_value(args, "--sig")?.ok_or_else(|| "missing --sig <sig>".to_owned())?;
    let manifest = fs::read(&input).map_err(|e| format!("failed to read {input}: {e}"))?;
    let sig_hex =
        fs::read_to_string(&sig_path).map_err(|e| format!("failed to read {sig_path}: {e}"))?;
    verify_release_manifest(&pubkey, &manifest, &sig_hex).map_err(|e| e.to_string())?;
    println!("ok");
    Ok(())
}
