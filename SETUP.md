# Lock-In — Developer Setup & Configuration Guide

This guide covers developer environment setup, pinned toolchains, environment variables, and Android signing key configuration.

---

## 1. Prerequisites & Toolchain Setup

Lock-In uses [`mise`](https://mise.jdx.dev/) and `rust-toolchain.toml` to keep compiler, runtime, and CLI versions consistent across developer machines and CI.

### System Dependencies (Debian / Ubuntu)
```bash
sudo apt update
sudo apt install -y \
  build-essential clang cmake ninja-build pkg-config git curl unzip xz-utils \
  protobuf-compiler libssl-dev libgtk-3-dev libgtk-4-dev \
  libgtk4-layer-shell-dev libwayland-dev wayland-protocols \
  nftables iproute2 libnotify-bin
```

### Installing Toolchains via `mise`
```bash
git clone https://github.com/POP-LABS-DEV/lock-in.git
cd lock-in

# Install managed toolchains (node, pnpm, buf, cargo-ndk)
mise install

# Optional: hydrate repo dependencies (Rust crates, Flutter packages, pnpm, proto)
mise run up
```

Exact toolchain versions targeted by the repository (`rust-toolchain.toml`, `.mise.toml`, `.github/workflows/release.yml`, and `app/apps/lockin/pubspec.yaml`):

- **Rust**: `1.99` (edition `2024`, `rustfmt`, `clippy`, Android & iOS targets)
- **Flutter**: `3.47.7` (Dart SDK `^3.13.0`)
- **Java**: Temurin `17`
- **Android SDK**: API `36` (`platforms;android-36`, `build-tools;35.0.0`, `platform-tools`)
- **Android NDK**: `28.2.13676358`
- **Buf CLI**: `1.50.0` (`.mise.toml` installs `latest`; CI pins `1.50.0`)
- **Node.js**: `26` and **pnpm**: `12`
- **just**: `1.60.0`

Set Android SDK & NDK environment paths in your shell profile (`~/.bashrc` or `~/.zshrc`):
```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/28.2.13676358"
export PATH="$ANDROID_HOME/platform-tools:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
```

Install `protoc-gen-dart` for protobuf generation:
```bash
dart pub global activate protoc_plugin
export PATH="$HOME/.pub-cache/bin:$PATH"
```

---

## 2. Environment Variables Reference

| Variable Name | Component | Required / Optional | Default Value | Description |
|---|---|---|---|---|
| `LOCKIN_RELAY_URL` | App / Client | Required for Sync | `http://127.0.0.1:8790` | Base HTTPS/HTTP URL of the blind E2EE sync relay server. |
| `LOCKIN_RELAY_ADDR` | Relay Server | Optional | `127.0.0.1:8790` | Bind address read by `lockin-relay` (gRPC and `/health` share this listener). |
| `DASHBOARD_PORT` | Web Dashboard | Optional | `8080` | Local port used by `just dashboard start` (`http://127.0.0.1:<port>`). |
| `LOCKIN_APP_ID` / `APP_ID` | Android Scripts / Build | Optional | `chrisalexanderpop.lockin.app` | Overrides the Android package ID for `just app install|start|stop|log`. `LOCKIN_APP_ID` (or `-Pdev.lockin.app=<id>`) also overrides the Gradle `prod` `applicationId`. |
| `LOCKIN_APP_NAMESPACE` | Android Scripts | Optional | `chrisalexanderpop.lockin.app` | Overrides the receiver class package passed by `just app install` if you rename the Android namespace in a fork. |
| `LOCKIN_BUNDLE_ID` | iOS Scripts | Optional | `chrisalexanderpop.lockin.app` | Overrides the bundle-ID prefix written by `scripts/ios-embed-extensions.rb` for iOS app extensions. |
| `LOCKIN_STATE_DIR` | Relay / Author | Optional | `.lockin-state` | State directory holding the relay database, generated keys (`relay.ed25519`, `db.key`), and default `author-allow.txt`. |
| `LOCKIN_ATTEST` | Relay Server | Optional | Unset (off) | Attestation report source (`fake` for dev/test, or file-backed report). Real AMD SEV-SNP cert-chain verification is not yet implemented. |
| `LOCKIN_TEST_BUDDY` | Relay Server | Dev only | `false` | Enables deterministic test-buddy invite code `000000`. Never enable in production. |
| `LOCKIN_AUTHOR_ADDR` | Rule Authoring | Optional | `127.0.0.1:8791` | Bind address read by `lockin-author`. |
| `LOCKIN_RELAY_PUBKEY` / `LOCKIN_RELAY_PUBKEY_FILE` | Rule Authoring | Required for Live | Unset | Hex-encoded Ed25519 public key used by `lockin-author` to verify relay-signed author tickets. |
| `LOCKIN_LLM_PROVIDER` | Rule Authoring | Optional | `fake` | LLM backend selector (`fake`, `openrouter`, `anthropic`, `openai`). `fake` runs offline deterministically. |
| `LOCKIN_AUTHOR_ALLOW_FILE` | Rule Authoring | Optional | `<state>/author-allow.txt` | Device IDs allowed to call the model, one per line. Missing/empty allows nobody. Reloaded on change. |
| `LOCKIN_AUTHOR_ALLOW` | Rule Authoring | Optional | Unset | Extra comma-separated device IDs combined with the allow file. |
| `LOCKIN_AUTHOR_DAILY_PER_DEVICE` | Rule Authoring | Optional | `50` | Daily request cap per device ID. |
| `LOCKIN_AUTHOR_MONTHLY_TOKEN_BUDGET` | Rule Authoring | Optional | `200000` | Monthly token budget across allowed requests. |
| `OPENROUTER_API_KEY` | Rule Authoring | Optional (Prod LLM) | Unset | API key for OpenRouter (falls back to free listed models when `LOCKIN_LLM_MODEL` is unset). |
| `ANTHROPIC_API_KEY` | Rule Authoring | Optional (Prod LLM) | Unset | API key for Anthropic (requires `--features anthropic`). |
| `OPENAI_API_KEY` | Rule Authoring | Optional (Prod LLM) | Unset | API key for OpenAI (requires `--features openai`). |
| `TAVILY_API_KEY` | App Classifier | Optional | Unset | Search API key used by `lockin-author` app classification (requires `--features tavily`). |
| `LOCKIN_SPEED_LIMIT_API_KEY` | Driving | Optional | Unset | Optional TomTom API key for `LookupSpeedLimit`. Unset fails open (`known=false`). |
| `LOCKIN_KEYSTORE_PATH` | Android Build | Optional (Release) | Unset | Path to the release `.keystore` / `.jks` file. |
| `LOCKIN_KEYSTORE_PASSWORD` | Android Build | Optional (Release) | Unset | Password for the release keystore. |
| `LOCKIN_KEY_ALIAS` | Android Build | Optional (Release) | Unset | Key alias inside the release keystore. |
| `LOCKIN_KEY_PASSWORD` | Android Build | Optional (Release) | Unset | Password for the key alias. |

---

## 3. Production Android Signing Key Setup

> [!IMPORTANT]
> **Never commit signing keys or passwords to version control.** Gradle loads signing keys from an external gitignored `key.properties` file or environment variables, falling back to debug signing for local development when unset.

### Step 1: Generate a Production Keystore
Run `keytool` (included with JDK 17) in a secure directory outside the repository:

```bash
keytool -genkey -v \
  -keystore "$HOME/.android/lockin-release.keystore" \
  -alias lockin-prod \
  -keyalg RSA \
  -keysize 4096 \
  -validity 10000 \
  -storetype PKCS12
```

### Step 2: Configure `key.properties`
Create `app/apps/lockin/android/key.properties` (gitignored):

```properties
storeFile=/path/to/your/.android/lockin-release.keystore
storePassword=YOUR_SECURE_STORE_PASSWORD
keyAlias=lockin-prod
keyPassword=YOUR_SECURE_KEY_PASSWORD
```

*Alternatively, export the environment variables directly:*
```bash
export LOCKIN_KEYSTORE_PATH="$HOME/.android/lockin-release.keystore"
export LOCKIN_KEYSTORE_PASSWORD="YOUR_SECURE_STORE_PASSWORD"
export LOCKIN_KEY_ALIAS="lockin-prod"
export LOCKIN_KEY_PASSWORD="YOUR_SECURE_KEY_PASSWORD"
```

### Step 3: Verify the Signing Pipeline
```bash
cd app/apps/lockin/android
./gradlew :app:validateSigningProdRelease
```

---

## 4. Building & Verifying the Workspace

### 1. Run the Full Repository Gate
```bash
just check
```
This validates:
- Repository layout and documentation boundaries
- Protobuf schema linting, formatting, and breaking-change checks (`buf`)
- Rust workspace crates (`lockin-proto`, `lockin-policy`, `lockin-runtime`, `lockin-sync`, `lockin-vision`, `lockin-netcore`, `lockin-netlinux`, `lockin-linux`, `lockin-ffi`, `lockin-harness`, `lockin-phone-ui`)
- Relay and author server crates (`server/`)
- Flutter analysis, formatting, and tests (`app/`)
- Browser extension checks (`extensions/`)
- Harness lint, host benchmarks, and replay fixtures

### 2. Launch Local Development Services
Start the local blind E2EE relay server (`127.0.0.1:8790`):
```bash
just api build start
```

Build, install, and launch the Android app on a connected device or emulator:
```bash
just app build install start
```

### 3. Keep App Data Across Installs

`just app install` runs `adb install -r`, which replaces the APK and preserves the app's data directory. Rules, alarms, installed packs, and runtime state live in device-protected storage (`policy_bundle.pb`, `policy_alarms.pb`, `installed-extensions.pb`, `policy_night_runtime.sealed`).

Use `just app install` for routine updates. Run `adb uninstall` only when you intend to wipe settings and rules. Note that:

- Keystore-bound secrets (the sealed pass vault and encrypted preferences) are excluded from backups because Android Keystore keys are per-device.
- Backups restore only when signed with the same key; switching between debug and release keys acts as a fresh install.
- The default production package ID is `chrisalexanderpop.lockin.app` and the emulator harness package ID is `dev.lockin.v2`. Each keeps its own data directory. Forks can override the package ID with `LOCKIN_APP_ID=com.example.lockin` (or `-Pdev.lockin.app=com.example.lockin` for Gradle) and the iOS extension bundle-ID prefix with `LOCKIN_BUNDLE_ID=com.example.lockin`.

Check which package IDs are installed:
```bash
adb shell pm list packages | grep -i lockin
```
