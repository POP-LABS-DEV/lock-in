import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/surface_targets.dart';
import 'package:lockin/rules/v2_bridge.dart';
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

const _youtube = SocialAppPackOption(
  extensionId: 'lock-in.extension.social.youtube',
  displayName: 'YouTube',
  appIds: ['com.google.android.youtube'],
  surfaces: [
    SocialAppSurfaceChoice(key: 'shorts', label: 'Shorts', group: 'Video'),
  ],
);

void main() {
  test('picking an app blocks the whole app until in-app blocking is on', () {
    final picked = pickedToBasicTargets(
      picked: const [
        RuleTarget(name: 'Instagram', package: 'com.instagram.android'),
      ],
      current: const [],
      socialPacks: const [_instagram],
    );
    expect(picked.single.inAppBlocking, isFalse);
    expect(picked.single.selectedSurfaces, isEmpty);
    expect(picked.single.extensionId, _instagram.extensionId);

    final flow = flowFromBasicModel(
      BasicRuleModel(id: 'ig-whole', title: 'Instagram', targets: picked),
      socialPacks: const [_instagram],
    );
    expect(flow.selects.single.kind, 'app');
    expect(flow.selects.single.key, 'com.instagram.android');
  });

  test('comments compile to the surface key and round-trip off', () {
    const model = BasicRuleModel(
      id: 'ig-comments',
      title: 'Instagram comments',
      enabled: false,
      targets: [
        BasicTargetItem(
          id: 'com.instagram.android',
          label: 'Instagram',
          inAppBlocking: true,
          selectedSurfaces: ['Comments'],
          extensionId: 'lock-in.extension.social.instagram',
        ),
      ],
    );
    final flow = flowFromBasicModel(model, socialPacks: const [_instagram]);
    expect(flow.enabled, isFalse);
    expect(flow.selects, hasLength(1));
    expect(flow.selects.single.extensionId, _instagram.extensionId);
    expect(flow.selects.single.kind, 'surface');
    expect(flow.selects.single.key, 'comments');
    expect(flow.selects.single.label, 'Comments');

    final back = basicModelFromFlow(flow, socialPacks: const [_instagram]);
    expect(back.enabled, isFalse);
    expect(back.targets.single.id, 'com.instagram.android');
    expect(back.targets.single.label, 'Instagram');
    expect(back.targets.single.inAppBlocking, isTrue);
    expect(back.targets.single.selectedSurfaces, ['comments']);
    expect(back.targets.single.extensionId, _instagram.extensionId);
  });

  test('a surface picked in the target list is carried onto its app', () {
    final carried = pickedToBasicTargets(
      picked: const [
        RuleTarget(
          name: 'Instagram: Comments',
          package: 'comments',
          kind: 'surface',
          extensionId: 'lock-in.extension.social.instagram',
        ),
      ],
      current: const [],
      socialPacks: const [_instagram, _youtube],
    );
    expect(carried, hasLength(1));
    expect(carried.single.id, 'com.instagram.android');
    expect(carried.single.inAppBlocking, isTrue);
    expect(carried.single.selectedSurfaces, ['comments']);
    expect(carried.single.extensionId, _instagram.extensionId);

    final shorts = pickedToBasicTargets(
      picked: const [
        RuleTarget(name: 'YouTube', package: 'com.google.android.youtube'),
        RuleTarget(
          name: 'YouTube: Shorts',
          package: 'shorts',
          kind: 'surface',
          extensionId: 'lock-in.extension.social.youtube',
        ),
      ],
      current: const [],
      socialPacks: const [_youtube],
    );
    expect(shorts.single.inAppBlocking, isTrue);
    expect(shorts.single.selectedSurfaces, ['shorts']);
    final saved = flowFromBasicModel(
      BasicRuleModel(id: 'yt-shorts', title: 'Shorts', targets: shorts),
      socialPacks: const [_youtube],
    );
    expect(saved.selects.single.key, 'shorts');
    expect(saved.selects.single.extensionId, _youtube.extensionId);
    expect(saved.selects.single.kind, 'surface');
  });
}
