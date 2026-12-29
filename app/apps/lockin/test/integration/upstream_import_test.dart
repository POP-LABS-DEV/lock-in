import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/edit_result.dart';
import 'package:lockin/data/providers.dart';
import 'package:lockin/device_api.g.dart';
import 'package:lockin/network/upstreams_page.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../fakes/repo_fakes.dart';

const _picker = MethodChannel('chrisalexanderpop.lockin.app/wg');

const _ovpn = 'client\ndev tun\nproto udp\nremote 192.0.2.2 1194\n';

class _ImportRepo extends FakeNetworkRepo {
  String? openVpn;
  List<String> fileNames = [];

  @override
  Future<EditResult> importOpenVpn(String rawOvpn, {Uint8List? grant}) async {
    openVpn = rawOvpn;
    return const EditResult.ok();
  }

  @override
  Future<EditResult> importFiles(List<WgFile> files, {Uint8List? grant}) async {
    fileNames = [for (final file in files) file.name];
    return const EditResult.ok();
  }
}

void main() {
  testWidgets('Add upstream button is present', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [networkRepoProvider.overrideWithValue(FakeNetworkRepo())],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const UpstreamsPage(),
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Add upstream'), findsOneWidget);
  });

  testWidgets('Choose files appears in add modal', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(
      ProviderScope(
        overrides: [networkRepoProvider.overrideWithValue(FakeNetworkRepo())],
        child: MaterialApp(
          theme: LockinTheme.dark(),
          home: const UpstreamsPage(),
        ),
      ),
    );
    await tester.pump();

    await tester.tap(find.text('Add upstream'));
    await tester.pumpAndSettle(const Duration(seconds: 2));

    expect(find.text('Choose files instead'), findsOneWidget);
    expect(
      find.text('A .conf file, or a .zip of .conf files, or a .ovpn file'),
      findsOneWidget,
    );
    expect(find.text('Choose files'), findsNothing);
  });

  test('a .ovpn name imports as OpenVPN even when the bytes are empty', () {
    expect(pickedFileIsOpenVpn('home.ovpn', Uint8List(0)), isTrue);
    expect(pickedFileIsOpenVpn('HOME.OVPN', Uint8List(0)), isTrue);
  });

  test('a downloads document id uses the profile text', () {
    final bytes = Uint8List.fromList(_ovpn.codeUnits);
    expect(pickedFileIsOpenVpn('msf:44', bytes), isTrue);
    expect(pickedFileIsOpenVpn('config', bytes), isTrue);
    expect(
      pickedFileIsOpenVpn(
        'office.conf',
        Uint8List.fromList('[Peer]\n'.codeUnits),
      ),
      isFalse,
    );
    expect(
      pickedFileIsOpenVpn('configs.zip', Uint8List.fromList([80, 75, 3, 4])),
      isFalse,
    );
  });

  testWidgets('picking a .ovpn file imports it as OpenVPN', (tester) async {
    final repo = _ImportRepo();
    await _pumpChooser(tester, repo);
    _stubPick([
      {'name': 'home.ovpn', 'bytes': Uint8List.fromList(_ovpn.codeUnits)},
    ]);

    await tester.tap(find.text('Choose files instead'));
    await tester.pumpAndSettle(const Duration(seconds: 2));

    expect(repo.openVpn, _ovpn);
    expect(repo.fileNames, isEmpty);
  });

  testWidgets('a picked .conf still imports as WireGuard', (tester) async {
    final repo = _ImportRepo();
    await _pumpChooser(tester, repo);
    _stubPick([
      {
        'name': 'office.conf',
        'bytes': Uint8List.fromList('[Interface]\n'.codeUnits),
      },
    ]);

    await tester.tap(find.text('Choose files instead'));
    await tester.pumpAndSettle(const Duration(seconds: 2));

    expect(repo.openVpn, isNull);
    expect(repo.fileNames, ['office.conf']);
  });

  testWidgets('a document id with OpenVPN text imports as OpenVPN', (
    tester,
  ) async {
    final repo = _ImportRepo();
    await _pumpChooser(tester, repo);
    _stubPick([
      {'name': 'msf:44', 'bytes': Uint8List.fromList(_ovpn.codeUnits)},
    ]);

    await tester.tap(find.text('Choose files instead'));
    await tester.pumpAndSettle(const Duration(seconds: 2));

    expect(repo.openVpn, _ovpn);
    expect(repo.fileNames, isEmpty);
  });
}

Future<void> _pumpChooser(WidgetTester tester, _ImportRepo repo) async {
  tester.view.physicalSize = const Size(800, 2200);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);

  await tester.pumpWidget(
    ProviderScope(
      overrides: [networkRepoProvider.overrideWithValue(repo)],
      child: MaterialApp(
        theme: LockinTheme.dark(),
        home: const UpstreamsPage(),
      ),
    ),
  );
  await tester.pump();
  await tester.tap(find.text('Add upstream'));
  await tester.pumpAndSettle(const Duration(seconds: 2));
  await tester.ensureVisible(find.text('Choose files instead'));
}

void _stubPick(List<Map<String, Object>> files) {
  TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
      .setMockMethodCallHandler(_picker, (call) async {
        expect(call.method, 'pickFiles');
        return files;
      });
  addTearDown(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(_picker, null);
  });
}
