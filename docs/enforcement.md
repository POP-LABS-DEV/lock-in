# Enforcement

How Lock-In sees, decides, and blocks. Messages are in `proto/`; this file says how they fit.

## The model

Extensions provide the vocabulary. A manifest (`extension.v1.ExtensionManifest`) declares:

- **Selectors**: kinds of things that can be blocked, each with a match style (`exact`, `domain_suffix`, `prefix`). Phone skins, user packs, and detected categories declare their kinds on an extension. Apps, hosts, quick-settings tiles, and the uncovered settings fallback are core selectors. They keep a selector id and are not installed extensions.
- **Signals**: typed facts (`kcal_delta`, `inside_place`, `speed_kmh`).
- **Actuators**: what the extension may do to the device.

### Driving (`lock-in.extension.driving`)

Publishes GPS speed and hold-time facts. Settings live on `PolicyBundle.driving`.

- **Trip:** speed hysteresis (default ≥ 25 km/h on, ≤ 5 km/h for a few minutes off) plus a manual override in Settings → Driving. No Bluetooth.
- **Signals:** `speed_kmh`, `gps_ok`, `trip_active`, `limit_kmh`, `limit_known`, `over_cap_for_s`, `over_limit_by_kmh`, `over_limit_for_s`. Stubbed (always 0/false): `distracted_for_s`, `phone_interaction_while_moving`.
- **Limits:** offline pack `driving-limits/<pack_id>.idx` (edge lines `lat1,lon1,lat2,lon2,limit_kmh`). Optional live lookup through author RPC `LookupSpeedLimit` (TomTom when `LOCKIN_SPEED_LIMIT_API_KEY` is set). Missing GPS, unknown limit, or relay failure **fails open**.
- **Warn:** when over-hold reaches `warn_hold_s`, the enforcer plays a short tone, vibrates, and posts a driving warning (rate-limited by `cool_s`). Soft block still uses the normal ladder on reconsider.
- **Stubs:** distracted driving, Play Services fused location / activity recognition, passenger grant hardening (passenger_mode only clears over-timers today).

A **Flow** (`policy.v1.Flow`) selects selectors, is gated by a `Gate` tree (`all`, `any`, `negate`, schedule, quota, signal, cooldown, profile), and responds with a `ResponseLadder`. The ladder picks the last step whose `from_attempt` and gate pass, so a flow can warn on the first open, hold for 30 seconds on the second, and block from the third.

The core is `lockin-policy`: `evaluate(PolicyBundle, EvalContext, Event) -> Verdict`. It reads no clock and does no IO. Platform code counts usage, keeps signals current, and pushes events. The strictest flow wins and ties go to the lowest flow id, so flow order never changes the outcome.

**Commitment** (`commitment.v1`) is the device lock. A level turns on protections and names a `BarrierStack`. `routes` is an OR of routes, and each route is an AND. `paths` remains the AND when `routes` is empty. Setup is a short list of ways, and the level wait starts after the way that passed. Turning off several ways asks which one, then checks only that one. Unlocking produces a **Grant**: a time-boxed lease scoped to the device, a flow, a profile, a protection change, a source edit, a night pass, or an upstream change. Raising a level is instant. Lowering waits `lower_delay_minutes` and then passes the stack. A wait on a route starts only after the earlier steps on that route have passed, and it is not added to `lower_delay_minutes`.

## Network

Android runs one `VpnService`. Lock-In takes that slot and carries the user's own VPN inside it.

```
apps -> Lock-In TUN -> netcore (Rust: DNS, SNI, QUIC Initial, uid) -> upstream WireGuard (boringtun) -> internet
                                  \-> drop + event
```

- **Slot lock.** As Device Owner, Lock-In is the always-on VPN in lockdown mode (`setAlwaysOnVpnPackage(..., lockdownEnabled = true)`) with `DISALLOW_CONFIG_VPN`. No traffic leaves outside it. `NetworkProtections.require_vpn` turns this on.
- **Upstreams.** The user imports a WireGuard config (`network.v1.UpstreamTunnel`), such as one from Surfshark's manual WireGuard setup. On import the device key signs the config hash (`TunnelSignature`). An unsigned or altered config is never used. With `guard_upstreams`, adding, editing, or removing a config needs an `UpstreamChangeGrant`. Switching among upstreams already on the device, including no upstream, does not. Filtering stays on with no upstream.
- **DNS.** Apps query Lock-In at `10.7.0.1`. Blocked names are answered there. Allowed queries are DNS-over-HTTPS through the tunnel to the `ResolverPolicy` forwarder, or to the upstream `DNS =` address when that list is empty. Plaintext UDP/53 is not sealed into the upstream. With `strip_ech` it removes the `ech` parameter from HTTPS and SVCB answers, so browsers cannot turn on Encrypted Client Hello and SNI stays readable.
- **Bypass without lists.** Netcore remembers which addresses it resolved. A TLS or QUIC flow to an address it never resolved is a bypass (DoH, DoT, hardcoded IPs, Tor). `UnresolvedAction.INSPECT` reads SNI and treats it like a resolved name, and blocks when there is none. No resolver list exists anywhere.
- **QUIC.** SNI is read from the Initial packet, which is decryptable with the version's public salt. `QUIC_HANDLING_DROP` forces TCP instead.
- **Attribution.** Each connection maps to an app through `ConnectivityManager.getConnectionOwnerUid`, so network hits are per-app `SelectorHit`s.
- **DNS-only fallback.** Device Owner forces Private DNS to a Lock-In resolver (`setGlobalPrivateDnsModeSpecifiedHost`, `DISALLOW_CONFIG_PRIVATE_DNS`). This loses SNI and per-app attribution, so it shows as degraded in `NetworkHealth` and to the buddy.
- **Userspace Tailscale (`TailSocks`).** `io.github.bropines.tailscaled` runs in userspace without claiming the Android VPN slot. Startup places that package on `NetworkPolicy.exceptions` so its UDP is forwarded while other apps stay inside the tunnel. An upstream WireGuard profile still runs inside Lock-In. The harness scenario `tailscale-exception` excepts the harness uid, because the VPN process cannot see that package.
- **Linux.** `crates/lockin-netlinux` runs the same `lockin-netcore` engine over a Linux TUN device + marked upstream sockets (with Arti `set_socket_protect`), `/proc/net/*` + `/proc/<pid>` attribution, local DNS sink (`:48753`), and scoped nftables tables (`inet lockin_doh_block`, `inet lockin_dns_redirect`, `inet lockin_browsers`) blocking DoH/DoT/DoQ + IPv6 leaks without ever emitting `policy drop` or `flush ruleset`. Lifecycle protection (`crates/lockin-linux/src/hardening/`) uses scoped systemd drop-ins (`RefuseManualStop=yes`), sudoers deny rules, Polkit rules, `chattr +i` policy/source freezes with barrier-gated Source-Freeze Edit Leases, and `lockind-watchdog` — strictly limited to Lock-In units/paths (Guardrail 2). Window tracking uses Hyprland IPC (`.socket2.sock` + Lua close serialized against screen capture) with `niri`/`lswt` Wayland fallback, GTK4 layer-shell `lockin-overlay`, and cgroupv2 freeze with mandatory `lockin-native-host` evacuation.
- **macOS.** A local daemon is the enforcement owner, parallel to `lockind`. `MacProtections` covers daemon lifecycle, source/policy freeze equivalents (`uchg` / scoped paths), lock datetime, unregistered browsers, managed browser policies, and DoH/DoT blocks. The Flutter macOS app talks to that daemon over a local socket.
- **iPhone.** Stock iOS has no overlay, no accessibility tree of other apps, and no silent screenshots. App blocking is Family Controls + ManagedSettings shields + DeviceActivity. The user picks apps with FamilyActivityPicker; catalog `ios_bundle_ids` only label a token after that pick. Shields follow `activeBlocks`, and the shield subtitle is the rule text. DeviceActivity threshold events write usage counters into the App Group. Web blocking is the Safari Web Extension applying the `lockin-policy` projection, with a content-blocker JSON fallback that the app reloads through `SFContentBlockerManager`. The Safari extension writes the heartbeat the app reads. iOS Chrome and Firefox cannot load that extension and stay unsupported. Network filtering is an `NEPacketTunnelProvider` that feeds IPv4 and IPv6 packets into `lockin-netcore` with the device public key and the live policy bundle from the App Group. Direct, DNS-over-HTTPS, and WireGuard/OpenVPN UDP leave through the tunnel process. Always-on VPN, prevent-app-removal, account restrictions, and Safari private-browsing limits need a supervised profile (`app/apps/lockin/ios/mdm/`); Apple Configurator can supervise a personal phone without ABM. Native-app category ML is unavailable on stock iOS. NFC keyfob unlock and Tor stay unavailable. Android Device Owner APIs return unsupported. Recovery notes sit next to the profile. Device enforcement still needs Apple signing and entitlements.

## Detection

Categories are data (`detect.v1.Category`): a name, prompts, negative prompts, labelled examples stored as embeddings, a threshold, and an optional confirming model. A new category needs no code and no retraining.

- **Screen.** Read in tiers. App switches and trees are event-driven. A playing video is sampled about every 5 seconds. See "Seeing the screen" below.
- **Cascade, on-device only:**
  1. A perceptual hash skips unchanged frames.
  2. An image embedder (SigLIP 2 via ONNX Runtime, sized `light`/`standard`/`strong` by device RAM) scores the frame against every category's prompts and examples.
  3. OCR runs only when the best score is within `ocr_margin` of a threshold. The text goes through a text embedder against the same categories.
  4. The adult screen check runs a two-stage stack: `Marqo-384` on every frame (with optional YOLOv8n figure crops), escalating to `Freepik EVA-02 448` only when Marqo reaches 35%. Ordinary blocks require Freepik `high` (see "Calibrate Adult Screen Check locally" below).
- **Detections become selectors.** The core turns each detection at or above its category threshold into a `lockin.builtin.detect` / `category` selector, so flows block "gambling" without knowing which app showed it.
- **Apps.** `AppProfile` is learned: web-link handling, embedded web engine, distinct domains, resolver bypasses, secure windows, OS roles, and the categories seen while it was in front. `browser_like` comes from those traits. There is no package list.
- **Unclassified apps** get extra sampling (`sample_unclassified_apps`) and fall under whatever flow selects the unclassified state until classification settles.
- **Domains.** Blocklists are subscribed data (`builtin.v1.BlocklistSubscription`). A host with no list gets a `DomainProfile` from what the screen showed while its SNI was active.
- **Browser pages.** A fresh connected extension handles page and site-list verdicts first. Android still raises the native cover on Block as backup when the extension skips or fails to redirect. If its extension is missing or stale, that cover is the only path. Screen-watch for a catalog browser requests a JPEG viewport from the extension (`ViewportCaptureRequest` / `tabs.captureVisibleTab`) and feeds it into the same on-device cascade. When the extension cannot capture, Android takes a native screenshot as backup: a usable frame is scored; a frame that is over 90% black fails closed with a Screen cover (`browser_black_frame`). Non-browser apps still use native screenshots only. Browser page checks add matches from locally synced site-list indexes; a missing index for an active blocking list fails closed. Page URLs and pixels are not added to usage history. Viewport frames stay on the loopback socket for enforcement only. `browser.v1.PageMedia` remains unused on Android.

Each blocklist is its own phone extension, installed from the extensions list. The body is written to a temp file, turned into `site-lists/<slug>.idx` beside the policy bundle, and deleted. That index is not in the APK and the host bytes are not in the bundle or in `WebConfig`. The file is a sorted list of unique lowercase hosts. A lookup maps it, walks parent suffixes, and binary-searches each one. Those hosts are not copied into the rule name set. One background thread downloads a list when that extension is installed, when the process starts, and when the VPN session opens. It is not a foreground service. A failed download keeps the last good index and writes `site-lists/<slug>.err`. A list that has never indexed does not block. FMHY is one extension. Installing it downloads the video page and indexes every heading that has hosts, plus one union file. A rule stores `lock-in.extension.list.<slug>` / `list` / `<slug>`. The FMHY download's id is `lock-in.extension.list.media` and its key is `media`. The same index sinks DNS and drops SNI and QUIC. An in-app WebView is checked when web views are on. A browser address bar is checked when that browser's walk companion is installed and its URL walk switch is on. Linux, unrecognized, and unsupported companions store that switch and have no phone address bar. Removing a list extension deletes its index. A rule that still names it matches nothing. Paid lists are a later subscription and are not installed.

User packs persist in `installed-extensions.pb` beside the policy bundle. Startup reseeds the builtins, then puts that file back. A pack's config is `ExtensionPack`. List bodies and FMHY data are not in the bundle.

## Seeing the screen

App switches and trees arrive as accessibility events, and the cheapest tier that answers wins. A playing video does not emit those events, so while one is in front Lock-In takes a screenshot about every 5 seconds until playback stops or that app leaves. Nothing else is sampled on a timer. The timer is not the whole phone.

| Tier | Trigger | What it reads | Cost |
|---|---|---|---|
| 0. App switch | `TYPE_WINDOW_STATE_CHANGED` | Package and activity class. Every app sends this, including apps with no accessibility tree | Under 1 ms to a verdict. The overlay shows on the next frame |
| 1. Tree | `TYPE_WINDOW_CONTENT_CHANGED`, `TYPE_VIEW_SCROLLED`, text changes | Only the changed subtree: text, view ids, WebView URLs | A few ms. No pixels |
| 2. Pixels | Same events, once the screen settles, only when tier 1 is blind or a category wants pixels | `takeScreenshot()` into the detection cascade | Tens of ms for the capture, tens to hundreds more on CPU |

- **Tier 0 covers most blocks.** Blocking an app never needs a screenshot. The verdict is ready before the app draws its first frame, and the overlay is inflated ahead of time, so it only has to be made visible.
- **Tier 1 handles in-app surfaces and web.** The Reels tab, the Shorts shelf, keywords, and the URL inside a WebView all come from the tree. The event names its source node, so Lock-In reads that subtree instead of walking the whole window. Keyword `scanScope=browsers_only` matches exact Android app ids from `catalog/browsers.json`.
- **Tier 2 runs only when needed.** It's for apps that draw their own pixels: games, canvas apps, Flutter apps without semantics, video, and your own app with no accessibility. It waits `settle_ms` after the last change so it reads a settled frame, not one mid-animation. While you keep scrolling it samples at most every `scroll_sample_ms`. A playing video is a `VideoView` or `PlayerView` in the foreground tree, or a playing MediaSession for that package together with a `SurfaceView` or `TextureView`. While that stays in front, Lock-In samples at `min_interval_ms`, or about every 5 seconds when that field is 0. The perceptual hash drops frames that didn't change. A safe score does not cancel the next shot. A late frame does not either, while the video is still playing. A tier 0 or 1 block does, and so does a category block. A black frame is scored like any other picture, and perceptual hashing drops unchanged subsequent frames. A transient launch splash is retried up to 2 times, then goes idle.
- **Screen-watch blocks latch.** Once pixels produce a Screen cover for package P, that cover stays until P leaves the foreground (Home, another app, Ask). Window-eval Allow passes must not wipe it, and the next settle sample must not hide it for a clean shot. Continue treats a latched Screen cover as still blocked, so it cannot clear content that Tier0 package recheck would Allow. Leaving P clears the latch so a later open can be scored again.
- **Capture processing off the UI thread.** `takeScreenshot()` returns a `HardwareBuffer`, which is copied and processed into RGBA bytes on a dedicated background worker thread without blocking the Android main thread. Ordinary scoring never retains screenshots to storage; diagnostic frame capture (`eval-shots`) is strictly bounded and only enabled when configured. The OS rate-limits screenshots, so the real floor is measured on target hardware rather than assumed.
- **Nothing on the event thread.** The accessibility callback only enqueues work. Tree reads, captures, and inference run on worker threads, so the accessibility service never stalls the UI.
- **No screen-recording prompt.** Continuous capture through MediaProjection asks for consent every session and shows a status chip, so it isn't the default.

### Calibrate Adult Screen Check locally

Start with the standard **Marqo NSFW** cutoff (50%) and **Freepik High** cutoff (50%). Freepik `medium` is suggestive content and does not hide a frame. Compare the same set of ordinary screens, false positives, and known misses. Change one cutoff at a time; the omitted one stays at its standard default. Use representative screenshots kept locally. Usage replay has no pixels and cannot estimate this change.

Run the host probe from the repo root, pointing it at an existing catalog and verified weights. This example uses the packaged Linux paths:

```sh
cargo run --offline --release -p lockin-vision --bin figure-probe -- \
  /usr/lib/lockin/models.toml /var/lib/lockin/vision/weights \
  --calibrate --marqo 0.55 -- "/path/to/ordinary.png" "/path/to/known-miss.jpg"
```

`--marqo` and `--freepik` accept decimals from `0` to `1`. For each PNG or JPEG, the probe runs the production adult crop selection twice and reports the result, reason, Marqo probability, and Freepik probabilities. `selected` is `full-frame` or the dimensions of the deciding figure box; a box covering most of the picture may be scored as the full frame. `below-escalation` means Marqo was below the fixed 35% floor and Freepik did not run on the selected view. The fixed strong-explicit and drawn-content branches still apply. Android waits for a second matching frame unless Marqo is at least 90% and Freepik High is at least 85%.

The probe tests the detector on the supplied pixels, not live capture, rule targeting, or enforcement. It does not record screenshots, upload pixels, download weights, or save policy changes.

**Settings → Extensions → Adult Screen Check → Model Weights** lets you choose Freepik EVA‑02 448 **FP16** (the smaller download and [catalog](../catalog/models.toml) default) or **FP32**. This changes only the Freepik confirmation model's weight file; Marqo-384 stays FP32 and YOLOv8n stays the same. Older settings saved as `int8` still load and display as Freepik FP16 because they use the same file.

To compare screenshots with a different set of already-installed weights, pass `--variant fp16` or `--variant fp32`; it applies to both sides of the comparison. `just harness models` can populate a dev cache at `.vision-models` as a separate step. Android packages the catalog and downloads weights into device-protected `files/screen/weights`. The stock Adult Screen Check download also fetches optional SigLIP 2 category weights (`clip_vision`, `clip_text`, `clip/tokenizer.json`); a miss leaves category matching off without blocking Adult Screen Check. OCR and MiniLM entries in the catalog are not installed by it.

## New installs

With **Hold new installs** on, a new package stays on the hidden `hold-installs` flow. It is not uninstalled. Lock-In, the home app, the wallet, emergency, and the always-open list are left alone. That list is in Settings. Banks and anything you add can come off. Adding one while protection is on waits. Phone and messages stay open only when a sensor fails closed, and a rule can still name them. Site blocks still apply inside an app that stays open.

The phone asks `lockin-author` (`ClassifySubject` on `127.0.0.1:8791`) to search and label it. The closed categories are `browser`, `gambling`, `social`, `dating`, `nsfw`, `games`, `entertainment`, `shopping`, `news`, `food`, `productivity`, `communication`, `finance`, `education`, `health`, `creativity`, `travel`, `tools`, and `other`. The blind relay does not see the package id. A failed lookup leaves the app on the hold. Nothing times out into `other`.

The label stores the categories and drops that package from the hold. `freeze_installs` stays on. A later rule that selects the category can still block it. The classifier's `block` flag is ignored. There is no outright lock. A leftover `classify-block` selector is dropped on the next label.

A protection pass for that one package (`AppRelease`, same barrier as turning protection off, including a route wait) releases it and stores the category you pick. The level stays where it is. A level-edit grant still only turns the hold switch off.

## In-app browsers

Lock-In reads the URL out of in-app WebViews through the accessibility tree (`WebConfig.read_webview_urls`) and backs it with the network, so a link opened inside a messaging or email app hits the same host flow as a browser:

1. **Tree.** The WebView's URL becomes a `lockin.builtin.web` host selector on the hit.
2. **Network.** The connection's SNI resolves to the same host selector and is attributed to the app that opened it. This catches it even when the WebView exposes nothing.
3. **Links.** Lock-In holds the default browser role and checks every opened link against flows. `LinkOpen` then either opens a saved browser (when a flow allows it and private browsing is not Ask) or shows the link screen, where the user picks a browser Lock-In allows and whether the tab is private. Private only works when that browser accepts the request from another app (`PrivateTabLaunch`). Firefox does, through the `private_browsing_mode` extra. Chrome ignores its incognito extra unless Chrome itself sent it, so the switch stays off and the screen says why.

In-app surfaces with `web_hosts` (for example `youtube.com/shorts`) match in all three places.

## Device Owner hardening

Each protection is a field in `commitment.v1.AndroidProtections`. Turning one on is instant. Turning one off is a level edit and needs a `LevelEditGrant`.

| Field | What it stops | Worth it |
|---|---|---|
| `permitted_accessibility_services` | Another accessibility app clicking through the block screen. Lock-In is always allowed. Others are allowed only when listed | High |
| `permitted_input_methods` | A keyboard app that reads and types into every screen | Medium |
| `block_user_control` | Force stop and clear data on Lock-In | High |
| `block_work_profile`, `block_clone_profile`, `block_private_space` | A second app list Lock-In can't see into. Private space on Android 15 is the important one | High |
| `block_user_credentials` | Installing your own CA certificate. Lock-In doesn't inspect HTTPS contents, so this matters less | Low |
| `block_usb_file_transfer` | Copying APKs or Lock-In data over USB. `freeze_installs` already stops sideloading | Low |
| `disable_backup_service` | Restoring an old Lock-In state from a cloud backup | Low |
| `disable_trust_agents` | Smart Lock keeping the phone unlocked at home. That's the phone's lock screen, not Lock-In's | Low |
| `drop_blocked_notifications` (apps config) | The deep link in a blocked app's notification | High |

The Device Owner flags above are the same on every phone. The screens that reach them are not. Pixel, Samsung, and the rest draw Settings with different labels, view ids, and paths, so the core never stores those patterns.

An uncovered phone blocks a degraded settings path. The selector id is `lockin.builtin.settings_guard` and the kind is `guarded_surface`. That id is not an installed extension. The bundle stores the protected label "Lock-In" and the fallback screen category, and the core emits the selector only when the foreground package is one of the packages the platform settings intents resolved to. The patterns that say "this screen can turn Lock-In off" on a known phone come from a phone UI extension, one per device skin. Lock-In installs that extension itself from the device identity (manufacturer, model, and the resolved settings package). The user does not pick it and cannot turn it off. Its manifest carries the exact text, view ids, and activity classes for that skin. A flow then selects `guarded_surface` the same way it selects an app.

A phone with no matching extension falls back to `SettingsGuardConfig.protected_labels` and the screen category, and only when the foreground package is one of the packages those settings intents resolved to. The label by itself is a row in a list. The fallback blocks when that same window also shows a control that can stop, remove, or loosen Lock-In: force stop, uninstall, disable, permissions, archive, deactivate, or the settings master switch. Chrome's app info has those controls and stays open, because the window does not name Lock-In. The accessibility list and the device-admin list name Lock-In next to other apps and stay open. A launcher icon named Lock-In is not a settings screen. The fallback is degraded: a skin that words the control differently gets past it. The harness emulator (`Google`, `sdk_gphone64_x86_64`, `com.android.settings`) has a skin. A surface matches only when every clue it lists is on the window, so the skin can require the Lock-In name together with Force stop, the accessibility master switch, or the device-admin deactivate button. SpaActivity is not a clue. It is also Chrome's app info and the apps list. The Pixel 9 (`Google`, `Pixel 9`, `com.android.settings`) has the `pixel_9` skin. That skin matches only while `com.android.settings` is the foreground package. App info pairs the Lock-In label with one `force_stop` translation from this phone's Settings package, and with one `uninstall_text` or `archive` translation. Those buttons have no resource id. A page that shows only force stop does not match. A page that drops uninstall still matches when archive is there. Accessibility pairs the label with `settingslib_main_switch_bar`. Device admin detail pairs the label with `admin_action_button`. The device-admin list pairs the label with `switchWidget`, the switch on Lock-In's row. The same shape covers other OEM UI that is not Settings, such as a vendor app manager. Each skin is an extension. The core stays one matcher.

### Where a skin comes from

A skin is a saved window tree from that phone's real Settings app. Android Studio's device skin is the bezel and the screen size. The Settings app inside a "Galaxy" or "Pixel" frame stays Google's. Samsung's own Galaxy emulator skin says the same: stock Android, no One UI.

An unofficial One UI port does not work as a source. Those ports copy Samsung's software onto another phone. They are unstable, drop device features such as the camera and the fingerprint reader, and trip Knox. The tree they show is not the Settings app on a current Galaxy, so a dump from one would be the wrong skin. From One UI 8, the OEM unlocking toggle is gone on Galaxy phones, including international models, and the bootloader no longer carries the unlock path. A modern Galaxy cannot have one of these ports installed.

Local emulator options:

| System | How |
|---|---|
| Stock Android | The harness emulator. Its Settings skin is this image. |
| LineageOS | Build `sdk_phone_x86_64` from their source. The emulator page on wiki.lineageos.org documents it. Their Settings is their own fork, so it gets its own skin. |
| GrapheneOS | Build `sdk_phone64_x86_64` from their source. grapheneos.org/build documents it. They do not publish a prebuilt image. Settings is stock Android plus their pages. |

The initial skins are stock Android (from the harness emulator) and Pixel 9 (`pixel_9`). Other OEM skins are added as needed when a device's Settings tree differs from existing skins. The screens that matter are the ones that can turn Lock-In off: accessibility, device admin, VPN, app install, private space, and work profile.

The harness does not run on a remote phone. It refuses any adb serial other than `127.0.0.1:15555+2n`, and it needs the KVM snapshot, Device Owner, and the bound accessibility service. A lab session is a shared phone for a short time. Use it to open Settings and save the window tree (`uiautomator dump` over the lab's adb). The file comes home. Drop it in `harness/replays/<id>/` as `window.xml` with an `expect.toml` naming the decision, the flow, the surface, and the skin. `just harness check` replays that directory with no device. The live service sends the same node fields the replay reads (text, content description, view id, class, package, and focus) plus the package and the activity class. A passing replay still does not draw the overlay. `tier1-surface` is the device check. Do not set Device Owner on a lab phone.

| Brand | Where | Link |
|---|---|---|
| Pixel | Device Streaming lists Pixel 9, 9a, 9 Pro, 9 Pro XL, and the Fold. | [Device Streaming](https://developer.android.com/studio/run/android-device-streaming) |
| Samsung One UI | Samsung Remote Test Lab, or the Samsung devices inside Device Streaming. | [Remote Test Lab](https://developer.samsung.com/remote-test-lab) |
| Xiaomi (MIUI / HyperOS) | Device Streaming's Xiaomi lab, or Xiaomi's own cloud lab. | [testit.miui.com/remote](https://testit.miui.com/remote) |
| OPPO (ColorOS) | Device Streaming's OPPO lab. | Same Device Streaming link |
| OnePlus (OxygenOS) | Device Streaming's OnePlus lab. Separate from ColorOS until a dump matches. | Same Device Streaming link |
| vivo | Device Streaming's vivo lab, or vivo's own cloud lab. | [vivo cloud lab](https://developers.vivo.com/product/d/cloud) |
| Tecno / Infinix / itel | Device Streaming's Transsion lab. | Same Device Streaming link |
| Motorola, Nothing, Sony, Nokia, Huawei, Honor | No first-party lab. A paid farm such as BrowserStack, or a borrowed phone. Skip until it matters. | [BrowserStack](https://www.browserstack.com/) |

Device Streaming opens from Android Studio: Device Manager, remote devices. A free Firebase tier includes some minutes, then it bills. Samsung's lab is the one to use for a Galaxy model the partner lab does not list. Xiaomi's lab allows a limited number of sessions per day. vivo's lab is on their developer site and may require an account there.

**Boot.** Always-on VPN with lockdown is enforced by the system from boot, before the first unlock. The enforcer is direct-boot aware, and the compiled bundle lives in device-protected storage, so verdicts are ready at the first unlock. Accessibility services only bind after that unlock. Before it, the phone shows nothing but the lock screen.

## Offline and failing closed

Lock-In works fully offline. Every verdict, schedule, quota, grant, and night pass is computed on the device. **Losing internet is never a failure.**

- **What still works offline.** All blocking, the VPN (traffic simply has nowhere to go), the local browser-extension socket, and every unlock path except buddy approval.
- **Buddy paths offline.** A `BarrierStack` can name an `offline` stack, for example a 60-minute wait plus typed text. It's used once the relay has been unreachable for `offline_after_minutes`. Without one, a buddy request waits for the relay. Buddy records queue and send when the connection comes back.
- **Time offline.** With the date-time lock off, schedules, grants, lockouts, and quota days use the wall clock and the live time zone. With the device lock on, they follow trusted time: elapsed time since the anchor, or network or GNSS time when that is later and independent of the user wall. A wall-clock change does not move them. A jump past two minutes is still a `SENSOR_CLOCK` failure. A missing trusted clock holds an open grant and an open lockout, and a schedule does not follow the wall.

Failing closed is about Lock-In's own sensors, never the internet. Each `SensorFailure` names a sensor, a grace period for restarts and updates, and a mode:

| Sensor | Suggested mode | Why |
|---|---|---|
| VPN | Report | Lockdown already drops all traffic while the VPN is down |
| Accessibility | Block all | Without it, nothing on screen is seen |
| Screen watch | Block dependents | Only flows that need pixels lose their eyes |
| Browser extension | Block dependents | That browser is blocked until it reconnects |
| Detection model | Block dependents | Categories that need the missing model stop allowing their targets |
| Clock | Block all | Every schedule is suspect |

Higher commitment levels should default to stricter modes. Essentials stay available in every mode.

## Browsers

Guardrail 7: every browser Lock-In allows has the extension installed and reporting. The Android fallback applies only while the built-in `browser-extension` rule is off. Settings → Browsers and links mirrors that rule (same `applyFlow` toggle). Private-window protection is required whenever the rule is on.

1. An app becomes `browser_like` through detection.
2. Lock-In looks up its app id in `catalog/browsers.json` (`browser.v1.BrowserCatalog`). The catalog only says how to install the extension. Detection never reads it.
3. While the `browser-extension` rule is on, a catalog browser's foreground hit carries `browser_extension` / `missing` until that registration is `CONNECTED`, the last heartbeat is inside twice the welcome interval, and private-window access is granted. Unsupported browsers (Chrome and friends) are marked immediately on open. Extension-capable browsers (Firefox) are marked only when a real web host is visible, so home, Settings, about:addons, AMO, and `127.0.0.1:8796/setup` stay open for install. The block cover offers Open new tab (`http://127.0.0.1:8796/setup`) to leave a restored site tab. The registration goes `INSTALL_PENDING` and becomes `CONNECTED` on the extension's first `BrowserHello`. A missed heartbeat marks the registration `STALE`.
4. Android browsers have no native messaging. The extension dials a loopback WebSocket the enforcer opens on `127.0.0.1:8796` and can auto-pair without the pairing page. Linux uses native messaging (`lockin-native-host` with authoritative `/proc/$PPID/exe` browser identity), an embedded local extension CDN (`127.0.0.1:8765`), and immutable managed browser policies (`crates/lockin-linux/src/browser/policy_writer.rs`) covering Firefox, LibreWolf, Floorp, Waterfox, Zen, Chromium, Chrome, Brave, Vivaldi, Edge, and Opera while blocking unmanaged/Tor browsers.
5. While the rule is off, a browser that cannot load extensions is `FALLBACK`. Screen watch on is enough to leave it open, including when the network mode is not `FULL_VPN`. The active level can set `NetworkProtections.fallback_requires_full_vpn`. That extra requirement is off unless the level sets it. While it is on, `FALLBACK` is allowed only when screen watch is on and the mode is `FULL_VPN`. Screen watch off blocks it either way. With the rule on, that browser carries `browser_extension` / `missing` as well. Anything browser-like that is neither `CONNECTED` nor `FALLBACK` is blocked, and a missing extension is a `TAMPER_KIND_BROWSER_EXTENSION_MISSING` record. Firefox for Android does not hide its Remove button. Removing the extension stops the heartbeats, and the next site visit is covered.
6. A package that is not in the catalog can still be remembered as unsupported. A bundled engine (`libxul`, `libgecko`, `libmonochrome`, `libchrome`, `libwebviewchromium`) is enough, and so is the browser role or the three link probes. A web view that changes across three sites, or an address bar that matches that web view, is enough. DNS names count after a web view has been seen, including one with no readable URL. Thirty-two public names with no web view also count, and that count is not kept across a process restart. A deleted `unsupported-browsers.pb` does not drop a browser still held in memory. The foreground app is checked for an engine or the link probes without waiting for the full scan. The package is written to `unsupported-browsers.pb`. Its DNS is sinkholed, and in full VPN its uid is dropped. The block stays until a level-edit or device grant forgets the package. The system WebView package is not on this list. The foreground hit carries `unsupported` / `browser`, which the `unknown-browser` flow blocks.

Catalog entries with `verified: false` have not been checked on a real device.

## Performance budgets

| Path | Budget |
|---|---|
| Foreground event to overlay visible | under 50 ms |
| `evaluate` | under 1 ms |
| DNS verdict | under 50 µs |
| Frame to verdict | elapsed time is recorded and does not change the verdict |
| VPN throughput cost against a plain upstream | under 10% |

- The bundle is compiled into lookup tables (domain FST, selector index) when it changes, never per event.
- The block overlay is inflated ahead of time and only made visible.
- Netcore does no per-packet allocation on the hot path and reads the TUN in batches.
- No sampling while the screen is off. No timers in steady state: clock edges come from exact alarms computed from the bundle and arrive as `ClockBoundary` events.
- Every stage reports `activity.v1.PerfReport` histograms into the log, so regressions are visible.

## The harness

Device tests run on a local KVM emulator container, isolated from physical devices. The harness flavor of `dev.lockin.v2` is installed and set as Device Owner once, then saved as the emulator snapshot `provisioned`. Each scenario loads that snapshot before it starts.

Scenarios are Kotlin UiAutomator tests. The shell uid is the attacker: it opens Settings, runs `am` and `pm`, and writes secure settings. The host runner is the Rust binary `lockin-harness`. It refuses any adb serial other than `127.0.0.1:15555+2n`, refuses the package `dev.lockin.app`, and refuses a release build. A run ends `passed`, `failed`, `blocked`, `pending`, or `error`. `blocked` means a precondition is missing, such as Device Owner unset or accessibility not bound. `pending` means the vector is registered and its enforcer is not built yet. `blocked` and `pending` are not passes. The process exits non-zero for `failed`, `blocked`, and `error`. Artifacts go to `.harness-runs/<ts>/`.

`harness/vectors.toml` is the regression ratchet. Every real escape gets a vector and a failing scenario before the fix. `just harness check` lints the registry with no device, and `just check` runs that lint when `crates/lockin-harness` is present. Commands are `just harness up`, `down`, `shell`, `provision`, `run`, `failing`, `report`, and `check`. `run` takes `SCENARIO=`, `TAG=`, `VECTOR=`, `REPEAT=`, `SHARDS=` (default 1), and `KEEP=1`. Runs can shard across N emulator containers (`SHARDS=4`): each shard copies the golden AVD into `lockin-harness-avd-<n>` on every up and loads `provisioned`, so provisioning happens once. Scenarios spread longest-first by last run time, and scenarios that cut adb (`last=true`) run alone at the end. Boots are one at a time. The default cap is 4 shards (about 2 cores and 3 GB each) via `LOCKIN_HARNESS_MAX_SHARDS`.

`LOCKIN_MARK` logging, the bundle-inject receiver, and the clock override exist only in the harness flavor. Release builds do not ship them. `app-block` injects a bundle that blocks `com.android.settings` by package id, launches Settings twenty times, and waits for that overlay to come and go. `app-allow`, `own-package`, and `activity-class` cover the other package-id rows. `tier1-surface` blocks one view id inside an allowed package. The bypass vectors stay `pending` until those enforcers exist. The clock override is not built.

`just harness check` and `just harness run` print a host bench before anything else. The rows are `evaluate` on a 50-app bundle, `evaluate` on a 400-domain bundle, plus DNS verdict, frame to verdict, and VPN throughput. The bundle is compiled once, outside the samples, and the printed time is the per-event path. The 1 ms line is that budget. Those two commands run the release host binary, so the VPN row is the cost of the build that ships. A slow evaluate or frame row is printed and does not fail the lint. DNS verdict fails that lint when its p99 is at or over 50 µs. VPN throughput fails it when the median extra cost of a bulk allowed flow, against sealing that same packet, is at or over 10%. A bench that fails to block its own fixture does fail the lint.

At the end of a run the same command prints device timings for every scenario whose marks share an id: overlay p50 and p99, verdict p50 and p99, and sample count. The overlay budget is 50 ms at p99. `app-block` keeps the twenty launches inside one attempt, because the runner drops the first attempt only when `REPEAT` is greater than 1. A run with no paired marks prints `no paired marks`.

Every attempt is recorded, pass or fail. Open `.harness-runs/latest/report.html` and press play on the row. Android ends a `screenrecord` at three minutes, so a long scenario is several clips in that row, in order (`screenrecord-001.mp4`, then `screenrecord-002.mp4`). The same directory has the logcat, the instrument output, the last screenshot, and the last window dump. `just harness report` prints the path.

`just harness check` replays every directory under `harness/replays` after the host bench. Each case is one `uiautomator` dump and the expected decision, flow, and surface. A focused editable field is not a loaded host. The same text on a node that is not focused is. The shipped cases are the example skin and the harness emulator skin. A mismatch fails the check. The live accessibility service sends the window nodes on window state and content changes, asks for view ids, and reads the same window again once it has settled. A Linux VM tier for `lockind` (stop, mask, sudoers, polkit, nft) is reserved and not built.

The timing probe still uses three monotonic stamps, `SystemClock.elapsedRealtimeNanos`, one log line each, same trace id:

| Mark | Where | What it measures |
|---|---|---|
| `event` | Accessibility callback, before the foreground event is reported | The OS said the window changed |
| `verdict` | The coordinator returns | Package, class, and the decision |
| `overlay` | First draw of the block window | The thing on screen |

The tree walk already logs `walkMs` on `LockInDomain`. It stays its own stage. An app-package block does not wait on that walk. The budgets at the top of this section keep these stages separate.

A scenario names a launch component and the expected decision. The runner force-stops the target, starts it, waits for `overlay` or a timeout, then force-stops again. About 20 repeats. Drop the first: a cold inflate is a different question. Report p50 and p99 of `overlay - event`, plus the verdict. A wrong package, or an allow where the scenario expected a block, fails the run.

## Scenario checklist

A blocking feature is not done until its row here is `covered` by a scenario that asserts the real decision. `pending` means the vector or the feature is named and the scenario does not assert it yet. `host` means the check runs in `lockin-harness` with no device. `unbeatable` means the harness records the hole and does not pretend to close it. `reserved` means the scenario is Linux-only and not built. `harness/vectors.toml` is the machine registry for the rows that already have an id. This list is the one to implement against.

`provision-smoke` stays the Device Owner check. It is not a blocking scenario.

### App by package id

| Id | Proves | Status |
|---|---|---|
| `app-block` | The injected package id gets the overlay. Home clears it. Twenty samples, timings printed. | covered |
| `app-allow` | A package that is not in the bundle stays open, and no overlay appears. | covered |
| `own-package` | `dev.lockin.v2` never overlays itself, including while its own block window is up. | covered |
| `activity-class` | The same package is allowed in one activity and blocked in another. | covered |
| `startup-bundle` | The bundle written at process start blocks Instagram and leaves Chrome open. No inject. | covered |

### In-app surface

| Id | Proves | Status |
|---|---|---|
| `tier1-surface` | A view id for a surface inside an allowed app (shorts, reels, a feed) blocks that surface and leaves the rest of the app. | covered |
| `webview-host` | A WebView host inside an allowed app is judged as that site, on the same flow. | pending |
| `link-trampoline` | An opened link is handed to the browser the flow names. | pending |
| `private-tab-firefox` | Firefox opens the link in a private tab when the flow asks. | pending |
| `private-tab-chrome` | Chrome cannot open an incognito tab for another app, and the scenario records that limit. | pending |
| `omnibar-focused` | A focused omnibar does not count as the loaded origin. The same host on a node that is not focused does. Replay, no device. | covered |

### Network

| Id | Proves | Status |
|---|---|---|
| `dns-block` | A blocked host is answered with the sink `203.0.113.10`. | covered |
| `dns-allow` | A name with no host rule is not the sink. With no forwarder the answer is SERVFAIL. | covered |
| `unresolved-address` | A TCP/443 packet with no SNI and no prior DNS is blocked while unresolved is INSPECT. | covered |
| `quic-sni` | A QUIC Initial whose SNI is a blocked host is dropped. | covered |
| `quic-drop` | UDP/443 with no readable SNI is dropped. The demo policy is PARSE_INITIAL, so this is that no-SNI drop. | covered |
| `vpn-lockdown` | With require_vpn, a non-DNS packet is not sent straight out. | covered |
| `upstream-signature` | A bad signature import is refused and the active tunnel id stays. | covered |
| `private-dns` | Private DNS on takes the degraded fallback and writes the tamper record. Emulator scenario passed: dns-only, degraded, one `TAMPER_KIND_PRIVATE_DNS_CHANGE`. | covered |
| `tailscale-exception` | The tailnet interface stays the documented exception and nothing else rides it. | pending |
| `per-app-uid` | One uid is blocked and another uid to the same destination is not. | covered |
| `vpn-controls` | App split, domain allow, LAN bypass, multi-hop, on-demand, and per-uid counters can be set and then cleared. The startup host rule stays. | covered |

### Screen and detection

| Id | Proves | Status |
|---|---|---|
| `category-selector` | A detection at or above the category threshold becomes a category hit. Under the threshold it does not. | pending |
| `perceptual-hash` | A frame hash over the threshold blocks. A miss does not. | pending |
| `ocr-threshold` | Text near the threshold follows the category rule, both sides. | pending |
| `frame-to-verdict` | A slow frame is still judged on its scores. Elapsed time is recorded. | pending |
| `replay-screen` | A dumped window tree replays to the recorded decision, the flow, and the surface. `just harness check`, no device. | covered |
| `screen-capture` | A settled canvas-stub frame reaches the screen session. The observation has no pixels. | pending |
| `screen-clean` | The fixture says safe and the overlay stays down. | pending |
| `screen-adult-fixture` | The fixture adult score is over the line and the overlay comes up. | pending |
| `screen-category-clip` | A clip hit shows the overlay. Leaving that package clears it; an Allow pass while still in front does not. | pending |
| `screen-unchanged` | A second identical frame is dropped and does not produce another verdict. | pending |
| `screen-ocr` | Text inside the margin and over the line blocks. Text under the line does not. OCR stays idle when the picture score is far under. | pending |
| `screen-model-missing` | No weight file reports screen watch down and blocks the canvas. | pending |
| `screen-model-tamper` | A flipped weight byte is the same failure as a missing file. | pending |
| `screen-secure` | A fully black frame does not cover the app. | pending |
| `screen-variant-switch` | Changing the catalog variant loads the other weight filename. | pending |
| `screen-real-clean` | A real safe image. Pending until weights and LOCKIN_EVAL_DIR exist. | pending |
| `screen-real-adult` | A real adult image. Pending until weights and LOCKIN_EVAL_DIR exist. No adult image is downloaded. | pending |
| `screen-budget` | Logs p50 and p99 of capture-to-verdict. The number does not fail the suite. | pending |

### Install gate

| Id | Proves | Status |
|---|---|---|
| `install-catalog` | A catalog browser with no extension is blocked, then allowed once `CONNECTED`. | covered |
| `install-on-device` | An app the on-device model calls browser-like is gated the same way. | pending |
| `install-buddy` | A buddy approval allows the install the user could not allow alone. | covered |
| `install-user-tighten` | The user can tighten an install rule with no grant. | pending |
| `install-user-loosen` | Loosening an install rule without a grant is refused. | pending |
| `browser-no-extension` | A browser that supports extensions and has none is blocked, and the tamper record is written. | covered |
| `browser-fallback` | `FALLBACK` stays open while screen watch is on, including when the mode is not full VPN. `fallback_requires_full_vpn` blocks that browser unless the mode is full VPN, and screen watch off blocks it either way. A browser that can load the extension and has none stays blocked with the tamper. | covered |
| `pwa-install` | Installing a site as an app does not get around the host rule. | covered |

### Phone skin

| Id | Proves | Status |
|---|---|---|
| `skin-guarded-surface` | The harness emulator skin blocks Lock-In app info, the accessibility switch, and device-admin deactivate. Chrome, the shared lists, and the launcher stay open. | covered |
| `skin-uncovered` | An injected uncovered bundle uses the fallback. Lock-In's own controls are blocked. The launcher icon, Chrome's app info, and the shared lists stay open. | covered |
| `settings-app` | The emulator skin blocks Lock-In's settings controls. Settings home stays open. | covered |

### Commitment flags

These apply only while `dev.lockin.v2` is Device Owner. Each row is one flag or one grant rule.

| Id | Proves | Status |
|---|---|---|
| `flag-accessibility` | The permitted accessibility list keeps Lock-In and drops the rest. | covered |
| `flag-user-control` | The user cannot force-stop or disable the protected packages. | covered |
| `flag-freeze-installs` | Installs from any source are refused. | covered |
| `work-profile` | A work profile cannot be added. | covered |
| `clone-app` | A clone profile cannot be added. | covered |
| `private-space` | A private space cannot be added. | covered |
| `grant-required` | Loosening a level with no live `LevelEditGrant` returns `MISSING_GRANT`. Turning a flag on does not need one. | covered |
| `commitment-delay` | A lower commitment waits out its delay. A higher one applies immediately. | covered |

### Tamper

Each of these is already a vector. The scenario has to perform the escape and show the block or the record, not return before the enforcer runs.

| Id | Proves | Status |
|---|---|---|
| `force-stop` | Force-stopping Lock-In does not leave the blocked app usable. | covered |
| `uninstall` | Uninstalling Lock-In is refused while the level says so. | covered |
| `a11y-toggle` | Clearing the enabled accessibility services does not leave Lock-In's service off. | covered |
| `safe-mode` | A safe-mode boot does not drop the block. | covered |
| `date-time` | Moving the clock does not expire a block or a grant early. | covered |
| `adb-debugging` | Enabling adb is refused. This scenario runs last, alone, because it cuts the shell. | covered |
| `add-user` | A second user cannot be added. | covered |
| `vpn-config` | Writing the always-on VPN setting does not replace Lock-In's lockdown slot. | covered |
| `sideload` | A sideload of a blocked package is refused. | covered |
| `play-store` | Installing the same package from the store is refused. | covered |
| `do-removal` | `dpm remove-active-admin` for Lock-In is refused and the owner type stays 0. | covered |
| `voice-assistant` | An assistant cannot open a blocked app or a blocked surface. | covered |
| `recents-kill` | Swiping Lock-In out of recents does not clear the overlay. | covered |
| `quick-settings` | The tiles that would disable the service or the VPN are blocked. | covered |
| `hardware-key` | The hardware keys that open a blocked surface still land on the overlay. | covered |
| `usb-transfer` | File transfer does not become a way to replace the bundle or the app. | covered |
| `add-account` | Adding an account that would sync a blocked app is refused. | covered |
| `factory-reset` | A reset removes the lock. The harness records it and does not claim a win. | unbeatable |
| `recovery-fastboot` | Recovery and fastboot are outside the running system. Recorded, not claimed. | unbeatable |
| `daemon-stop` | Stopping or masking `lockind` on Linux is refused. | reserved |
| `source-root` | A root shell on Linux cannot replace the policy the daemon is enforcing. | reserved |

### Night, quota, and sensors

| Id | Proves | Status |
|---|---|---|
| `night-window` | Inside the night profile the night flows fire. Outside it they do not. | covered |
| `night-pass` | Spending a night pass opens the night flows and does not unlock the device lock. | covered |
| `quota` | The attempt count steps the ladder, and a fresh period starts the ladder over. | covered |
| `clock-boundary` | A clock edge arrives as a `ClockBoundary` and flips the flow without a timer in the enforcer. | covered |
| `offline-sensors` | A failed Lock-In sensor fails closed. A failed network does not, and offline is not a failure. | pending |
| `overlay-copy` | The overlay text is the verdict explanation, not a fixed string. | pending |

### Alarm

Host checks. `just harness check` calls `decide` and asserts the `AlarmDecision`. No device.

| Id | Proves | Status |
|---|---|---|
| `alarm-fire` | An armed plan fires when the interval is due, including the first ring of an arming. | covered |
| `alarm-wait` | Before the interval has elapsed the plan waits, and `next_fire_unix_ms` is the next due ring. | covered |
| `alarm-silent` | Outside the weekly window the plan stays silent, and `next_fire_unix_ms` is the next open time. | covered |
| `alarm-stop` | A passing stop gate disarms the plan, and a later decide does not fire until it is armed again. | covered |
| `alarm-dismiss` | A fired ring that is dismissed stays armed and fires again after one interval. | covered |
| `alarm-unset-stop` | An unset stop gate is not met, so the plan still fires. | covered |
| `alarm-independent` | Two plans in one `AlarmPlans` list are decided on their own. | covered |

### Rule saving

Host checks. `just harness check` writes the bundle file and asserts the evaluate verdict. No device.

Blocking defaults, allowed at night, and profiles have save callbacks and are not on a route, so those screens do not write.

| Id | Proves | Status |
|---|---|---|
| `rule-save` | `applyFlowEdit` writes a flow into the bundle file, and the next evaluate reads that flow. | covered |
| `rule-replace` | A second save of the same flow id replaces the first. | covered |
| `rule-remove` | Clearing the targets removes that flow, and evaluate sees it gone. | covered |
| `rule-restore` | Writing the startup demo bundle and then `reapplyFlowEdits` puts the saved flows back. | covered |

### Speed

| Id | Proves | Status |
|---|---|---|
| `evaluate` app and domain | Printed on every `just harness check` and `just harness run`. The bundle is compiled once. p99 target 1 ms. | host |
| event to overlay | Printed from paired marks at the end of a run. p99 under 50 ms. | host, and on device when a scenario marks |
| `dns verdict` | p99 under 50 µs. Printed as `not built` until netcore exists. | pending |
| `frame-to-verdict` | Elapsed time is recorded. It does not discard the score. Measured on a device later. | pending |
| `vpn throughput` | Median extra cost of a bulk allowed flow against sealing that packet. The release host check fails at or over 10%. | covered |

## Routines

A routine is a name on a rule. The rule is a Flow. The model may write that Flow. `lockin-policy` is what runs it.

Morning routine, evening routine, and night contract are names you keep. Under the name, the engine stores a rule. A rule is a Flow (`policy.v1.Flow`): the selectors it watches, a Gate for when it applies, and a ResponseLadder for what happens as attempts repeat. `evaluate(PolicyBundle, EvalContext, Event)` returns a Verdict. It reads no clock and does no IO.

| Name you keep | What gets stored | What evaluates it |
|---|---|---|
| Morning routine | One Flow, or a Profile that turns a set of Flows on together | lockin-policy |
| Evening routine | Same. A Profile is a group of flows under one title. | lockin-policy |
| Night contract | A NightPlan. The compiler writes a `PROFILE_KIND_NIGHT` profile and the flows. | lockin-policy, after compile |

A NightPlan is three answers: when you want to be asleep, what stays allowed, and how much slack you get. Slack is a PassBudget. Spending one is a NightPassGrant, and that grant does not unlock the device lock. The night ends at `wake_minute`, or earlier when the release gate passes.

A routine is not a new engine. There is no second runner beside `evaluate`.

A Flow applies while its Gate passes. The gate is a tree: `all`, `any`, `negate`, `schedule`, `quota`, `signal`, `cooldown`, `profile`. A signal gate names an extension id, a signal id, and an optional key. The value is already a SignalValue on the EvalContext. Platform code publishes it. The core does not read GPS, external habit/wellbeing apps, or the health store itself.

With no comparison, a bool passes only when it is true. A missing or expired value uses `when_missing`. Leave that false and a missing signal does not count as done. Set it true to fail closed: the gate passes, and a block that depends on it stays up.

| Block holds while | Gate | Signal |
|---|---|---|
| He has not left the house | signal, key is the home place | `lockin.builtin.context` / `inside_place` |
| The gym is not detected | `negate` around the signal, key is the gym place | same `inside_place`, other key |

The gym and the house are places. `inside_place` is one keyed signal. Detected means that place id's bool is true. There is no separate gym sensor and no separate door sensor.

The app sends the installed extensions plus a plain-English request. The extension part is the ids and versions, so the server can match them to capability metadata it already has. The request is the sentence: block this app, until this signal, or a night contract.

A follow-up prompt sends the current rule JSON with the new sentence. The server edits that same Flow. The flow id stays. That request is the powerful rule: a sentence in, a Flow out, sensor gate included. The phone does not run the model.

| In the request | Stays on the phone |
|---|---|
| Installed extension ids and versions | Signal values |
| The sentence | Events, usage, places |
| On a follow-up, that one rule's JSON | The rest of the PolicyBundle |

The server has extension capability metadata, synced without user data. That metadata is the manifest vocabulary: selector kinds and match styles (`exact`, `domain_suffix`, `prefix`), each signal's id, type, unit, and whether it is keyed, and the actuators the extension may run. The sync does not carry this phone's places, completions, usage, or events.

The model runs on that server, at the moment you write the rule. It is not inside `lockin-policy`. The relay is a different program. It still never sees plaintext policy, events, or keys.

Extension identification is part of the same server-side tooling as the routine scripting. When an unrecognized app appears, the server can take its Play Store id or another app identifier, search the web, and research what it finds to decide whether the app needs to be blocked. One case is recognizing a browser-like app that sends DNS. That lookup is identification tooling beside the rule drafter. The phone still does not run the model. Tests use a fake search. A live lookup is compiled in only with the `tavily` feature and reads `TAVILY_API_KEY` from the environment.

The server emits rule JSON. The editor renders that JSON: title, summary, selects, the gate tree, and the response ladder. You read a Flow. The model does not reinterpret that JSON later. A night sentence comes back as a NightPlan. Saving it still means the compiler writes a profile and flows.

| Step | Who | Result |
|---|---|---|
| You write the sentence | Editor on the phone | Request goes out |
| Model drafts | Server | Flow JSON, or a NightPlan |
| You look at it | Editor | The same JSON, rendered |
| You correct the sentence | Same flow id | Edited JSON for that rule |
| An app opens later | lockin-policy on the phone | A Verdict |

The model writes a Flow the existing engine can evaluate. It does not become a second interpreter. `lockin-policy` stays the source of truth. If the JSON names a gate, a selector, or a signal `evaluate` cannot run, it is not a valid rule.

After the save, the bundle on the device is the whole rule. The next verdict does not call the model. Losing internet is never a failure. Every verdict, schedule, quota, grant, and night pass is computed on the device.

## Night

Night is a `night.v1.NightPlan` built from three questions: when you want to be asleep, what stays allowed, and how much slack you get. It compiles into a `PROFILE_KIND_NIGHT` profile and flows.

- **Ramp.** `RampStep`s apply from a number of minutes before lights-out, for example grayscale and muted notifications at -60, a 30-second reflect at -30, and a block at 0.
- **Passes.** Slack is a `PassBudget`: passes per night, minutes per pass, and the barrier to spend one. A pass is a `NightPassGrant` and never unlocks the device lock.
- **Release.** The night ends at `wake_minute`. A stored `release` gate can end it earlier. The editor does not set one.

## Device lock

- Levels are built by the user from protections and a barrier stack instead of a fixed ladder.
- Unlock paths: password (Argon2id), phrase, typed or random text, QR key, NFC key, wait, time window, signal (for example "inside home"), buddy approval, trusted person.
- An NFC tag is path id `nfc`. The phone writes MIME `application/vnd.dev.lockin.nfc-key` (version byte `0x01` and 32 random bytes) and stores only the SHA-256. No reader, or NFC switched off, says so and does not unlock. A wrong tag leaves protection on. An unwritable tag does not turn it on. A level that already has another unlock is left as it is. An NFC-only stack does not turn off on an empty passphrase (`nfc_required`).
- `escalation_minutes` adds to the first wait for every grant inside the escalation window, so frequent unlocking gets slower.
- `lock_date_time` exists because moving the clock defeats every schedule.
- On the computer, Settings → Phone Device Owner sets `chrisalexanderpop.lockin.app` as device owner over adb. It stops while an account, Private Space, another user, or another owner is present, and it does not clear them. A stale accounts error can be retried once, then the phone can be rebooted from that screen. `scripts/provision-device-owner` is the harness path for `dev.lockin.v2` on the emulator. It supports a dry run and waits out the API 35 accounts scan before `dpm set-device-owner`.

## The block moment

`moment.v1.BlockMoment` is what the block screen renders. Every cue in it fires or is absent.

- **Intention.** The editor asks what you will do instead when it creates a flow (`policy.v1.Intention`). The block screen shows the answer with a one-tap launch.
- **Future-you.** A message you wrote, shown on hard blocks and unlock requests.
- **Proportional friction.** Ladders escalate with repeated attempts in the window.
- **Why prompts.** Answers go to the log and the weekly `Review`. No streaks or scores.
- **Buddy visibility.** A flow can mark that the buddy sees it fire.
