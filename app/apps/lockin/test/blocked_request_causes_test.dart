import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/network/blocked_request_row.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _host = 'instantmessaging-pa-jms-us.googleapis.com';
const _split = TlsParseOutcome.TLS_PARSE_OUTCOME_TRUNCATED_CLIENT_HELLO;

BlockedRequestRow _row(BlockedRequest request) => blockedRequestRow(
  BlockedRequest.fromBuffer(request.writeToBuffer()),
  [AllowedHost(host: _host)],
  DateTime.utc(2026, 12, 19),
  const {},
);

BlockedRequestRow _interruption(Transport transport, int hits) => _row(
  BlockedRequest(
    host: _host,
    appId: 'com.google.android.apps.messaging',
    transport: transport,
    destinationPort: 443,
    outcome: FlowOutcome.FLOW_OUTCOME_BYPASS_BLOCKED,
    bypassKind: BypassKind.BYPASS_KIND_VPN_DOWN,
    rememberedDnsHit: true,
    reason: 'VPN not ready',
    hitCount: hits,
  ),
);

void main() {
  test('a missing socket owner is not a system UID or a policy ID', () {
    for (final kind in [
      AttributionKind.ATTRIBUTION_KIND_UNSPECIFIED,
      AttributionKind.ATTRIBUTION_KIND_UID_ONLY,
      AttributionKind.ATTRIBUTION_KIND_UNIDENTIFIED,
    ]) {
      final row = _row(BlockedRequest(uid: 0xffffffff, attributionKind: kind));
      expect(row.appLabel, 'Unidentified owner');
      expect(row.glyph, BlockedOwnerGlyph.warning);
      expect(row.allowAppIds, isEmpty);
    }
    expect(_row(BlockedRequest(uid: 0)).appLabel, 'System');
    expect(_row(BlockedRequest(uid: 10007)).appLabel, 'UID 10007');
  });

  test('decision takes precedence over DNS and TLS evidence', () {
    final row = _row(
      BlockedRequest(
        host: _host,
        bypassKind: BypassKind.BYPASS_KIND_VPN_DOWN,
        reason: 'No route available',
        parseOutcome: _split,
      ),
    );
    expect(row.cause, BlockedRequestCause.network);
    expect(row.reason, 'No route available');
    expect(row.reasonDetail, isEmpty);
    expect(row.alreadyAllowed, isFalse);
    expect(row.canAllow, isFalse);

    for (final kind in [
      BypassKind.BYPASS_KIND_NO_SNI,
      BypassKind.BYPASS_KIND_CLIENT_HELLO_TIMEOUT,
    ]) {
      final inspection = _row(
        BlockedRequest(
          host: _host,
          bypassKind: kind,
          rememberedDnsHit: true,
          parseOutcome: _split,
        ),
      );
      expect(inspection.cause, BlockedRequestCause.inspection);
      expect(inspection.reasonDetail, 'Split TLS ClientHello');
      expect(inspection.canAllow, isFalse);
      expect(inspection.alreadyAllowed, isFalse);
    }

    final policy = _row(
      BlockedRequest(
        host: 'example.org',
        outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
        reason: 'Manual block',
        parseOutcome: _split,
      ),
    );
    expect(policy.cause, BlockedRequestCause.policy);
    expect(policy.reason, 'Manual block');
    expect(policy.reasonDetail, isEmpty);
    expect(policy.canAllow, isTrue);
    expect(
      blockedCause(
        BlockedRequest(bypassKind: BypassKind.BYPASS_KIND_BROWSER_VPN),
      ),
      BlockedRequestCause.policy,
    );
  });

  testWidgets('all rows stay visible; only policy domains can be selected', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(390, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final tcp = _interruption(Transport.TRANSPORT_TCP, 38);
    final udp = _interruption(Transport.TRANSPORT_UDP, 14);
    expect(tcp.id, isNot(udp.id));
    final requests = [
      tcp,
      udp,
      _row(
        BlockedRequest(
          uid: 0xffffffff,
          bypassKind: BypassKind.BYPASS_KIND_NO_SNI,
          parseOutcome: _split,
          destinationIp: '192.0.2.73',
          destinationPort: 443,
        ),
      ),
      _row(
        BlockedRequest(
          host: 'graph.instagram.com',
          appId: 'org.mozilla.firefox',
          reason: 'Site list: social',
          isDns: true,
          outcome: FlowOutcome.FLOW_OUTCOME_BLOCKED,
        ),
      ),
    ];
    List<AllowHostSelection>? allowed;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: BlockedRequestsScreen(
          requests: requests,
          allowedHosts: const [],
          onAllow: (items) => allowed = items,
        ),
      ),
    );

    Future<void> tap(String text) async {
      await tester.tap(find.text(text));
      await tester.pump();
    }

    expect(find.text('Log (4)'), findsOneWidget);
    expect(find.text('Network interruption'), findsNWidgets(2));
    expect(find.text('VPN not ready'), findsNWidgets(2));
    expect(find.text('38 hits'), findsOneWidget);
    expect(find.text('14 hits'), findsOneWidget);
    expect(find.text('Hits include retries.'), findsOneWidget);
    expect(find.text('Inspection failed'), findsOneWidget);
    expect(find.text('Policy block'), findsOneWidget);

    await tap('Network (2)');
    expect(find.text(_host), findsNWidgets(2));
    expect(find.text('Policy block'), findsNothing);
    expect(find.text('Select all'), findsNothing);

    await tap('Inspection (1)');
    expect(find.text('192.0.2.73:443'), findsOneWidget);
    expect(find.text('Unidentified owner'), findsOneWidget);
    expect(find.text('Split TLS ClientHello'), findsOneWidget);
    expect(find.text('1 hit'), findsOneWidget);
    expect(find.textContaining('4294967295'), findsNothing);

    await tap('Policy (1)');
    expect(find.text('Site list: social'), findsOneWidget);
    expect(find.text('VPN not ready'), findsNothing);
    await tap('All (4)');
    await tap('Select all');
    await tap('Allow 1 domain');
    expect(allowed!.single.host, 'graph.instagram.com');
    expect(allowed!.single.appId, 'org.mozilla.firefox');
  });
}
