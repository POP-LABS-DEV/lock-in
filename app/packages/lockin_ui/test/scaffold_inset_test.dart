import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('the title sits below the status bar inset', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.light(),
        home: MediaQuery(
          data: const MediaQueryData(
            size: Size(390, 844),
            padding: EdgeInsets.only(top: 40, bottom: 24),
          ),
          child: const LockinScaffold(
            title: 'Inset title',
            body: SizedBox.shrink(),
            footer: Text('Footer line'),
          ),
        ),
      ),
    );

    expect(tester.getTopLeft(find.text('Inset title')).dy, greaterThan(40));
    expect(
      tester.getBottomLeft(find.text('Footer line')).dy,
      lessThanOrEqualTo(844 - 24),
    );
  });
}
