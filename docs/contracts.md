# Contracts

`proto/` is the only schema. Do not hand-write a second copy of a message in Dart, Kotlin, Rust, or TypeScript.

| Package | Holds |
|---|---|
| `lockin.common.v1` | Time windows, `Platform` (`ANDROID`, `LINUX`, `WEB`, `MACOS`, `IOS`), `DeviceScope`, typed `Value` and `Comparison` |
| `lockin.extension.v1` | `ExtensionManifest`, `SelectorSpec`/`SelectorRef`, `SignalSpec`/`SignalValue` |
| `lockin.policy.v1` | `Flow`, `Gate`, `ResponseLadder`, `Profile`, `Event`, `EvalContext`, `Verdict` |
| `lockin.commitment.v1` | Levels, `Protections` (`AndroidProtections`, `LinuxProtections`, `MacProtections`, `IosProtections`), `BarrierStack` unlock paths, `Grant`, `GrantRequest`/`GrantDecision`, provisioning |
| `lockin.network.v1` | `NetworkPolicy`, `UpstreamTunnel` (signed WireGuard), flow and bypass observations |
| `lockin.detect.v1` | Data-defined `Category`, models, `Detection`, learned `AppProfile`/`DomainProfile` |
| `lockin.night.v1` | `NightPlan` (ramp, passes, release) and `NightState` |
| `lockin.moment.v1` | `BlockMoment` and the weekly `Review` |
| `lockin.settings.v1` | Block screen, psychology, notifications, retention |
| `lockin.activity.v1` | Block, tamper, and grant records, usage, insights, `PerfReport`, hash-chained `LogEntry` |
| `lockin.buddy.v1` | Pairing, `Partnership`, `SharingPolicy`, `Agreement`, `AccountabilityPayload` |
| `lockin.browser.v1` | `BrowserCatalog` (data in `catalog/browsers.json`), `BrowserRegistration`, extension wire protocol |
| `lockin.builtin.v1` | Config for builtin extensions: apps, web, surfaces, settings guard, context, health, namida (legacy `AnimalConfig` is deprecated; use `ExternalCompanionConfig`) |
| `lockin.sync.v1` | `PolicyBundle` (24 fields incl. `device_overrides`), plus `account_state.proto` (`SyncedBuddyVault`, `SyncedRuntimeState`, `SyncedDayUsage`) stored encrypted on the relay |
| `lockin.ipc.v1` | `DaemonService` over Linux Unix domain socket (`InvokeEnforcer`, `InvokeDevice`, `WatchEvents`, `NativeHostStream`, Reverse-QR / sync / Source-Freeze Edit Lease RPCs) |
| `lockin.relay.v1` | `RelayService`, `DeviceService` (incl. Reverse-QR `CreateJoinRequest`/`ApproveJoinRequest`/`PollJoinRequest` & `MigrateSoloDevice`), `PairingService`, `SyncService` (incl. `PutStateBlob`/`GetStateBlob`/`WatchAccount`), `ShareService`, `EmergencyService`, `CatalogService`. Ciphertext only |
| `lockin.author.v1` | `DraftRule` and `ClassifySubject`, served by `lockin-author` on `127.0.0.1:8791` |

Cross-platform target definitions live in `catalog/services.json` (binding Android packages, Linux desktop IDs, Mac bundle IDs, iOS bundle IDs, and web hosts) and `catalog/browsers.json` (Android, Linux, macOS, and iOS browsers). iOS Chrome and Firefox cannot load the desktop extension.

How the pieces behave is in `enforcement.md`.

## External companion plugin contract

Private or third-party apps (for example external habit, prayer, nutrition, or dashboard companions) integrate out-of-repo without modifying Lock-In core code, catalogs, manifests, or Flow DSL grammar.

### 1. Manifest and config

Ship or import an `InstalledExtension` whose `ExtensionManifest` declares:

- `origin`: `EXTENSION_ORIGIN_THIRD_PARTY` (or `EXTENSION_ORIGIN_USER`)
- `extension_class`: `EXTENSION_CLASS_EXTERNAL_COMPANION`
- `config_type`: `"lockin.extension.v1.ExternalCompanionConfig"`
- `signals`: typed `SignalSpec` entries (`id`, `type`, `unit`, `keyed`, `max_age_ms`, `operators`). Only declared signals are accepted from the companion.

The encoded `ExternalCompanionConfig` supplies:

| Field | Purpose |
|---|---|
| `provider_uri` | Android `ContentProvider` URI to query and observe (e.g. `content://com.example.habits.signals/state`). |
| `provider_package` | Android package name expected to own `provider_uri`. Verified before querying. |
| `signing_cert_sha256` | Optional hex SHA-256 signing certificate fingerprints (colons allowed). When non-empty, the resolved package must match at least one cert. |
| `poll_interval_seconds` | Optional periodic refresh fallback (`0` = observer-driven only). |
| `desktop_signal_file` | Optional local feed identifier or path hint for desktop companion apps. |
| `exempt_from_screen_watch` | When `true`, exempts `provider_package` from Screen Watch scoring and unknown-browser heuristics. |

Any installed extension declaring `manifest.signals` automatically surfaces in the rule editor's signal picker and compiles to generic `signal("<extension_id>", "<signal_id>", ...)` gates in Flow DSL.

### 2. Android `ContentProvider` cursor schema and security

`ExternalCompanionWatch` discovers every enabled `InstalledExtension` with `config_type == "lockin.extension.v1.ExternalCompanionConfig"`, registers a `ContentObserver` on `provider_uri` dynamically (honoring `pauseIdleWatchers()` when no enabled rule references the extension), and verifies:

1. `PackageManager.resolveContentProvider(authority, 0)` resolves to `provider_package`.
2. If `signing_cert_sha256` is non-empty, at least one APK signing certificate SHA-256 fingerprint matches.

Each cursor row emits one `SignalValue` tagged with `manifest.id`:

| Column | Type | Notes |
|---|---|---|
| `signal_id` | `TEXT` (required) | Must match a `SignalSpec.id` declared in `manifest.signals`; undeclared rows are dropped. |
| `key` | `TEXT` (optional) | Empty unless `SignalSpec.keyed` is `true`. |
| `bool_value` / `int_value` / `double_value` / `string_value` | typed (or `value_type` + matching column) | Converted strictly according to `SignalSpec.type`. |
| `observed_at_unix_ms` | `INTEGER` (optional) | Defaults to query time. |
| `expires_at_unix_ms` | `INTEGER` (optional) | `0` means no explicit deadline (falls back to `SignalSpec.max_age_ms`, or holds until replaced). |

### 3. Expiry and cross-device sync

Signal lifetime is driven purely by `SignalValue.expires_at_unix_ms` and `SignalSpec.max_age_ms` — there are no extension-specific sunrise or reset rules in core. Live `SignalValue` entries sync end-to-end encrypted across linked devices via `SyncedRuntimeState.signals` (field 8) using per-`(extension_id, signal_id, key)` LWW on `observed_at_unix_ms`. Legacy `SyncedRuntimeState.prayer` (field 7) and `SyncedPrayerSnapshot` are deprecated wire-compatibility fields only.

### 4. Integrating out-of-repo apps

To connect a private or third-party app:

1. Expose the read-only `ContentProvider` (Android) or local feed file (desktop) using the schema above, protected with your own signature or custom permission if desired.
2. Package the `ExtensionManifest` + `ExternalCompanionConfig` JSON/protobuf as a third-party extension pack and install it via `EnforcerApi.installExtension(manifestBytes, configBytes)` (or the app's extension import flow).
3. Reference its signals in any rule via the generic signal condition UI or Flow DSL:
   ```text
   signal("com.example.habits", "daily_done", op: eq, value: false)
   ```

## Browser extension revamp

### Goal

The app authors and owns web policy. The extension is a required browser adapter that connects browser events and supported browser actions to the local enforcement owner. It must not become a second policy engine. Users configure blocks for sites and categories in Lock-In (for example YouTube, Instagram, gambling, or adult content); the same policy should apply across supported browsers and private tabs.

This is a target contract for the next extension generation, not a claim that every behavior is available in every browser today. Store review remains required: a bridge still requests browser privileges, observes navigation, and may modify pages. A smaller policy surface makes behavior easier to review but does not remove that requirement.

### Ownership and flow

1. The app edits a typed web policy and presents a preview of its effects. Policy is persisted in `PolicyBundle` and evaluated by `lockin-policy`, the sole decision maker.
2. The host sends the extension a revisioned policy projection plus explicit capability requirements. It contains only data the extension needs to enforce web policy: host/site selectors, category identifiers, safe-search provider settings, YouTube mode, and approved page-action descriptors.
3. The extension reports browser events and bounded page signals to the host, and applies host verdicts or approved actions. It may cache the last accepted policy revision for offline operation, but it cannot invent, broaden, or weaken policy.
4. The host reports connection, policy revision, private-window access, and capability health to the app. Missing extension, stale heartbeat, unsupported capability, or required private access not granted is an enforcement state, not a silent success.

The extension package contains transport, browser lifecycle adaptation, a small fixed set of enforcement primitives, and compatibility code. It must not contain user-editable rule logic, category taxonomies, provider policy, or bespoke per-site blocking decisions. No remote JavaScript or remotely downloaded executable rule code is permitted. Policy changes are data, revisioned and validated against the schema.

### App-authored controls

The app's Web Protection editor should support these controls as independent policy fields, all with clear preview and status:

- **Site and app blocks:** select a site or service such as YouTube or Instagram; choose whole-site blocking or a supported surface such as Shorts/Reels. Site selectors map to the existing web host selectors and flow/response model. App-level blocking remains an OS policy, so a browser page rule is not presented as blocking the native app.
- **Category controls:** enable categories such as adult content, gambling, or other configured categories, then choose the response (block, friction, or allow). The app/core owns category definitions, thresholds, and verdicts. Page-based classifications use the existing on-device detection path where possible; network and screen signals remain available for native apps and unsupported pages.
- **Search controls:** enable Force Safe Search and choose supported providers individually. Unsupported providers show as unavailable instead of implying coverage.
- **YouTube mode:** off, Moderate, or Strict. Mode is configured by the app and applied using the browser-supported mechanism. It is separate from blocking YouTube or a selected YouTube surface.
- **Page cleanup:** optional, policy-authored interventions can hide or remove narrowly described elements (for example a known gambling promotion area). They are advisory presentation actions, not a substitute for a block verdict. Each action is scoped to an origin, has a stable identifier and revision, and uses a constrained, validated descriptor. No arbitrary script, general CSS injection, or silently expanding selector is accepted from the policy service.
- **Private browsing:** a device policy can require extension enforcement in private windows. Show per-browser readiness and require explicit user or managed-browser authorization where the browser controls it. If permission is absent or cannot be verified, the browser is not considered protected; apply the configured browser fallback (block browser use or show a blocking gate) rather than silently allowing private use.

All controls are per device/profile and may participate in existing schedules and response flows. Defaults are off, except a user-selected required-extension/private-browsing commitment. The UI must distinguish “configured” from “currently enforced.”

### Page actions and privacy boundary

Start with deterministic, low-risk actions: URL/navigation decisions, request header changes for named modes, and hide/remove actions using reviewed origin-scoped selectors. Actions carry a policy revision, origin allowlist, expiry/refresh behavior, and a reason shown in app diagnostics. If a site's DOM changes and an action no longer matches, report unsupported/stale action state; do not widen it automatically.

For content classification, prefer sending bounded signals or local detections to the host, not page contents. Page text, images, form values, account data, and private browsing history must not be uploaded or persisted as telemetry. Private-window events are used only for live enforcement unless a separately specified policy and consent authorizes retention; default retention is none. Private and regular browsing state must not leak through extension storage or logs.

### Mandatory private browsing contract

“Mandatory” means Lock-In refuses to report a browser as protected until the extension is installed, connected, and authorized to run in private mode. It does not mean the extension can silently override browser privacy settings. Firefox requires the user to grant private-window access, including Firefox for Android; Chrome requires incognito access to be enabled for the extension. The extension/host should query the browser permission where supported and report the result. [Firefox for Android add-on guidance](https://support.mozilla.org/en-US/kb/find-and-install-add-ons-firefox-android), [Firefox private-window permissions](https://support.mozilla.org/en-US/kb/extensions-private-browsing), and [Chrome incognito access guidance](https://developer.chrome.com/docs/extensions/develop/concepts/declare-permissions) describe these user-controlled gates.

The browser catalog must declare private-mode detection and permission capabilities per browser/version. Acceptance tests cover regular and private navigation, permission revoked while open, browser restart, and unsupported browsers. Where a managed browser exposes an administrator policy that can grant the capability, Lock-In may use it; otherwise the app must use the configured fail-closed fallback. Do not claim full private-mode enforcement for a browser that cannot expose or grant the needed capability.

### Compatibility and review requirements

- Keep one cross-platform extension where APIs and review policy permit; isolate browser differences behind adapters, not policy branches.
- Use the existing `browser.v1` transport and add versioned capability/status fields through `proto/`. Preserve native messaging on desktop and the paired loopback WebSocket on Android.
- Keep the existing extension gate and heartbeat. Browser registration becomes protected only after hello, fresh heartbeat, current policy revision, and all required capabilities are confirmed.
- Store listing/review notes must explain requested host access, page observation, private-window behavior, data handling, and why each permission is necessary. Test Firefox Android, desktop Firefox, and supported Chromium browsers against the same policy fixtures.
- Do not ship a new app-bundled XPI until the reviewed artifact's ID, version, permissions, and capability set match the catalog and packaging checks.

### Delivery sequence

1. Define the protobuf policy projection, capability report, and private-mode status; add host/extension protocol tests.
2. Move existing Safe Search and YouTube settings behind the app-authored policy projection; remove extension defaults that activate without policy.
3. Add site/service and category policy authoring using existing flows and selectors; validate policy parity across host and extension checks.
4. Add constrained page actions behind explicit origin scopes and report unsupported/stale actions.
5. Add private-mode readiness and fail-closed browser gating, then verify browser/version support before enabling the commitment in production.
6. Submit the minimum-permission extension to store review, then package only the reviewed artifact.

### Acceptance criteria

- With no relevant controls enabled, the extension changes no search, video, or page presentation behavior.
- The app can create, edit, schedule, preview, and revoke site/category rules; supported browsers produce the same verdict for the same policy fixture.
- Turning a feature off removes its rules/actions on the next policy revision and survives extension restart without stale behavior.
- An unconnected, stale, outdated, or capability-incomplete extension is visible as unprotected and follows the configured fail-closed response.
- Required private browsing cannot be marked protected until private access is confirmed; private tab navigation and policy updates are covered by browser tests.
- Page actions are limited to declared origins and validated descriptors; unknown actions are rejected and reported.
- Logs contain policy/action IDs, revisions, capability, and outcome, but not page contents, query terms, or private URLs.

## Evolving the schema

- `just proto check` runs `buf lint` (STANDARD), `buf format`, and `buf breaking` (WIRE_JSON) against `main`.
- Never reuse or renumber a field. Remove with `reserved`.
- A breaking change gets a new package version (`lockin.policy.v2`). Both versions are served until every client has moved.
- Generated code is not committed. `just proto build` writes Dart, TypeScript, Java lite, and Kotlin. `just core build` writes the UniFFI Kotlin bindings and the Android `.so` files. `just core darwin` writes the UniFFI Swift bindings and the Apple `lockin-ffi` libraries.

## Seams

| Client | Talks to | Notes |
|---|---|---|
| `apps/lockin` | Enforcer (Pigeon), relay (gRPC) | Buddy pairing, grant approve/deny, policy edit, enforcement UI. |
| `apps/dashboard` | Relay (gRPC-web) | Dashboard and summaries. No enforcer socket on the web. Buddy **actions** stay in `lockin`. |
| Browser extension | Device native host | Events into the local owner. |

| Seam | Wire |
|---|---|
| Flutter to Kotlin enforcer (Android) | Pigeon `EnforcerApi` / `DeviceApi` (`app/packages/lockin_enforcer/pigeons/`). Payloads are encoded protobuf. |
| Flutter to `lockind` (Linux) | Tonic gRPC over UDS (`/run/lockin/lockind.sock`, `lockin.ipc.v1.DaemonService`) implementing `EnforcerApi` & `DeviceApi` with `SO_PEERCRED` peer checks. |
| Flutter to Mac daemon | Local socket client (`MacEnforcerApi` / `MacDeviceApi`) implementing the same contracts as Linux. |
| Flutter to iOS enforcer | Swift plugin Pigeon `EnforcerApi` / `DeviceApi` over UniFFI `lockin-ffi`. |
| Kotlin / Swift enforcer to Rust core | UniFFI `lockin_ffi`. `evaluate(PolicyBundle bytes, EvalContext bytes, Event bytes) -> Verdict bytes`. Apple hosts generate Swift bindings. |
| Clients to relay | gRPC (with `WatchAccount` server streaming), and gRPC-web for browsers and Flutter web. Default dev address `127.0.0.1:8790`. |
| Extension to device | `browser.v1` `ExtensionToHost`/`HostToExtension`. Linux native host `dev.lockin.v2.native_host` speaks 4-byte length-prefixed JSON to `lockind` (`NativeHostStream`). Android speaks binary protobuf on the loopback WebSocket from the pairing page `socket` param (`ws://127.0.0.1:<port>` only). |
