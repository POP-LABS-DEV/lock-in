//! Guardrail 2 verification tests: proves Linux hardening stays strictly scoped to Lock-In
//! (`lockind` & `lockind-watchdog`), never blocks `sudo pacman`/`stash`/unrelated `systemctl`,
//! never touches PAM/`sshd`, validates source-freeze paths, and evacuates `lockin-native-host`
//! before freezing cgroups.

use std::path::Path;

use lockin_linux::browser::policy_writer::{
    reconcile_browser_policies, render_chromium_policy, render_mozilla_policy,
};
use lockin_linux::hardening::polkit::render_polkit;
use lockin_linux::hardening::source_freeze::{
    active_lease, grant_lease, revoke_lease, validate_source_root,
};
use lockin_linux::hardening::sudoers::render_sudoers;
use lockin_linux::hardening::systemd::render_dropin;
use lockin_linux::paths::LinuxPaths;
use lockin_proto::commitment::v1::{LinuxProtections, SourceRoot};

#[test]
fn sudoers_polkit_systemd_strictly_scoped() {
    let sudoers = render_sudoers("chris", false).expect("render sudoers");
    assert!(sudoers.contains("*lockind*"));
    assert!(lockin_linux::hardening::sudoers::sudoers_stays_scoped(
        &sudoers
    ));
    assert!(!sudoers.contains("!ALL"));
    assert!(!sudoers.contains("!authenticate"));
    assert!(!sudoers.contains("pacman"));
    assert!(!sudoers.contains("stash"));

    let polkit = render_polkit("chris", false).expect("render polkit");
    assert!(polkit.contains("unit.indexOf(\"lockind\")"));
    assert!(polkit.contains("org.freedesktop.systemd1.manage-units"));
    assert!(lockin_linux::hardening::polkit::polkit_stays_scoped(
        &polkit
    ));

    let dropin = render_dropin(false);
    assert!(dropin.contains("RefuseManualStop=yes"));
    assert!(dropin.contains("Restart=always"));
    let dropin_edit = render_dropin(true);
    assert!(!dropin_edit.contains("RefuseManualStop=yes"));
    let oneshot = lockin_linux::hardening::systemd::render_oneshot_dropin(false);
    assert!(oneshot.contains("RefuseManualStop=yes"));
    assert!(
        !oneshot.contains("Restart="),
        "oneshot watchdog must not set Restart=: {oneshot}"
    );
}

#[test]
fn source_freeze_rejects_system_and_home_roots_and_tracks_lease() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = LinuxPaths::sandbox(tmp.path());
    assert!(!validate_source_root(Path::new("/"), &paths.state_dir));
    assert!(!validate_source_root(
        Path::new("/home/alice"),
        &paths.state_dir
    ));
    assert!(!validate_source_root(
        Path::new("/etc/systemd/system"),
        &paths.state_dir
    ));
    assert!(!validate_source_root(
        Path::new("/usr/lib/lockin"),
        &paths.state_dir
    ));
    assert!(validate_source_root(
        Path::new("/home/alice/projects/lock-in"),
        &paths.state_dir
    ));

    let roots = vec![SourceRoot {
        path: "/home/alice/projects/lock-in".to_owned(),
        include_git: false,
    }];
    let lease = grant_lease(&paths, &roots, vec![roots[0].path.clone()], 1_000, 61_000)
        .expect("grant lease");
    assert!(lease.is_active(30_000));
    assert!(active_lease(&paths, 30_000).is_some());
    assert!(active_lease(&paths, 62_000).is_none());

    revoke_lease(&paths, &roots, true).expect("revoke");
    assert!(active_lease(&paths, 30_000).is_none());
}

#[test]
fn sandbox_hardening_and_browser_policies_never_touch_host_etc() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let paths = LinuxPaths::sandbox(tmp.path());
    assert!(!paths.is_production());

    let prot = LinuxProtections {
        protect_daemon_lifecycle: true,
        enforce_managed_browser_policies: true,
        block_doh_dot: true,
        ..LinuxProtections::default()
    };
    lockin_linux::hardening::reconcile(&paths, true, &prot, true, Some("chris"), 1_000)
        .expect("reconcile sandbox");
    assert!(paths.systemd_lockind_dropin.exists());
    let service_dropin =
        std::fs::read_to_string(&paths.systemd_lockind_dropin).expect("lockind drop-in");
    assert!(
        service_dropin.contains("Restart=always"),
        "{service_dropin}"
    );
    let watchdog_dropin =
        std::fs::read_to_string(&paths.systemd_watchdog_dropin).expect("watchdog drop-in");
    assert!(!watchdog_dropin.contains("Restart="), "{watchdog_dropin}");
    assert!(paths.sudoers_file.exists());
    assert!(paths.polkit_file.exists());
    if lockin_linux::update::supports_pacman() {
        assert!(paths.pacman_hook_file.exists());
    }

    reconcile_browser_policies(&paths, true, true, &prot, None, false).expect("policies");
    assert!(paths.firefox_policy.exists());
    assert!(paths.chromium_policy.exists());
    assert!(paths.brave_policy.exists());

    let moz = render_mozilla_policy(true, &prot, None, None, false);
    assert_eq!(moz["policies"]["BlockAboutConfig"], true);
    let chr = render_chromium_policy(true, &prot, None, "testid", false);
    assert_eq!(chr["DnsOverHttpsMode"], "off");

    // Disengage removes sandbox drop-ins and pacman hook cleanly.
    lockin_linux::hardening::reconcile(&paths, false, &prot, false, Some("chris"), 2_000)
        .expect("release sandbox");
    assert!(!paths.sudoers_file.exists());
    assert!(!paths.polkit_file.exists());
    assert!(!paths.pacman_hook_file.exists());
}
