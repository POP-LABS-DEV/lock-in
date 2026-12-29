import 'package:alchemist/alchemist.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pumpWithImages(WidgetTester tester) async {
  await tester.pump();
  final images = find.byType(Image).evaluate().toList();
  if (images.isNotEmpty) {
    await tester.runAsync(() async {
      for (final element in images) {
        final widget = element.widget as Image;
        await precacheImage(widget.image, element);
      }
    });
  }
  await tester.pump();
  await tester.pump();
}

/// One frame golden. Defaults to a 390px phone frame; pass [width] for desktop slides.
void slideGolden(
  String name,
  Widget child, {
  double width = 390,
  double height = 844,
  bool light = false,
}) {
  goldenTest(
    name,
    fileName: name,
    pumpBeforeTest: _pumpWithImages,
    builder: () => GoldenTestGroup(
      columns: 1,
      children: [
        GoldenTestScenario(
          name: name,
          constraints: BoxConstraints.tightFor(width: width, height: height),
          child: light ? Theme(data: LockinTheme.light(), child: child) : child,
        ),
      ],
    ),
  );
}
