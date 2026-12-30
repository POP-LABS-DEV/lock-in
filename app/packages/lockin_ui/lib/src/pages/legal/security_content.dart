import 'package:flutter/material.dart';

import '../../colors.dart';

class SecurityPoint {
  const SecurityPoint({
    required this.icon,
    required this.tone,
    required this.title,
    required this.subtitle,
  });

  final IconData icon;
  final LockinTone tone;
  final String title;
  final String subtitle;
}

const relayFlowPoints = <SecurityPoint>[
  SecurityPoint(
    icon: Icons.lock_outline_rounded,
    tone: LockinTone.ok,
    title: 'Locked Before It Leaves',
    subtitle:
        'Your device encrypts rules, usage rollups, and buddy updates with '
        'XChaCha20-Poly1305 and signs every envelope with its Ed25519 key '
        'before sending a single byte.',
  ),
  SecurityPoint(
    icon: Icons.hub_outlined,
    tone: LockinTone.info,
    title: 'A Blind Post Office',
    subtitle:
        'The relay checks signatures and delivers sealed envelopes between '
        'your devices and your buddy. Its server build does not even compile '
        'decryption code for user envelopes.',
  ),
  SecurityPoint(
    icon: Icons.layers_outlined,
    tone: LockinTone.neutral,
    title: 'Size-Hiding Padding',
    subtitle:
        'Synced rule bundles are padded to powers of two (at least 4 KiB) '
        'and buddy messages to 256-byte blocks, so the relay cannot guess '
        'how many rules you have or what you sent.',
  ),
  SecurityPoint(
    icon: Icons.vpn_key_outlined,
    tone: LockinTone.accent,
    title: 'Post-Quantum Buddy Keys & Ratchet',
    subtitle:
        'Pairing a buddy combines X25519 with post-quantum ML-KEM-768 and '
        'advances keys per message. Even if a future key leaked, past '
        'messages stay locked.',
  ),
];

const relayCannotSeePoints = <SecurityPoint>[
  SecurityPoint(
    icon: Icons.rule_rounded,
    tone: LockinTone.ok,
    title: 'Rules, Blocked Apps, and Blocked Sites',
    subtitle:
        'Your schedules, time limits, site lists, and block reasons are '
        'encrypted with your account key before syncing.',
  ),
  SecurityPoint(
    icon: Icons.visibility_off_outlined,
    tone: LockinTone.ok,
    title: 'Screen Watch Frames',
    subtitle:
        'All vision models and text checks run 100% on your device. Frames '
        'are checked in memory and discarded immediately — never uploaded.',
  ),
  SecurityPoint(
    icon: Icons.vpn_lock_outlined,
    tone: LockinTone.ok,
    title: 'Browsing Traffic and DNS Queries',
    subtitle:
        'Site filtering runs locally. When you add WireGuard, OpenVPN, or '
        'Tor, traffic goes straight to the provider you chose — never '
        'through the Lock-In relay.',
  ),
  SecurityPoint(
    icon: Icons.place_outlined,
    tone: LockinTone.ok,
    title: 'Places, Driving GPS, Health, Calendar, and Alarms',
    subtitle:
        'Sensor rules are evaluated on your device. Saved places sync only '
        'inside your encrypted account bundle. External companions share only '
        'their declared typed signals.',
  ),
  SecurityPoint(
    icon: Icons.people_outline_rounded,
    tone: LockinTone.ok,
    title: 'Buddy Requests and Tamper Logs',
    subtitle:
        'Unlock requests, approvals, and hash-chained tamper entries are '
        'sealed to your buddy channel and cannot be opened or forged by the '
        'relay.',
  ),
];

const relayMetadataPoints = <SecurityPoint>[
  SecurityPoint(
    icon: Icons.fingerprint_rounded,
    tone: LockinTone.neutral,
    title: 'Random IDs and Public Keys',
    subtitle:
        'No email, password, or phone number is required. The relay stores '
        'random account and device IDs, platform (Android or Linux), '
        'optional device display names, and public keys.',
  ),
  SecurityPoint(
    icon: Icons.link_rounded,
    tone: LockinTone.neutral,
    title: 'Pairing Graph and Timestamps',
    subtitle:
        'To route envelopes, the relay knows which random account IDs are '
        'linked as buddies, message counters, padded sizes, and when a '
        'device last connected.',
  ),
  SecurityPoint(
    icon: Icons.auto_delete_outlined,
    tone: LockinTone.neutral,
    title: 'Temporary Storage and Push Tokens',
    subtitle:
        'Encrypted buddy blobs expire automatically after 30 days. Push '
        'tokens and emergency reset notes are encrypted at rest with the '
        'relay database key.',
  ),
  SecurityPoint(
    icon: Icons.speed_rounded,
    tone: LockinTone.neutral,
    title: 'Brute-Force Rate Limits',
    subtitle:
        'Failed 6-digit link-code attempts are temporarily rate-limited by '
        'IP address to block guessing, then cleared on success.',
  ),
];

const optionalNetworkPoints = <SecurityPoint>[
  SecurityPoint(
    icon: Icons.auto_awesome_outlined,
    tone: LockinTone.info,
    title: 'AI Rule Drafting & App Lookup',
    subtitle:
        'Runs only when you tap Draft from a Sentence or classify an unknown '
        'app. A separate authoring service receives only your prompt and '
        'installed extension IDs via a short-lived ticket — never your '
        'rules, usage history, or saved places.',
  ),
  SecurityPoint(
    icon: Icons.public_outlined,
    tone: LockinTone.info,
    title: 'Third-Party VPN Upstreams & Lists',
    subtitle:
        'External WireGuard, OpenVPN, or Tor upstreams are governed by the '
        'provider you configure. Optional site lists and vision weights are '
        'downloaded on demand and verified locally.',
  ),
];

const verifyItPoints = <SecurityPoint>[
  SecurityPoint(
    icon: Icons.pin_outlined,
    tone: LockinTone.accent,
    title: 'Compare Your 20-Digit Buddy Safety Number',
    subtitle:
        'Compare the 20-digit Safety Number with your buddy in person or on '
        'a call. If the digits match, nobody — including the relay — can sit '
        'in the middle of your link.',
  ),
  SecurityPoint(
    icon: Icons.devices_outlined,
    tone: LockinTone.accent,
    title: 'Match the 20-Digit Device Transfer Code',
    subtitle:
        'When linking your phone and computer, both screens show the same '
        '20-digit Short Authentication String (SAS) before accepting your '
        'account key.',
  ),
  SecurityPoint(
    icon: Icons.verified_user_outlined,
    tone: LockinTone.ok,
    title: 'Key Shares Stay Local Without Attestation',
    subtitle:
        'Lock-In checks the relay attestation report on connect. Unless a '
        'relay presents a recognized pinned confidential-VM (AMD SEV-SNP) '
        'measurement, threshold unlock shares stay strictly on your device.',
  ),
  SecurityPoint(
    icon: Icons.code_rounded,
    tone: LockinTone.info,
    title: 'Audit the Open-Source Code or Self-Host',
    subtitle:
        'Both the app and relay are licensed under GNU AGPL v3.0. Anyone '
        'can inspect lockin-crypto, confirm the relay has no decryption '
        'code, verify zero analytics SDKs, or run their own relay.',
  ),
];
