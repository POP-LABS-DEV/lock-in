# Fedora Workstation & SELinux Notes (`lockin-v2`)

## Build dependencies

```bash
sudo dnf install -y \
  gcc gcc-c++ make pkgconf-pkg-config wayland-devel wayland-protocols-devel \
  gtk3-devel gtk4-devel gtk4-layer-shell-devel clang cmake ninja-build \
  rpm-build python3 curl git xz
```

## Build & install

```bash
crates/lockin-linux/packaging/rpm/build-rpm.sh
sudo dnf install -y ./dist/linux/lockin-v2-*.x86_64.rpm
sudo systemctl enable --now lockind.service lockind-watchdog.timer
```

## SELinux Considerations (Enforcing Mode)

Fedora runs SELinux in `Enforcing` mode by default.

1. **Daemon domain (`unconfined_service_t`):** Because `/usr/bin/lockind` ships without a custom SELinux policy module, systemd launches it in `unconfined_service_t`, which permits:
   - Opening `/dev/net/tun` (`tun_tap_device_t`)
   - Creating netlink sockets for `nftables` (`inet lockin_net`) and `NFQUEUE`
   - Managing policy routing (`table 51820` / `4200`)
   - Reading/writing `/var/lib/lockin` and `/run/lockin`
   - Invoking `systemd-run` for self-updates via `/usr/lib/lockin/lockin-apply-update.sh`
2. **`CAP_LINUX_IMMUTABLE` & `chattr +i`:** On ext4/btrfs, `unconfined_service_t` allows `FS_IOC_GETFLAGS` and `chattr +i/-i` on Lock-In binaries and drop-ins. Ensure `/var/lib/lockin` and `/run/lockin` keep sane labels after manual restores:
   ```bash
   sudo restorecon -Rv /usr/bin/lockin /usr/bin/lockind /usr/lib/lockin /var/lib/lockin
   ```
3. **Browser native messaging hosts:** Firefox on Fedora x86_64 loads native messaging manifests from `/usr/lib64/mozilla/native-messaging-hosts/`. This RPM installs the manifest there and in `/usr/lib/mozilla/native-messaging-hosts/` for compatibility.
4. **Diagnosing unexpected AVC denials:** If hardening or `lockin-native-host` (which may run under a confined browser context) hits an AVC denial:
   ```bash
   sudo ausearch -m avc -ts recent | grep -E 'lockin|nft|tun'
   ```
   If a confined browser blocks executing `/usr/lib/lockin/lockin-native-host`, inspect the label with `ls -Z /usr/lib/lockin/lockin-native-host` (should be `bin_t` or `lib_t` readable/executable by user domains) and file a targeted local module via `audit2allow -M lockin-local` only after reviewing every rule.
5. **GeoClue2:** Enabled via `/etc/geoclue/conf.d/lockin.conf` (`system=true`). If unavailable, run `sudo dnf install -y geoclue2 && sudo systemctl enable --now geoclue.service`.
6. **Self-update:** Uses `/usr/lib/lockin/lockin-apply-update.sh` via `systemd-run` invoking `dnf install -y`.
