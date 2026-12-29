import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _igExtId = 'lock-in.extension.social.instagram';

SocialAppPackOption _sampleInstagramPack() => const SocialAppPackOption(
  extensionId: _igExtId,
  displayName: 'Instagram',
  supportsHide: true,
  supportsRedirect: true,
  redirectChoices: [SocialAppChoice(key: 'direct', label: 'Direct Messages')],
  surfaces: [
    SocialAppSurfaceChoice(
      key: 'non_dm',
      label: 'Everything except DMs',
      group: 'Feed & Discovery',
      supportsRedirect: true,
    ),
    SocialAppSurfaceChoice(
      key: 'home_feed',
      label: 'Home Feed',
      group: 'Feed & Discovery',
    ),
    SocialAppSurfaceChoice(
      key: 'explore',
      label: 'Explore Grid',
      group: 'Feed & Discovery',
    ),
    SocialAppSurfaceChoice(
      key: 'reels',
      label: 'Reels Tab',
      group: 'Stories & Reels',
      supportsRedirect: true,
    ),
    SocialAppSurfaceChoice(
      key: 'stories',
      label: 'Stories Viewer',
      group: 'Stories & Reels',
    ),
    SocialAppSurfaceChoice(
      key: 'other_profile',
      label: 'Other Accounts',
      group: 'Profiles',
    ),
    SocialAppSurfaceChoice(
      key: 'direct_inbox',
      label: 'DM Inbox List',
      group: 'Direct Messages',
      supportsHide: true,
    ),
    SocialAppSurfaceChoice(
      key: 'direct_thread',
      label: 'DM Conversations',
      group: 'Direct Messages',
    ),
    SocialAppSurfaceChoice(
      key: 'notifications',
      label: 'Notifications Feed',
      group: 'Notifications & Follow Requests',
      supportsHide: true,
    ),
    SocialAppSurfaceChoice(
      key: 'follow_requests',
      label: 'Follow Requests',
      group: 'Notifications & Follow Requests',
    ),
    SocialAppSurfaceChoice(
      key: 'reels_button',
      label: 'Reels Tab Button',
      group: 'UI Elements to Hide',
      supportsHide: true,
    ),
  ],
  notificationCategories: [
    SocialAppChoice(key: 'follow_requests', label: 'Follow Requests'),
    SocialAppChoice(key: 'direct_message', label: 'Direct Messages'),
    SocialAppChoice(key: 'likes', label: 'Likes & Views'),
  ],
);

void main() {
  testWidgets(
    'SocialAppCard presets unlock Hide & Redirect and save exceptions',
    (tester) async {
      tester.view.physicalSize = const Size(1080, 2400);
      tester.view.devicePixelRatio = 2.0;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);

      RuleDraft? saved;
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: RuleEditorScreen(
            draft: const RuleDraft(when: 0, action: 'launch'),
            socialPacks: [_sampleInstagramPack()],
            onSave: (draft) => saved = draft,
          ),
        ),
      );
      await tester.pumpAndSettle();

      final listScroll = find.byType(Scrollable).first;

      // Expand the collapsible Instagram controls card.
      final cardHeader = find.text('INSTAGRAM CONTROLS');
      await tester.scrollUntilVisible(cardHeader, 200, scrollable: listScroll);
      await tester.tap(cardHeader);
      await tester.pumpAndSettle();

      // Select preset: Follow Requests only.
      final frPreset = find.byKey(const Key('preset-follow-requests'));
      await tester.scrollUntilVisible(frPreset, 200, scrollable: listScroll);
      await tester.tap(frPreset);
      await tester.pumpAndSettle();

      // Add an allowed account (@alice).
      Future<void> scrollToCenter(Finder target) async {
        await tester.scrollUntilVisible(target, 200, scrollable: listScroll);
        await Scrollable.ensureVisible(tester.element(target), alignment: 0.5);
        await tester.pumpAndSettle();
      }

      final accountInput = find.byKey(const Key('social-account-input'));
      await scrollToCenter(accountInput);
      await tester.enterText(accountInput, '@alice');
      await tester.tap(find.byKey(const Key('social-account-add')));
      await tester.pumpAndSettle();

      // Add an allowed DM thread (Mom).
      final dmInput = find.byKey(const Key('social-dm-input'));
      await scrollToCenter(dmInput);
      await tester.enterText(dmInput, 'Mom');
      await tester.tap(find.byKey(const Key('social-dm-add')));
      await tester.pumpAndSettle();

      // Toggle a push notification category ("Direct Messages").
      final notifDm = find.byKey(const ValueKey('social-notif-direct_message'));
      await scrollToCenter(notifDm);
      await tester.tap(notifDm);
      await tester.pumpAndSettle();

      // Hide part of it and Redirect should now both be unlocked in ActionCard.
      final redirectTile = find.text('Open another app');
      await scrollToCenter(redirectTile);
      expect(find.text('Hide part of it'), findsAtLeastNWidgets(1));
      expect(redirectTile, findsOneWidget);

      // Save the rule and verify the produced draft.
      final saveButton = find.text('Save rule');
      await tester.tap(saveButton);
      await tester.pumpAndSettle();

      expect(saved, isNotNull);
      expect(saved!.action, 'hide');
      expect(
        saved!.targets.map((t) => '${t.kind}:${t.package}'),
        containsAll([
          'surface:notifications_activity',
          'notif_category:likes',
          'notif_category:direct_message',
        ]),
      );
      expect(
        saved!.socialAppExceptions.map((e) => '${e.kind}:${e.package}'),
        containsAll([
          'surface:follow_requests',
          'profile:alice',
          'story_author:alice',
          'dm_thread:Mom',
        ]),
      );
    },
  );

  testWidgets(
    'ExtensionDetailSheet shows Instagram capability pills and Create Rule CTA',
    (tester) async {
      var created = false;
      const row = ExtensionRow(
        id: _igExtId,
        name: 'Instagram',
        version: '0.2.0',
        origin: 'Catalog',
        classLabel: 'Social',
        description:
            'Granular Instagram surfaces, accounts, DMs, and push alerts.',
        removable: true,
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: LockinTheme.dark(),
          home: Scaffold(
            body: Stack(
              fit: StackFit.expand,
              children: [
                ExtensionDetailSheet(
                  row: row,
                  installed: true,
                  onClose: () {},
                  onRemove: () {},
                  onCreateRule: () => created = true,
                ),
              ],
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('RULE CONTROLS'), findsOneWidget);
      expect(find.text('Accounts'), findsOneWidget);
      expect(find.text('DMs'), findsOneWidget);
      expect(find.text('Push Alerts'), findsOneWidget);
      expect(find.text('Element Hiding'), findsOneWidget);
      expect(find.text('Create Instagram Rule'), findsOneWidget);

      await tester.tap(find.byKey(const Key('create-rule-$_igExtId')));
      await tester.pumpAndSettle();
      expect(created, isTrue);
    },
  );
}
