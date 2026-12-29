import 'fakes/repo_fakes.dart';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/network_repo.dart';
import 'package:lockin/device_api.g.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/network/client_state.dart';
import 'package:lockin/network/power.dart';
import 'package:lockin/router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

class _GrantNetwork extends FakeNetworkRepo {
  int importConfigCalls = 0;
  int importOpenVpnCalls = 0;
  String? lastOpenVpn;
  @override
  Future<EditResult> importConfig(String text, {Uint8List? grant}) async {
    importConfigCalls++;
    return const EditResult.missingGrant('UPSTREAM_CHANGE');
  }

  @override
  Future<EditResult> importOpenVpn(String rawOvpn, {Uint8List? grant}) async {
    importOpenVpnCalls++;
    lastOpenVpn = rawOvpn;
    return const EditResult.missingGrant('UPSTREAM_CHANGE');
  }
}

class _BareNetwork extends FakeNetworkRepo {
  int starts = 0;

  @override
  Future<EditResult> start() async {
    starts++;
    return const EditResult.ok();
  }
}

class _PowerNetwork extends FakeNetworkRepo {
  _PowerNetwork({
    required bool running,
    NetworkRuntimeState? snapshot,
    this.otherActive = false,
  }) {
    current = NetworkClientState(
      tunnels: [
        TunnelSummary(
          id: 'surf',
          name: 'Surfshark',
          endpoint: '203.0.113.10:51820',
          active: true,
        ),
      ],
      activeId: 'surf',
      serviceRunning: running,
    ).writeToBuffer();
    if (snapshot != null) runtimeBytes = snapshot.writeToBuffer();
  }

  final bool otherActive;
  int starts = 0;
  int stops = 0;

  @override
  Future<bool> otherVpnActive() async => otherActive;

  @override
  Future<EditResult> start() async {
    starts++;
    return const EditResult.ok();
  }

  @override
  Future<EditResult> stop() async {
    stops++;
    return const EditResult.ok();
  }
}

GoRouter _router(String location) {
  return lockinRouter()..go(location);
}

Future<void> _pump(
  WidgetTester tester,
  NetworkRepo repo,
  String location,
) async {
  final router = _router(location);
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [networkRepoProvider.overrideWithValue(repo)],
      child: MaterialApp.router(routerConfig: router),
    ),
  );
}

/// Name, private key, address, DNS, MTU, peer public key, PSK, endpoint, …
Future<void> _fillUpstreamFields(
  WidgetTester tester, {
  required String name,
}) async {
  final fields = find.byType(TextField);
  await tester.enterText(fields.at(0), name);
  await tester.enterText(
    fields.at(1),
    'YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE=',
  );
  await tester.enterText(
    fields.at(5),
    'YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI=',
  );
  await tester.enterText(fields.at(7), 'vpn.example.com:51820');
}

void main() {
  test('upstreamsFrom uses the stored protocol and does not invent a link', () {
    final bytes = NetworkClientState(
      activeId: 'onion',
      lockdown: true,
      health: NetworkHealth(upstreamConnected: true),
      tunnels: [
        TunnelSummary(
          id: 'surf',
          name: 'Surfshark',
          protocol: TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD,
        ),
        TunnelSummary(
          id: 'onion',
          name: 'Tor',
          protocol: TunnelProtocol.TUNNEL_PROTOCOL_TOR,
        ),
      ],
    ).writeToBuffer();
    final view = upstreamsFrom(bytes);
    expect(view.tunnels[0].protocol, UpstreamProtocol.wireGuard);
    expect(view.tunnels[0].link, UpstreamLink.unspecified);
    expect(view.tunnels[1].protocol, UpstreamProtocol.tor);
    expect(view.tunnels[1].link, UpstreamLink.connected);
    expect(tunnelFrom(bytes, const [], null).lockdownLabel, 'On');
    expect(tunnelFrom(Uint8List(0), const [], null).lockdownLabel, isNull);
    expect(homeFrom(bytes).tailsocksLabel, 'Not excepted');
    expect(homeFrom(Uint8List(0)).tailsocksLabel, 'Unknown');
    final excepted = NetworkClientState(tailsocksExcepted: true)
        .writeToBuffer();
    expect(homeFrom(excepted).tailsocksLabel, 'Excepted');
  });

  test('start and stop surface the coordinator status', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final messenger =
        TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    const start = 'dev.flutter.pigeon.lockin.DeviceApi.netStart';
    const stop = 'dev.flutter.pigeon.lockin.DeviceApi.netStop';
    Future<ByteData?> token(String status) async {
      return const StandardMessageCodec().encodeMessage(<Object?>[status]);
    }

    addTearDown(() {
      messenger.setMockMessageHandler(start, null);
      messenger.setMockMessageHandler(stop, null);
    });

    final repo = DeviceNetworkRepo(DeviceApi());
    for (final status in [
      'pending',
      'accepted',
      'failed',
      'cancelled',
      'superseded',
      'blocked_by_policy',
      'blocked_by_os',
    ]) {
      messenger.setMockMessageHandler(start, (_) => token(status));
      final result = await repo.start();
      expect(result.commandStatus, status);
      expect(result.ok, isFalse);
      expect(identical(result, const EditResult.ok()), isFalse);
    }

    messenger.setMockMessageHandler(start, (_) => token('applied'));
    final applied = await repo.start();
    expect(applied.commandStatus, 'applied');
    expect(applied.ok, isTrue);
    expect(identical(applied, const EditResult.ok()), isFalse);

    messenger.setMockMessageHandler(start, (_) => token(''));
    final empty = await repo.start();
    expect(empty.commandStatus, 'unspecified');
    expect(empty.ok, isFalse);

    messenger.setMockMessageHandler(stop, (_) => token('cancelled'));
    final stopped = await repo.stop();
    expect(stopped.commandStatus, 'cancelled');
    expect(stopped.ok, isFalse);
    expect(stopped.reason, 'cancelled');
  });

  test('a blocked start explains policy and Always-on VPN', () {
    expect(
      networkNotice(EditResult.command('blocked_by_policy')),
      'Lock-In’s network policy did not allow this change.',
    );
    expect(
      networkNotice(EditResult.command('blocked_by_os')),
      'Android Always-on VPN keeps this connection on.',
    );
  });

  testWidgets('turn on without an imported config starts networking', (
    tester,
  ) async {
    final repo = _BareNetwork();
    await _pump(tester, repo, '/network');
    await tester.pumpAndSettle();

    expect(find.text('Unknown'), findsWidgets);
    expect(find.text('VPN is off'), findsNothing);
    expect(find.text('VPN is on'), findsNothing);
    expect(
      find.text('Import a WireGuard config under Upstreams first.'),
      findsNothing,
    );
    final turnOn = tester.widget<FilledButton>(
      find.ancestor(
        of: find.text('Start networking'),
        matching: find.byType(FilledButton),
      ),
    );
    expect(turnOn.onPressed, isNotNull);

    await tester.tap(find.text('Start networking'));
    await tester.pumpAndSettle();
    expect(find.byType(VpnTakeoverSheet), findsNothing);
    expect(repo.starts, 1);
  });

  testWidgets('turn on warns when another VPN is active, then starts', (
    tester,
  ) async {
    final repo = _PowerNetwork(
      running: false,
      otherActive: true,
      snapshot: NetworkRuntimeState(
        androidCapture: CaptureState.CAPTURE_STATE_ABSENT,
        peerContact: PeerContact.PEER_CONTACT_NONE,
      ),
    );
    await _pump(tester, repo, '/network');
    await tester.pumpAndSettle();

    await tester.tap(find.text('Start networking'));
    await tester.pumpAndSettle();
    expect(find.text('Start networking?'), findsOneWidget);
    expect(find.text('The VPN on now disconnects'), findsOneWidget);

    await tester.tap(find.text('Not now'));
    await tester.pumpAndSettle();
    expect(repo.starts, 0);

    await tester.tap(find.text('Start networking'));
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byType(VpnTakeoverSheet),
        matching: find.text('Start networking'),
      ),
    );
    await tester.pumpAndSettle();
    expect(repo.starts, 1);
  });

  testWidgets('local networking offers stop', (tester) async {
    final repo = _PowerNetwork(
      running: true,
      snapshot: NetworkRuntimeState(
        androidCapture: CaptureState.CAPTURE_STATE_UP,
        egress: ObservedEgress.OBSERVED_EGRESS_LOCAL_DIRECT,
        peerContact: PeerContact.PEER_CONTACT_NONE,
      ),
    );
    await _pump(tester, repo, '/network');
    await tester.pumpAndSettle();

    expect(find.text('Local networking active'), findsOneWidget);
    expect(find.text('VPN is on'), findsNothing);
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    expect(repo.stops, 1);
  });

  testWidgets('starting offers cancel', (tester) async {
    final repo = _PowerNetwork(
      running: false,
      snapshot: NetworkRuntimeState(
        androidCapture: CaptureState.CAPTURE_STATE_ESTABLISHING,
      ),
    );
    await _pump(tester, repo, '/network');
    await tester.pumpAndSettle();

    expect(find.text('Starting networking'), findsOneWidget);
    expect(find.text('Start networking'), findsNothing);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(repo.stops, 1);
    expect(repo.starts, 0);
  });

  testWidgets('add upstream calls repo importConfig', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final repo = _GrantNetwork();
    await _pump(tester, repo, '/network/upstreams');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle(const Duration(seconds: 2));

    await _fillUpstreamFields(tester, name: 'Test Tunnel');
    await tester.ensureVisible(find.text('Save'));
    await tester.tap(find.text('Save'));

    // Wait for the async onSave to complete
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle(const Duration(seconds: 5));

    // Verify the repo's importConfig was called
    expect(repo.importConfigCalls, greaterThan(0));
    expect(repo.importOpenVpnCalls, 0);
  });

  testWidgets('add upstream openvpn calls importOpenVpn', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final repo = _GrantNetwork();
    await _pump(tester, repo, '/network/upstreams');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle(const Duration(seconds: 2));
    await tester.tap(
      find.descendant(
        of: find.byType(UpstreamEditorSheet),
        matching: find.text('OpenVPN'),
      ),
    );
    await tester.pumpAndSettle();

    final fields = find.byType(TextField);
    await tester.enterText(fields.at(0), 'Office');
    await tester.enterText(fields.at(1), 'vpn.example.com');
    await tester.enterText(fields.at(2), '1194');
    await tester.ensureVisible(find.text('CA certificate'));
    await tester.enterText(
      fields.at(7),
      '-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----',
    );
    await tester.ensureVisible(find.text('Save'));
    await tester.tap(find.text('Save'));
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle(const Duration(seconds: 5));

    expect(repo.importOpenVpnCalls, 1);
    expect(repo.importConfigCalls, 0);
    expect(repo.lastOpenVpn, contains('proto udp'));
    expect(repo.lastOpenVpn, contains('remote vpn.example.com 1194'));
    expect(repo.lastOpenVpn, contains('<ca>'));
    expect(repo.lastOpenVpn, contains('MIIB'));
    expect(repo.lastOpenVpn, contains('# Name = Office'));
  });

  testWidgets('upstream import does not redirect to buddy grant', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final repo = _GrantBytes();
    final container = ProviderContainer(
      overrides: [networkRepoProvider.overrideWithValue(repo)],
    );
    addTearDown(container.dispose);
    final router = _router('/network/upstreams');
    addTearDown(router.dispose);
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(routerConfig: router),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle(const Duration(seconds: 2));

    await _fillUpstreamFields(tester, name: 'Test Tunnel');
    await tester.ensureVisible(find.text('Save'));
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle(const Duration(seconds: 5));

    // Must not kick to buddy grant screen
    expect(find.text('Allow an upstream change.'), findsNothing);
    expect(find.text('Add upstream'), findsOneWidget);
  });

  testWidgets('dns only calls the mode setter', (tester) async {
    final repo = _ModeNetwork();
    await _pump(tester, repo, '/network/tunnel');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));

    await tester.tap(find.text('DNS only'));
    await tester.pump();
    expect(repo.dnsOnly, isTrue);
  });
}

class _GrantBytes extends FakeNetworkRepo {
  List<int>? passed;

  @override
  Future<EditResult> importConfig(String text, {Uint8List? grant}) async {
    final bytes = grant ?? Uint8List(0);
    if (bytes.isEmpty) {
      return const EditResult.missingGrant('UPSTREAM_CHANGE');
    }
    passed = bytes;
    return const EditResult.ok();
  }
}

class _ModeNetwork extends FakeNetworkRepo {
  bool? dnsOnly;

  @override
  Future<EditResult> setMode(bool dnsOnly) async {
    this.dnsOnly = dnsOnly;
    return const EditResult.ok();
  }
}
