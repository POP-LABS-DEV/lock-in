import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/pack_options.dart';
import 'package:lockin/rules/present.dart';
import 'package:lockin/rules/save_flow.dart';
import 'package:lockin/rules/stored_save.dart';
import 'package:lockin/settings/extension_catalog.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

const _igExtId = 'lock-in.extension.social.instagram';

void main() {
  test('catalog/extensions.json decodes granular Instagram social pack', () {
    final jsonText = File('assets/extensions.json').readAsStringSync();
    final entries = catalogEntries(jsonText);
    final ig = entries.firstWhere((e) => e.manifest.id == _igExtId);

    expect(
      ig.manifest.extensionClass,
      ExtensionClass.EXTENSION_CLASS_SOCIAL_APP,
    );
    expect(
      ig.manifest.selectors.map((s) => s.kind),
      containsAll(<String>[
        'surface',
        'profile',
        'dm_thread',
        'story_author',
        'notif_category',
        'notif_sender',
      ]),
    );
    expect(ig.pack.surfaces.length, greaterThanOrEqualTo(20));
    expect(ig.pack.entityExtractors.length, 3);
    expect(ig.pack.rowHideRules.length, greaterThanOrEqualTo(2));
    expect(ig.pack.notificationPatterns.length, greaterThanOrEqualTo(6));

    final bundle = PolicyBundle(
      extensions: [
        InstalledExtension(
          enabled: true,
          manifest: ig.manifest,
          config: ig.pack.writeToBuffer(),
        ),
      ],
    );
    final socialPacks = socialAppPacksFor(bundle);
    expect(socialPacks, hasLength(1));
    final pack = socialPacks.single;
    expect(pack.extensionId, _igExtId);
    expect(pack.appIds, ['com.instagram.android']);
    expect(pack.supportsHide, isTrue);
    expect(pack.supportsRedirect, isTrue);
    expect(
      pack.notificationCategories.map((c) => c.key),
      contains('follow_requests'),
    );
    expect(
      pack.notificationCategories.map((c) => c.key),
      contains('direct_message'),
    );
    expect(
      pack.surfaces.map((s) => s.key),
      containsAll([
        'reels',
        'stories',
        'other_profile',
        'direct_thread',
        'follow_requests',
      ]),
    );
  });

  test(
    'social Instagram surfaces, exceptions, hide, and redirect round-trip',
    () {
      final draft = RuleDraft(
        id: 'ig-granular-1',
        title: 'Instagram focus',
        summary: 'Instagram: Other Profiles is blocked (except @alice, Follow Requests).',
        action: 'redirect',
        redirectExtensionId: _igExtId,
        redirectSurfaceKey: 'direct',
        redirectName: 'Direct Messages',
        targets: const [
          RuleTarget(
            name: 'Instagram: Other Accounts',
            package: 'other_profile',
            detail: 'other_profile',
            kind: 'surface',
            extensionId: _igExtId,
          ),
          RuleTarget(
            name: 'Instagram: Notifications Feed',
            package: 'notifications',
            detail: 'notifications',
            kind: 'surface',
            extensionId: _igExtId,
          ),
          RuleTarget(
            name: 'Instagram push: Likes',
            package: 'likes',
            detail: 'likes',
            kind: 'notif_category',
            extensionId: _igExtId,
          ),
        ],
        socialAppExceptions: const [
          RuleTarget(
            name: '@alice',
            package: 'alice',
            detail: 'alice',
            kind: 'profile',
            extensionId: _igExtId,
          ),
          RuleTarget(
            name: 'Follow Requests',
            package: 'follow_requests',
            detail: 'follow_requests',
            kind: 'surface',
            extensionId: _igExtId,
          ),
        ],
      );

      final flow = flowFromDraft(draft);
      expect(flow.selects.map((s) => '${s.kind}:${s.key}'), [
        'surface:other_profile',
        'surface:notifications',
        'notif_category:likes',
      ]);
      expect(flow.exceptions.map((e) => '${e.kind}:${e.key}'), [
        'profile:alice',
        'surface:follow_requests',
      ]);
      expect(flow.respond.steps.first.hasRedirect(), isTrue);
      expect(flow.respond.steps.first.redirect.target.key, 'direct');
      expect(storedHeldAction(flow), isNull);

      final roundTrip = draftFromFlow(flow);
      expect(roundTrip.action, 'redirect');
      expect(roundTrip.redirectSurfaceKey, 'direct');
      expect(roundTrip.redirectName, 'Direct Messages');
      expect(
        roundTrip.socialAppExceptions.map((e) => '${e.kind}:${e.package}'),
        ['profile:alice', 'surface:follow_requests'],
      );

      final card = ruleCardFromFlow(flow, PolicyBundle());
      expect(
        card.details.map((d) => d.text),
        contains('Except @alice, Follow Requests'),
      );
      expect(
        card.details.map((d) => d.text),
        contains('Redirects to Direct Messages'),
      );

      // Switching action from redirect -> hide and adding a DM exception patches stored flow cleanly.
      final edited = RuleDraft(
        id: roundTrip.id,
        title: roundTrip.title,
        summary: roundTrip.summary,
        targets: roundTrip.targets,
        action: 'hide',
        socialAppExceptions: [
          ...roundTrip.socialAppExceptions,
          const RuleTarget(
            name: 'Mom',
            package: 'Mom',
            detail: 'Mom',
            kind: 'dm_thread',
            extensionId: _igExtId,
          ),
        ],
      );
      final updated = flowFromStored(flow, edited);
      expect(updated.respond.steps.first.hasHideSurface(), isTrue);
      expect(storedHeldAction(updated), isNull);
      expect(updated.exceptions.map((e) => '${e.kind}:${e.key}'), [
        'profile:alice',
        'surface:follow_requests',
        'dm_thread:Mom',
      ]);

      // Non-social flows keep HideSurface/Redirect held as before.
      final genericHide = Flow(
        id: 'generic-hide',
        selects: [
          SelectorRef(
            extensionId: 'lockin.builtin.apps',
            kind: 'app',
            key: 'com.example.app',
          ),
        ],
        respond: ResponseLadder(
          steps: [
            ResponseStep(fromAttempt: 1, hideSurface: HideSurfaceAction()),
          ],
        ),
      );
      expect(storedHeldAction(genericHide), 'hide');
    },
  );
}
