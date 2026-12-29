# Lock-In commands.
#
# Grammar: just <domain> <action> [action…]
#   just app build install
#   just check
#   ADB_SERIAL=abc just app install
#   just app build RELEASE=1
#   just stats                         size and coverage, no test run
#
# `just --list` lists domains. Actions are words after the domain.
# C builds under crates/lockin-linux/native keep their own Makefiles.
# DRY=1 just app build install prints the command and does not run it.
#
# Compile on this machine. CO=cloud sends cargo and go to the builder.
#   just core build
#   CO=cloud just core build       compile on the builder
#   CO=offload just core build     same as CO=cloud
# cargo run, cargo ndk, and coverage stay on this machine either way.

set shell := ["mise", "exec", "--", "bash", "-eu", "-o", "pipefail", "-c"]
set script-interpreter := ["mise", "exec", "--", "bash", "-eu", "-o", "pipefail"]
set positional-arguments

root := justfile_directory()
export PATH := env_var("HOME") + "/.pub-cache/bin:" + env_var("PATH")
co := env_var_or_default("CO", "local")
export CO_MODE := if co == "local" {
    "local"
} else if co == "cloud" {
    "cloud"
} else if co == "offload" {
    "remote"
} else {
    error("CO must be local, cloud, or offload")
}

core_crates := "-p lockin-proto -p lockin-policy -p lockin-runtime -p lockin-sync -p lockin-vision -p lockin-netcore -p lockin-netlinux -p lockin-ffi -p lockin-harness -p lockin-phone-ui"
linux_crates := "-p lockin-runtime -p lockin-sync -p lockin-netlinux -p lockin-linux"
macos_crates := "-p lockin-netmacos -p lockin-macos"

[private]
default:
    @just --list

# --- gate ---

[doc('Layout, docs ceiling, then proto, core, api, app, linux, ext, and harness')]
[group('gate')]
check: layout proto-check proto-build core-check api-check app-check linux-check ext-check harness-check
    @echo "check: v2 ok (proto, core, api, app, linux, ext, harness)"

[group('gate')]
[private]
layout:
    ./scripts/check.sh

[doc('Point git at .githooks')]
[group('gate')]
hooks:
    ./scripts/install-hooks.sh

[doc('Files, code lines, authored tests, and coverage from the last test run')]
[group('gate')]
stats:
    python3 scripts/stats.py

[doc('Validate and compile catalog/apps/*.json into catalog/extensions.json')]
[group('catalog')]
catalog-build:
    python3 scripts/app-mapper/compile-catalog.py build

[doc('Validate catalog/apps/*.json schema, nav graphs, CSS safety, and replay collisions')]
[group('catalog')]
catalog-check:
    python3 scripts/app-mapper/compile-catalog.py check

# --- proto ---

[doc('just proto build. Also check, format, clean')]
[group('proto')]
proto *actions:
    ./scripts/just-run.sh v2 proto {{ actions }}

[doc('Regenerate Dart, Kotlin, Java lite, and TypeScript. Keeps UniFFI bindings')]
[group('proto')]
[private]
[script]
proto-build:
    # buf generate cleans each plugin out dir. Java and Kotlin share
    # android/src/main/gen with the UniFFI bindings, so those are moved aside
    # and put back.
    . "{{ root }}/scripts/dev.sh"
    gen="$ENFORCER/android/src/main/gen"
    stash="$ENFORCER/android/src/main/.uniffi-stash"
    restore_uniffi() {
        if [[ -d "$stash" ]]; then
            mkdir -p "$gen"
            rm -rf "$gen/uniffi"
            mv "$stash" "$gen/uniffi"
        fi
    }
    rm -rf "$stash"
    if [[ -d "$gen/uniffi" ]]; then
        mv "$gen/uniffi" "$stash"
    fi
    trap restore_uniffi EXIT
    if [[ ! -x "$EXT/node_modules/.bin/protoc-gen-es" ]]; then
        (cd "$EXT" && pnpm install --frozen-lockfile --ignore-scripts)
    fi
    (cd "{{ root }}/proto" && buf generate)
    if [[ ! -d "$EXT/node_modules/wxt" ]]; then
        (cd "$EXT" && pnpm install --frozen-lockfile)
    fi
    if [[ ! -f "$EXT/.wxt/tsconfig.json" ]]; then
        (cd "$EXT" && pnpm exec wxt prepare)
    fi
    restore_uniffi
    trap - EXIT

[doc('buf lint, format check, and breaking changes against main')]
[group('proto')]
[private]
[script]
proto-check:
    cd "{{ root }}/proto"
    buf lint
    buf format --diff --exit-code
    if git -C "{{ root }}" cat-file -e main:proto/buf.yaml 2>/dev/null; then
        buf breaking --against "{{ root }}/.git#branch=main,subdir=proto"
    fi

[group('proto')]
[private]
[working-directory('proto')]
proto-format:
    buf format --write

[group('proto')]
[private]
proto-clean:
    rm -rf app/packages/lockin_proto/lib/src/gen extensions/src/gen app/packages/lockin_enforcer/android/src/main/gen/dev

# --- core ---

[doc('just core build. Also test, check, format, clean')]
[group('core')]
core *actions:
    ./scripts/just-run.sh v2 core {{ actions }}

[doc('Host lib, Android .so (arm64, x86_64, vision), libc++, UniFFI Kotlin')]
[group('core')]
[private]
[script]
core-build:
    . "{{ root }}/scripts/dev.sh"
    cargo build -q -p lockin-ffi
    CO_MODE=local cargo ndk -t arm64-v8a -t x86_64 -o "$ENFORCER/android/src/main/jniLibs" \
        build -q --release -p lockin-ffi --features vision
    copy_libcxx_shared
    host_lib="target/debug/liblockin_ffi.so"
    if [[ "$(uname -s)" == Darwin ]]; then
        host_lib="target/debug/liblockin_ffi.dylib"
    fi
    CO_MODE=local cargo run -q -p uniffi-bindgen -- generate --no-format \
        --library "$host_lib" --language kotlin \
        --out-dir "$ENFORCER/android/src/main/gen"

[group('core')]
[private]
core-test:
    ./scripts/rust-test.sh core -- -q {{ core_crates }} --features lockin-ffi/harness,lockin-ffi/vision

[doc('fmt, clippy -D warnings, then core-test')]
[group('core')]
[private]
core-check:
    cargo fmt --all --check
    cargo clippy -q {{ core_crates }} --all-targets -- -D warnings
    just core-test

[group('core')]
[private]
core-format:
    cargo fmt --all

[group('core')]
[private]
core-clean:
    rm -rf app/packages/lockin_enforcer/android/src/main/jniLibs app/packages/lockin_enforcer/android/src/main/gen/uniffi app/packages/lockin_enforcer/darwin/uniffi

[doc('Build lockin-ffi for Apple targets and write UniFFI Swift bindings')]
[group('core')]
[private]
[script]
core-darwin:
    rustup target add aarch64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim
    cargo build -q -p lockin-ffi --target aarch64-apple-darwin
    cargo build -q --release -p lockin-ffi --target aarch64-apple-darwin
    cargo build -q --release -p lockin-ffi --target aarch64-apple-ios
    cargo build -q --release -p lockin-ffi --target aarch64-apple-ios-sim
    mkdir -p "{{ root }}/app/packages/lockin_enforcer/darwin/uniffi"
    cargo run -q -p uniffi-bindgen -- generate --no-format \
        --library target/aarch64-apple-darwin/debug/liblockin_ffi.dylib --language swift \
        --out-dir "{{ root }}/app/packages/lockin_enforcer/darwin/uniffi"

# --- api / author ---

[doc('just api build start. Also release, test, check, format, clean')]
[group('api')]
api *actions:
    ./scripts/just-run.sh v2 api {{ actions }}

[group('api')]
[private]
[script]
api-build:
    if [[ "${RELEASE:-}" == 1 ]]; then
        cargo build --release -p lockin-relay
    else
        cargo build -q -p lockin-relay
    fi

[group('api')]
[private]
api-release:
    cargo build --release -p lockin-relay

[group('api')]
[private]
[script]
api-start:
    set -euo pipefail
    eval "$(portree env --format shell)"
    echo "relay ${LOCKIN_RELAY_ADDR}"
    echo "release with: just ports-down"
    CO_MODE=local cargo run -q -p lockin-relay

[group('api')]
[private]
api-test:
    ./scripts/rust-test.sh crypto -- -q -p lockin-crypto --all-features
    ./scripts/rust-test.sh api -- -q -p lockin-relay -p lockin-test-buddy

[group('api')]
[private]
api-check:
    cargo fmt --all --check
    cargo clippy -q -p lockin-crypto --all-features --all-targets -- -D warnings
    cargo clippy -q -p lockin-relay --all-targets --all-features -- -D warnings
    just api-test

[group('api')]
[private]
api-format:
    cargo fmt --all

[group('api')]
[private]
api-clean:
    cargo clean -q -p lockin-relay

[doc('just author build start. Also test, check, format, clean')]
[group('author')]
author *actions:
    ./scripts/just-run.sh v2 author {{ actions }}

[group('author')]
[private]
author-build:
    cargo build -q -p lockin-relay --bin lockin-author --features openrouter,tavily

[group('author')]
[private]
author-start:
    LOCKIN_AUTHOR_ALLOW_FILE="${LOCKIN_AUTHOR_ALLOW_FILE:-{{justfile_directory()}}/author-allow.txt}" CO_MODE=local cargo run -q -p lockin-relay --bin lockin-author --features openrouter,tavily

[group('author')]
[private]
author-test:
    ./scripts/rust-test.sh author -- -q -p lockin-relay --test author_flow

[group('author')]
[private]
author-check: api-check
    @true

[group('author')]
[private]
author-format:
    cargo fmt -p lockin-relay -p lockin-crypto

[group('author')]
[private]
author-clean:
    cargo clean -q -p lockin-relay

# --- app ---

[doc('just app build install. Also release, aab, start, stop, log, test, check, format, wear, clean')]
[group('app')]
app *actions:
    ./scripts/just-run.sh v2 app {{ actions }}

[doc('Pigeon for the enforcer API and the device API')]
[group('app')]
[private]
[script]
pigeon:
    . "{{ root }}/scripts/dev.sh"
    pigeon_generate

[doc('Prod debug APK. RELEASE=1 release APK, AAB=1 app bundle. Runs proto, core, and pigeon')]
[group('app')]
[private]
[script]
app-build: proto-build core-build pigeon
    . "{{ root }}/scripts/dev.sh"
    if [[ "${AAB:-}" == 1 ]]; then
        flutter_prod release-aab
    elif [[ "${RELEASE:-}" == 1 ]]; then
        flutter_prod release-apk
    else
        flutter_prod debug-apk
    fi

[doc('Signed production App Bundle')]
[group('app')]
[private]
[script]
app-aab: proto-build core-build pigeon
    . "{{ root }}/scripts/dev.sh"
    flutter_prod release-aab

[doc('Signed production release APK')]
[group('app')]
[private]
[script]
app-release: proto-build core-build pigeon
    . "{{ root }}/scripts/dev.sh"
    flutter_prod release-apk

[doc('adb install -r. Opens the own-update window first. Prompts when several phones are online')]
[group('app')]
[private]
[script]
app-install:
    . "{{ root }}/scripts/dev.sh"
    ensure_adb_pick
    target_apk="${APK:-}"
    if [[ -z "$target_apk" ]]; then
        if [[ "${RELEASE:-}" == 1 ]]; then
            target_apk="$APK_RELEASE"
        elif [[ -f "$APK_DEBUG" ]]; then
            target_apk="$APK_DEBUG"
        elif [[ -f "$APK_RELEASE" ]]; then
            target_apk="$APK_RELEASE"
        else
            target_apk="$APK_DEBUG"
        fi
    fi
    if [[ ! -f "$target_apk" ]]; then
        echo "app install: no apk at $target_apk" >&2
        echo "build one with: just app build    or    just app release" >&2
        exit 1
    fi
    echo "app install: $(basename "$target_apk")"
    adb_cmd shell am broadcast \
        -a "$APP_ID.ALLOW_OWN_UPDATE" \
        -n "$APP_ID/chrisalexanderpop.lockin.app.protections.OwnPackageUpdateReceiver" \
        --el duration_ms 120000 >/dev/null || true
    sleep 0.4
    adb_cmd install -r "$target_apk"

[group('app')]
[private]
[script]
app-start:
    . "{{ root }}/scripts/dev.sh"
    ensure_adb_pick
    adb_cmd shell am start -n "$APP_ID/$ACTIVITY"

[group('app')]
[private]
[script]
app-stop:
    . "{{ root }}/scripts/dev.sh"
    ensure_adb_pick
    adb_cmd shell am force-stop "$APP_ID"

[doc('logcat for the app. Follows the first selected phone')]
[group('app')]
[private]
[script]
app-log:
    . "{{ root }}/scripts/dev.sh"
    ensure_adb_pick
    serial=""
    if [[ ${#ADB_SERIALS[@]} -gt 0 ]]; then
        serial="${ADB_SERIALS[0]}"
        if [[ ${#ADB_SERIALS[@]} -gt 1 ]]; then
            echo "log: ${serial} (first selected)" >&2
        fi
    fi
    if [[ -n "$serial" ]]; then
        pid="$(adb -s "$serial" shell pidof -s "$APP_ID")"
        exec adb -s "$serial" logcat -v color --pid="$pid"
    fi
    pid="$(adb shell pidof -s "$APP_ID")"
    exec adb logcat -v color --pid="$pid"

[group('app')]
[private]
[script]
app-test:
    . "{{ root }}/scripts/dev.sh"
    flutter_test_all

[doc('Pigeon, analyze, dart format check, unit tests, prod Kotlin compile, wear compile, enforcer tests')]
[group('app')]
[private]
[script]
app-check:
    just pigeon
    (cd "{{ root }}/app" && flutter analyze --no-pub)
    echo "==> dart format --set-exit-if-changed (sources only)"
    . "{{ root }}/scripts/dev.sh"
    dart_sources | xargs dart format --output=none --set-exit-if-changed
    flutter_test_all
    if [[ ! -x "{{ root }}/app/apps/lockin/android/gradlew" ]]; then
        (cd "{{ root }}/app/apps/lockin" && flutter build apk --config-only --flavor prod)
    fi
    host_lib="{{ root }}/target/debug/liblockin_ffi.so"
    if [[ "$(uname -s)" == Darwin ]]; then
        host_lib="{{ root }}/target/debug/liblockin_ffi.dylib"
    fi
    if [[ ! -f "$host_lib" ]]; then
        CO_MODE=local cargo build -q -p lockin-ffi
    fi
    if [[ ! -d "{{ root }}/app/packages/lockin_enforcer/android/src/main/gen/uniffi" ]]; then
        CO_MODE=local cargo run -q -p uniffi-bindgen -- generate --no-format \
            --library "$host_lib" --language kotlin \
            --out-dir "{{ root }}/app/packages/lockin_enforcer/android/src/main/gen"
    fi
    (cd "{{ root }}/app/apps/lockin/android" && ./gradlew --console=plain :app:compileProdDebugKotlin :wear:compileDebugKotlin)
    (cd "{{ root }}/app/apps/lockin/android" && ./gradlew --console=plain :app:testProdDebugUnitTest :lockin_enforcer:testDebugUnitTest)

[group('app')]
[private]
[script]
app-format:
    . "{{ root }}/scripts/dev.sh"
    dart_sources | xargs dart format

[doc('Wear OS debug APK. ADB_SERIAL installs it on that watch')]
[group('app')]
[private]
[script]
app-wear:
    . "{{ root }}/scripts/dev.sh"
    (cd "$APP/apps/lockin/android" && ./gradlew --console=plain :wear:assembleDebug)
    apk="$APP/apps/lockin/build/wear/outputs/apk/debug/wear-debug.apk"
    echo "wear apk: $apk"
    echo "Install on the watch with ADB_SERIAL set to its wireless-debugging serial."
    if [[ -n "${ADB_SERIAL:-}" || -n "${LOCKIN_ADB_SERIALS:-}" ]]; then
        ensure_adb_pick
        adb_cmd install -r "$apk"
    fi

[group('app')]
[private]
[script]
app-clean:
    . "{{ root }}/scripts/dev.sh"
    for dir in "$APP"/apps/*; do
        (cd "$dir" && flutter clean)
    done

# --- ios ---

[doc('just ios build. Also test, device. Debug iOS simulator build')]
[group('ios')]
ios *actions:
    ./scripts/just-run.sh v2 ios {{ actions }}

[doc('lockin-ffi xcframework, Pigeon Swift, UniFFI Swift, Flutter iOS simulator build')]
[group('ios')]
[private]
[script]
ios-build:
    . "{{ root }}/scripts/dev.sh"
    export PATH="$HOME/flutter/bin:$HOME/.pub-cache/bin:/opt/homebrew/bin:$PATH"
    just proto-build
    just pigeon
    ./scripts/ios-ffi.sh
    python3 "{{ root }}/scripts/ios-gen-uniffi-wrappers.py"
    python3 "{{ root }}/scripts/ios-gen-enforcer-host.py"
    bash "{{ root }}/scripts/ios-sync-spm.sh"
    ruby -e 'gem "xcodeproj"' >/dev/null 2>&1 || gem install xcodeproj --user-install --no-document
    GEM_PATH="$(ruby -e 'print Gem.user_dir'):${GEM_PATH:-}" ruby "{{ root }}/scripts/ios-embed-extensions.rb"
    flutter config --no-enable-swift-package-manager >/dev/null
    cd "$APP/apps/lockin" && flutter build ios --simulator --debug --no-codesign
    mkdir -p "{{ root }}/dist/ios"
    rm -rf "{{ root }}/dist/ios/Runner.app"
    cp -R "$APP/apps/lockin/build/ios/iphonesimulator/Runner.app" "{{ root }}/dist/ios/Runner.app"
    cp "{{ root }}/app/apps/lockin/ios/README-INSTALL.txt" "{{ root }}/dist/ios/README-INSTALL.txt"

[doc('Device archive / IPA attempt. Uses a signing identity when one exists')]
[group('ios')]
[private]
[script]
ios-device:
    . "{{ root }}/scripts/dev.sh"
    export PATH="$HOME/flutter/bin:$HOME/.pub-cache/bin:/opt/homebrew/bin:$PATH"
    just proto-build
    just pigeon
    ./scripts/ios-ffi.sh
    python3 "{{ root }}/scripts/ios-gen-uniffi-wrappers.py"
    python3 "{{ root }}/scripts/ios-gen-enforcer-host.py"
    bash "{{ root }}/scripts/ios-sync-spm.sh"
    ruby -e 'gem "xcodeproj"' >/dev/null 2>&1 || gem install xcodeproj --user-install --no-document
    GEM_PATH="$(ruby -e 'print Gem.user_dir'):${GEM_PATH:-}" ruby "{{ root }}/scripts/ios-embed-extensions.rb"
    mkdir -p "{{ root }}/dist/ios"
    flutter config --no-enable-swift-package-manager >/dev/null
    identities="$(security find-identity -v -p codesigning | awk -F'\"' '/Apple Development|iPhone Developer|Apple Distribution/ {print $2}')"
    archive="{{ root }}/dist/ios/LockIn.xcarchive"
    if [[ -n "$identities" ]]; then
        cd "$APP/apps/lockin" && flutter build ipa --release
        cp -R "$APP/apps/lockin/build/ios/archive/Runner.xcarchive" "$archive" || true
        cp "$APP/apps/lockin/build/ios/ipa/"*.ipa "{{ root }}/dist/ios/" || true
    else
        echo "No signing identity. Writing an unsigned device archive."
        cd "$APP/apps/lockin/ios" && xcodebuild -workspace Runner.xcworkspace -scheme Runner -configuration Release -destination 'generic/platform=iOS' -archivePath "$archive" archive CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY="" || true
        printf '%s\n' "Unsigned archive attempted at dist/ios/LockIn.xcarchive." "This Mac has no Apple signing identity, so a device IPA cannot be produced here." "Open app/apps/lockin/ios/Runner.xcworkspace in Xcode, select your team, and run on a real iPhone." > "{{ root }}/dist/ios/ARCHIVE-NOTES.txt"
    fi
    cp "{{ root }}/app/apps/lockin/ios/README-INSTALL.txt" "{{ root }}/dist/ios/README-INSTALL.txt"

[doc('iOS mapping, plugin-path, setup copy, and stub-audit tests')]
[group('ios')]
[private]
[script]
ios-test:
    . "{{ root }}/scripts/dev.sh"
    export PATH="$HOME/flutter/bin:$HOME/.pub-cache/bin:/opt/homebrew/bin:$PATH"
    just proto-build
    just pigeon
    python3 "{{ root }}/scripts/ios-stub-audit.py"
    cd "$APP/apps/lockin" && flutter test --reporter=failures-only test/ios_lockin_test.dart test/ios_plugin_path_test.dart test/settings_home_test.dart
    cd "$ENFORCER" && flutter test --reporter=failures-only test/ios_unsupported_test.dart test/ios_enforcer_path_test.dart test/apple_api_parity_test.dart
    bash "{{ root }}/scripts/ios-swift-unit.sh"

# --- linux ---


[doc('just linux build install. Also release, start, stop, log, test, vpn-test, check, format, clean, host-net, pkg, install-prod')]
[group('linux')]
linux *actions:
    ./scripts/just-run.sh v2 linux {{ actions }}

[doc('lockind, overlay, grab, and the Flutter linux bundle. RELEASE=1 for release')]
[group('linux')]
[private]
[script]
linux-build:
    profile_flag=()
    flutter_mode="debug"
    if [[ "${RELEASE:-}" == 1 ]]; then
        profile_flag=(--release)
        flutter_mode="release"
    fi
    cargo build -q "${profile_flag[@]}" -p lockin-ffi
    cargo build -q "${profile_flag[@]}" -p lockin-linux --features vision
    if pkg-config --exists gtk4 gtk4-layer-shell-0 2>/dev/null; then
        make -C "{{ root }}/crates/lockin-linux/native/overlay"
    else
        echo "linux build: skipping lockin-overlay (gtk4 / gtk4-layer-shell-0 not installed)" >&2
    fi
    if command -v wayland-scanner >/dev/null 2>&1 && pkg-config --exists wayland-client 2>/dev/null; then
        make -C "{{ root }}/crates/lockin-linux/native/grab"
    else
        echo "linux build: skipping lockin-grab (wayland-scanner / wayland-client not installed)" >&2
    fi
    # The tree-shaken Material Icons font is cached against asset files, not
    # the kernel. A new Icons.* constant otherwise ships as a blank badge.
    rm -f "{{ root }}/app/apps/lockin/build/flutter_assets/fonts/MaterialIcons-Regular.otf" \
          "{{ root }}/app/apps/lockin/build/linux/x64/$flutter_mode/bundle/data/flutter_assets/fonts/MaterialIcons-Regular.otf"
    . "{{ root }}/scripts/dev.sh"
    flutter_cmd=(flutter build linux "--$flutter_mode")
    append_update_dart_defines flutter_cmd
    (cd "{{ root }}/app/apps/lockin" && "${flutter_cmd[@]}")

[doc('Install built binaries. Dev to ~/.local, or prod Arch package when RELEASE=1')]
[group('linux')]
[private]
[script]
linux-install:
    if [[ "${RELEASE:-}" == 1 ]]; then
        just linux-install-prod
        exit 0
    fi
    root="{{ root }}"
    if [[ ! -x "$root/target/debug/lockind-v2" || ! -d "$root/app/apps/lockin/build/linux/x64/debug/bundle" ]]; then
        echo "linux install: no debug build found" >&2
        echo "build one with: just linux build    or    just linux release" >&2
        exit 1
    fi
    mkdir -p "$HOME/.local/bin" "$HOME/.local/share/lockin-v2"
    install -m755 "$root/target/debug/lockind-v2" "$HOME/.local/bin/lockind-v2"
    install -m755 "$root/target/debug/lockind-watchdog" "$HOME/.local/bin/lockind-watchdog-v2"
    install -m755 "$root/target/debug/lockin-native-host" "$HOME/.local/bin/lockin-native-host"
    install -m755 "$root/target/debug/lockin-tray" "$HOME/.local/bin/lockin-tray"
    if [[ -x "$root/crates/lockin-linux/native/overlay/lockin-overlay" ]]; then
        install -m755 "$root/crates/lockin-linux/native/overlay/lockin-overlay" "$HOME/.local/bin/lockin-overlay"
    fi
    if [[ -x "$root/crates/lockin-linux/native/grab/lockin-grab" ]]; then
        install -m755 "$root/crates/lockin-linux/native/grab/lockin-grab" "$HOME/.local/bin/lockin-grab"
    fi
    rm -rf "$HOME/.local/share/lockin-v2/bundle"
    cp -a "$root/app/apps/lockin/build/linux/x64/debug/bundle" "$HOME/.local/share/lockin-v2/bundle"
    ln -sf "$HOME/.local/share/lockin-v2/bundle/lockin" "$HOME/.local/bin/lockin-v2"
    # User-level native-messaging manifests shadow /usr/lib and /etc; production
    # lockind rejects ~/.local/bin/lockin-native-host via peer.rs and closes browsers.
    if systemctl is-active --quiet lockind.service 2>/dev/null \
        || { [[ -x /usr/lib/lockin/lockin-native-host ]] && ! systemctl --user is-active --quiet lockind-v2-dev.service 2>/dev/null; }; then
        echo "linux install: skipping user native-messaging manifests (production lockind is installed)"
    else
        mkdir -p \
            "$HOME/.mozilla/native-messaging-hosts" \
            "$HOME/.config/chromium/NativeMessagingHosts" \
            "$HOME/.config/google-chrome/NativeMessagingHosts" \
            "$HOME/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts"
        sed "s|/usr/lib/lockin/lockin-native-host|$HOME/.local/bin/lockin-native-host|g" \
            "$root/crates/lockin-linux/packaging/native-messaging/dev.lockin.v2.native_host.mozilla.json" \
            > "$HOME/.mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json"
        for dir in \
            "$HOME/.config/chromium/NativeMessagingHosts" \
            "$HOME/.config/google-chrome/NativeMessagingHosts" \
            "$HOME/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts"; do
            sed "s|/usr/lib/lockin/lockin-native-host|$HOME/.local/bin/lockin-native-host|g" \
                "$root/crates/lockin-linux/packaging/native-messaging/dev.lockin.v2.native_host.chromium.json" \
                > "$dir/dev.lockin.v2.native_host.json"
        done
    fi
    if systemctl --user is-active --quiet lockind-v2-dev.service 2>/dev/null; then
        systemctl --user restart lockind-v2-dev.service
    fi

[group('linux')]
[private]
[script]
linux-start:
    flutter_mode="debug"
    if [[ "${RELEASE:-}" == 1 ]]; then
        flutter_mode="release"
    fi
    bin="{{ root }}/app/apps/lockin/build/linux/x64/$flutter_mode/bundle/lockin"
    if [[ ! -x "$bin" ]]; then
        just linux-build
    fi
    exec "$bin"

[group('linux')]
[private]
[script]
linux-stop:
    if systemctl --user is-active --quiet lockind-v2-dev.service 2>/dev/null; then
        systemctl --user stop lockind-v2-dev.service
        echo "linux stop: stopped lockind-v2-dev (root lockind left untouched)"
    else
        echo "linux stop: lockind-v2-dev is not active (root lockind left untouched)"
    fi
    if [[ -x /usr/lib/lockin/lockin-native-host ]]; then
        rm -f \
            "$HOME/.mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json" \
            "$HOME/.config/chromium/NativeMessagingHosts/dev.lockin.v2.native_host.json" \
            "$HOME/.config/google-chrome/NativeMessagingHosts/dev.lockin.v2.native_host.json" \
            "$HOME/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts/dev.lockin.v2.native_host.json"
    fi

[group('linux')]
[private]
linux-log:
    journalctl -u lockind -n 80 -f

[doc('Build lockind-v2 and setcap net admin, raw, and bind')]
[group('linux')]
[private]
[script]
linux-host-net:
    cargo_dir="debug"
    profile_flag=()
    if [[ "${RELEASE:-}" == 1 ]]; then
        profile_flag=(--release)
        cargo_dir="release"
    fi
    cargo build -q "${profile_flag[@]}" -p lockin-linux --bin lockind-v2
    sudo setcap 'cap_net_admin,cap_net_raw,cap_net_bind_service=+ep' "{{ root }}/target/$cargo_dir/lockind-v2"

[doc('Build the production Arch package via crates/lockin-linux/packaging/PKGBUILD')]
[group('linux')]
[private]
[script]
linux-release:
    stage="$(mktemp -d)"
    trap 'rm -rf "$stage"' EXIT
    cp "{{ root }}/crates/lockin-linux/packaging/PKGBUILD" "$stage/PKGBUILD"
    cp "{{ root }}/crates/lockin-linux/packaging/lockin-v2.install" "$stage/lockin-v2.install"
    (cd "$stage" && LOCKIN_SRC="{{ root }}" makepkg -sf --noconfirm)
    mkdir -p "{{ root }}/target"
    rm -f "{{ root }}/target"/lockin-v2-*.pkg.tar.*
    cp -f "$stage"/*.pkg.tar.* "{{ root }}/target/"
    echo "linux release: package built in target/"

[doc('Alias for linux release')]
[group('linux')]
[private]
linux-pkg: linux-release

[doc('pacman -U the built production package from target/')]
[group('linux')]
[private]
[script]
linux-install-prod:
    shopt -s nullglob
    pkgs=("{{ root }}/target"/lockin-v2-*.pkg.tar.*)
    if [[ ${#pkgs[@]} -eq 0 ]]; then
        echo "linux install-prod: no package in target/" >&2
        echo "build one with: just linux release" >&2
        exit 1
    fi
    # These two paths may already be on disk from a hand install, owned by no package.
    sudo pacman -U --noconfirm \
        --overwrite '/usr/share/polkit-1/actions/dev.lockin.v2.authenticate.policy' \
        --overwrite '/etc/geoclue/conf.d/lockin.conf' \
        "${pkgs[@]}"
    rm -f \
        "$HOME/.mozilla/native-messaging-hosts/dev.lockin.v2.native_host.json" \
        "$HOME/.config/chromium/NativeMessagingHosts/dev.lockin.v2.native_host.json" \
        "$HOME/.config/google-chrome/NativeMessagingHosts/dev.lockin.v2.native_host.json" \
        "$HOME/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts/dev.lockin.v2.native_host.json"

[group('linux')]
[private]
linux-test:
    ./scripts/rust-test.sh linux -- -q {{ linux_crates }} --features lockin-linux/vision

[group('linux')]
[private]
linux-vpn-test:
    CO_MODE=local ./scripts/rust-test.sh linux-vpn -- -q -p lockin-linux --features vpn-netns --test vpn_netns -- --test-threads=1 --nocapture

[group('linux')]
[private]
[script]
linux-check:
    cargo fmt --all --check
    cargo clippy --no-deps -q {{ linux_crates }} --features lockin-linux/vision --all-targets -- -D warnings
    just linux-test
    if pkg-config --exists gtk4 gtk4-layer-shell-0 2>/dev/null; then
        make -C "{{ root }}/crates/lockin-linux/native/overlay" clean
        make -C "{{ root }}/crates/lockin-linux/native/overlay"
    fi
    if command -v wayland-scanner >/dev/null 2>&1 && pkg-config --exists wayland-client 2>/dev/null; then
        make -C "{{ root }}/crates/lockin-linux/native/grab" clean
        make -C "{{ root }}/crates/lockin-linux/native/grab"
    fi
    cargo build -q -p lockin-ffi
    (cd "{{ root }}/app/apps/lockin" && flutter build linux --debug)

[group('linux')]
[private]
linux-format:
    cargo fmt {{ linux_crates }}

[group('linux')]
[private]
linux-clean:
    make -C "{{ root }}/crates/lockin-linux/native/overlay" clean
    make -C "{{ root }}/crates/lockin-linux/native/grab" clean
    rm -rf "{{ root }}/app/apps/lockin/build/linux"

# --- macos / ios ---

[doc('just macos build. Also test, check, clean. RELEASE=1 for release')]
[group('macos')]
macos *actions:
    ./scripts/just-run.sh v2 macos {{ actions }}

[doc('Proto, Darwin FFI, Mac daemon, overlay host, and the Flutter macOS app. RELEASE=1 for release')]
[group('macos')]
[private]
[script]
macos-build: proto-build pigeon
    just core-darwin
    profile_flag=()
    flutter_mode="debug"
    if [[ "${RELEASE:-}" == 1 ]]; then
        profile_flag=(--release)
        flutter_mode="release"
    fi
    cargo build -q ${profile_flag[@]+"${profile_flag[@]}"} -p lockin-netmacos -p lockin-macos --features lockin-macos/vision
    mkdir -p "{{ root }}/target/macos-native"
    if command -v swiftc >/dev/null 2>&1; then
        swiftc -O -o "{{ root }}/target/macos-native/lockin-macos-host" \
            "{{ root }}/crates/lockin-macos/native/host.swift" \
            -framework AppKit -framework ScreenCaptureKit -framework CoreLocation \
            -framework ApplicationServices || \
            echo "macos build: Swift host failed; overlay helper not built" >&2
        swiftc -O -o "{{ root }}/target/macos-native/lockin-macos-auth" \
            "{{ root }}/crates/lockin-macos/native/auth.swift" \
            -framework AVFoundation -framework LocalAuthentication || \
            echo "macos build: Swift auth helper failed" >&2
    else
        echo "macos build: swiftc missing; overlay helper not built" >&2
    fi
    (cd "{{ root }}/app/apps/lockin" && flutter build macos "--$flutter_mode")
    "{{ root }}/scripts/macos-dist.sh"
    if security find-identity -v -p codesigning 2>/dev/null | grep -q 'Apple Development\|Developer ID'; then
        echo "macos build: signing identity present; notarize separately"
    else
        echo "macos build: no signing identity; ad-hoc signed dist/macos"
    fi

[doc('Install Lock-In.app and launchd agent into the user prefix')]
[group('macos')]
[private]
macos-install:
    "{{ root }}/scripts/macos-install.sh"

[doc('Mac crate tests')]
[group('macos')]
[private]
macos-test:
    cargo test -p lockin-netmacos -p lockin-macos

[group('macos')]
[private]
[script]
macos-check:
    cargo clippy -p lockin-netmacos -p lockin-macos --all-targets -- -D warnings
    cargo test -p lockin-netmacos -p lockin-macos
    (cd "{{ root }}/app" && flutter analyze --no-pub)
    (cd "{{ root }}/app/apps/lockin" && flutter build macos --debug)

[group('macos')]
[private]
macos-clean:
    rm -rf "{{ root }}/app/apps/lockin/build/macos"

[group('ios')]
[private]
[script]
ios-check:
    (cd "{{ root }}/app" && flutter analyze --no-pub)
    (cd "{{ root }}/app/apps/lockin" && flutter build ios --simulator --debug --no-codesign)

[group('ios')]
[private]
ios-clean:
    rm -rf "{{ root }}/app/apps/lockin/build/ios"

# --- dashboard / gallery ---

[doc('Release relay and dashboard leases')]
[group('dashboard')]
ports-down:
    portree down

[doc('just dashboard build start. Also test, check, clean')]
[group('dashboard')]
dashboard *actions:
    ./scripts/just-run.sh v2 dashboard {{ actions }}

[group('dashboard')]
[private]
[working-directory('app/apps/dashboard')]
dashboard-build:
    flutter build web --wasm

[group('dashboard')]
[private]
[script]
[working-directory('app/apps/dashboard')]
dashboard-start:
    set -euo pipefail
    eval "$(portree env --format shell)"
    echo "dashboard https://lock-in.localhost  port ${DASHBOARD_PORT}"
    echo "release with: just ports-down"
    flutter run -d web-server --web-port "${DASHBOARD_PORT}"

[group('dashboard')]
[private]
[working-directory('app/apps/dashboard')]
dashboard-test:
    flutter test --reporter=failures-only --coverage

[group('dashboard')]
[private]
dashboard-check: dashboard-test
    @true

[group('dashboard')]
[private]
[working-directory('app/apps/dashboard')]
dashboard-clean:
    flutter clean

[doc('just gallery start. Also build, clean')]
[group('gallery')]
gallery *actions:
    ./scripts/just-run.sh v2 gallery {{ actions }}

[group('gallery')]
[private]
[working-directory('app/apps/gallery')]
gallery-build:
    flutter build linux

[group('gallery')]
[private]
[working-directory('app/apps/gallery')]
gallery-start:
    flutter run -d linux

[group('gallery')]
[private]
[working-directory('app/apps/gallery')]
gallery-clean:
    flutter clean

# --- extensions ---

[doc('just ext build. Also start, test, check, format, clean, candidate-android, package-android')]
[group('ext')]
ext *actions:
    ./scripts/just-run.sh v2 ext {{ actions }}

[group('ext')]
[private]
[working-directory('extensions')]
ext-build:
    pnpm build

[group('ext')]
[private]
[working-directory('extensions')]
ext-start:
    pnpm dev

[group('ext')]
[private]
[working-directory('extensions')]
ext-test:
    pnpm test

[group('ext')]
[private]
[working-directory('extensions')]
ext-check:
    pnpm install --frozen-lockfile
    pnpm lint
    pnpm typecheck
    pnpm test
    pnpm build

[doc('Unsigned Firefox zip under extensions/.output')]
[group('ext')]
[private]
[script]
ext-candidate-android:
    cd "{{ root }}/extensions"
    pnpm build:firefox
    npx wxt zip -b firefox --sources
    version="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' package.json)"
    echo "Unsigned Firefox candidate: {{ root }}/extensions/.output/lockin-extensions-$version-firefox.zip"

[doc('Validate the Mozilla-signed XPI and install it into the Android assets')]
[group('ext')]
[private]
[script]
ext-package-android:
    version="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["version"])' "{{ root }}/extensions/package.json")"
    python3 "{{ root }}/scripts/package_android_extension.py" \
        "{{ root }}/extensions/.signed/lockin-signed-$version.xpi" \
        "{{ root }}/app/apps/lockin/android/app/src/main/assets/lockin-firefox.xpi" \
        "$version"

[group('ext')]
[private]
[working-directory('extensions')]
ext-format:
    pnpm format

[group('ext')]
[private]
[working-directory('extensions')]
ext-clean:
    rm -rf .output .wxt node_modules

# --- harness ---

[doc('just harness up, run, check. Also down, shell, provision, failing, report, models, eval-init, eval-pass, eval-seal, eval-add, eval-open, eval-copy')]
[group('harness')]
harness *actions:
    ./scripts/just-run.sh v2 harness {{ actions }}

[group('harness')]
[private]
harness-up:
    ./harness/emulator/ctl.sh up

[group('harness')]
[private]
harness-shell:
    ./harness/emulator/ctl.sh shell

[group('harness')]
[private]
harness-down:
    ./harness/emulator/ctl.sh down-all

[group('harness')]
[private]
[script]
harness-provision:
    "{{ root }}/harness/scripts/build-app.sh"
    "{{ root }}/harness/scripts/build-scenarios.sh"
    "{{ root }}/harness/scripts/build-instagram-stub.sh"
    CO_MODE=local cargo run -q -p lockin-harness -- provision

[group('harness')]
[private]
[script]
harness-run:
    . "{{ root }}/scripts/dev.sh"
    args=(run)
    harness_run_args args
    CO_MODE=local cargo run -q --release -p lockin-harness -- "${args[@]}"

[group('harness')]
[private]
[script]
harness-failing:
    . "{{ root }}/scripts/dev.sh"
    args=(failing)
    harness_run_args args
    CO_MODE=local cargo run -q --release -p lockin-harness -- "${args[@]}"

[group('harness')]
[private]
harness-report:
    CO_MODE=local cargo run -q -p lockin-harness -- report

[group('harness')]
[private]
harness-models:
    CO_MODE=local cargo run -q -p lockin-vision --bin fetch-models -- catalog/models.toml .vision-models

[group('harness')]
[private]
harness-eval-init:
    CO_MODE=local cargo run -q -p lockin-harness -- eval-init

[group('harness')]
[private]
harness-eval-pass:
    CO_MODE=local cargo run -q -p lockin-harness -- eval-pass

[group('harness')]
[private]
harness-eval-seal:
    CO_MODE=local cargo run -q -p lockin-harness -- eval-seal

[group('harness')]
[private]
[script]
harness-eval-add:
    if [[ -z "${FILE:-}" ]]; then
        echo "FILE is required" >&2
        exit 1
    fi
    args=(eval-add --file "$FILE")
    if [[ "${SHRED:-}" == 1 ]]; then
        args+=(--shred)
    fi
    CO_MODE=local cargo run -q -p lockin-harness -- "${args[@]}"

[group('harness')]
[private]
harness-eval-open:
    CO_MODE=local cargo run -q -p lockin-harness -- eval-open

[group('harness')]
[private]
[script]
harness-eval-copy:
    if [[ -z "${ID:-}" ]]; then
        echo "ID is required" >&2
        exit 1
    fi
    if [[ -z "${DEST:-}" ]]; then
        echo "DEST is required" >&2
        exit 1
    fi
    if ! keyctl request user lockin-eval-passphrase @s >/dev/null 2>&1; then
        echo "keyring passphrase is missing. Run just harness eval-pass first" >&2
        exit 1
    fi
    CO_MODE=local cargo run -q -p lockin-harness -- eval-copy --id "$ID" --dest "$DEST"

[group('harness')]
[private]
[script]
harness-check:
    if [[ ! -d "{{ root }}/crates/lockin-harness" ]]; then
        echo "check: harness skipped (crate missing)"
        exit 0
    fi
    cargo build -q --release -p lockin-harness
    "{{ root }}/target/release/lockin-harness" check

# --- release ---

[doc('just release local|cloud|bump|init-keys. Knobs: BUMP=patch|minor|major, VERSION=X.Y.Z, NOTES=..., DRAFT=1, SKIP_CHECK=1')]
[group('release')]
release *actions:
    ./scripts/just-run.sh v2 release {{ actions }}

[doc('Convenience alias for just release local (pass BUMP=patch|minor|major or VERSION=X.Y.Z)')]
[group('release')]
publish *args:
    ./scripts/just-run.sh v2 release local {{ args }}

[group('release')]
[private]
release-local:
    ./scripts/release.sh local

[group('release')]
[private]
release-cloud:
    ./scripts/release.sh cloud

[group('release')]
[private]
release-bump:
    ./scripts/release.sh bump

[group('release')]
[private]
release-init-keys:
    ./scripts/release.sh init-keys
