import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _instagram = SocialAppPackOption(
  extensionId: 'lock-in.extension.social.instagram',
  displayName: 'Instagram',
  appIds: ['com.instagram.android'],
  surfaces: [
    SocialAppSurfaceChoice(key: 'comments', label: 'Comments', group: 'Feed'),
    SocialAppSurfaceChoice(key: 'reels', label: 'Reels', group: 'Stories'),
  ],
);

void main() {
  testWidgets('in-app blocking stays off until the user picks a surface', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    BasicRuleModel? saved;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: BasicRuleEditorScreen(
          initialModel: const BasicRuleModel(
            title: 'Instagram',
            enabled: false,
            targets: [
              BasicTargetItem(
                id: 'com.instagram.android',
                label: 'Instagram',
                extensionId: 'lock-in.extension.social.instagram',
              ),
            ],
          ),
          metadata: const RuleEditorMetadata(socialPacks: [_instagram]),
          onSave: (model) => saved = model,
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Entire app'), findsOneWidget);
    expect(find.text('This rule is off until you turn it on.'), findsOneWidget);
    expect(find.text('Comments'), findsNothing);
    expect(find.text('In-app blocking'), findsOneWidget);

    final flag = find.ancestor(
      of: find.text('In-app blocking'),
      matching: find.byType(Row),
    );
    await tester.tap(find.descendant(of: flag, matching: find.byType(Switch)));
    await tester.pump();

    expect(find.text('Choose surfaces'), findsOneWidget);
    expect(find.text('Comments'), findsOneWidget);
    await tester.tap(find.text('Comments'));
    await tester.pump();
    expect(find.text('1 surface'), findsOneWidget);

    await tester.tap(find.text('Save Rule'));
    await tester.pump();

    expect(saved?.enabled, isFalse);
    expect(saved?.targets.single.inAppBlocking, isTrue);
    expect(saved?.targets.single.selectedSurfaces, ['comments']);
    expect(saved?.targets.single.extensionId, _instagram.extensionId);
  });
}
