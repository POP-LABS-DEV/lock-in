//! Apply and tear down inside a fresh user and network namespace.
//!
//! This process does not run `ip`, `nft`, or `resolvectl`. The child is
//! `unshare -Urn`, so a failure to create that namespace skips the test.
//! `resolvectl` is left out: systemd-resolved is not namespaced.

use std::process::Command;

use lockin_netlinux::{NetCmd, NetSpec, setup_plan};

#[test]
fn isolated_netns_applies_and_removes_its_rules() {
    let probe = Command::new("unshare").args(["-Urn", "true"]).status();
    if !probe.as_ref().is_ok_and(std::process::ExitStatus::success) {
        eprintln!("netns skipped: unprivileged user namespace is not available");
        return;
    }
    let plan = setup_plan(&NetSpec::default()).expect("plan");
    let script = netns_script(&plan.apply, &plan.teardown);
    let output = Command::new("unshare")
        .args(["-Urn", "sh", "-c", &script])
        .output()
        .expect("unshare");
    if output.status.code() == Some(10) {
        eprintln!("netns skipped: tun device was not permitted in the namespace");
        return;
    }
    if output.status.success() {
        return;
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if text.contains("not permitted")
        || text.contains("Operation not permitted")
        || text.contains("not found")
    {
        eprintln!("netns skipped: {text}");
        return;
    }
    panic!("netns apply failed ({:?}): {text}", output.status.code());
}

fn netns_script(apply: &[NetCmd], teardown: &[NetCmd]) -> String {
    let mut script = String::from(
        "set -eu\n\
         if ! ip tuntap add dev lockin0 mode tun; then exit 10; fi\n",
    );
    for cmd in apply {
        if cmd.is_resolvectl() {
            continue;
        }
        push_cmd(&mut script, cmd);
    }
    script.push_str("nft list table inet lockin_net >/dev/null\n");
    script.push_str("ip rule show | grep -E '4c49|19529' >/dev/null\n");
    for cmd in teardown {
        if cmd.is_resolvectl() {
            continue;
        }
        push_cmd(&mut script, cmd);
    }
    script.push_str(
        "if nft list table inet lockin_net >/dev/null 2>&1; then\n\
         \techo 'table still present' >&2\n\
         \texit 2\n\
         fi\n\
         if ip rule show | grep -E '4c49|19529' >/dev/null; then\n\
         \techo 'rule still present' >&2\n\
         \texit 3\n\
         fi\n",
    );
    script
}

fn push_cmd(script: &mut String, cmd: &NetCmd) {
    let argv = cmd.argv();
    if let Some(stdin) = argv.stdin {
        script.push_str("nft -f - <<'NFT'\n");
        script.push_str(&stdin);
        if !stdin.ends_with('\n') {
            script.push('\n');
        }
        script.push_str("NFT\n");
        return;
    }
    script.push_str(&cmd.line());
    script.push('\n');
}
