# Lock-In — Production Deployment Guide

This guide describes production packaging and deployment for Lock-In: signed Android App Bundles (AAB), standalone APKs, Linux packages (via CI), and self-hosted blind E2EE relay servers.

---

## 1. Android Production Packaging & Release

### A. Prerequisites
Configure your production signing keystore in `app/apps/lockin/android/key.properties` (or via environment variables) as described in [`SETUP.md`](SETUP.md).

### B. Building the Production Android App Bundle (AAB)
Google Play requires `.aab` format for store uploads:

```bash
# Optional: clean previous build artifacts
just app clean

# Build signed production release App Bundle (.aab)
just app aab
# (equivalent to: just app build AAB=1)
```

Output path:
```text
app/apps/lockin/build/app/outputs/bundle/prodRelease/app-prod-release.aab
```

### C. Building the Standalone Production APK
For direct GitHub Releases or self-hosted distribution:

```bash
just app release
# (equivalent to: just app build RELEASE=1)
```

Output path:
```text
app/apps/lockin/build/app/outputs/flutter-apk/app-prod-release.apk
```

### D. Google Play Store Submission Checklist
1. **Version Bump**: Increment `version: X.Y.Z+N` (currently `1.2.0+9`) in `app/apps/lockin/pubspec.yaml` and keep monorepo versions aligned (`scripts/release-version.py --check`).
2. **Permissions Declaration**:
   - `BIND_VPN_SERVICE`: Required for fail-closed DNS/SNI filtering and upstream VPN tunneling.
   - `BIND_DEVICE_ADMIN` / `MANAGE_DEVICE_POLICY_APPS`: Required for tamper-resistant Device Owner protection.
   - `BIND_ACCESSIBILITY_SERVICE`: Declared for on-device window boundary observation.
   - `BIND_QUICK_SETTINGS_TILE`: Required for Quick Settings status and controls.
3. **Data Safety Disclosures** (must stay aligned with [`PRIVACY.md`](PRIVACY.md)):
   - Screen frames, app usage, browsing history, and DNS queries stay **on the device** and are never uploaded.
   - No ads, no analytics SDKs, and no third-party trackers.
   - Multi-device sync and buddy pairing send end-to-end encrypted (`XChaCha20-Poly1305`) ciphertext associated with a **random device identifier** and public key (not name, email, or advertising ID).
   - Opt-in network features send only the data required for that action when enabled: prompt text and single rule JSON (rule-writing assistant), app package ID (app-category lookup), or road coordinates (optional live driving speed-limit lookup when configured).

---

## 2. Blind E2EE Relay Server Deployment

`lockin-relay` is a lightweight async Rust service that routes and stores encrypted envelopes between paired devices without inspecting plaintext.

### A. Compiling the Production Binary
```bash
just api build RELEASE=1
# (or: cargo build --release -p lockin-relay)
```
Binary location: `target/release/lockin-relay`.

### B. Production `systemd` Service Setup
Create a dedicated service user and state directory:
```bash
sudo useradd -r -s /bin/false lockin
sudo mkdir -p /var/lib/lockin-relay /etc/lockin
sudo chown -R lockin:lockin /var/lib/lockin-relay /etc/lockin
sudo cp target/release/lockin-relay /usr/local/bin/lockin-relay
```

Create `/etc/lockin/relay.env`:
```ini
# gRPC and /health share one listener; lockin-relay reads LOCKIN_RELAY_ADDR.
LOCKIN_RELAY_ADDR=127.0.0.1:8790
LOCKIN_STATE_DIR=/var/lib/lockin-relay
RUST_LOG=info,lockin_relay=info
# Optional: set LOCKIN_ATTEST=file and LOCKIN_ATTEST_FILE=... when running with attestation.
# Never set LOCKIN_TEST_BUDDY=true in production.
```

Create `/etc/systemd/system/lockin-relay.service`:
```ini
[Unit]
Description=Lock-In Blind E2EE Sync Relay
After=network.target

[Service]
Type=simple
User=lockin
Group=lockin
EnvironmentFile=/etc/lockin/relay.env
ExecStart=/usr/local/bin/lockin-relay
Restart=always
RestartSec=5s
LimitNOFILE=65535

# Sandboxing & Hardening
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=/var/lib/lockin-relay
PrivateTmp=true
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
```

Enable and start the service:
```bash
sudo systemctl daemon-reload
sudo systemctl enable --now lockin-relay
sudo systemctl status lockin-relay
```

If you also deploy the optional rule-authoring service (`lockin-author`), bind it on `127.0.0.1:8791` (`LOCKIN_AUTHOR_ADDR`), point `LOCKIN_RELAY_PUBKEY_FILE` at the relay's public key, and configure `LOCKIN_AUTHOR_ALLOW_FILE` with authorized device IDs.

---

## 3. Reverse Proxy & TLS Configuration

Expose the relay behind a TLS reverse proxy (Caddy or Nginx). Route `lockin.author.v1` to `lockin-author` (if enabled) and all other traffic to `lockin-relay`.

### Option A: Caddy (`/etc/caddy/Caddyfile`)
```caddy
relay.yourdomain.com {
    reverse_proxy 127.0.0.1:8790
}
```

### Option B: Nginx (`/etc/nginx/sites-available/lockin-relay`)
```nginx
server {
    server_name relay.yourdomain.com;

    location / {
        proxy_pass http://127.0.0.1:8790;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    listen 443 ssl http2;
    ssl_certificate /etc/letsencrypt/live/relay.yourdomain.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/relay.yourdomain.com/privkey.pem;
}
```

---

## 4. Disaster Recovery & Security Notes

1. **Blind State Integrity**: The relay state directory stores opaque ciphertext envelopes alongside generated relay keys (`relay.ed25519`, `db.key`). A relay compromise does not reveal user policies, URLs, screen frames, or device encryption keys.
2. **Client Rollback Protection**: Android clients verify sealed StrongBox / Keystore monotonic sequence counters before accepting state changes, rejecting replayed or downgraded envelopes with `rollback_detected`.
3. **Attestation Status**: Real AMD SEV-SNP certificate-chain verification is not yet implemented in `lockin-relay`. Clients treat unattested relays as development-only and withhold key shares from them.
4. **Backup Strategy**: Back up `/var/lib/lockin-relay/` regularly using standard SQLite backup tooling or filesystem snapshots. Keep `relay.ed25519` and `db.key` backed up separately and never commit them to version control.
