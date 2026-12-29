import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/network/blocked_request_row.dart';
import 'package:lockin/network/tunnel_readiness.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  final now = DateTime.utc(2026, 12, 17, 18);

  test('a desktop app keeps its name, icon, and both policy ids', () {
    final row = blockedRequestRow(
      BlockedRequest(
        host: 'example.com',
        appId: 'zen-bin',
        binaryName: 'zen-bin',
        desktopId: 'app.zen_browser.zen',
        displayName: 'Zen',
        iconKey: 'zen-browser',
        attributionKind: AttributionKind.ATTRIBUTION_KIND_DESKTOP_APP,
        transport: Transport.TRANSPORT_TCP,
        destinationPort: 443,
        isTlsHandshake0x16: true,
        outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
        reason: 'Host rule',
      ),
      const [],
      now,
      {
        'app.zen_browser.zen': InstalledApp(
          packageName: 'app.zen_browser.zen',
          label: 'Zen Browser',
          icon: Uint8List.fromList(const [1, 2, 3]),
        ),
      },
    );
    expect(row.appLabel, 'Zen');
    expect(row.detail, 'zen-bin');
    expect(row.kindLabel, 'TLS');
    expect(row.glyph, BlockedOwnerGlyph.app);
    expect(row.appImage, isNotNull);
    expect(row.policyAppIds, ['app.zen_browser.zen', 'zen-bin']);
    expect(row.policyAppIds, isNot(contains('Zen')));
    expect(row.appId, 'app.zen_browser.zen');
    expect(blockedGroupKey(_zen()), 'app.zen_browser.zen');
  });

  test('cli, runtime, and unidentified rows do not use a letter title', () {
    final adb = blockedRequestRow(_adb(), const [], now, const {});
    expect(adb.appLabel, 'adb');
    expect(adb.badge, 'CLI tool');
    expect(adb.glyph, BlockedOwnerGlyph.terminal);
    expect(adb.kindLabel, 'TCP');
    expect(adb.reason, 'No SNI');
    expect(adb.reasonDetail, 'Non-TLS packet without DNS record');
    expect(adb.policyAppIds, ['adb']);

    final vite = blockedRequestRow(_node('vite'), const [], now, const {});
    final inline = blockedRequestRow(_node('inline'), const [], now, const {});
    expect(vite.appLabel, 'node (vite)');
    expect(vite.badge, 'Runtime');
    expect(vite.glyph, BlockedOwnerGlyph.runtime);
    expect(vite.detail, 'node · vite');
    expect(blockedGroupKey(_node('vite')), 'node|vite');
    expect(blockedGroupKey(_node('inline')), 'node|inline');
    expect(vite.id, isNot(inline.id));

    final missed = blockedRequestRow(_missed(), const [], now, const {});
    expect(missed.appLabel, 'Unidentified process');
    expect(missed.glyph, BlockedOwnerGlyph.warning);
    expect(
      missed.detail,
      contains('The socket owner could not be identified.'),
    );
    expect(missed.policyAppIds, isEmpty);

    final uid = blockedRequestRow(
      BlockedRequest(
        uid: 1000,
        attributionKind: AttributionKind.ATTRIBUTION_KIND_UID_ONLY,
        destinationIp: '203.0.113.8',
        destinationPort: 443,
        transport: Transport.TRANSPORT_TCP,
      ),
      const [],
      now,
      const {},
    );
    expect(uid.appLabel, 'Unidentified (uid 1000)');
    expect(uid.glyph, BlockedOwnerGlyph.warning);

    final packet = blockedRequestRow(
      BlockedRequest(
        attributionKind: AttributionKind.ATTRIBUTION_KIND_NON_SOCKET,
        transport: Transport.TRANSPORT_UNSPECIFIED,
      ),
      const [],
      now,
      const {},
    );
    expect(packet.appLabel, 'System / non-socket');
    expect(packet.glyph, BlockedOwnerGlyph.packet);
  });

  test(
    'protocol badges and No SNI subtitles follow the packet, not the port',
    () {
      expect(blockedProtocolBadge(_port443()), 'TCP');
      expect(blockedProtocolBadge(_port443(tls: true)), 'TLS');
      expect(
        blockedProtocolBadge(
          _port443(outcome: TlsParseOutcome.TLS_PARSE_OUTCOME_FOUND),
        ),
        'TLS',
      );
      expect(
        blockedProtocolBadge(
          BlockedRequest(
            isDns: true,
            destinationPort: 443,
            transport: Transport.TRANSPORT_UDP,
          ),
        ),
        'DNS',
      );
      expect(
        blockedProtocolBadge(
          BlockedRequest(
            transport: Transport.TRANSPORT_QUIC,
            destinationPort: 443,
          ),
        ),
        'QUIC',
      );

      final syn = blockedRequestRow(_syn(), const [], now, const {});
      expect(syn.kindLabel, 'TCP');
      expect(syn.detail, contains('TCP (SYN)'));
      expect(syn.reason, 'No SNI');
      expect(syn.reasonDetail, 'No DNS record for this connection attempt.');

      expect(
        blockedReasonDetail(
          BlockedRequest(
            bypassKind: BypassKind.BYPASS_KIND_NO_SNI,
            parseOutcome:
                TlsParseOutcome.TLS_PARSE_OUTCOME_TRUNCATED_CLIENT_HELLO,
          ),
        ),
        'Split TLS ClientHello',
      );
      expect(
        blockedReasonDetail(
          BlockedRequest(
            bypassKind: BypassKind.BYPASS_KIND_NO_SNI,
            parseOutcome: TlsParseOutcome.TLS_PARSE_OUTCOME_EMPTY_PAYLOAD,
          ),
        ),
        'No hostname in packet',
      );
      expect(
        blockedReason(
          BlockedRequest(bypassKind: BypassKind.BYPASS_KIND_VPN_DOWN),
        ),
        'VPN not ready',
      );
      expect(
        blockedReason(BlockedRequest(bypassKind: BypassKind.BYPASS_KIND_ECH)),
        'Encrypted SNI (ECH) blocked',
      );
      expect(
        blockedReason(
          BlockedRequest(
            bypassKind: BypassKind.BYPASS_KIND_CLIENT_HELLO_TIMEOUT,
          ),
        ),
        'Incomplete TLS handshake',
      );
      expect(
        blockedReason(
          BlockedRequest(bypassKind: BypassKind.BYPASS_KIND_BROWSER_VPN),
        ),
        'Browser VPN extension',
      );
      final ech = blockedRequestRow(
        BlockedRequest(
          host: 'hidden.example',
          bypassKind: BypassKind.BYPASS_KIND_ECH,
          outcome: FlowOutcome.FLOW_OUTCOME_BYPASS_BLOCKED,
          attributionKind: AttributionKind.ATTRIBUTION_KIND_CLI_TOOL,
          binaryName: 'curl',
        ),
        const [],
        now,
        const {},
      );
      expect(ech.cause, BlockedRequestCause.inspection);
      expect(ech.canAllow, isFalse);
      expect(ech.reason, 'Encrypted SNI (ECH) blocked');
    },
  );

  test('an older record still falls back to the app id', () {
    final row = blockedRequestRow(
      BlockedRequest(
        host: 'gateway.discord.gg',
        appId: 'com.discord',
        destinationPort: 443,
        transport: Transport.TRANSPORT_TCP,
        isDns: true,
        reason: 'Site list: streaming-sites',
      ),
      const [],
      now,
      {
        'com.discord': InstalledApp(
          packageName: 'com.discord',
          label: 'Discord',
        ),
      },
    );
    expect(row.appLabel, 'Discord');
    expect(row.appId, 'com.discord');
    expect(row.glyph, BlockedOwnerGlyph.app);
    expect(row.badge, isEmpty);
    expect(row.kindLabel, 'DNS');
  });

  test('the connecting banner is only for a full VPN without a handshake', () {
    expect(
      showConnectingVpn(
        plane: TunnelPlane.TUNNEL_PLANE_FULL_VPN,
        handshakeLive: false,
      ),
      isTrue,
    );
    expect(
      showConnectingVpn(
        plane: TunnelPlane.TUNNEL_PLANE_FULL_VPN,
        handshakeLive: true,
      ),
      isFalse,
    );
    expect(
      showConnectingVpn(
        plane: TunnelPlane.TUNNEL_PLANE_LOCAL_DIRECT,
        handshakeLive: false,
      ),
      isFalse,
    );
    expect(
      showConnectingVpn(
        plane: TunnelPlane.TUNNEL_PLANE_OFF,
        handshakeLive: false,
      ),
      isFalse,
    );
  });
}

BlockedRequest _zen() => BlockedRequest(
  binaryName: 'zen-bin',
  desktopId: 'app.zen_browser.zen',
  displayName: 'Zen',
  attributionKind: AttributionKind.ATTRIBUTION_KIND_DESKTOP_APP,
);

BlockedRequest _adb() => BlockedRequest(
  appId: 'adb',
  binaryName: 'adb',
  displayName: 'adb',
  attributionKind: AttributionKind.ATTRIBUTION_KIND_CLI_TOOL,
  destinationIp: '192.168.68.10',
  destinationPort: 5037,
  transport: Transport.TRANSPORT_TCP,
  bypassKind: BypassKind.BYPASS_KIND_NO_SNI,
  parseOutcome: TlsParseOutcome.TLS_PARSE_OUTCOME_NOT_TLS,
  outcome: FlowOutcome.FLOW_OUTCOME_BYPASS_BLOCKED,
);

BlockedRequest _node(String target) => BlockedRequest(
  appId: 'node',
  binaryName: 'node',
  safeTarget: target,
  displayName: 'node ($target)',
  attributionKind: AttributionKind.ATTRIBUTION_KIND_RUNTIME,
  destinationIp: '127.0.0.1',
  destinationPort: 5173,
  transport: Transport.TRANSPORT_TCP,
);

BlockedRequest _missed() => BlockedRequest(
  attributionKind: AttributionKind.ATTRIBUTION_KIND_UNIDENTIFIED,
  destinationIp: '203.0.113.9',
  destinationPort: 443,
  transport: Transport.TRANSPORT_TCP,
);

BlockedRequest _port443({bool tls = false, TlsParseOutcome? outcome}) {
  return BlockedRequest(
    destinationPort: 443,
    transport: Transport.TRANSPORT_TCP,
    isTlsHandshake0x16: tls,
    parseOutcome: outcome,
  );
}

BlockedRequest _syn() => BlockedRequest(
  destinationIp: '172.64.80.1',
  destinationPort: 443,
  transport: Transport.TRANSPORT_TCP,
  isTcpSyn: true,
  bypassKind: BypassKind.BYPASS_KIND_NO_SNI,
  rememberedDnsHit: false,
  outcome: FlowOutcome.FLOW_OUTCOME_BYPASS_BLOCKED,
);
