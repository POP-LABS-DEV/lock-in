# Architecture

## Repository layout

| Path | What | Command |
|---|---|---|
| `proto/` | Canonical schema. Protobuf under buf. Every other tree generates from it. | `just proto` |
| `crates/lockin-proto` | Rust types (prost), gRPC services behind the `grpc` feature | `just core` |
| `crates/lockin-policy` | The enforcement owner. Pure rule evaluation: no IO, no clock, no polling | `just core` |
| `crates/lockin-netcore` | Cross-platform VPN, DNS/SNI/QUIC filter, WireGuard, Tor (Arti), OpenVPN data path | `just core` |
| `crates/lockin-vision` | On-device visual classification, perceptual hashing, OCR/MiniLM confirmation | `just core` |
| `crates/lockin-crypto` | XChaCha20-Poly1305, Ed25519/X25519, AEAD, tickets | `just core` |
| `crates/lockin-runtime` | Platform-neutral device identity, Lamport stamping, cross-platform `services.json`, usage rollups, Linux/Mac/iOS seeds | `just core`, `just linux`, `just macos`, `just ios` |
| `crates/lockin-sync` | Shared E2EE multi-device sync engine (lossless 24-field `PolicyBundle` CRDT, `SyncedBuddyVault`, `SyncedRuntimeState`, `SyncedDayUsage`, Reverse-QR & 6-digit pairing) | `just core`, `just linux` |
| `crates/lockin-netlinux` | Linux TUN + nftables (DoH/DoT/DoQ + IPv6 leak guard) + `/proc/net` attribution + async `lockin-netcore` carrier | `just linux` |
| `crates/lockin-linux` | Root Linux enforcer daemon (`lockind`), watchdog, native messaging host, tray (`lockin-tray`), GTK4 layer-shell overlay (`native/overlay`), Arch/deb/rpm packaging | `just linux` |
| `crates/lockin-netmacos` | macOS packet filtering backend (in development) | `just macos` |
| `crates/lockin-macos` | macOS daemon backend (in development) | `just macos` |
| `crates/lockin-ffi` | UniFFI surface over the policy core & sync helpers. Protobuf bytes in, protobuf bytes out. Android gets Kotlin; Apple targets get Swift | `just core`, `just macos`, `just ios` |
| `crates/lockin-phone-ui` | Device Settings skin definitions and window-tree matching | `just core` |
| `crates/lockin-harness` | Regression and invariant test harness | `just harness` |
| `server/` | `lockin-relay`. Rust, tonic, gRPC-web for browsers and Flutter web | `just api` |
| `app/` | Flutter pub workspace | `just app`, `just linux`, `just macos`, `just ios`, `just dashboard`, `just gallery` |
| `app/apps/lockin` | Single shared Lock-In app for **Android, Linux desktop, Mac, and iPhone** (zero-drift UI, responsive `NavigationRail` at ≥ 840px). **Buddy/accountability UX lives here**, not in a separate app. | `just app`, `just linux`, `just macos`, `just ios` |
| `app/apps/dashboard` | Optional **web dashboard**: view summaries and status in a browser (Flutter web). Not buddy approvals. | `just dashboard` |
| `app/apps/gallery` | Widgetbook. Screens and components against mocks, with hot reload | `just gallery` |
| `app/packages/lockin_ui` | Design system: theme, tokens, shared widgets (currently also hosts mockable gallery screens; decoupling is phased) | |
| `app/packages/lockin_proto` | Dart types and gRPC clients generated from `proto/` | |
| `app/packages/lockin_enforcer` | Flutter plugin. Pigeon bridge to Kotlin on Android and Swift on iOS; compile-time checked `LinuxEnforcerApi` over UDS gRPC (`lockin.ipc.v1`) on Linux; Mac daemon client over a local socket | |
| `app/packages/lockin_wear` | Wear OS companion package | |
| `extensions/` | WXT (Manifest V3) browser extensions, TypeScript, Biome, Vitest | `just ext` |

Toolchains are pinned in `.mise.toml` (node, pnpm, buf, cargo-ndk) and `rust-toolchain.toml`. Flutter is the system install (3.47+). `protoc-gen-dart` comes from `dart pub global activate protoc_plugin`.

## Surfaces (who uses what)

| Surface | User | Role |
|---|---|---|
| **`apps/lockin`** | You and your accountability partner | Full product: blocks, rules, device lock, **buddy pairing, unlock requests, approve/deny**. One app; role is account/session, not a separate “buddy app.” |
| **`apps/dashboard`** | You (and later maybe read-only views for a partner) | **Web only.** Sign in and see a dashboard: status, summaries, history-style views. Convenience for laptop/browser; not required for enforcement. |
| **`apps/gallery`** | Developers | Widgetbook mocks. Not shipped. |

Buddy pairing, unlock requests, and approvals live directly inside `apps/lockin` rather than in a standalone buddy web app.

### UI architecture and Gallery coupling

The target boundary requires pure UI components in `lockin_ui` and full navigation screens in `apps/lockin`. Currently, `lockin_ui/lib/src/pages/` hosts mockable screen widgets so `apps/gallery` (Widgetbook) can hot-reload and golden-test them with mock state. Domain models and repository wiring remain isolated in `apps/lockin`. Decoupling full screens from `lockin_ui` into feature modules is phased with domain revamps.

## Runtime topology

```
platform event sources            one owner                    surfaces
AccessibilityEvent, VpnService  ─▶ Kotlin enforcer ─UniFFI─▶ lockin-policy ─▶ Verdict ─▶ block UI (lockin app)
Hyprland/Wayland, TUN+nftables  ─▶ lockind (Rust)  ────────▶ lockin-policy ─▶ Verdict ─▶ lockin-overlay / lockin-tray / lockin app
macOS windows, packet filter    ─▶ Mac daemon     ────────▶ lockin-policy ─▶ Verdict ─▶ lockin app (macOS)
Screen Time, Packet Tunnel      ─▶ iOS enforcer   ─UniFFI─▶ lockin-policy ─▶ Verdict ─▶ lockin app (iOS)
browser extension (WXT)         ─▶ native messaging / WS  ─▶ same owner on that device
                                                              │
                                                     signed, encrypted events + state blobs
                                                              ▼
                         lockin-relay (in a TEE) ◀─ gRPC (WatchAccount) ─ lockin app (Android / iOS / Mac) / lockind (Linux)
                                              ◀─ gRPC-web ─ dashboard web (read-oriented)
```

Event sources push. Nothing polls. The policy core decides, and every decision carries the rule id and the explanation the user sees.

On Linux the same `lockin-policy`, `lockin-netcore`, `lockin-vision`, and `lockin-sync` crates run inside `lockind` directly, without FFI. The Linux Flutter desktop app (`app/apps/lockin`) talks to `lockind` over a `SO_PEERCRED`-verified Unix domain socket (`lockin.ipc.v1.DaemonService`) implementing the exact same `EnforcerApi` and `DeviceApi` contracts as Android.

On Mac the same policy crates run inside `lockind-macos`. The Flutter macOS app talks to that daemon over a local socket through `MacEnforcerApi` and `MacDeviceApi`.

On iPhone the same policy crates run behind a Swift plugin (Screen Time / Family Controls, Packet Tunnel, Safari extension) over UniFFI and Pigeon.

## Relay and TEE

The relay is an end-to-end encrypted blind relay. It stores ciphertext, signed events, and buddy key shares it cannot open. Unlocks that need a buddy use threshold key shares. The policy event log is hash-chained so a dropped or rewritten event is detectable on the device.

It runs inside a confidential VM (AMD SEV-SNP). `Health` returns the attestation report, and clients refuse to send key shares to a relay whose measurement they do not recognize. Outside a TEE the attestation field is empty and clients treat that relay as development only.

The `lockin-relay` package is two programs. `lockin-relay` stores ciphertext, checks envelope signatures and counters, and signs author tickets. `lockin-author` is the only process that calls a model. The phone and the desktop dial it on the same `https://lockin.poplabs.dev` name as the relay. Caddy sends `lockin.author.v1` to the author and every other call to the relay. `DraftRule` and `ClassifySubject` run only for a device id listed in `LOCKIN_AUTHOR_ALLOW_FILE` or `LOCKIN_AUTHOR_ALLOW`. The file is reread when it changes. An empty list allows nobody. Keys are generated in the state directory (`relay.ed25519`, `db.key`) and are not committed. `LOCKIN_ATTEST=fake` returns a test report bound to the caller's nonce. A real AMD certificate chain is not checked yet, and any other report fails closed. Buddy grant checks live in `lockin-crypto`. The app buddy screen seals requests through the relay. An empty attestation is still a dev server, so key shares stay on the phone.

## Packaging identifiers

Lock-In installs on Android as `chrisalexanderpop.lockin.app` (production) or `dev.lockin.v2` (harness flavor for emulator tests). Device Owner work is developed and tested on an emulator or Waydroid before running on physical hardware.
