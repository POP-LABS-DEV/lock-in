import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

Future<void> _pump(WidgetTester tester, Widget child) {
  return tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
}

void main() {
  testWidgets('each group header shows the count picked', (tester) async {
    await _pump(tester, _list(const {'nfc'}));

    expect(find.text('UNLOCK WAYS'), findsOneWidget);
    expect(find.text('1 OF 2'), findsOneWidget);
    expect(find.text('PROTECTION WAYS'), findsOneWidget);
    expect(find.text('0 OF 1'), findsOneWidget);
  });

  testWidgets('a tapped row reports its value once', (tester) async {
    final picked = <String>[];
    await _pump(
      tester,
      GroupedCheckList<String>(
        groups: _groups,
        selected: const {'nfc'},
        onToggle: picked.add,
      ),
    );

    await tester.tap(find.text('Device owner'));
    await tester.pumpAndSettle();

    expect(picked, ['owner']);
  });
}

Widget _list(Set<String> selected) => GroupedCheckList<String>(
  groups: _groups,
  selected: selected,
  onToggle: (_) {},
);

const _groups = <CheckGroup<String>>[
  CheckGroup<String>(
    title: 'Unlock ways',
    items: <CheckItem<String>>[
      CheckItem<String>(
        value: 'pass',
        title: 'Passphrase',
        icon: Icons.password_outlined,
      ),
      CheckItem<String>(
        value: 'nfc',
        title: 'NFC tag',
        icon: Icons.nfc_outlined,
      ),
    ],
  ),
  CheckGroup<String>(
    title: 'Protection ways',
    items: <CheckItem<String>>[
      CheckItem<String>(
        value: 'owner',
        title: 'Device owner',
        icon: Icons.admin_panel_settings_outlined,
      ),
    ],
  ),
];
