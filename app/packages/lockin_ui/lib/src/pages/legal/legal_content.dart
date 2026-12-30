const legalEffectiveDate = 'December 4, 2026';

class LegalSection {
  const LegalSection({
    required this.title,
    this.paragraphs = const [],
    this.bullets = const [],
  });

  final String title;
  final List<String> paragraphs;
  final List<String> bullets;
}

class LicenseEntry {
  const LicenseEntry({
    required this.name,
    required this.license,
    required this.detail,
  });

  final String name;
  final String license;
  final String detail;
}

const privacyPolicySections = <LegalSection>[
  LegalSection(
    title: '1. Overview & No-Account Identity',
    paragraphs: [
      'Lock-In is an accountability and device-boundary app for Android and '
          'Linux. You do not create an account with an email address, phone '
          'number, or password. Instead, each device generates cryptographic '
          'keys locally (Ed25519 for signing and X25519 for key exchange) and '
          'registers a random device ID and account ID if you connect to a '
          'sync relay.',
      'Lock-In contains no advertising SDKs, no third-party analytics '
          'trackers, and no behavioral profiling. We never sell or rent user '
          'data.',
    ],
  ),
  LegalSection(
    title: '2. Data Processed Strictly On Your Device',
    paragraphs: [
      'Enforcement happens locally inside the device policy engine. The '
          'following data is evaluated on your device and never sent in '
          'plaintext to any Lock-In server:',
    ],
    bullets: [
      'App usage time, foreground window detection, and block decisions.',
      'Screen Watch frames: on-device vision models (ViT, SigLIP 2, and '
          'local OCR) score frames in memory and discard them immediately.',
      'VPN and DNS filtering: packet filtering and site-list lookups run '
          'locally on your device.',
      'Hardware-backed pass vaults: exception pass counters and protection '
          'state are sealed locally (using Android StrongBox/TEE when '
          'available) with rollback protection.',
      'External companion extensions: read only the typed signals declared '
          'in an installed companion manifest. Lock-In verifies provider package '
          'ownership and optional signing certificate pins, and exempts opted-in '
          'companions from Screen Watch.',
    ],
  ),
  LegalSection(
    title: '3. Device Permissions & Why They Are Needed',
    paragraphs: [
      'Lock-In requests elevated permissions only to enforce the rules and '
          'tamper protections you turn on. Every optional sensor permission '
          'is requested only when you enable a feature that depends on it:',
    ],
    bullets: [
      'Accessibility Service & Usage Access: detect the active app, browser '
          'address bar, and daily usage totals so your blocking and time-limit '
          'rules apply accurately.',
      'Device Admin / Device Owner (Android) & Root Daemon (Linux): enforce '
          'tamper shields such as preventing force-stop, uninstall, or '
          'settings bypass while Device Protection is active.',
      'VPN Service: create a local tunnel on your device to filter blocked '
          'domains and route traffic through your chosen WireGuard, OpenVPN, '
          'or Tor upstream.',
      'Location, Wi-Fi & Bluetooth (including background location): evaluate '
          'Saved Places and Driving speed rules using offline maps and local '
          'GPS.',
      'Health Connect & Wear OS Heart Rate: evaluate optional activity or '
          'heart-rate conditions on your device.',
      'Calendar, Media & Storage: evaluate calendar-scheduled rules, play '
          'custom alarm audio you upload, and run Download Protection checks.',
      'Camera & NFC (foreground only): scan pairing QR codes and read QR or '
          'NFC unlock keys.',
      'Notifications & Overlay: show block screens, countdowns, and rule '
          'alerts, and optionally hide notifications from blocked apps.',
    ],
  ),
  LegalSection(
    title: '4. End-to-End Encrypted Sync & Blind Relay',
    paragraphs: [
      'When you sync across your own devices or pair with an accountability '
          'buddy, your device encrypts every payload with XChaCha20-Poly1305 '
          'and pads its size before sending it to the Lock-In relay. The '
          'relay does not have your decryption keys and cannot read your '
          'rules, usage summaries, or buddy messages.',
      'To route encrypted envelopes, the relay handles minimal operational '
          'metadata: random account and device IDs, platform, optional device '
          'display name, public keys, buddy link IDs, monotonic counters, '
          'last-seen timestamps, and temporary IP rate-limit counters for '
          'link-code entry. Push tokens and emergency reset notes, if used, '
          'are encrypted at rest with the relay database key.',
    ],
  ),
  LegalSection(
    title: '5. Accountability Buddy Sharing',
    paragraphs: [
      'Pairing with a buddy is opt-in and uses a hybrid X25519 + ML-KEM-768 '
          'key exchange with a verifiable 20-digit Safety Number. You control '
          'explicit toggles for what a buddy may see (such as status, tamper '
          'alerts, daily rollups, weekly reviews, unlock requests, blocked '
          'events, or browsing activity). Everything shared is encrypted end '
          'to end directly to your buddy.',
    ],
  ),
  LegalSection(
    title: '6. Optional Network Services',
    bullets: [
      'AI Rule Drafting & App Lookup: triggered only when you ask to draft '
          'a rule from plain English or classify an unknown app. It calls a '
          'separate authoring service with a short-lived anonymous ticket and '
          'sends only your text prompt and installed extension IDs/versions — '
          'never your rules, logs, or saved places.',
      'Third-Party VPN Upstreams: if you import WireGuard, OpenVPN, or Tor '
          'profiles, your network traffic is routed directly to that provider '
          'under their own privacy policy.',
      'On-Demand Site Lists & Vision Weights: downloaded only when you '
          'enable those extensions and verified locally (including SHA-256 '
          'checks for vision weights).',
    ],
  ),
  LegalSection(
    title: '7. Data Retention, Control & Deletion',
    bullets: [
      'Encrypted buddy blobs on the relay are automatically deleted after '
          '30 days.',
      'You can remove any linked device from Settings → Other Devices, '
          'which deletes its device record, sessions, challenges, and pending '
          'key transfers on the relay.',
      'You can unlink a buddy at any time (subject to any unlink delay you '
          'configured) and stop syncing by removing your device or self-hosting '
          'your own relay.',
      'Uninstalling Lock-In (after turning off Device Protection / '
          'decommissioning Device Owner) removes all local app data from your '
          'device.',
    ],
  ),
  LegalSection(
    title: '8. Children’s Privacy & Changes',
    paragraphs: [
      'Lock-In is intended for individuals managing their own devices and '
          'is not directed at children under 13 (or the minimum digital '
          'consent age in your jurisdiction). We do not knowingly collect '
          'personal information from children.',
      'If this policy changes materially before or after release, the '
          'updated text and effective date will be published in the app and '
          'in the public source repository.',
    ],
  ),
];

const termsOfUseSections = <LegalSection>[
  LegalSection(
    title: '1. Purpose of Lock-In',
    paragraphs: [
      'Lock-In is a voluntary personal boundary, focus, and accountability '
          'tool. It is not a medical device, mental-health treatment, '
          'emergency safety product, or legal compliance service. Always use '
          'your own judgment regarding health, driving, and personal safety.',
    ],
  ),
  LegalSection(
    title: '2. Authorized Devices Only',
    paragraphs: [
      'You may install and provision Lock-In only on devices that you '
          'personally own or have clear, lawful authority to administer. You '
          'must not use Lock-In for covert monitoring, unauthorized '
          'restriction, or harassment of any other person.',
    ],
  ),
  LegalSection(
    title: '3. Device Protection, Lockouts & Recovery',
    paragraphs: [
      'By design, Lock-In makes it difficult to bypass rules once you turn '
          'on Device Protection, wait delays, challenges, Android Device '
          'Owner, or the Linux root daemon (lockind). Before turning on '
          'high-barrier protection, you are responsible for:',
    ],
    bullets: [
      'Testing your rules and Never Block list so essential apps remain '
          'accessible.',
      'Keeping any passphrase, NFC tag, QR key, buddy link, or emergency '
          'recovery method you choose safe and available.',
      'Understanding that removing Android Device Owner or Linux root '
          'protections follows the decommission and wait flow you configured, '
          'or may otherwise require a factory reset of the device.',
    ],
  ),
  LegalSection(
    title: '4. Emergency Access',
    paragraphs: [
      'Lock-In keeps essential system surfaces open by default and is '
          'designed never to block emergency calls. Because operating systems, '
          'carriers, and custom rules vary, you remain responsible for '
          'verifying that emergency calling and critical tools work on your '
          'device after changing rules.',
    ],
  ),
  LegalSection(
    title: '5. Relay Service & Self-Hosting',
    paragraphs: [
      'Any hosted Lock-In relay is provided on a best-effort basis without '
          'a guarantee of uninterrupted availability. Core enforcement runs '
          'offline on your device, and you may self-host your own relay '
          'instance using the open-source server code.',
    ],
  ),
  LegalSection(
    title: '6. Third-Party Services & Extensions',
    paragraphs: [
      'When you configure third-party VPN upstreams, custom site lists, or '
          'external integrations, those services are governed by their own '
          'terms and privacy policies. Lock-In is not responsible for third-'
          'party uptime, routing, or content.',
    ],
  ),
  LegalSection(
    title: '7. Open-Source License',
    paragraphs: [
      'Lock-In is free and open-source software licensed under the GNU '
          'Affero General Public License v3.0 (AGPL-3.0). Your rights to use, '
          'inspect, modify, and redistribute the software are governed by '
          'that license.',
    ],
  ),
  LegalSection(
    title: '8. Disclaimer of Warranties & Liability',
    paragraphs: [
      'Consistent with sections 15 and 16 of the GNU AGPL v3.0, Lock-In is '
          'provided “AS IS”, without warranty of any kind, express or implied, '
          'including merchantability, fitness for a particular purpose, or '
          'uninterrupted operation. To the maximum extent permitted by law, '
          'the authors and contributors are not liable for any indirect, '
          'incidental, or consequential damages arising from device lockouts, '
          'blocked access, or use of the software.',
    ],
  ),
];

const coreLicenseEntries = <LicenseEntry>[
  LicenseEntry(
    name: 'Lock-In App, Policy Core & Blind Relay',
    license: 'GNU AGPL v3.0',
    detail:
        'Copyleft open-source license covering the client app, Rust policy/'
        'crypto/vision/network crates, browser extension, and blind relay.',
  ),
  LicenseEntry(
    name: 'Cryptography Primitives',
    license: 'MIT / Apache-2.0',
    detail:
        'XChaCha20-Poly1305, Ed25519, X25519, ML-KEM-768, HKDF-SHA256, and '
        'Shamir Secret Sharing (Sharks) via audited Rust crypto crates.',
  ),
  LicenseEntry(
    name: 'Networking & On-Device Vision',
    license: 'BSD-3-Clause / MIT / Apache-2.0',
    detail:
        'BoringTun (WireGuard), smoltcp, ONNX Runtime, and open vision '
        'backbones running locally on your device.',
  ),
  LicenseEntry(
    name: 'QR Scanner & Watch Link',
    license: 'MIT / Apache-2.0',
    detail:
        'QR reading uses ZXing on this phone. Watch heart-rate samples '
        'travel over a bonded Bluetooth link.',
  ),
  LicenseEntry(
    name: 'Flutter & UI Framework',
    license: 'BSD-3-Clause',
    detail:
        'Cross-platform UI framework for Android and Linux desktop. Tap '
        'below to browse every bundled package license.',
  ),
];
