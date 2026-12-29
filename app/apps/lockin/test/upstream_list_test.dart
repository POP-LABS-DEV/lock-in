import 'fakes/repo_fakes.dart';

import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/network/routes.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

class _UpstreamTestRepo extends FakeNetworkRepo {
  final List<UpstreamRow> tunnels;
  int starts = 0;
  int disconnects = 0;
  int vpnStarts = 0;

  _UpstreamTestRepo({
    required this.tunnels,
    this.selectedId,
    this.vpnRunning = true,
  }) {
    final activeTunnel = selectedId == null
        ? (tunnels.isEmpty
              ? null
              : tunnels.firstWhere(
                  (t) => t.active,
                  orElse: () => tunnels.first,
                ))
        : tunnels.where((t) => t.id == selectedId).firstOrNull;
    current = NetworkClientState(
      tunnels: [
        for (final t in tunnels)
          TunnelSummary(
            id: t.id,
            name: t.name,
            endpoint: t.endpoint,
            active: t.active,
          ),
      ],
      activeId: activeTunnel?.id ?? '',
      serviceRunning: vpnRunning,
    ).writeToBuffer();
  }

  final String? selectedId;
  final bool vpnRunning;

  @override
  Future<EditResult> activate(String id, {Uint8List? grant}) async {
    starts++;
    return const EditResult.ok();
  }

  @override
  Future<EditResult> deactivate({Uint8List? grant}) async {
    disconnects++;
    return const EditResult.ok();
  }

  @override
  Future<EditResult> start() async {
    vpnStarts++;
    return const EditResult.ok();
  }

  @override
  Future<String> config(String id) async => '''
[Interface]
PrivateKey = YWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWE=
Address = 10.0.0.2/32
DNS = 1.1.1.1

[Peer]
PublicKey = YmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmJiYmI=
Endpoint = 203.0.113.10:51820
AllowedIPs = 0.0.0.0/0
''';
}

Future<void> _pumpUpstreams(WidgetTester tester, _UpstreamTestRepo repo) async {
  final router = _router('/network/upstreams');
  addTearDown(router.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [networkRepoProvider.overrideWithValue(repo)],
      child: MaterialApp.router(routerConfig: router),
    ),
  );
  await tester.pump();
}

GoRouter _router(String location) {
  return GoRouter(initialLocation: location, routes: networkRoutes);
}

void main() {
  testWidgets('imported upstreams are listed with their endpoint', (
    tester,
  ) async {
    final repo = _UpstreamTestRepo(
      tunnels: [
        UpstreamRow(
          id: 'surf',
          name: 'Surfshark',
          endpoint: '203.0.113.10:51820',
          active: true,
        ),
        UpstreamRow(
          id: 'office',
          name: 'Office',
          endpoint: '198.51.100.4:51820',
          active: false,
        ),
      ],
    );
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    expect(find.text('Surfshark'), findsOneWidget);
    expect(find.text('203.0.113.10:51820'), findsOneWidget);
    expect(find.text('Office'), findsOneWidget);
    expect(find.text('No tunnels imported yet'), findsNothing);
    expect(find.text('Selected'), findsOneWidget);
    expect(find.text('No upstream'), findsOneWidget);
  });

  testWidgets('selecting an upstream while VPN is off does not start it', (
    tester,
  ) async {
    final repo = _UpstreamTestRepo(
      selectedId: '',
      vpnRunning: false,
      tunnels: [
        UpstreamRow(
          id: 'surf',
          name: 'Surfshark',
          endpoint: '203.0.113.10:51820',
          active: false,
        ),
      ],
    );
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    expect(find.text('Select'), findsOneWidget);
    await tester.tap(find.text('Select'));
    await tester.pumpAndSettle();

    expect(repo.starts, 1);
    expect(repo.vpnStarts, 0);
  });

  testWidgets('selecting no upstream disconnects the active tunnel', (
    tester,
  ) async {
    final repo = _UpstreamTestRepo(
      tunnels: [
        UpstreamRow(
          id: 'surf',
          name: 'Surfshark',
          endpoint: '203.0.113.10:51820',
          active: true,
        ),
      ],
    );
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    await tester.tap(find.text('No upstream'));
    await tester.pumpAndSettle();

    expect(repo.disconnects, 1);
  });

  testWidgets('an empty list says to add one', (tester) async {
    final repo = _UpstreamTestRepo(tunnels: []);
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    expect(find.text('No tunnels imported yet'), findsOneWidget);
    expect(
      find.text('Add a WireGuard, OpenVPN, or Tor tunnel'),
      findsOneWidget,
    );
  });

  testWidgets('choose files names the formats it takes', (tester) async {
    final repo = _UpstreamTestRepo(tunnels: []);
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    expect(
      find.text('A .conf file, or a .zip of .conf files, or a .ovpn file'),
      findsNothing,
    );
    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle();
    expect(
      find.text('A .conf file, or a .zip of .conf files, or a .ovpn file'),
      findsOneWidget,
    );
  });

  testWidgets('edit button opens the editor', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final repo = _UpstreamTestRepo(
      tunnels: [
        UpstreamRow(
          id: 'surf',
          name: 'Surfshark',
          endpoint: '203.0.113.10:51820',
          active: true,
        ),
      ],
    );
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    await tester.tap(find.text('Edit'));
    await tester.pumpAndSettle(const Duration(seconds: 2));
    expect(
      find.descendant(
        of: find.byType(UpstreamEditorSheet),
        matching: find.text('Edit Upstream'),
      ),
      findsOneWidget,
    );
  });

  testWidgets('add button opens the editor', (tester) async {
    final repo = _UpstreamTestRepo(tunnels: []);
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle(const Duration(seconds: 2));
    expect(
      find.descendant(
        of: find.byType(UpstreamEditorSheet),
        matching: find.text('Add Upstream'),
      ),
      findsOneWidget,
    );
    final sheet = tester.widget<Material>(
      find
          .descendant(
            of: find.byType(UpstreamEditorSheet),
            matching: find.byType(Material),
          )
          .first,
    );
    expect(sheet.color, LockinPalette.light.surface);
    expect(sheet.color, isNot(Colors.transparent));
  });

  testWidgets('add upstream can switch to an OpenVPN profile', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final repo = _UpstreamTestRepo(tunnels: []);
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle(const Duration(seconds: 2));
    expect(find.text('Private key'), findsOneWidget);
    expect(find.text('CA certificate'), findsNothing);

    await tester.tap(
      find.descendant(
        of: find.byType(UpstreamEditorSheet),
        matching: find.text('OpenVPN'),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('Remote'), findsOneWidget);
    expect(find.text('CA certificate'), findsOneWidget);
    expect(find.text('Client key'), findsOneWidget);
    expect(find.text('Private key'), findsNothing);
    expect(
      find.text('Server, port, and keys. A .ovpn file works too.'),
      findsOneWidget,
    );
  });

  testWidgets('a selected tunnel is not called Connected', (tester) async {
    final repo = _UpstreamTestRepo(
      vpnRunning: true,
      tunnels: [
        UpstreamRow(
          id: 'surf',
          name: 'Surfshark',
          endpoint: '203.0.113.10:51820',
          active: true,
        ),
      ],
    );
    await _pumpUpstreams(tester, repo);
    await tester.pumpAndSettle();

    expect(find.text('Selected'), findsOneWidget);
    expect(find.text('Connected'), findsNothing);
    expect(find.text('WireGuard'), findsNothing);
  });

  testWidgets('protocol and link badges use the values they were given', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const UpstreamListScreen(
          view: UpstreamListView(
            vpnRunning: true,
            tunnels: [
              UpstreamRow(
                id: 'surf',
                name: 'Surfshark',
                endpoint: '203.0.113.10:51820',
                active: true,
                protocol: UpstreamProtocol.wireGuard,
                link: UpstreamLink.connected,
              ),
              UpstreamRow(
                id: 'ovpn',
                name: 'Office',
                endpoint: '198.51.100.4:1194',
                active: false,
                protocol: UpstreamProtocol.openVpn,
                link: UpstreamLink.failed,
              ),
            ],
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('WireGuard'), findsOneWidget);
    expect(find.text('Connected'), findsOneWidget);
    expect(find.text('Selected'), findsNothing);
    expect(find.text('OpenVPN'), findsOneWidget);
    expect(find.text('Failed'), findsOneWidget);
  });

  testWidgets('network home does not say the list is WireGuard only', (
    tester,
  ) async {
    await tester.binding.setSurfaceSize(const Size(800, 2400));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const NetworkHomeScreen(
          view: NetworkHomeView(
            up: true,
            activeName: 'Office',
            endpoint: '198.51.100.4:1194',
            modeLabel: 'Full VPN',
            upstreamConnected: false,
            degradedReason: '',
            privateDnsDegraded: false,
            lockdown: false,
            traffic: [],
            headline: 'Starting networking',
            pill: 'Starting',
            protocol: UpstreamProtocol.openVpn,
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Import or switch a tunnel'), findsOneWidget);
    expect(find.text('Import or switch a WireGuard tunnel'), findsNothing);
    expect(find.text('OpenVPN'), findsOneWidget);
    expect(find.text('Starting'), findsOneWidget);
    expect(find.text('Connected'), findsNothing);
  });
}
