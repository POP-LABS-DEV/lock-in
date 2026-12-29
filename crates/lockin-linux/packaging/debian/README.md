# Debian / Ubuntu Packaging (`lockin-v2`)

Builds `lockin-v2_<version>-<release>_amd64.deb` targeting Ubuntu 24.04 LTS and Debian 12/13 (usrmerge layouts).

## Build dependencies

```bash
sudo apt-get update
sudo apt-get install -y \
  build-essential pkg-config wayland-protocols libwayland-dev \
  libgtk-3-dev libgtk-4-dev libgtk4-layer-shell-dev \
  clang cmake ninja-build dpkg-dev python3 curl git xz-utils
```

## Build & install

```bash
crates/lockin-linux/packaging/debian/build-deb.sh
sudo apt-get install -y ./dist/linux/lockin-v2_*_amd64.deb
sudo systemctl enable --now lockind.service lockind-watchdog.timer
```

Pass `--skip-build` to package pre-built binaries from `target/release/`, `crates/lockin-linux/native/`, and `app/apps/lockin/build/linux/x64/release/bundle/`.

## Notes

- **Ubuntu 22.04 LTS:** `libgtk4-layer-shell0` is not present in stock jammy repositories; use Ubuntu 24.04 LTS+ or Debian 12+ (`bookworm`/`trixie`).
- **AppArmor:** Ubuntu 24.04's default `/usr/bin/curl` profile restricts `-o` writes under `/var/lib/lockin/`; `lockind` already streams `curl` via stdout to avoid exit 23 denials.
- **GeoClue2:** Enabled via `/etc/geoclue/conf.d/lockin.conf` (`system=true`). If the daemon reports GeoClue2 unavailable, run `sudo apt-get install -y geoclue-2.0 && sudo systemctl enable --now geoclue.service`.
- **Self-update:** Uses `/usr/lib/lockin/lockin-apply-update.sh` via `systemd-run` invoking `DEBIAN_FRONTEND=noninteractive apt-get install -y`.
