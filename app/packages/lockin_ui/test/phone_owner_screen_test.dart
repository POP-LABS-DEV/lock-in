import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _checks = [
  PhoneOwnerCheck(
    title: 'USB debugging',
    detail: 'This computer is allowed.',
    ok: true,
  ),
  PhoneOwnerCheck(
    title: 'Lock-In',
    detail: 'The production app is on the phone.',
    ok: true,
  ),
  PhoneOwnerCheck(title: 'Users', detail: 'Only the main user.', ok: true),
  PhoneOwnerCheck(
    title: 'Accounts',
    detail: 'No accounts on the phone.',
    ok: true,
  ),
  PhoneOwnerCheck(
    title: 'Device owner',
    detail: 'No device owner yet.',
    ok: true,
  ),
];

Future<void> _pump(WidgetTester tester, Widget child) async {
  await tester.binding.setSurfaceSize(const Size(390, 2400));
  addTearDown(() => tester.binding.setSurfaceSize(null));
  await tester.pumpWidget(MaterialApp(theme: LockinTheme.dark(), home: child));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('a ready phone can be set and accounts stay put', (tester) async {
    var set = 0;
    await _pump(
      tester,
      PhoneOwnerScreen(
        onBack: () {},
        status: 'This phone is ready.',
        statusOk: true,
        phones: const [
          PhoneOwnerChoice(
            serial: 'TESTSERIAL0001',
            label: 'Pixel 8 Pro',
            stateLabel: 'Ready',
            selected: true,
            ready: true,
          ),
        ],
        checks: _checks,
        buttonLabel: 'Set device owner',
        onSetOwner: () => set += 1,
        onRefresh: () {},
      ),
    );

    expect(find.text('This phone is ready.'), findsOneWidget);
    expect(find.text('Pixel 8 Pro'), findsOneWidget);
    expect(
      find.textContaining('leaves accounts and Private Space'),
      findsOneWidget,
    );
    expect(find.textContaining('pm clear'), findsNothing);
    expect(find.textContaining('factory reset'), findsNothing);
    await tester.tap(find.widgetWithText(FilledButton, 'Set device owner'));
    expect(set, 1);
  });

  testWidgets('accounts keep the button off', (tester) async {
    await _pump(
      tester,
      PhoneOwnerScreen(
        onBack: () {},
        status: 'Remove the Google account on the phone, then look again.',
        phones: const [
          PhoneOwnerChoice(
            serial: 'TESTSERIAL0001',
            label: 'Pixel 8 Pro',
            stateLabel: 'Ready',
            selected: true,
            ready: true,
          ),
        ],
        checks: const [
          PhoneOwnerCheck(
            title: 'Accounts',
            detail: 'Remove the Google account on the phone, then look again. Add it back after device owner is set.',
            ok: false,
          ),
        ],
        buttonLabel: 'Set device owner',
      ),
    );

    expect(find.textContaining('Google account'), findsWidgets);
    final button = tester.widget<FilledButton>(
      find.widgetWithText(FilledButton, 'Set device owner'),
    );
    expect(button.onPressed, isNull);
  });

  testWidgets('an owner that is already set offers the repair grant', (
    tester,
  ) async {
    await _pump(
      tester,
      PhoneOwnerScreen(
        onBack: () {},
        status: 'Lock-In is device owner on this phone.',
        statusOk: true,
        phones: const [
          PhoneOwnerChoice(
            serial: 'TESTSERIAL0001',
            label: 'Pixel 8 Pro',
            stateLabel: 'Ready',
            selected: true,
            ready: true,
          ),
        ],
        checks: const [
          PhoneOwnerCheck(
            title: 'Device owner',
            detail: 'Lock-In is device owner.',
            ok: true,
            value: 'On',
          ),
        ],
        buttonLabel: 'Grant accessibility repair',
        onSetOwner: () {},
      ),
    );

    expect(find.text('On'), findsOneWidget);
    expect(find.text('Grant accessibility repair'), findsOneWidget);
  });

  testWidgets('Shizuku sits beside device owner and can be started', (
    tester,
  ) async {
    var started = 0;
    await _pump(
      tester,
      PhoneOwnerScreen(
        onBack: () {},
        status: 'Lock-In is device owner on this phone.',
        statusOk: true,
        phones: const [
          PhoneOwnerChoice(
            serial: 'TESTSERIAL0001',
            label: 'Pixel 11 Pro',
            stateLabel: 'Ready',
            selected: true,
            ready: true,
          ),
        ],
        buttonLabel: 'Device owner is set',
        shizuku: const [
          PhoneOwnerCheck(
            title: 'Shizuku service',
            detail: 'The Shizuku service is not running.',
            ok: false,
          ),
        ],
        shizukuLabel: 'Start Shizuku',
        onShizuku: () => started += 1,
      ),
    );

    expect(find.text('SHIZUKU'), findsOneWidget);
    expect(
      find.textContaining('Namida and Download Protection'),
      findsOneWidget,
    );
    await tester.tap(find.widgetWithText(FilledButton, 'Start Shizuku'));
    expect(started, 1);
  });
}
