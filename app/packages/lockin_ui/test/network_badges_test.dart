import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('a selected tunnel is not called Connected', (tester) async {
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
              ),
            ],
          ),
        ),
      ),
    );
    await tester.pump();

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
    expect(find.text('Add a WireGuard, OpenVPN, or Tor tunnel'), findsNothing);
  });

  testWidgets('network home does not say the list is WireGuard only', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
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

  testWidgets('Tor is a row when the home can open it', (tester) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NetworkHomeScreen(
          view: const NetworkHomeView(
            up: false,
            activeName: '',
            endpoint: '',
            modeLabel: 'Full VPN',
            upstreamConnected: false,
            degradedReason: '',
            privateDnsDegraded: false,
            lockdown: false,
            traffic: [],
          ),
          onTor: () {},
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Tor'), findsOneWidget);
    expect(
      find.text('Configure built-in Tor upstream & bridges'),
      findsOneWidget,
    );
  });

  testWidgets('TailSocks excepted is not a Tailscale VPN session', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const NetworkHomeScreen(
          view: NetworkHomeView(
            up: true,
            activeName: 'Office',
            endpoint: '203.0.113.10:51820',
            modeLabel: 'Full VPN',
            upstreamConnected: true,
            degradedReason: '',
            privateDnsDegraded: false,
            lockdown: false,
            traffic: [],
            tailsocksLabel: 'Excepted',
            showTailsocks: true,
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('TailSocks'), findsOneWidget);
    expect(find.text('Excepted'), findsOneWidget);
    expect(
      find.text('Userspace path on this phone. Not the Tailscale VPN.'),
      findsOneWidget,
    );
    expect(find.text('Connected'), findsNothing);
  });

  testWidgets('TailSocks stays hidden when the package is not installed', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: const NetworkHomeScreen(
          view: NetworkHomeView(
            up: true,
            activeName: 'Office',
            endpoint: '203.0.113.10:51820',
            modeLabel: 'Full VPN',
            upstreamConnected: true,
            degradedReason: '',
            privateDnsDegraded: false,
            lockdown: false,
            traffic: [],
            tailsocksLabel: 'Excepted',
          ),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('TailSocks'), findsNothing);
    expect(find.text('Speed Test'), findsOneWidget);
  });

  testWidgets('the force slot switch reports the new value', (tester) async {
    tester.view.physicalSize = const Size(800, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    var forced = false;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NetworkHomeScreen(
          view: const NetworkHomeView(
            up: false,
            activeName: '',
            endpoint: '',
            modeLabel: 'Full VPN',
            upstreamConnected: false,
            degradedReason: '',
            privateDnsDegraded: false,
            lockdown: false,
            traffic: [],
          ),
          onForceSlot: (on) => forced = on,
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Force the VPN slot'), findsOneWidget);
    final slotRow = find.ancestor(
      of: find.text('Force the VPN slot'),
      matching: find.byType(Row),
    );
    await tester.tap(
      find.descendant(of: slotRow, matching: find.byType(Switch)),
    );
    await tester.pump();
    expect(forced, isTrue);
  });
}
