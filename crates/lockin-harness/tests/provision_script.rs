//! `scripts/provision-device-owner` against a fake adb, and one emulator proof.
//!
//! The emulator test boots a private AVD on the first free `127.0.0.1:15555+2n`
//! port. It does not stop `lockin-harness-emu-*` and it does not wipe the golden
//! snapshot. `cargo test -p lockin-harness --test provision_script -- --ignored`
//! is the run that starts that instance.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use lockin_harness::harness_lock_path;

const PACKAGE: &str = "dev.lockin.v2";
const ADMIN: &str = "dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver";
const BASE_PORT: u16 = 15_555;
const IMAGE: &str = "lockin-harness-emu:local";
const CONTAINER: &str = "lockin-harness-provision-script";
const VOLUME: &str = "lockin-harness-provision-script";
static SEQ: AtomicU64 = AtomicU64::new(0);

const STEPS: [&str; 15] = [
    "serial",
    "boot",
    "emulator",
    "setup",
    "accounts",
    "install-app",
    "install-scenarios",
    "install-stub",
    "sync",
    "device-owner",
    "owner-persist",
    "accessibility",
    "grants",
    "stay-awake",
    "confirm",
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn script_path(root: &Path) -> PathBuf {
    root.join("scripts/provision-device-owner")
}

fn write_fake_adb(dir: &Path) -> PathBuf {
    let path = dir.join("adb");
    fs::write(
        &path,
        r#"#!/bin/bash
printf '%s\n' "$*" >> "$ADB_LOG"
case "$*" in
  *install*)
    if [[ "${FAIL_AT:-}" == install ]]; then
      echo INSTALL_FAILED_TEST >&2
      exit 1
    fi
    ;;
  *"dumpsys device_policy"*)
    if [[ "${FAIL_AT:-}" == profile ]]; then
      printf '%s\n' "Profile Owner:" "  admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}"
    else
      printf '%s\n' "Device Owner:" "  admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}"
    fi
    ;;
  *"dumpsys package"*)
    echo "dev.lockin.v2.harness.HarnessDeviceAdminReceiver"
    ;;
  *"dumpsys accessibility"*)
    printf '%s\n' "Service[label=lockin-harness-a11y]" "enabled=true" "Bound: true"
    ;;
  *logcat*)
    echo "I DevicePolicyManager: Finished calculating hasIncompatibleAccountsTask"
    ;;
  *"getprop sys.boot_completed"*)
    echo 1
    ;;
  *"getprop ro.kernel.qemu"*|*"getprop ro.boot.qemu"*)
    echo 1
    ;;
  *"enabled_accessibility_services"*)
    echo "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService"
    ;;
  *"always_on_vpn_app"*)
    echo null
    ;;
  *"pm path dev.lockin.app"*)
    echo "Unknown package" >&2
    exit 1
    ;;
esac
exit 0
"#,
    )
    .expect("write fake adb");
    let mut perms = fs::metadata(&path)
        .expect("fake adb metadata")
        .permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        perms.set_mode(0o755);
    }
    fs::set_permissions(&path, perms).expect("chmod fake adb");
    path
}

struct ScriptOut {
    code: i32,
    text: String,
    adb_calls: String,
}

fn ensure_apk_standins(root: &Path) {
    // shortcut: empty file, when the fake adb starts reading apk bytes
    for rel in [
        "harness/out/lockin-v2-harness.apk",
        "harness/out/lockin-v2-scenarios.apk",
        "harness/out/instagram-stub.apk",
    ] {
        let path = root.join(rel);
        if path.is_file() {
            continue;
        }
        fs::create_dir_all(path.parent().expect("apk dir")).expect("apk dir");
        fs::write(&path, b"stub").expect("apk stand-in");
    }
}

fn run_script(root: &Path, args: &[&str], fail_at: Option<&str>) -> ScriptOut {
    ensure_apk_standins(root);
    let dir = root.join("target/provision-script-tests");
    let stamp = format!(
        "{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let work = dir.join(&stamp);
    fs::create_dir_all(&work).expect("temp dir");
    let log = work.join("adb.log");
    let fake = write_fake_adb(&work);
    let mut cmd = Command::new(script_path(root));
    cmd.args(args)
        .arg("--adb")
        .arg(&fake)
        .current_dir(root)
        .env("ADB_LOG", &log)
        .env_remove("ANDROID_SERIAL");
    if let Some(mode) = fail_at {
        cmd.env("FAIL_AT", mode);
    }
    let output = cmd.output().expect("run provision script");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let adb_calls = fs::read_to_string(&log).unwrap_or_default();
    let _ = fs::remove_dir_all(&work);
    ScriptOut {
        code: output.status.code().unwrap_or(1),
        text,
        adb_calls,
    }
}

fn is_device_owner_heading(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("device owner") else {
        return false;
    };
    rest.starts_with(':')
}

fn indent_of(line: &str) -> usize {
    line.chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .count()
}

fn device_owner_blocks(dump: &str) -> Vec<String> {
    let lines: Vec<&str> = dump.lines().collect();
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if !is_device_owner_heading(lines[index]) {
            index += 1;
            continue;
        }
        let heading_indent = indent_of(lines[index]);
        let mut body = vec![lines[index].to_owned()];
        let mut next = index + 1;
        while next < lines.len() {
            let row = lines[next];
            if row.trim().is_empty() {
                body.push(row.to_owned());
                next += 1;
                continue;
            }
            if indent_of(row) <= heading_indent {
                break;
            }
            body.push(row.to_owned());
            next += 1;
        }
        blocks.push(body.join("\n"));
        index = next;
    }
    blocks
}

fn component_package(block: &str) -> Option<&str> {
    let marker = "ComponentInfo{";
    let start = block.find(marker)? + marker.len();
    let rest = block.get(start..)?;
    let pkg = rest.split(['/', '}']).next()?;
    (!pkg.is_empty()).then_some(pkg)
}

fn package_field(block: &str) -> Option<&str> {
    let lower = block.to_ascii_lowercase();
    let start = lower.find("package")?;
    let after = block.get(start + "package".len()..)?.trim_start();
    let after = after.strip_prefix([':', '=']).unwrap_or(after).trim_start();
    let end = after
        .find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_'))
        .unwrap_or(after.len());
    let pkg = after.get(..end)?;
    (pkg == PACKAGE).then_some(PACKAGE)
}

fn block_owner_is_lockin(block: &str) -> bool {
    if block.contains("ComponentInfo{") {
        return component_package(block) == Some(PACKAGE);
    }
    if block.contains("dev.lockin.v2/.harness.HarnessDeviceAdminReceiver") || block.contains(ADMIN)
    {
        return true;
    }
    package_field(block).is_some()
}

fn is_lockin_device_owner(dump: &str) -> bool {
    device_owner_blocks(dump)
        .iter()
        .any(|block| block_owner_is_lockin(block))
}

#[test]
fn device_owner_block_ignores_profile_owner() {
    let profile = "\
Profile Owner:
  admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
";
    assert!(!is_lockin_device_owner(profile));
    let foreign = "\
Device Owner:
  admin=ComponentInfo{com.example.other/com.example.other.Admin}
  package=dev.lockin.v2
";
    assert!(
        !is_lockin_device_owner(foreign),
        "ComponentInfo wins over a package field"
    );
    let owned = "\
User 0:
  Profile Owner:
    admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
  Device Owner:
    admin=ComponentInfo{dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver}
";
    assert!(is_lockin_device_owner(owned));
    let short = "\
Device Owner:
  admin=dev.lockin.v2/.harness.HarnessDeviceAdminReceiver
";
    assert!(is_lockin_device_owner(short));
}

#[test]
fn dry_run_reports_every_step_and_does_not_call_adb() {
    let root = repo_root();
    let out = run_script(&root, &["--dry-run"], None);
    assert_eq!(out.code, 0, "{}", out.text);
    assert!(
        out.adb_calls.is_empty(),
        "dry-run called adb:\n{}",
        out.adb_calls
    );
    assert!(out.text.contains("summary: dry-run"), "{}", out.text);
    assert!(!out.text.contains("summary: succeeded"), "{}", out.text);
    assert!(out.text.contains("\"device_owner\": false"), "{}", out.text);
    for step in STEPS {
        assert!(
            out.text.contains(&format!("[skip] {step}\n")),
            "missing step {step}\n{}",
            out.text
        );
    }
}

#[test]
fn refused_serial_fails_before_later_steps() {
    let root = repo_root();
    let out = run_script(&root, &["--dry-run", "--serial", "9889ABCDEF"], None);
    assert_ne!(out.code, 0, "{}", out.text);
    assert!(out.adb_calls.is_empty(), "{}", out.adb_calls);
    assert!(out.text.contains("[fail] serial"), "{}", out.text);
    assert!(!out.text.contains("[ok] boot"), "{}", out.text);
    assert!(!out.text.contains("[ok] confirm"), "{}", out.text);
    assert!(out.text.contains("[skip] confirm"), "{}", out.text);
    assert!(out.text.contains("summary: failed"), "{}", out.text);
}

#[test]
fn install_failure_is_a_failure_and_later_steps_are_not_ok() {
    let root = repo_root();
    let out = run_script(&root, &["--serial", "127.0.0.1:15557"], Some("install"));
    assert_ne!(out.code, 0, "{}", out.text);
    assert!(out.text.contains("[fail] install-app"), "{}", out.text);
    assert!(out.text.contains("INSTALL_FAILED_TEST"), "{}", out.text);
    assert!(!out.text.contains("[ok] device-owner"), "{}", out.text);
    assert!(out.text.contains("[skip] device-owner"), "{}", out.text);
    assert!(!out.text.contains("[ok] confirm"), "{}", out.text);
    assert!(out.text.contains("summary: failed"), "{}", out.text);
    assert!(!out.text.contains("summary: succeeded"), "{}", out.text);
    assert!(out.text.contains("\"device_owner\": false"), "{}", out.text);
}

#[test]
fn profile_owner_is_not_reported_as_success() {
    let root = repo_root();
    let out = run_script(&root, &["--serial", "127.0.0.1:15557"], Some("profile"));
    assert_ne!(out.code, 0, "{}", out.text);
    assert!(out.text.contains("[fail] device-owner"), "{}", out.text);
    assert!(!out.text.contains("[ok] confirm"), "{}", out.text);
    assert!(out.text.contains("summary: failed"), "{}", out.text);
    assert!(!out.text.contains("summary: succeeded"), "{}", out.text);
}

#[test]
fn reported_success_requires_the_device_owner_dump() {
    let root = repo_root();
    let out = run_script(&root, &["--serial", "127.0.0.1:15557"], None);
    assert_eq!(out.code, 0, "{}", out.text);
    assert!(out.text.contains("summary: succeeded"), "{}", out.text);
    assert!(out.text.contains("[ok] device-owner"), "{}", out.text);
    assert!(out.text.contains("[ok] confirm"), "{}", out.text);
    assert!(out.text.contains("\"device_owner\": true"), "{}", out.text);
    assert!(
        out.text.contains("\"vpn_always_on\": false"),
        "{}",
        out.text
    );
    assert!(out.text.contains(ADMIN), "{}", out.text);
    assert!(
        out.text.contains("PROVISIONING_STEP_STATE_DONE"),
        "{}",
        out.text
    );
}

struct LockGuard {
    child: std::process::Child,
}

impl LockGuard {
    fn acquire() -> Result<Self, String> {
        let path = harness_lock_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let mut child = Command::new("flock")
            .arg("-w")
            .arg("180")
            .arg(&path)
            .args(["bash", "-c", "echo locked; exec sleep 7200"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|err| format!("flock: {err}"))?;
        let stdout = child.stdout.take().ok_or("flock stdout")?;
        let mut line = String::new();
        let read = BufReader::new(stdout)
            .read_line(&mut line)
            .map_err(|err| err.to_string())?;
        if read == 0 || !line.contains("locked") {
            let _ = child.kill();
            let _ = child.wait();
            return Err(
                "another harness operation holds the lock. This test does not stop that emulator."
                    .to_string(),
            );
        }
        Ok(Self { child })
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Instance {
    serial: String,
    key: PathBuf,
}

impl Instance {
    fn cleanup() {
        let _ = Command::new("docker")
            .args(["rm", "-f", CONTAINER])
            .output();
        let _ = Command::new("docker")
            .args(["volume", "rm", "-f", VOLUME])
            .output();
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = Command::new("adb")
            .env("ANDROID_ADB_SERVER_PORT", "15037")
            .env_remove("ANDROID_SERIAL")
            .env("ADB_VENDOR_KEYS", &self.key)
            .args(["disconnect", &self.serial])
            .output();
        Self::cleanup();
    }
}

fn max_shards() -> u32 {
    std::env::var("LOCKIN_HARNESS_MAX_SHARDS")
        .ok()
        .and_then(|text| text.parse().ok())
        .filter(|count| *count > 0)
        .unwrap_or(4)
}

fn port_taken(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_err()
}

fn require_image() -> Result<(), String> {
    let output = Command::new("docker")
        .args(["image", "inspect", IMAGE])
        .output()
        .map_err(|err| format!("docker: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "missing {IMAGE}. Build it with harness/emulator/ctl.sh build. {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}

fn container_running() -> bool {
    let output = Command::new("docker")
        .args(["inspect", "-f", "{{.State.Running}}", CONTAINER])
        .output();
    output.is_ok_and(|out| out.status.success() && out.stdout.starts_with(b"true"))
}

fn docker_logs() -> String {
    let output = Command::new("docker")
        .args(["logs", "--tail", "100", CONTAINER])
        .output();
    match output {
        Ok(out) => format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(err) => err.to_string(),
    }
}

fn boot_shard(root: &Path, shard: u32, port: u16) -> Result<(), String> {
    let proxy = 25_000u32 + shard;
    let key_pub = root.join("harness/emulator/.keys/adbkey.pub");
    if !key_pub.is_file() {
        return Err(format!("missing {}", key_pub.display()));
    }
    let _ = Command::new("docker")
        .args(["rm", "-f", CONTAINER])
        .output();
    let _ = Command::new("docker")
        .args(["volume", "rm", "-f", VOLUME])
        .output();
    let created = Command::new("docker")
        .args(["volume", "create", VOLUME])
        .output()
        .map_err(|err| format!("docker volume create: {err}"))?;
    if !created.status.success() {
        return Err(format!(
            "volume create failed: {}",
            String::from_utf8_lossy(&created.stderr)
        ));
    }
    let publish = format!("127.0.0.1:{port}:{proxy}");
    let key_mount = format!("{}:/keys/adbkey.pub:ro", key_pub.display());
    let volume_mount = format!("{VOLUME}:/avd");
    let started = Command::new("docker")
        .args([
            "run",
            "-d",
            "--name",
            CONTAINER,
            "--init",
            "--label",
            "lockin.harness.role=provision-script",
            "--device",
            "/dev/kvm",
            "--shm-size=4g",
            "--security-opt",
            "seccomp=unconfined",
            "-p",
            &publish,
            "-v",
            &key_mount,
            "-v",
            &volume_mount,
            "-e",
            "GOLDEN=1",
            "-e",
            "WIPE_DATA=1",
            "-e",
            &format!("SHARD={shard}"),
            "-e",
            &format!("LOCKIN_HARNESS_PROXY_PORT={proxy}"),
            "-e",
            "SNAPSHOT=",
            "-e",
            "LOCKIN_HARNESS_CORES=2",
            "-e",
            "LOCKIN_HARNESS_MEM_MB=3072",
            IMAGE,
        ])
        .output()
        .map_err(|err| format!("docker run: {err}"))?;
    if !started.status.success() {
        return Err(format!(
            "docker run failed: {}{}",
            String::from_utf8_lossy(&started.stdout),
            String::from_utf8_lossy(&started.stderr)
        ));
    }
    let published = Command::new("docker")
        .args(["port", CONTAINER, &format!("{proxy}/tcp")])
        .output()
        .map_err(|err| format!("docker port: {err}"))?;
    let shown = String::from_utf8_lossy(&published.stdout);
    if !published.status.success() || !shown.contains(&format!("127.0.0.1:{port}")) {
        return Err(format!(
            "adb was not published on 127.0.0.1:{port}: {shown} {}",
            String::from_utf8_lossy(&published.stderr)
        ));
    }
    Ok(())
}

fn adb(key: &Path, serial: &str, args: &[&str]) -> Result<std::process::Output, String> {
    Command::new("timeout")
        .arg("40")
        .arg("adb")
        .env("ANDROID_ADB_SERVER_PORT", "15037")
        .env_remove("ANDROID_SERIAL")
        .env("ADB_VENDOR_KEYS", key)
        .arg("-s")
        .arg(serial)
        .args(args)
        .output()
        .map_err(|err| format!("adb: {err}"))
}

fn adb_text(key: &Path, serial: &str, args: &[&str]) -> Result<String, String> {
    let output = adb(key, serial, args)?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if output.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

fn wait_for_boot(key: &Path, serial: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(600);
    let mut saw = 0;
    while Instant::now() < deadline {
        if !container_running() {
            return Err(format!(
                "emulator container exited before boot completed\n{}",
                docker_logs()
            ));
        }
        let _ = Command::new("timeout")
            .args(["15", "adb", "connect", serial])
            .env("ANDROID_ADB_SERVER_PORT", "15037")
            .env_remove("ANDROID_SERIAL")
            .env("ADB_VENDOR_KEYS", key)
            .output();
        match adb_text(key, serial, &["shell", "getprop", "sys.boot_completed"]) {
            Ok(text) if text.trim().trim_matches('\r') == "1" => {
                saw += 1;
                if saw >= 2 {
                    return Ok(());
                }
            }
            _ => saw = 0,
        }
        thread::sleep(Duration::from_secs(2));
    }
    Err(format!(
        "timed out waiting for {serial} to boot\n{}",
        docker_logs()
    ))
}

fn run_real_script(root: &Path, serial: &str) -> Result<ScriptOut, String> {
    let mut child = Command::new(script_path(root))
        .args(["--serial", serial])
        .current_dir(root)
        .env("ANDROID_ADB_SERVER_PORT", "15037")
        .env("LOCKIN_PROVISION_BOOT_TIMEOUT", "480")
        .env_remove("ANDROID_SERIAL")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("spawn script: {err}"))?;
    let mut stdout = child.stdout.take().ok_or("script stdout")?;
    let mut stderr = child.stderr.take().ok_or("script stderr")?;
    let out_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let err_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + Duration::from_mins(25);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("provision script ran longer than 25 minutes".to_string());
            }
            Ok(None) => thread::sleep(Duration::from_secs(2)),
            Err(err) => return Err(err.to_string()),
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    let mut text = String::from_utf8_lossy(&stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&stderr));
    Ok(ScriptOut {
        code: status.code().unwrap_or(1),
        text,
        adb_calls: String::new(),
    })
}

fn start_fresh_instance(root: &Path) -> Result<Instance, String> {
    require_image()?;
    let key = root.join("harness/emulator/.keys/adbkey");
    if !key.is_file() {
        return Err(format!("missing {}", key.display()));
    }
    let mut skipped = Vec::new();
    for shard in 0..max_shards() {
        let port_u32 = u32::from(BASE_PORT).saturating_add(shard.saturating_mul(2));
        let Ok(port) = u16::try_from(port_u32) else {
            skipped.push(format!("port {port_u32} does not fit"));
            continue;
        };
        let serial = format!("127.0.0.1:{port}");
        if port_taken(port) {
            skipped.push(format!("{serial} is already in use"));
            continue;
        }
        if let Err(err) = boot_shard(root, shard, port) {
            Instance::cleanup();
            return Err(err);
        }
        println!("starting a fresh emulator on {serial}");
        if !skipped.is_empty() {
            println!("left these alone: {}", skipped.join("; "));
        }
        if let Err(err) = wait_for_boot(&key, &serial) {
            Instance::cleanup();
            return Err(err);
        }
        println!("{serial} booted");
        return Ok(Instance { serial, key });
    }
    Err(format!(
        "no free harness serial in 127.0.0.1:15555+2n ({} shards). Not stopping another emulator. {}",
        max_shards(),
        skipped.join("; ")
    ))
}

#[test]
#[ignore = "boots a private harness emulator and sets device owner"]
fn provision_script_sets_device_owner() {
    let root = repo_root();
    let _lock = LockGuard::acquire().unwrap_or_else(|err| panic!("{err}"));
    let instance = start_fresh_instance(&root).unwrap_or_else(|err| panic!("{err}"));
    let before = adb_text(
        &instance.key,
        &instance.serial,
        &["shell", "dumpsys", "device_policy"],
    )
    .unwrap_or_default();
    assert!(
        !is_lockin_device_owner(&before),
        "fresh instance on {} was already device owner, so the script would not be the proof:\n{before}",
        instance.serial
    );
    println!(
        "running scripts/provision-device-owner --serial {}",
        instance.serial
    );
    let out = run_real_script(&root, &instance.serial).unwrap_or_else(|err| panic!("{err}"));
    for line in out.text.lines() {
        if line.starts_with('[')
            || line.starts_with("summary:")
            || line.starts_with("device owner:")
            || line.starts_with("ok:")
            || line.starts_with("failed:")
            || line.starts_with("skipped:")
        {
            println!("{line}");
        }
    }
    assert_eq!(
        out.code, 0,
        "provision script failed on {}\n{}",
        instance.serial, out.text
    );
    assert!(
        out.text.contains("summary: succeeded"),
        "script did not report success\n{}",
        out.text
    );
    let after = adb(
        &instance.key,
        &instance.serial,
        &["shell", "dumpsys", "device_policy"],
    )
    .unwrap_or_else(|err| panic!("{err}"));
    let dump = format!(
        "{}{}",
        String::from_utf8_lossy(&after.stdout),
        String::from_utf8_lossy(&after.stderr)
    );
    assert!(
        after.status.success(),
        "dumpsys device_policy failed on {}\n{dump}",
        instance.serial
    );
    assert!(
        is_lockin_device_owner(&dump),
        "dumpsys on {} has no Device Owner block for {PACKAGE} ({ADMIN})\n{dump}",
        instance.serial
    );
    println!("pass: {} is device owner {ADMIN}", instance.serial);
}
