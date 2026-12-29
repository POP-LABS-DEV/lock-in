# Privacy Policy

Lock-In is built by Chris Alexander Pop, carrying on business as Pop Labs, as a
local-first commitment and boundary-enforcement tool. Enforcement happens on
your device, with zero ads, zero analytics, and zero third-party trackers.

## What stays on your device vs. what leaves

| Data | Stays on device? | What leaves (and when) |
|---|---|---|
| Screen frames & on-device visual classification | **Yes** | Never uploaded. Processed locally via on-device models and immediately discarded. |
| App usage, browsing history, & DNS queries | **Yes** | Never uploaded. Evaluated locally by `lockin-policy` and `lockin-netcore`. |
| Policy bundles, commitments, & buddy vaults | Default: **Yes** | Only when multi-device sync is enabled: end-to-end encrypted (`XChaCha20-Poly1305`) ciphertext routed through the blind relay. |
| Accountability / buddy events & unlock requests | Default: **Yes** | Only when paired with a buddy: end-to-end encrypted blobs readable only by paired devices. |
| Rule-writing assistant prompts | Opt-in only | When you invoke the assistant (`lockin-author`), only your prompt text, installed extension IDs/versions, and (for edits) the single rule JSON being modified are sent. |
| App-category lookup | Opt-in only | When *Hold new installs* is enabled and you opt in, only the app package identifier is sent to classify its category. |
| Live speed-limit lookup | Opt-in only | Only when optional live driving speed-limit lookup is configured by the user/operator: road coordinates needed for that lookup. Missing/offline lookups fail open. |
| Advertising IDs, analytics, & crash trackers | **None** | Never collected or sent. |

## Identifiers

Device sync and buddy workflows use randomly generated device identifiers and
cryptographic public keys — not your name, email address, phone number, or
advertising ID.

## Blind relay & encryption

When you enable multi-device sync or buddy pairing, payloads are end-to-end
encrypted on your device before leaving it. The relay server routes and stores
opaque ciphertext, verifies envelope signatures and monotonic counters, and
cannot decrypt policies, events, or key material.

Clients only treat a relay as trusted for key shares when its hardware
attestation report matches a recognized measurement. Unattested relays are
treated as development-only, and key shares stay on the device.

## Ads and trackers

Lock-In ships with no ads, no behavioral analytics, no telemetry SDKs, and no
third-party trackers.

## Local storage & deletion

All enforcement state, rules, and logs are stored locally on your device in
protected storage. You can remove synced relay state by unlinking or
decommissioning your device from Settings, or erase local data by uninstalling
the application (subject to any active commitment lock you configured).

## Contact

Privacy questions or data requests: `chris@poplabs.dev`.
