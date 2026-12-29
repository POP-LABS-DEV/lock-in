import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  testWidgets(
    'PrivacySecurityScreen explains relay encryption and verification',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(390, 2600));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      var legalOpened = false;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: PrivacySecurityScreen(
            relayStatusTitle: 'Key shares stay on this phone',
            relayStatusDetail: 'Sync envelopes are end-to-end encrypted.',
            relayStatusBadge: 'Encrypted',
            deviceId: 'fln7vcwny5xcmfk3y5rao4geem',
            onOpenLegal: () => legalOpened = true,
          ),
        ),
      );
      await tester.pump();

      expect(find.text('Data & Relay Security'), findsOneWidget);
      expect(find.text('End-to-End Encrypted'), findsOneWidget);
      expect(find.text('Key shares stay on this phone'), findsOneWidget);
      expect(find.text('fln7vcwny5xcmfk3y5rao4geem'), findsOneWidget);
      expect(find.text('HOW THE RELAY WORKS'), findsOneWidget);
      expect(find.text('Locked Before It Leaves'), findsOneWidget);
      expect(find.text('NEVER SEEN BY THE RELAY'), findsOneWidget);

      await tester.scrollUntilVisible(
        find.text('MINIMAL METADATA THE RELAY HANDLES'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('MINIMAL METADATA THE RELAY HANDLES'), findsOneWidget);

      await tester.scrollUntilVisible(
        find.text('Compare Your 20-Digit Buddy Safety Number'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('HOW YOU CAN VERIFY IT'), findsOneWidget);
      expect(
        find.text('Compare Your 20-Digit Buddy Safety Number'),
        findsOneWidget,
      );

      await tester.scrollUntilVisible(
        find.text('Privacy Policy, Terms & Licenses'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Privacy Policy, Terms & Licenses'));
      await tester.pump();
      expect(legalOpened, isTrue);
    },
  );

  testWidgets(
    'LegalScreen switches between Privacy Policy, Terms, and Licenses',
    (tester) async {
      await tester.binding.setSurfaceSize(const Size(390, 1400));
      addTearDown(() => tester.binding.setSurfaceSize(null));
      var securityOpened = false;
      var licensesOpened = false;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: LegalScreen(
            appVersion: '2.0.0',
            onOpenSecurity: () => securityOpened = true,
            onShowThirdPartyLicenses: () => licensesOpened = true,
          ),
        ),
      );
      await tester.pump();

      expect(find.text('Privacy & Legal'), findsOneWidget);
      expect(find.text('1. Overview & No-Account Identity'), findsOneWidget);

      await tester.tap(find.text('How the Relay & Encryption Work'));
      await tester.pump();
      expect(securityOpened, isTrue);

      await tester.tap(find.text('Terms'));
      await tester.pump();
      expect(find.text('1. Purpose of Lock-In'), findsOneWidget);
      expect(
        find.text('3. Device Protection, Lockouts & Recovery'),
        findsOneWidget,
      );

      await tester.tap(find.text('Licenses'));
      await tester.pump();
      expect(find.text('GNU AGPL v3.0'), findsWidgets);
      expect(find.text('Version 2.0.0'), findsOneWidget);

      await tester.scrollUntilVisible(
        find.text('Open-Source Package Licenses'),
        200,
        scrollable: find.byType(Scrollable).first,
      );
      await tester.tap(find.text('Open-Source Package Licenses'));
      await tester.pump();
      expect(licensesOpened, isTrue);
    },
  );

  testWidgets(
    'FirstOpenScreen shows privacy link only when callback is provided',
    (tester) async {
      var tapped = false;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: FirstOpenScreen(
            points: const [],
            steps: const [FirstOpenStep(title: 'Step', body: 'Body')],
            onStart: () {},
            onOpenPrivacy: () => tapped = true,
          ),
        ),
      );
      await tester.pump();

      final link = find.text('Privacy Policy & How Data Is Protected');
      expect(link, findsOneWidget);
      await tester.tap(link);
      await tester.pump();
      expect(tapped, isTrue);
    },
  );
}
