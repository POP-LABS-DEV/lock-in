import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:alchemist/alchemist.dart';
// goldenTest() calls setUp(loadFonts) once per test. package:test then runs
// every setUp before every test, so a file of N goldens loads the font
// manifest N² times and the engine keeps each copy. Swallow that setUp and
// load the manifest once for the file.
// ignore: implementation_imports
import 'package:alchemist/src/golden_test_adapter.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _loadMonospaceFont() async {
  const candidates = [
    '/usr/share/fonts/noto/NotoSansMono-Regular.ttf',
    '/usr/share/fonts/TTF/DejaVuSansMono.ttf',
    '/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf',
  ];
  for (final path in candidates) {
    final file = File(path);
    if (!file.existsSync()) continue;
    final bytes = await file.readAsBytes();
    final loader = FontLoader('monospace')
      ..addFont(Future.value(ByteData.sublistView(bytes)));
    await loader.load();
    return;
  }
}

Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  setUpFn = (ValueGetter<dynamic> callback) {};
  setUpAll(() async {
    await loadFonts();
    await _loadMonospaceFont();
    RenderErrorBox.textStyle = ui.TextStyle(fontFamily: 'Roboto');
  });

  final background = LockinPalette.dark.background;
  return AlchemistConfig.runWithConfig(
    config: AlchemistConfig(
      theme: LockinTheme.dark(),
      ciGoldensConfig: const CiGoldensConfig(enabled: false),
      platformGoldensConfig: const PlatformGoldensConfig(),
      goldenTestTheme: GoldenTestTheme(
        backgroundColor: background,
        borderColor: background,
        padding: EdgeInsets.zero,
        nameTextStyle: TextStyle(fontSize: 1, height: 0, color: background),
      ),
    ),
    run: testMain,
  );
}
