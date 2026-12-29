# Lock-In — Master Roadmap

Current status and remaining milestones across all Lock-In surfaces: Android, Linux desktop, macOS, iOS, Browser Extensions, and the blind E2EE relay server.

---

## 1. Status Matrix

| Subsystem | Milestone | Scope | Status | Verification |
|---|---|---|---|---|
| **Policy & Rules** | **RB1** | Local authoring, lossless AST, typed signals, response ladders (Warn/Reflect/Delay/Block/DO Suspend), local simulation | **COMPLETE** | `cargo test -p lockin-policy`, Flutter rule tests |
| **Policy & Rules** | **RB2** | Cross-adapter parity: screen facts cascade and host/browser revision cache invalidation | **COMPLETE** | `cargo test -p lockin-ffi --lib` |
| **Policy & Rules** | **RB3** | Durable FIFO outbox queue, live block enqueueing, Android/Flutter bridge, buddy relay drain, native night pass engine | **COMPLETE** | `cargo test -p lockin-ffi --lib`, Flutter buddy tests |
| **Policy & Rules** | **RB-STORE** | Hardware-backed pass storage: Android Keystore / StrongBox sealing with monotonic rollback detection | **COMPLETE** | `cargo test -p lockin-ffi`, Gradle tests |
| **Policy & Rules** | **RB-PASS** | General daytime passes: app- and site-specific temporary unlock leases feeding `EvalContext::grants` | **COMPLETE** | `cargo test -p lockin-policy -p lockin-ffi` |
| **Policy & Rules** | **RB-VISION** | Configurable on-device visual classification & distraction/habit detection (SigLIP 2 embeddings, prompt caching, perceptual hashing, PP-OCRv6 / MiniLM confirmation, per-app filters) | **COMPLETE** | `cargo test -p lockin-vision`, Flutter rule tests |
| **Policy & Rules** | **RB-ACTION** | Advanced response actions: package redirection and progressive display friction (grayscale / dimming) | **COMPLETE** | `cargo test -p lockin-policy`, `:lockin_enforcer:testDebugUnitTest` |
| **Policy & Rules** | **RB-LLM** | Optional prompt-to-rule drafting assistant (`lockin-author`) with local simulation previews | **COMPLETE** | `cargo test -p lockin-policy`, `cargo test -p lockin-relay` |
| **Networking / VPN** | **C01–C10** | Single-owner lifecycle, DoH bootstrap, WireGuard single-hop, server-first TCP connect, DNS correlation tokens, TCP/53 & EDNS, per-flow socket release | **COMPLETE** | `cargo test -p lockin-netcore`, Gradle VPN tests |
| **Networking / VPN** | **P3** | WireGuard resilience: async endpoint re-resolution on roaming, PMTU clamping, safe `wgquick` parser | **COMPLETE** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P4** | Route engine: generation pinning, per-app UID split tunneling, CIDR precedence, loopback preservation | **COMPLETE** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P5** | OpenVPN adapter: `.ovpn` parser, framing, anti-replay, TLS-Crypt-v2, AEAD data channel, VpnService wiring (live TLS handshake driver remaining) | **PARTIAL** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P6** | Provider catalog ingestion (Surfshark, Proton, IVPN, Mullvad), credential rotation, private latency probing | **COMPLETE** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P7** | Multi-hop chaining: cascaded encapsulation with make-before-break transitions | **COMPLETE** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P8** | Tor integration: Arti under Tokio, synthetic `.onion` DNS mapping (RFC 2544), UID stream isolation, fail-closed UDP/ICMP drop | **COMPLETE** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P9** | Dynamic IP rotation: generation-pinned server pool rotation with bounded flow draining | **COMPLETE** | `cargo test -p lockin-netcore` |
| **Networking / VPN** | **P10** | Android lockdown verification under `"Block connections without VPN"`, Doze standby testing, Quick Settings tile | **COMPLETE** | Gradle VPN test suite |
| **Extensions** | **EXT-WEB** | WXT Manifest V3 browser extension: policy projection, Safe Search, YouTube modes, native messaging & loopback WebSocket | **ACTIVE** | `just ext check` |
| **Extensions** | **EXT-NAMIDA** | YouTube audio-only companion: Shizuku config pin, DNS toggle, per-app host allow, download guard | **PARTIAL** | Accessibility/vision fallback remaining |
| **Sync / Relay** | **SYNC-1** | Multi-device pairing: QR code, reverse-QR join, and 6-digit dual confirmation pairing | **COMPLETE** | Flutter sync/relay tests |
| **Sync / Relay** | **SYNC-2** | E2EE sync layer: `PolicyBundle` CRDT merging, `SyncedBuddyVault`, `SyncedRuntimeState`, `SyncedDayUsage`, `WatchAccount` streaming | **COMPLETE** | `lockin-sync` & Flutter tests |
| **Sync / Relay** | **SYNC-SEC** | Device key hierarchy, key rotation, envelope signatures, replay counters, decommission flows | **COMPLETE** | `server/tests/sync_security_audit.rs` |
| **Sync / Relay** | **TEE-ATTEST** | Hardware AMD SEV-SNP certificate-chain attestation verification in relay clients | **OPEN** | Track 5 |
| **Linux Desktop** | **LINUX-1** | `lockind` root daemon, watchdog, Hyprland/Wayland window tracking, cgroupv2 freeze, scoped hardening | **COMPLETE** | `just linux check` |
| **Linux Desktop** | **LINUX-2** | `lockin-netlinux`: TUN + scoped nftables (DoH/DoT/DoQ + IPv6 leak guard) + `/proc/net` attribution | **COMPLETE** | `just linux check` |
| **Linux Desktop** | **LINUX-3** | Linux desktop Flutter UI, tray (`lockin-tray`), GTK4 layer-shell overlay, managed browser policy writer, Arch/deb/rpm packaging | **COMPLETE** | `just linux check`, release workflow |
| **macOS** | **MAC-1** | `lockind-macos` daemon, `lockin-netmacos` filtering backend, Flutter macOS client over local socket | **IN PROGRESS** | Track 4 |
| **iOS** | **IOS-1** | Family Controls / ManagedSettings shields, DeviceActivity counters, Safari Web Extension, `NEPacketTunnelProvider`, supervised MDM profile | **IN PROGRESS** | Needs Apple signing & entitlements |
| **Packaging** | **PROD-PKG** | Production package ID `chrisalexanderpop.lockin.app`, keystore signing pipeline, CI release builds (APK, Wear, Arch, deb, rpm) | **COMPLETE** | `.github/workflows/release.yml` |

---

## Track 1: Networking & VPN Engine

- **Delivered:** Single-owner TUN lifecycle, DoH bootstrap, WireGuard (BoringTun), Tor (Arti), commercial provider catalog parsing (Surfshark, Proton, IVPN, Mullvad), multi-hop chaining, automated IP rotation with generation-pinned flow draining, and Android lockdown certification tests.
- **Remaining:**
  1. **OpenVPN Live TLS Handshake Driver (P5):** Complete the live TLS handshake state machine so `OpenVpnRuntime` transitions to `Ready` end-to-end without requiring external `set_data_crypto()` injection.

---

## Track 2: Policy Engine, Enforcement & Visual Classification

- **Delivered:** Deterministic rule evaluation (`lockin-policy`), escalating ladders, hardware-backed sealed pass vault (StrongBox/Keystore), daytime general passes, package redirection, progressive display friction (grayscale/dimming), optional LLM rule drafting (`lockin-author`), and configurable on-device visual classification (`crates/lockin-vision`):
  - **SigLIP 2 Zero-Shot Categories:** Evaluates configurable distraction and habit categories (such as gambling interfaces, vertical short-form video, infinite-scroll social feeds, mobile gaming/gacha UIs, dating swipe cards, and impulse-shopping overlays) plus custom user-defined prompts and negative prompts. Model size (`light`/`standard`/`strong`) adapts to device RAM.
  - **Prompt Caching & Perceptual Hashing:** Pre-computes prompt embeddings and caches them locally so the text tower unloads after activation; perceptual hashing skips unchanged frames.
  - **Optional Text Confirmation (OCR + MiniLM):** Borderline frames within `ocr_margin` can run PP-OCRv6 and `all-MiniLM-L6-v2` confirmation locally on-device.
  - **Rule Builder Integration:** Per-category toggles, sensitivity thresholds, and per-app inclusion/exclusion filters.
- **Remaining:**
  1. **Namida Companion Fallback:** Add accessibility/vision fallback when Shizuku is unavailable.

---

## Track 3: Multi-Device Sync & Blind Relay

- **Delivered:** Dual-confirmation QR / reverse-QR / 6-digit pairing, Ed25519/X25519 device identities, `XChaCha20-Poly1305` encrypted state blobs, CRDT merging in `lockin-sync`, server streaming (`WatchAccount`), signature/counter verification, and security audit tests.
- **Remaining:**
  1. **AMD SEV-SNP Certificate-Chain Verification (`TEE-ATTEST`):** Verify real hardware attestation certificate chains in clients against `catalog/relay-measurements.toml`. Today `LOCKIN_ATTEST=fake` supports testing, while empty attestation keeps the relay marked development-only and prevents clients from sending key shares.

---

## Track 4: Desktop & Apple Platforms

### Linux Desktop (Complete Core)
- `crates/lockin-linux` (`lockind`, `lockind-watchdog`, `lockin-native-host`, `lockin-tray`, GTK4 layer-shell overlay, scoped systemd/sudoers/Polkit hardening, managed browser policies).
- `crates/lockin-netlinux` (TUN device, scoped nftables DoH/DoT/DoQ and IPv6 leak guards, `/proc/net` attribution).
- Shared Flutter desktop app (`app/apps/lockin`) communicating over `SO_PEERCRED`-verified Unix domain socket gRPC (`lockin.ipc.v1.DaemonService`).
- Packaging for Arch (`PKGBUILD`), Debian/Ubuntu (`.deb`), and Fedora (`.rpm`) built in CI.

### macOS (In Progress)
- `crates/lockin-macos` and `crates/lockin-netmacos` provide the daemon and packet-filter foundations; Flutter macOS client communicates over a local socket (`MacEnforcerApi` / `MacDeviceApi`).
- **Remaining:** Full desktop parity testing, distribution signing/notarization, and daemon lifecycle hardening.

### iOS (In Progress)
- Screen Time / Family Controls shields, DeviceActivity usage counters, Safari Web Extension, `NEPacketTunnelProvider` packet tunnel over `lockin-netcore`, and supervised MDM profile templates are in place.
- **Remaining:** Apple Developer signing, Family Controls / Network Extension entitlements, and physical-device verification.

---

## Track 5: Browser Extensions & Store Distribution

- **Delivered:** Cross-browser WXT (Manifest V3) extension applying app-authored policy projections, Safe Search enforcement, YouTube modes, constrained origin-scoped page actions, and private-browsing readiness checks.
- **Remaining:**
  1. Complete store review submissions (Firefox AMO / Android and Chromium stores) with minimum-permission justifications.
  2. Bundle only store-reviewed artifacts matching `catalog/browsers.json` capability checks.
