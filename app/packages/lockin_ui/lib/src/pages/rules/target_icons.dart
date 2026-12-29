import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../popular_targets.dart';
import 'v2/models/site_list_label.dart';

const _nsfwTlds = <String>['.xxx', '.porn', '.sex', '.adult', '.cams', '.sexy'];

const _nsfwExactLabels = <String>{
  'xxx',
  'sex',
  'adult',
  'boobs',
  'nude',
  'nudes',
  'milf',
  'cams',
  'erotica',
};

const _nsfwSubstrings = <String>[
  'porn',
  'hentai',
  'xvideos',
  'xnxx',
  'xhamster',
  'redtube',
  'youporn',
  'chaturbate',
  'onlyfans',
  'rule34',
  'nhentai',
  'e621',
  'brazzers',
  'bangbros',
  'spankbang',
  'stripchat',
  'bongacams',
  'myfreecams',
  'cam4',
  'eporner',
  'tnaflix',
  'erome',
  'hanime',
  'gelbooru',
  'danbooru',
  'sankaku',
  'fakku',
  'nsfw',
  'fapello',
  'coomer',
  'kemono',
  'xbooru',
  'javhd',
  'missav',
  'motherless',
  'efukt',
  'sexvid',
  'nudist',
  'livejasmin',
  'camsoda',
  'fansly',
  'manyvids',
  'clips4sale',
];

const _reverseDnsPrefixes = <String>{
  'com',
  'org',
  'net',
  'io',
  'app',
  'dev',
  'tv',
  'me',
  'co',
  'xyz',
  'air',
  'jp',
  'de',
  'fr',
  'uk',
  'ca',
  'au',
  'cn',
  'kr',
  'ru',
  'br',
  'pl',
  'nl',
  'ch',
  'se',
  'no',
  'fi',
  'es',
  'it',
  'gov',
  'edu',
};

/// Extracts a clean public hostname suitable for favicon lookup, or `null` for
/// wildcards, IP literals, localhost, reverse-DNS app IDs, or non-host patterns.
String? normalizeWebsiteHost(String raw) {
  var text = raw.trim().toLowerCase();
  if (text.isEmpty || text.contains('*') || text.contains(' ')) return null;
  final scheme = text.indexOf('://');
  if (scheme >= 0) text = text.substring(scheme + 3);
  for (final sep in const ['/', '?', '#']) {
    final cut = text.indexOf(sep);
    if (cut >= 0) text = text.substring(0, cut);
  }
  final at = text.lastIndexOf('@');
  if (at >= 0) text = text.substring(at + 1);
  if (text.startsWith('[')) return null;
  final colon = text.lastIndexOf(':');
  if (colon > 0 && int.tryParse(text.substring(colon + 1)) != null) {
    text = text.substring(0, colon);
  }
  while (text.startsWith('www.')) {
    text = text.substring(4);
  }
  text = text.replaceAll(RegExp(r'\.+$'), '');
  if (text.isEmpty || text.length > 253 || !text.contains('.')) return null;
  if (text == 'localhost' ||
      text.endsWith('.localhost') ||
      text.endsWith('.local') ||
      text.endsWith('.internal') ||
      text.endsWith('.arpa') ||
      text.endsWith('.onion')) {
    return null;
  }
  if (RegExp(r'^\d+\.\d+\.\d+\.\d+$').hasMatch(text)) return null;
  final labels = text.split('.');
  if (labels.length < 2) return null;
  for (final label in labels) {
    if (label.isEmpty ||
        label.length > 63 ||
        label.startsWith('-') ||
        label.endsWith('-') ||
        !RegExp(r'^[a-z0-9-]+$').hasMatch(label)) {
      return null;
    }
  }
  final tld = labels.last;
  if (tld.length < 2 || RegExp(r'^\d+$').hasMatch(tld)) return null;
  return text;
}

/// True when [raw] looks like a web domain/URL rather than a reverse-DNS app package ID.
bool looksLikeWebsiteHost(String raw) {
  final host = normalizeWebsiteHost(raw);
  if (host == null) return false;
  final labels = host.split('.');
  if (labels.length >= 3 && _reverseDnsPrefixes.contains(labels.first)) {
    return false;
  }
  if (labels.length == 2 &&
      _reverseDnsPrefixes.contains(labels.first) &&
      labels.last.length > 4) {
    // e.g. `com.discord`, `com.whatsapp`, `com.duolingo`, `com.pinterest`
    return false;
  }
  return true;
}

/// Conservative client-side check for obvious adult/NSFW hosts.
///
/// Paired with the native `isSuspectedNsfwHost` check (which also queries
/// on-device `site-lists/porn.idx`) before any network favicon fetch.
bool isSuspectedNsfwHostLocal(String raw) {
  final lower = raw.trim().toLowerCase();
  if (lower.isEmpty) return false;
  final host = normalizeWebsiteHost(lower) ?? lower;
  for (final tld in _nsfwTlds) {
    if (host.endsWith(tld)) return true;
  }
  for (final label in host.split(RegExp(r'[./:@?&=_-]+'))) {
    if (label.isEmpty) continue;
    if (_nsfwExactLabels.contains(label)) return true;
    for (final needle in _nsfwSubstrings) {
      if (label.contains(needle)) return true;
    }
  }
  return false;
}

/// Shared icon resolver for apps, websites, site blocklists, app lists,
/// detection categories, surfaces, and system/whole-rule rows.
IconData targetIconFor({
  String kind = '',
  String id = '',
  String title = '',
  String flowId = '',
  String extensionId = '',
  bool suspectedNsfw = false,
}) {
  final normKind = kind.trim().toLowerCase();
  final normId = id.trim().toLowerCase();
  final normTitle = title.trim().toLowerCase();
  final normFlow = flowId.trim().toLowerCase();
  final slug = siteListSlug(id: normId, extensionId: extensionId).toLowerCase();

  if (suspectedNsfw) return Icons.no_adult_content_rounded;

  // Special / system rule kinds first
  if (normKind == 'night' || normFlow.startsWith('night:')) {
    return Icons.bedtime_rounded;
  }
  if (normKind == 'strike' || normFlow.startsWith('strike:')) {
    return Icons.gavel_rounded;
  }
  if (normKind == 'screen_watch' ||
      normId.contains('vision.adult') ||
      extensionId.toLowerCase().contains('vision') ||
      normTitle == 'screen check' ||
      normTitle == 'adult screen check') {
    return Icons.visibility_off_rounded;
  }
  if (normKind == 'browser_extension' ||
      normFlow == 'browser-extension' ||
      normTitle == 'browser extension') {
    return Icons.extension_rounded;
  }
  if (normKind == 'keywords' ||
      normKind == 'keyword' ||
      normTitle == 'keywords') {
    return Icons.find_in_page_rounded;
  }
  if (normKind == 'every_site') return Icons.public_off_rounded;
  if (normKind == 'every_app') return Icons.apps_rounded;

  // Site blocklists (explicit kind or recognized catalog slug)
  final listIcon = _siteListIcon(slug, normTitle);
  if (normKind == 'list' ||
      (listIcon != null && (normKind.isEmpty || normKind == 'rule'))) {
    return listIcon ?? Icons.public_off_rounded;
  }

  // Curated & custom App Lists
  final appListIcon = _appListIcon(normId, normTitle);
  if (normKind == 'app_list' ||
      (appListIcon != null && (normKind.isEmpty || normKind == 'rule'))) {
    return appListIcon ?? Icons.playlist_add_check_rounded;
  }

  // Detection categories
  if (normKind == 'category') {
    if (normId == 'adult' || normId == 'nsfw' || normId == 'porn') {
      return Icons.no_adult_content_rounded;
    }
    if (normId == 'gambling') return Icons.casino_rounded;
    return Icons.visibility_off_rounded;
  }

  // In-app / web surfaces
  if (normKind == 'surface') {
    if (normId.contains('reel') ||
        normId.contains('short') ||
        normTitle.contains('reel') ||
        normTitle.contains('short')) {
      return Icons.smart_display_rounded;
    }
    return Icons.layers_rounded;
  }

  // Websites / domains / URLs / wildcards
  final isWeb =
      normKind == 'host' ||
      normKind == 'domain' ||
      normKind == 'url' ||
      normId.contains('*') ||
      looksLikeWebsiteHost(normId);
  if (isWeb) {
    if (isSuspectedNsfwHostLocal(normId) ||
        isSuspectedNsfwHostLocal(normTitle)) {
      return Icons.no_adult_content_rounded;
    }
    final popularHostIcon = _popularHostIcon(normId);
    if (popularHostIcon != null) return popularHostIcon;
    return Icons.language_rounded;
  }

  // Popular Android/desktop packages
  if (id.isNotEmpty) {
    final pkgIcon = PopularTargets.iconFor(id);
    if (pkgIcon != Icons.apps_outlined) return pkgIcon;
  }

  // Whole-rule fallback
  if (normKind == 'rule' || (id.isEmpty && title.isNotEmpty)) {
    if (normTitle.contains('screen')) return Icons.visibility_off_rounded;
    if (normTitle.contains('browser')) return Icons.extension_rounded;
    if (normTitle.contains('keyword')) return Icons.find_in_page_rounded;
    if (normTitle.contains('night')) return Icons.bedtime_rounded;
    if (normTitle.contains('adult') || normTitle.contains('porn')) {
      return Icons.no_adult_content_rounded;
    }
    if (normTitle.contains('site') || normTitle.contains('web')) {
      return Icons.public_off_rounded;
    }
    return Icons.shield_rounded;
  }

  // Known titles even when target_key was empty or non-standard
  if (normTitle == 'adult') return Icons.no_adult_content_rounded;
  if (normTitle == 'browsers') return Icons.public_rounded;
  if (normTitle == 'social' || normTitle == 'social media') {
    return Icons.groups_rounded;
  }
  if (normTitle == 'shortform video' || normTitle == 'shortform & video') {
    return Icons.smart_display_rounded;
  }

  return Icons.apps_outlined;
}

/// Optional semantic badge tone for [TargetIcon] / [IconBadge].
LockinTone? targetToneFor({
  String kind = '',
  String id = '',
  String title = '',
  String flowId = '',
  String extensionId = '',
  bool suspectedNsfw = false,
}) {
  if (suspectedNsfw) return LockinTone.danger;
  final normKind = kind.trim().toLowerCase();
  final normId = id.trim().toLowerCase();
  final normTitle = title.trim().toLowerCase();
  final slug = siteListSlug(id: normId, extensionId: extensionId).toLowerCase();
  if (slug == 'porn' ||
      slug == 'adult' ||
      normId == 'porn' ||
      normId == 'adult' ||
      normId == 'nsfw' ||
      normTitle == 'adult') {
    return LockinTone.danger;
  }
  if ((normKind == 'host' ||
          normKind == 'domain' ||
          normKind == 'url' ||
          looksLikeWebsiteHost(normId)) &&
      isSuspectedNsfwHostLocal(normId)) {
    return LockinTone.danger;
  }
  if (normKind == 'night' || flowId.toLowerCase().startsWith('night:')) {
    return LockinTone.info;
  }
  if (normKind == 'strike' || flowId.toLowerCase().startsWith('strike:')) {
    return LockinTone.danger;
  }
  return null;
}

IconData? _siteListIcon(String slug, [String normTitle = '']) {
  final bySlug = switch (slug) {
    'porn' || 'adult' || 'nsfw' => Icons.no_adult_content_rounded,
    'gambling' => Icons.casino_rounded,
    'ads' => Icons.block_rounded,
    'tracking' => Icons.track_changes_rounded,
    'malware' ||
    'ransomware' ||
    'phishing' ||
    'fraud' ||
    'scam' ||
    'abuse' => Icons.gpp_bad_rounded,
    'piracy' ||
    'torrent' ||
    'torrent-sites' ||
    'download-sites' => Icons.file_download_off_rounded,
    'crypto' => Icons.currency_bitcoin_rounded,
    'drugs' || 'vaping' => Icons.smoke_free_rounded,
    'streaming-sites' ||
    'tv-drama-sites' ||
    'live-tv-sports' => Icons.live_tv_rounded,
    'anime-sites' || 'cartoon-sites' => Icons.movie_filter_rounded,
    'facebook' => Icons.facebook,
    'twitter' => Icons.alternate_email_rounded,
    'tiktok' => Icons.music_note_outlined,
    'whatsapp' => Icons.message,
    'smart-tv' => Icons.tv_rounded,
    'redirect' => Icons.alt_route_rounded,
    'basic' => Icons.shield_rounded,
    'media' => Icons.video_library_rounded,
    _ => siteListNames.containsKey(slug) ? Icons.public_off_rounded : null,
  };
  if (bySlug != null) return bySlug;
  if (normTitle.contains('adult') || normTitle.contains('porn')) {
    return Icons.no_adult_content_rounded;
  }
  if (normTitle.contains('anime') || normTitle.contains('cartoon')) {
    return Icons.movie_filter_rounded;
  }
  if (normTitle.contains('stream') || normTitle.contains('video')) {
    return Icons.live_tv_rounded;
  }
  if (normTitle.contains('gambl')) return Icons.casino_rounded;
  return null;
}

IconData? _appListIcon(String normId, String normTitle) {
  final key = normId.replaceAll('_', '-');
  return switch (key) {
    'browsers' || 'browser' => Icons.public_rounded,
    'social' || 'social-media' => Icons.groups_rounded,
    'shortform-video' || 'shortform' || 'video' => Icons.smart_display_rounded,
    'games' || 'gaming' => Icons.sports_esports_rounded,
    'messaging' || 'communication' || 'chat' => Icons.chat_bubble_rounded,
    'shopping' => Icons.shopping_bag_rounded,
    'dating' => Icons.favorite_rounded,
    'entertainment' => Icons.movie_rounded,
    'news' => Icons.newspaper_rounded,
    'gambling' => Icons.casino_rounded,
    _ => switch (normTitle) {
      'browsers' => Icons.public_rounded,
      'social' || 'social media' => Icons.groups_rounded,
      'shortform video' || 'shortform & video' => Icons.smart_display_rounded,
      'games' => Icons.sports_esports_rounded,
      'messaging' => Icons.chat_bubble_rounded,
      'shopping' => Icons.shopping_bag_rounded,
      'dating' => Icons.favorite_rounded,
      _ => null,
    },
  };
}

IconData? _popularHostIcon(String raw) {
  final host = normalizeWebsiteHost(raw);
  if (host == null) return null;
  for (final entry in PopularTargets.hosts) {
    final known = entry.host.toLowerCase();
    if (known.isEmpty || entry.icon.isEmpty) continue;
    if (host == known || host.endsWith('.$known')) {
      final icon = PopularTargets.iconNamed(entry.icon);
      if (icon != Icons.apps_outlined) return icon;
    }
  }
  return null;
}
