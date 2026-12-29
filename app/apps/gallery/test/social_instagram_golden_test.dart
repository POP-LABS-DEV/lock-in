import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

const _igExtId = 'lock-in.extension.social.instagram';

const _instagramPack = SocialAppPackOption(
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
    SocialAppChoice(key: 'comments', label: 'Comments'),
  ],
);

void main() {
  slideGolden(
    'rule_editor_instagram_granular',
    RuleEditorScreen(
      draft: const RuleDraft(
        id: 'ig-focus',
        title: 'Instagram Focus',
        when: 0,
        action: 'redirect',
        redirectExtensionId: _igExtId,
        redirectSurfaceKey: 'direct',
        redirectName: 'Direct Messages',
        targets: [
          RuleTarget(
            name: 'Instagram: Reels Tab',
            package: 'reels',
            detail: 'reels',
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
            name: 'Instagram push: Likes & Views',
            package: 'likes',
            detail: 'likes',
            kind: 'notif_category',
            extensionId: _igExtId,
          ),
        ],
        socialAppExceptions: [
          RuleTarget(
            name: 'Follow Requests',
            package: 'follow_requests',
            detail: 'follow_requests',
            kind: 'surface',
            extensionId: _igExtId,
          ),
          RuleTarget(
            name: '@alice',
            package: 'alice',
            detail: 'alice',
            kind: 'profile',
            extensionId: _igExtId,
          ),
          RuleTarget(
            name: 'Mom',
            package: 'Mom',
            detail: 'Mom',
            kind: 'dm_thread',
            extensionId: _igExtId,
          ),
        ],
      ),
      socialPacks: const [_instagramPack],
      onBack: _noop,
      onSave: _noopDraft,
    ),
    height: 1580,
  );

  slideGolden(
    'extension_detail_instagram',
    ExtensionsScreen(
      installed: const [
        ExtensionRow(
          id: _igExtId,
          name: 'Instagram',
          version: '0.2.0',
          origin: 'Catalog',
          classLabel: 'Social',
          description: 'Block or hide Instagram Reels, Explore, Stories, specific accounts, DM threads, and push alerts while keeping Follow Requests.',
          removable: true,
        ),
      ],
      inspectingId: _igExtId,
      onBack: _noop,
      onAskRemove: _noopId,
      onCreateRule: _noopId,
    ),
  );
}

void _noop() {}
void _noopId(String _) {}
void _noopDraft(RuleDraft _) {}
