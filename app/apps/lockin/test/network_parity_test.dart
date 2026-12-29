import 'dart:io';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/network/client_state.dart';
import 'package:lockin/network/network_home_page.dart';
import 'package:lockin/network/tunnel_page.dart';
import 'package:lockin/network/upstreams_page.dart';
import 'package:lockin_enforcer/lockin_enforcer.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'fakes/repo_fakes.dart';

class _RecordingNetworkRepo extends FakeNetworkRepo {
  List<String>? lastHops;
  bool? lastCoexist;

  @override
  Future<EditResult> setHops(List<String> tunnelIds) async {
    lastHops = tunnelIds;
    return const EditResult.ok();
  }

  @override
  Future<EditResult> setCoexist(bool on) async {
    lastCoexist = on;
    coexistEnabled = on;
    return const EditResult.ok();
  }
}

void main() {
  tearDown(() {
    debugLinuxDesktopOverride = null;
  });

  test('VpnHopChainCard enforces hop.rs Tor ordering rules', () {
    const wg = UpstreamRow(
      id: 'wg1',
      name: 'Surfshark',
      endpoint: '1.2.3.4:51820',
      active: false,
      protocol: UpstreamProtocol.wireGuard,
    );
    const torBoot = UpstreamRow(
      id: 'tor',
      name: 'Tor',
      endpoint: '',
      active: false,
      protocol: UpstreamProtocol.tor,
      statusLabel: 'Bootstrapping 40%',
      ready: false,
    );
    const torReady = UpstreamRow(
      id: 'tor',
      name: 'Tor',
      endpoint: '',
      active: false,
      protocol: UpstreamProtocol.tor,
      statusLabel: 'Ready',
      ready: true,
    );

    // Tor cannot be entry hop or used when not ready.
    expect(VpnHopChainCard.hopAppendBlockReason(const [], torReady), isNotNull);
    expect(
      VpnHopChainCard.hopAppendBlockReason(const [
        HopStop(
          id: 'wg1',
          name: 'Surfshark',
          protocol: UpstreamProtocol.wireGuard,
        ),
      ], torBoot),
      'Bootstrapping 40%',
    );
    // Tor IS allowed as exit hop after WG when ready.
    expect(
      VpnHopChainCard.hopAppendBlockReason(const [
        HopStop(
          id: 'wg1',
          name: 'Surfshark',
          protocol: UpstreamProtocol.wireGuard,
        ),
      ], torReady),
      isNull,
    );
    // Nothing can be appended after Tor.
    expect(
      VpnHopChainCard.hopAppendBlockReason(const [
        HopStop(
          id: 'wg1',
          name: 'Surfshark',
          protocol: UpstreamProtocol.wireGuard,
        ),
        HopStop(id: 'tor', name: 'Tor', protocol: UpstreamProtocol.tor),
      ], wg),
      isNotNull,
    );
  });

  testWidgets(
    'TunnelPage builds WG -> Tor chain and submits outer-first IDs to core',
    (tester) async {
      tester.view.physicalSize = const Size(500, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final repo = _RecordingNetworkRepo();
      final state = NetworkClientState(
        torStatus: 'ready',
        tunnels: [
          TunnelSummary(
            id: 'wg1',
            name: 'Surfshark',
            endpoint: '1.2.3.4:51820',
            protocol: TunnelProtocol.TUNNEL_PROTOCOL_WIREGUARD,
          ),
          TunnelSummary(
            id: 'tor',
            name: 'Tor',
            protocol: TunnelProtocol.TUNNEL_PROTOCOL_TOR,
          ),
        ],
      );
      repo.current = state.writeToBuffer();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            networkRepoProvider.overrideWithValue(repo),
            deviceRepoProvider.overrideWithValue(FakeDeviceRepo()),
          ],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const TunnelPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Scroll to Multi-Hop Route builder.
      await tester.scrollUntilVisible(
        find.text('Build multi-hop chain'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Build multi-hop chain'));
      await tester.pumpAndSettle();

      // Pick entry hop (Surfshark).
      await tester.tap(find.text('Surfshark').last);
      await tester.pumpAndSettle();
      // Still drafting 1st hop; core setHops not called yet.
      expect(repo.lastHops, isNull);

      // Now add exit hop (Tor).
      await tester.tap(find.text('Add hop'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Tor').last);
      await tester.pumpAndSettle();

      // Core expects outer-first: ['tor', 'wg1'] for UI Entry(wg1) -> Exit(tor).
      expect(repo.lastHops, ['tor', 'wg1']);
    },
  );

  testWidgets(
    'UpstreamsPage displays Tor status pill and blocks activation while bootstrapping',
    (tester) async {
      final repo = _RecordingNetworkRepo();
      repo.runtimeBytes = NetworkRuntimeState(stateRevision: Int64(1))
          .writeToBuffer();
      repo.current = NetworkClientState(
        torStatus: 'bootstrapping:45',
        tunnels: [
          TunnelSummary(
            id: 'tor',
            name: 'Tor',
            protocol: TunnelProtocol.TUNNEL_PROTOCOL_TOR,
          ),
        ],
      ).writeToBuffer();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [networkRepoProvider.overrideWithValue(repo)],
          child: MaterialApp(
            theme: LockinTheme.dark(),
            home: const UpstreamsPage(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Bootstrapping 45%'), findsOneWidget);
      expect(find.text('Not ready'), findsOneWidget);
      expect(find.text('Configure'), findsOneWidget);
      expect(find.text('Select'), findsNothing);

      // Once Tor becomes ready, Select button appears.
      final readyView = upstreamsFrom(
        NetworkClientState(
          torStatus: 'ready',
          tunnels: [
            TunnelSummary(
              id: 'tor',
              name: 'Tor',
              protocol: TunnelProtocol.TUNNEL_PROTOCOL_TOR,
            ),
          ],
        ).writeToBuffer(),
      );
      expect(readyView.tunnels.single.ready, isTrue);
      expect(readyView.tunnels.single.statusLabel, 'Ready');
    },
  );

  testWidgets(
    'NetworkHomePage on Linux hides Android-isms and toggles Coexist mode',
    (tester) async {
      tester.view.physicalSize = const Size(500, 1600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      debugLinuxDesktopOverride = true;
      final repo = _RecordingNetworkRepo();
      repo.runtimeBytes = NetworkRuntimeState(stateRevision: Int64(1))
          .writeToBuffer();
      repo.current = NetworkClientState(
        serviceRunning: true,
        coexistMode: true,
        coexistFallbackDnsGuard: true,
        coexistOtherVpnIface: 'wg0-mullvad',
        torStatus: 'ready',
        blockedRequestCount: 5,
      ).writeToBuffer();

      // The readiness poll otherwise opens a real lockind socket during mount.
      await IOOverrides.runZoned(
        () => tester.pumpWidget(
          ProviderScope(
            overrides: [
              networkRepoProvider.overrideWithValue(repo),
              policyRepoProvider.overrideWithValue(FakePolicyRepo()),
            ],
            child: MaterialApp(
              theme: LockinTheme.dark(),
              home: const NetworkHomePage(),
            ),
          ),
        ),
        socketConnect: (
          host,
          port, {
          sourceAddress,
          sourcePort = 0,
          timeout,
        }) async => throw const SocketException('No daemon in widget tests'),
      );
      await tester.pump();

      // Android-only items must not appear on Linux desktop.
      expect(find.text('Force the VPN slot'), findsNothing);
      expect(find.text('TailSocks'), findsNothing);

      // Linux-native Coexist + DNS Guard banner + Tailscale + Tor Ready badge appear.
      expect(find.text('Coexist with other VPN'), findsOneWidget);
      expect(find.textContaining('wg0-mullvad'), findsWidgets);
      expect(find.text('Tailscale'), findsOneWidget);
      expect(find.text('5 entries'), findsOneWidget);
      expect(find.text('Ready'), findsOneWidget);

      // Toggling Coexist switch invokes repo.setCoexist.
      final toggle = find.descendant(
        of: find.ancestor(
          of: find.text('Coexist with other VPN'),
          matching: find.byType(GroupRow),
        ),
        matching: find.byType(LockinSwitch),
      );
      await tester.ensureVisible(toggle);
      await tester.tap(toggle);
      await tester.pump();
      expect(repo.lastCoexist, isFalse);
    },
  );
}
