import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/main.dart';

void main() {
  testWidgets('the rules puzzle button opens extensions', (tester) async {
    await tester.binding.setSurfaceSize(const Size(800, 1800));
    addTearDown(() => tester.binding.setSurfaceSize(null));
    await tester.pumpWidget(const ProviderScope(child: LockinApp()));
    await tester.pumpAndSettle();

    expect(find.text('Rules'), findsWidgets);
    await tester.tap(find.byTooltip('Extensions'));
    await tester.pumpAndSettle();

    expect(find.text('Extensions'), findsWidgets);
    expect(find.text('Rules'), findsNothing);
  });
}
