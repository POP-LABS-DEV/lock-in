import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets('the clock opens and the picked minute is saved', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final saved = <NightDraft>[];
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NightEditorScreen(onSave: saved.add),
      ),
    );
    await tester.pump();

    await tester.tap(find.byKey(const ValueKey('lights-out')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.byType(TimePickerDialog), findsOneWidget);

    await tester.tap(find.byIcon(Icons.keyboard_outlined));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    final clockFields = find.descendant(
      of: find.byType(TimePickerDialog),
      matching: find.byType(TextField),
    );
    expect(clockFields, findsNWidgets(2));
    await tester.enterText(clockFields.at(0), '09');
    await tester.enterText(clockFields.at(1), '17');
    await tester.tap(find.text('OK'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));

    expect(find.text('9:17 pm'), findsOneWidget);
    expect(find.text('8 pm'), findsOneWidget);
    expect(find.text('11 pm'), findsOneWidget);

    expect(find.byType(DigitField), findsNothing);
  });

  testWidgets('the wind down picker warns before lights out', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final saved = <NightDraft>[];
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NightEditorScreen(
          draft: const NightDraft(windDown: 5),
          onSave: saved.add,
        ),
      ),
    );
    await tester.pump();

    expect(
      find.textContaining('A lights-out warning 5 minutes before 9:00 pm.'),
      findsOneWidget,
    );

    await _selectPickerValue(tester, 'Off – 60 min', 20 / 60);
    await tester.pump();

    expect(
      find.textContaining('A lights-out warning 20 minutes before 9:00 pm.'),
      findsOneWidget,
    );
    expect(
      find.textContaining('stay blocked from 9:00 pm to 7:00 am'),
      findsOneWidget,
    );

    await tester.tap(find.text('Save night'));
    await tester.pump();

    expect(saved.single.windDown, 20);
  });

  testWidgets('a night with no wind down only says the block', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NightEditorScreen(
          draft: const NightDraft(windDown: 0),
          onSave: (_) {},
        ),
      ),
    );
    await tester.pump();

    expect(
      find.text(
        'Apps that are not allowed stay blocked from 9:00 pm to 7:00 am.',
      ),
      findsOneWidget,
    );
    expect(find.textContaining('warning'), findsNothing);
  });

  testWidgets('the pass picker saves a tapped count', (tester) async {
    tester.view.physicalSize = const Size(800, 2200);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final saved = <NightDraft>[];
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NightEditorScreen(onSave: saved.add),
      ),
    );
    await tester.pump();

    await _selectPickerValue(tester, 'Off – 15', 3 / 15);
    await tester.pump();
    await tester.tap(find.text('Save night'));
    await tester.pump();

    expect(saved.single.passes, 3);
  });

  testWidgets('saved confirmation notice renders in the footer and dismisses', (
    tester,
  ) async {
    var dismissed = 0;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: NightEditorScreen(
          notice: 'Night Contract saved.',
          onDismissNotice: () => dismissed += 1,
          onSave: (_) {},
        ),
      ),
    );
    await tester.pump();

    expect(find.byKey(const Key('night-saved-banner')), findsOneWidget);
    expect(find.text('Night Contract saved.'), findsOneWidget);
    await tester.tap(find.byTooltip('Dismiss'));
    await tester.pump();
    expect(dismissed, 1);
  });
}

Future<void> _selectPickerValue(
  WidgetTester tester,
  String rangeLabel,
  double fraction,
) async {
  final picker = find.ancestor(
    of: find.text(rangeLabel),
    matching: find.byType(ValuePicker<int>),
  );
  final slider = find
      .descendant(of: picker, matching: find.byType(Slider))
      .first;
  final rect = tester.getRect(slider);
  await tester.tapAt(
    Offset(rect.left + 16 + (rect.width - 32) * fraction, rect.center.dy),
  );
}
