/// Metadata for an installed `social_app` extension rendered in the Rule Editor.
class SocialAppPackOption {
  const SocialAppPackOption({
    required this.extensionId,
    required this.displayName,
    this.appIds = const [],
    this.webHosts = const [],
    this.surfaces = const [],
    this.elements = const [],
    this.controls = const [],
    this.entityKinds = const [],
    this.notificationCategories = const [],
    this.supportsHide = false,
    this.supportsRedirect = false,
    this.redirectChoices = const [],
    this.defaultRedirectSurface = '',
  });

  final String extensionId;
  final String displayName;

  /// Android or desktop ids this pack covers, such as `com.instagram.android`.
  final List<String> appIds;

  /// Canonical web hosts owned by this pack, such as `youtube.com`.
  final List<String> webHosts;
  final List<SocialAppSurfaceChoice> surfaces;

  /// Inline UI elements (selector kind `element`) that can be masked or nudged.
  final List<SocialAppSurfaceChoice> elements;

  /// Declarative web auto-controls (selector kind `control`).
  final List<SocialAppChoice> controls;

  /// Custom entity selector kinds declared by this pack (e.g. `channel`, `server`, `dm_user`).
  final List<SocialAppChoice> entityKinds;
  final List<SocialAppChoice> notificationCategories;
  final bool supportsHide;
  final bool supportsRedirect;
  final List<SocialAppChoice> redirectChoices;
  final String defaultRedirectSurface;
}

class SocialAppSurfaceChoice {
  const SocialAppSurfaceChoice({
    required this.key,
    required this.label,
    required this.group,
    this.supportsHide = false,
    this.supportsRedirect = false,
    this.nudgeScroll = false,
  });

  final String key;
  final String label;
  final String group;
  final bool supportsHide;
  final bool supportsRedirect;
  final bool nudgeScroll;
}

class SocialAppChoice {
  const SocialAppChoice({required this.key, required this.label});

  final String key;
  final String label;
}

/// Selector kinds owned by granular `social_app` extensions (Instagram, YouTube, Discord, etc.).
const socialEntityKinds = <String>{
  'element',
  'control',
  'profile',
  'dm_thread',
  'story_author',
  'channel',
  'server',
  'dm_user',
  'group_dm',
  'notif_category',
  'notif_sender',
};
