# Lock-In

**Local-first digital boundary and commitment enforcement across Android, Linux, macOS, iOS, and the browser.**

Lock-In helps you keep personal commitments without handing your data to a cloud service. It enforces app, website, network, and visual-distraction boundaries directly on your device—with zero ads, zero trackers, optional end-to-end encrypted multi-device sync, and reversible commitment levels with guaranteed exits.

---

## Why Lock-In?

- **On-Device Enforcement**: Rules, schedules, usage quotas, DNS filtering, and visual checks all execute locally inside a single deterministic Rust policy engine (`lockin-policy`). Losing internet never breaks enforcement.
- **Zero Ads, Zero Trackers**: No behavioral analytics, no telemetry SDKs, and no advertising identifiers. Screen frames, browsing history, and DNS queries stay on your device.
- **Optional Blind E2EE Relay**: When you pair devices or add an accountability partner, state syncs as end-to-end encrypted `XChaCha20-Poly1305` ciphertext. The relay verifies signatures and monotonic counters without reading plaintext.
- **Reversible Commitments with Clear Exits**: Every block explains what was blocked, which rule triggered it, and when it ends. Commitment levels are user-configured with explicit unlock routes (passphrase, typed text, QR/NFC key, cooldown waits, or buddy approval) and guaranteed exits.
- **Tamper-Resistant Where Platforms Allow**: Hardware-backed pass sealing (Android StrongBox / Keystore), Device Owner lockdown, scoped Linux daemon protections, and fail-closed browser extension checks protect active commitments without interfering with unrelated system tools.

---

## Platform Support & Status

| Surface | Status | Implementation |
|---|---|---|
| **Android** | Active | Flutter app + Device Owner enforcer, Accessibility / Screen Watch, `VpnService`, StrongBox pass vault, Wear OS companion |
| **Linux Desktop** | Active | `lockind` root daemon, `lockin-netlinux` (TUN + nftables + `/proc/net`), Hyprland / Wayland window hooks, GTK4 layer-shell overlay, tray, Flutter desktop UI |
| **Browser Extensions** | Active | WXT (Manifest V3) extension for Chromium & Firefox-family browsers with native messaging (desktop) and loopback WebSocket (Android) |
| **macOS** | In development | `lockind-macos` daemon, `lockin-netmacos`, Flutter macOS app (local socket IPC) |
| **iOS** | In development | Screen Time / Family Controls, `NEPacketTunnelProvider`, Safari Web Extension (device enforcement awaits Apple signing & entitlements) |
| **Web Dashboard** | Optional companion | Read-oriented Flutter web client speaking gRPC-web to the relay |

---

## Architecture

```
                         ┌────────────────────────────────────────┐
                         │           Flutter Client UI            │
                         │   Android · Linux · macOS · iOS · Web  │
                         └───────────────────┬────────────────────┘
                                             │ Pigeon/UniFFI · UDS gRPC
                         ┌───────────────────┴────────────────────┐
                         │       Platform Enforcer & Daemon       │
                         │  Android DO · lockind · macOS · iOS    │
                         └───────────────────┬────────────────────┘
                                             │
        ┌────────────────────────────────────┼───────────────────────────────────┐
        │                                    │                                   │
┌───────▼─────────────┐          ┌───────────▼──────────┐          ┌─────────────▼─────────┐
│   lockin-netcore    │          │    lockin-policy     │          │     lockin-vision     │
│  Multi-Protocol VPN │          │ Deterministic Engine │          │   On-Device Visual    │
│ WireGuard, Tor/Arti │          │   Response Ladders   │          │  Classification & OCR │
│ DNS/SNI/QUIC Filter │          │  Schedules & Grants  │          │ SigLIP 2 + pHash/Text │
└───────┬─────────────┘          └───────────┬──────────┘          └─────────────┬─────────┘
        │                                    │                                   │
        └────────────────────────────────────┼───────────────────────────────────┘
                                             │
                         ┌───────────────────▼────────────────────┐
                         │  lockin-crypto · lockin-sync · server  │
                         │  E2EE Multi-Device Sync & Blind Relay  │
                         │  Ed25519 / X25519 Pairing & CRDTs      │
                         └────────────────────────────────────────┘
```

### Core Subsystems

- **Deterministic Policy Engine (`crates/lockin-policy`)**: Pure, IO-free evaluation (`evaluate(PolicyBundle, EvalContext, Event) -> Verdict`) with multi-gate rule trees (`all`, `any`, `negate`, schedules, quotas, cooldowns, typed signals, profiles), escalating response ladders (`Warn`, `Reflect`, `Delay`, `Redirect`, `DisplayFilter`, `Block`), and time-boxed grants.
- **Networking & VPN Engine (`crates/lockin-netcore`, `crates/lockin-netlinux`, `crates/lockin-netmacos`)**: DNS/SNI/QUIC Initial filtering, per-app attribution, WireGuard upstream encapsulation (BoringTun), Tor integration (Arti), dynamic IP rotation with generation pinning, and multi-hop chaining. Commercial provider catalog parsers cover Surfshark, Proton, IVPN, and Mullvad. *Maturity note:* the OpenVPN data path is implemented, while the live OpenVPN TLS handshake driver is still in progress.
- **On-Device Visual Classification (`crates/lockin-vision`)**: Configurable, zero-upload visual classification for distraction and habit detection—such as short-form video feeds, infinite-scroll social feeds, gambling interfaces, mobile gaming/gacha UIs, dating swipe interfaces, impulse shopping overlays, and custom user-defined prompt/example categories. Uses ONNX Runtime, SigLIP 2 embeddings (`light`/`standard`/`strong` selected by device RAM with pre-computed prompt caching), perceptual hashing to skip unchanged frames, and optional PP-OCRv6 / MiniLM text confirmation on borderline frames. Zero pixels leave the device.
- **Hardware-Backed Pass Vault (`crates/lockin-ffi`, `app/packages/lockin_enforcer`)**: Seals temporary pass state using Android Keystore / StrongBox keys with monotonic sequence checks to detect state rollback or replay (`rollback_detected`).
- **E2EE Sync & Blind Relay (`crates/lockin-crypto`, `crates/lockin-sync`, `server/`)**: Dual-confirmation QR and 6-digit pairing, Ed25519/X25519 device identity keys, and conflict-free policy reconciliation (`PolicyBundle`, buddy vault, runtime state, and usage rollups). *Maturity note:* the relay verifies envelope signatures, counters, and issues author tickets; full AMD SEV-SNP certificate-chain attestation verification is not yet wired, so clients treat empty attestation as development-only and keep key shares on-device.
- **Rule Authoring Assistant (`server/src/author.rs`, `server/src/bin/lockin-author.rs`)**: Optional, allow-listed natural-language-to-rule drafting that compiles prompts into validated protobuf `Flow` and `NightPlan` definitions and previews them locally before saving. Works offline with the built-in `fake` provider during development.
- **Browser Extensions (`extensions/`)**: Minimal Manifest V3 bridge enforcing the app-authored policy projection, Safe Search, YouTube modes, origin-scoped page cleanup, and mandatory private-browsing readiness checks without becoming a second policy engine.

---

## Repository Structure

```text
lock-in/
├── app/
│   ├── apps/
│   │   ├── lockin/          # Shared Flutter client (Android, Linux, macOS, iOS)
│   │   ├── dashboard/       # Optional read-oriented Flutter web dashboard
│   │   └── gallery/         # Widgetbook UI preview & Alchemist golden tests
│   └── packages/
│       ├── lockin_ui/       # Design system, tokens, and shared widgets
│       ├── lockin_proto/    # Generated Dart protobuf & gRPC clients
│       ├── lockin_enforcer/ # Platform plugin (Pigeon/UniFFI Android & iOS, UDS gRPC Linux)
│       └── lockin_wear/     # Wear OS companion package
├── crates/
│   ├── lockin-proto/        # Generated Rust protobuf & gRPC bindings
│   ├── lockin-policy/       # Pure deterministic rule engine & simulation
│   ├── lockin-runtime/      # Device identity, Lamport stamping, service seeds, rollups
│   ├── lockin-sync/         # Shared E2EE multi-device sync & CRDT merge logic
│   ├── lockin-netcore/      # Cross-platform VPN, DNS/SNI/QUIC filter, WireGuard, Tor, OpenVPN
│   ├── lockin-netlinux/     # Linux TUN, nftables rules, /proc/net attribution
│   ├── lockin-linux/        # Linux root daemon (lockind), watchdog, tray, GTK4 overlay
│   ├── lockin-netmacos/     # macOS packet filtering backend (in development)
│   ├── lockin-macos/        # macOS daemon backend (in development)
│   ├── lockin-vision/       # On-device visual classification, pHash, OCR/MiniLM
│   ├── lockin-crypto/       # XChaCha20-Poly1305, Ed25519/X25519, AEAD, tickets
│   ├── lockin-ffi/          # UniFFI bridge (Kotlin/Swift) & sealed pass vault
│   ├── lockin-phone-ui/     # Device Settings skin definitions & tree matching
│   ├── lockin-harness/      # Regression & invariant test runner
│   ├── lockin-test-buddy/   # Local test buddy helper
│   └── uniffi-bindgen/      # UniFFI binding generator binary
├── extensions/              # WXT (Manifest V3) browser extensions (TypeScript)
├── catalog/                 # Browser, service, model, and extension catalogs
├── server/                  # lockin-relay (blind E2EE relay) & lockin-author
├── proto/                   # Canonical Protocol Buffer schemas (Buf)
├── harness/                 # Emulator scenarios, replay fixtures, regression vectors
├── scripts/                 # Repository checks, provisioning, and release helpers
├── docs/                    # Architecture, contracts, enforcement, and guardrails
├── SETUP.md                 # Developer toolchain, environment, and signing setup
├── DEPLOYMENT.md            # Production Android packaging & relay deployment guide
└── ROADMAP.md               # Subsystem status and remaining milestones
```

---

## Quickstart

Toolchains are managed via [`mise`](https://mise.jdx.dev/) and `rust-toolchain.toml` (Rust `1.99`, Flutter `3.47.7`, Android NDK `28.2.13676358`, Buf `1.50.0`). See [`SETUP.md`](SETUP.md) for full installation details.

```bash
# Run the full verification gate (layout, proto, Rust, Flutter, Linux, ext, harness)
just check

# Build the production Android APK
just app build

# Build and start the local blind E2EE relay server (127.0.0.1:8790)
just api build start
```

Run `just --list` to see all available commands.

---

## Documentation

- [Setup & Environment Guide (`SETUP.md`)](SETUP.md) — Toolchains, environment variables, and Android signing keys.
- [Deployment Guide (`DEPLOYMENT.md`)](DEPLOYMENT.md) — AAB/APK release builds and self-hosted relay deployment.
- [Architecture (`docs/architecture.md`)](docs/architecture.md) — Repository layout, runtime topology, and relay design.
- [Enforcement (`docs/enforcement.md`)](docs/enforcement.md) — Policy evaluation, networking, detection, offline behavior, and test harness.
- [Contracts (`docs/contracts.md`)](docs/contracts.md) — Protobuf schemas, IPC seams, and browser extension contract.
- [Guardrails (`docs/guardrails.md`)](docs/guardrails.md) — Engineering and user-trust invariants.
- [Roadmap (`ROADMAP.md`)](ROADMAP.md) — Delivered milestones and remaining work.

---

## Privacy, Security & Contributing

- [Privacy Policy (`PRIVACY.md`)](PRIVACY.md) — What stays on your device vs. what leaves.
- [Security Policy (`SECURITY.md`)](SECURITY.md) — Coordinated vulnerability disclosure (`security@poplabs.dev`).
- [Contributing (`CONTRIBUTING.md`)](CONTRIBUTING.md) & [CLA (`CLA.md`)](CLA.md) — DCO sign-off and contribution terms.
- [Terms (`TERMS.md`)](TERMS.md) & [Third-Party Notices (`NOTICE`)](NOTICE).

---

## License

Lock-In is dual-licensed:

- **Open Source (`AGPL-3.0-only`)**: The source code in this repository is licensed under the **GNU Affero General Public License v3.0** (`AGPL-3.0-only`). See [`LICENSE`](LICENSE) for the full verbatim license text and [`NOTICE`](NOTICE) for third-party attributions.
- **Commercial Licensing**: Organizations or commercial partners requiring non-copyleft embedding, custom deployments, or managed relay services can request a commercial license at `chris@poplabs.dev`.
