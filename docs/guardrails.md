# Guardrails

Core engineering and user-trust invariants enforced across Lock-In:

1. **Scoped Linux daemon protection.** Linux enforcement may deny stopping, killing, disabling, and masking of `lockind` and `lockind-watchdog` only. Package managers and unrelated `systemctl` or `pkexec` operations continue working normally.
2. **Single policy owner.** One owner applies enforcement: `lockin-policy`. UI code, platform adapters, and browser extensions report events and render verdicts. They do not decide or rewrite policy on their own.
3. **Event-driven architecture.** Event sources push state changes. Avoid continuous polling loops unless a platform lacks push hooks and the reason is documented alongside the change.
4. **Self-explaining blocks.** Every block tells the user what was blocked, which rule triggered it, and when it ends.
5. **Blind E2EE relay.** The relay never sees plaintext policy, events, or keys. Key shares go only to a relay whose attestation report the client accepts; unattested relays are development-only.
6. **Fail-closed browser extension contract.** Every browser Lock-In allows under *Require the extension* must have the Lock-In extension installed, connected, heartbeating, and authorized for required private browsing. When *Require the extension* is off, a browser that cannot load extensions may use the documented fallback while screen watch is on (and full VPN if the commitment level requires it).
7. **No hidden or stalkerware mode.** Lock-In is a transparent personal commitment tool for devices you own or are authorized to administer. It must not operate covertly or monitor another person without their knowledge and consent.
8. **Ask permissions only when needed.** Request OS privileges narrowly for features the user turns on, and do not read unrelated personal or third-party wellbeing apps without explicit opt-in integrations.
