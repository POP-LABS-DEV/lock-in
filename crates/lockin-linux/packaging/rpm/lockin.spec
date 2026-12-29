%global debug_package %{nil}
%global _build_id_links none
%global __strip /bin/true

%{!?lockin_src: %global lockin_src %{_sourcedir}}
%{!?lockin_version: %global lockin_version 1.1.2}
%{!?lockin_release: %global lockin_release 1}
%{!?lockin_skip_build: %global lockin_skip_build 0}

Name:           lockin
Version:        %{lockin_version}
Release:        %{lockin_release}%{?dist}
Summary:        Lock-In Linux desktop app, enforcer daemon, and overlay
License:        AGPL-3.0-only
URL:            https://github.com/POP-LABS-DEV/lock-in
ExclusiveArch:  x86_64
Obsoletes:      lockin-v2 < 1.3.2
Provides:       lockin-v2 = %{version}-%{release}

BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  make
BuildRequires:  pkgconf-pkg-config
BuildRequires:  wayland-devel
BuildRequires:  wayland-protocols-devel
BuildRequires:  gtk3-devel
BuildRequires:  gtk4-devel
BuildRequires:  gtk4-layer-shell-devel
BuildRequires:  clang
BuildRequires:  cmake
BuildRequires:  ninja-build

Requires:       gtk3
Requires:       gtk4
Requires:       gtk4-layer-shell
Requires:       libwayland-client
Requires:       libwayland-cursor
Requires:       libwayland-egl
Requires:       vulkan-loader
Requires:       nftables
Requires:       iproute
Requires:       polkit
Requires:       sudo
Requires:       libnotify
Requires:       curl
Requires:       geoclue2
Requires:       systemd
Requires:       e2fsprogs
Requires:       glibc
Requires:       libgcc
Requires:       libstdc++

Recommends:     grim
Recommends:     NetworkManager
Recommends:     bluez
Recommends:     playerctl
Suggests:       hyprland
Suggests:       pulseaudio-utils

%description
Accountability and device-boundary enforcement for Linux desktops.
Includes the Flutter desktop UI, root systemd enforcer daemon (lockind),
watchdog timer, native messaging host, tray helper, Wayland capture helper,
and GTK4 layer-shell block overlay.

%prep
# Built directly from %{lockin_src} to match PKGBUILD layout.

%build
%if !%{lockin_skip_build}
cd "%{lockin_src}"
unset CFLAGS CXXFLAGS LDFLAGS RUSTFLAGS
cargo build --release -p lockin-ffi
cargo build --release -p lockin-linux --features vision
if pkg-config --exists gtk4 gtk4-layer-shell-0; then
  make -C crates/lockin-linux/native/overlay
fi
if command -v wayland-scanner >/dev/null 2>&1 && pkg-config --exists wayland-client; then
  make -C crates/lockin-linux/native/grab
fi
if command -v flutter >/dev/null 2>&1; then
  rm -f app/apps/lockin/build/flutter_assets/fonts/MaterialIcons-Regular.otf \
        app/apps/lockin/build/linux/x64/release/bundle/data/flutter_assets/fonts/MaterialIcons-Regular.otf
  flutter_cmd=(flutter build linux --release)
  if [ -f scripts/dev.sh ]; then
    . scripts/dev.sh
    append_update_dart_defines flutter_cmd
  fi
  (cd app/apps/lockin && "${flutter_cmd[@]}")
fi
if command -v npm >/dev/null 2>&1 && [ -d extensions/node_modules ]; then
  (cd extensions && npm run build)
fi
%endif

%install
rm -rf %{buildroot}
SRC="%{lockin_src}"
PKGDIR="$SRC/crates/lockin-linux/packaging"

install -Dm755 "$SRC/target/release/lockind" "%{buildroot}/usr/bin/lockind"
install -Dm755 "$SRC/target/release/lockind-watchdog" "%{buildroot}/usr/bin/lockind-watchdog"
install -Dm755 "$SRC/target/release/lockin-tray" "%{buildroot}/usr/bin/lockin-tray"
install -Dm755 "$SRC/target/release/lockin-native-host" "%{buildroot}/usr/lib/lockin/lockin-native-host"
install -Dm755 "$SRC/target/release/liblockin_ffi.so" "%{buildroot}/usr/lib/lockin/liblockin_ffi.so"
ln -sf /usr/bin/lockind-watchdog "%{buildroot}/usr/lib/lockin/lockind-watchdog"

if [ -f "$SRC/crates/lockin-linux/native/overlay/lockin-overlay" ]; then
  install -Dm755 "$SRC/crates/lockin-linux/native/overlay/lockin-overlay" \
    "%{buildroot}/usr/lib/lockin/lockin-overlay"
fi
if [ -f "$SRC/crates/lockin-linux/native/grab/lockin-grab" ]; then
  install -Dm755 "$SRC/crates/lockin-linux/native/grab/lockin-grab" \
    "%{buildroot}/usr/lib/lockin/lockin-grab"
fi
if [ -f "$SRC/catalog/models.toml" ]; then
  install -Dm644 "$SRC/catalog/models.toml" "%{buildroot}/usr/lib/lockin/models.toml"
fi
if [ -f "$SRC/catalog/release-pubkey.txt" ]; then
  install -Dm644 "$SRC/catalog/release-pubkey.txt" "%{buildroot}/usr/lib/lockin/release-pubkey.txt"
fi
if [ -f "$PKGDIR/lockin-apply-update.sh" ]; then
  install -Dm755 "$PKGDIR/lockin-apply-update.sh" \
    "%{buildroot}/usr/lib/lockin/lockin-apply-update.sh"
fi

BUNDLE="$SRC/app/apps/lockin/build/linux/x64/release/bundle"
if [ -x "$BUNDLE/lockin" ]; then
  install -dm755 "%{buildroot}/usr/lib/lockin/app"
  cp -a "$BUNDLE/." "%{buildroot}/usr/lib/lockin/app/"
  # Regular executable wrapper (not a symlink) so chattr +i can protect /usr/bin/lockin directly.
  install -Dm755 /dev/stdin "%{buildroot}/usr/bin/lockin" <<'EOF'
#!/bin/sh
exec /usr/lib/lockin/app/lockin "$@"
EOF
fi

XPI="$SRC/app/apps/lockin/android/app/src/main/assets/lockin-firefox.xpi"
if [ -f "$XPI" ]; then
  install -Dm644 "$XPI" "%{buildroot}/usr/lib/lockin/extensions/lockin-firefox.xpi"
fi

CHR_MANIFEST="$PKGDIR/native-messaging/dev.lockin.v2.native_host.chromium.json"
RENDERED_CHR="$(mktemp)"
cp "$CHR_MANIFEST" "$RENDERED_CHR"
if [ -d "$SRC/extensions/.output/chrome-mv3" ] && command -v python3 >/dev/null 2>&1; then
  CRX_KEY="$SRC/extensions/.local-crx.pem"
  python3 "$SRC/scripts/pack-crx3.py" \
    --dir "$SRC/extensions/.output/chrome-mv3" \
    --key "$CRX_KEY" \
    --out "%{buildroot}/usr/lib/lockin/extensions/lockin-chromium.crx" \
    --id-out "%{buildroot}/usr/lib/lockin/extensions/lockin-chromium.id" \
    --version-out "%{buildroot}/usr/lib/lockin/extensions/lockin-chromium.version"
  CHR_ID="$(tr -d '[:space:]' < "%{buildroot}/usr/lib/lockin/extensions/lockin-chromium.id")"
  if [ -n "$CHR_ID" ]; then
    sed -i "s|lockinv2extensionplaceholderid00|${CHR_ID}|g" "$RENDERED_CHR"
  fi
fi

install -Dm755 "$PKGDIR/systemd/lockind-stop-post.sh" \
  "%{buildroot}/usr/lib/lockin/lockind-stop-post.sh"
install -Dm644 "$PKGDIR/systemd/lockind.service" \
  "%{buildroot}/usr/lib/systemd/system/lockind.service"
install -Dm644 "$PKGDIR/systemd/lockind-watchdog.service" \
  "%{buildroot}/usr/lib/systemd/system/lockind-watchdog.service"
install -Dm644 "$PKGDIR/systemd/lockind-watchdog.timer" \
  "%{buildroot}/usr/lib/systemd/system/lockind-watchdog.timer"

# Native messaging manifests (Fedora Firefox x86_64 reads /usr/lib64/mozilla/native-messaging-hosts)
MOZ_MANIFEST="$PKGDIR/native-messaging/dev.lockin.v2.native_host.mozilla.json"
install -Dm644 "$MOZ_MANIFEST" \
  "%{buildroot}%{_libdir}/mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$MOZ_MANIFEST" \
  "%{buildroot}/usr/lib/mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$MOZ_MANIFEST" \
  "%{buildroot}/usr/lib/librewolf/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "%{buildroot}/etc/chromium/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "%{buildroot}/etc/opt/chrome/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "%{buildroot}/etc/brave/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "%{buildroot}/etc/vivaldi/native-messaging-hosts/dev.lockin.v2.native_host.json"
install -Dm644 "$RENDERED_CHR" \
  "%{buildroot}/etc/opt/edge/native-messaging-hosts/dev.lockin.v2.native_host.json"
rm -f "$RENDERED_CHR"

install -Dm644 "$PKGDIR/dev.lockin.v2.authenticate.policy" \
  "%{buildroot}/usr/share/polkit-1/actions/dev.lockin.v2.authenticate.policy"
install -Dm644 "$PKGDIR/geoclue-lockin.conf" \
  "%{buildroot}/etc/geoclue/conf.d/lockin.conf"
install -Dm644 "$PKGDIR/dev.lockin.lockin.desktop" \
  "%{buildroot}/usr/share/applications/dev.lockin.lockin.desktop"
install -Dm644 "$PKGDIR/lockin.svg" \
  "%{buildroot}/usr/share/icons/hicolor/scalable/apps/lockin.svg"

install -dm755 "%{buildroot}/var/lib/lockin"
install -dm700 "%{buildroot}/var/lib/lockin/updates"

%pre
mkdir -p /var/lib/lockin /var/lib/lockin/updates /run/lockin
chmod 0755 /var/lib/lockin 2>/dev/null || true
chmod 0700 /var/lib/lockin/updates 2>/dev/null || true
chmod 0755 /run/lockin 2>/dev/null || true

%post
if command -v systemctl >/dev/null 2>&1; then
  systemctl daemon-reload 2>/dev/null || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor 2>/dev/null || true
fi
if [ "$1" -eq 1 ]; then
  echo "Lock-In installed. Enable & start on boot with:"
  echo "  sudo systemctl enable --now lockind.service lockind-watchdog.timer"
elif [ "$1" -ge 2 ]; then
  if command -v systemctl >/dev/null 2>&1 && systemctl is-active --quiet lockind.service 2>/dev/null; then
    systemctl restart lockind.service 2>/dev/null || true
  fi
fi

%preun
if [ "$1" -eq 0 ]; then
  if command -v systemctl >/dev/null 2>&1; then
    systemctl stop lockind-watchdog.timer lockind-watchdog.service lockind.service 2>/dev/null || true
    systemctl disable lockind-watchdog.timer lockind.service 2>/dev/null || true
  fi
fi

%postun
if command -v systemctl >/dev/null 2>&1; then
  systemctl daemon-reload 2>/dev/null || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor 2>/dev/null || true
fi

%files
/usr/bin/lockind
/usr/bin/lockind-watchdog
/usr/bin/lockin-tray
/usr/bin/lockin
/usr/lib/lockin
/usr/lib/systemd/system/lockind.service
/usr/lib/systemd/system/lockind-watchdog.service
/usr/lib/systemd/system/lockind-watchdog.timer
%{_libdir}/mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json
/usr/lib/mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json
/usr/lib/librewolf/native-messaging-hosts/dev.lockin.v2.native_host.json
%config(noreplace) /etc/chromium/native-messaging-hosts/dev.lockin.v2.native_host.json
%config(noreplace) /etc/opt/chrome/native-messaging-hosts/dev.lockin.v2.native_host.json
%config(noreplace) /etc/brave/native-messaging-hosts/dev.lockin.v2.native_host.json
%config(noreplace) /etc/vivaldi/native-messaging-hosts/dev.lockin.v2.native_host.json
%config(noreplace) /etc/opt/edge/native-messaging-hosts/dev.lockin.v2.native_host.json
/usr/share/polkit-1/actions/dev.lockin.v2.authenticate.policy
%config(noreplace) /etc/geoclue/conf.d/lockin.conf
/usr/share/applications/dev.lockin.lockin.desktop
/usr/share/icons/hicolor/scalable/apps/lockin.svg
%dir %attr(0755,root,root) /var/lib/lockin
%dir %attr(0700,root,root) /var/lib/lockin/updates

%changelog
* Thu Dec 24 2026 Lock-In Project <maintainers@lockin.dev> - %{lockin_version}-%{lockin_release}
- Initial Fedora Workstation RPM packaging for Lock-In v2.
