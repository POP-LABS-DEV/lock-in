import 'package:flutter/material.dart';

import 'colors.dart';
import 'extension_row.dart';

/// A browse group. Empty groups are not built.
class ExtensionKind {
  const ExtensionKind({
    required this.id,
    required this.label,
    required this.icon,
    this.tone = LockinTone.accent,
    this.summary = '',
  });

  final String id;
  final String label;
  final IconData icon;
  final LockinTone tone;
  final String summary;

  static const companions = ExtensionKind(
    id: 'companions',
    label: 'Companions',
    icon: Icons.hub_outlined,
    tone: LockinTone.accent,
    summary: 'Watchers and companion apps that feed facts into rules',
  );
  static const browsers = ExtensionKind(
    id: 'browsers',
    label: 'Browsers',
    icon: Icons.language_rounded,
    tone: LockinTone.info,
    summary: 'Address-bar reading and URL checks for mobile browsers',
  );
  static const vision = ExtensionKind(
    id: 'vision',
    label: 'Vision',
    icon: Icons.visibility_outlined,
    tone: LockinTone.ok,
    summary: 'On-device visual screen analysis models',
  );
  static const apps = ExtensionKind(
    id: 'apps',
    label: 'Apps',
    icon: Icons.apps_rounded,
    tone: LockinTone.accent,
    summary: 'App-specific enforcement packs',
  );
  static const siteLists = ExtensionKind(
    id: 'site_lists',
    label: 'Site Lists',
    icon: Icons.shield_outlined,
    tone: LockinTone.accent,
    summary: 'Curated domain lists for DNS and web blocking',
  );
}

/// Phone skins stay locked even when the origin label is not Built-in.
bool extensionLocked(ExtensionRow row) {
  return row.origin == 'Built-in' || row.id.startsWith('lockin.phone.');
}

/// Category for a pack someone can install or remove.
///
/// `lock-in.extension.list.*` is Site Lists, including curated site collections.
/// Adult screen check is Vision even though its class is app.
ExtensionKind? extensionKind(ExtensionRow row) {
  if (extensionLocked(row)) return null;
  if (row.id == 'lock-in.extension.vision.adult') return ExtensionKind.vision;
  if (row.id == 'lock-in.extension.chrisalexanderpop.lychnikon' ||
      row.id == 'lock-in.extension.health_connect' ||
      row.id == 'lock-in.extension.wearable' ||
      row.id == 'lock-in.extension.calendar' ||
      row.id == 'lock-in.extension.driving' ||
      row.id == 'lock-in.extension.com.msob7y.namida' ||
      row.id == 'lock-in.extension.download_protection') {
    return ExtensionKind.companions;
  }
  if (row.id.startsWith('lock-in.extension.list.') ||
      row.classLabel == 'Site list') {
    return ExtensionKind.siteLists;
  }
  if (row.classLabel == 'Browser' ||
      row.id.startsWith('lock-in.extension.browser.') ||
      row.id.contains('.browser.')) {
    return ExtensionKind.browsers;
  }
  if (row.classLabel == 'Social' || row.classLabel == 'App') {
    return ExtensionKind.apps;
  }
  if (row.classLabel.isEmpty) return null;
  return ExtensionKind(
    id: 'class-${row.classLabel.toLowerCase().replaceAll(' ', '-')}',
    label: row.classLabel,
    icon: Icons.extension_outlined,
  );
}

const _kindOrder = ['companions', 'browsers', 'vision', 'apps', 'site_lists'];

List<ExtensionKind> extensionKindsIn(Iterable<ExtensionRow> rows) {
  final byId = <String, ExtensionKind>{};
  for (final row in rows) {
    final kind = extensionKind(row);
    if (kind == null) continue;
    byId.putIfAbsent(kind.id, () => kind);
  }
  final kinds = byId.values.toList();
  kinds.sort((a, b) {
    final rank = _rank(a.id).compareTo(_rank(b.id));
    if (rank != 0) return rank;
    return a.label.compareTo(b.label);
  });
  return kinds;
}

int _rank(String id) {
  final index = _kindOrder.indexOf(id);
  return index < 0 ? _kindOrder.length : index;
}

/// A mark already in the Material set. Firefox is the fire mark.
IconData extensionIcon(String id) {
  if (id.startsWith('lockin.phone.')) return Icons.smartphone_outlined;
  return switch (id) {
    'lockin.user.browser.firefox' => Icons.local_fire_department,
    'lock-in.extension.browser.chromium' => Icons.public_outlined,
    'lock-in.extension.browser.samsung' => Icons.phone_android_outlined,
    'lock-in.extension.browser.opera' => Icons.album_outlined,
    'lock-in.extension.browser.opera-touch' => Icons.touch_app_outlined,
    'lock-in.extension.browser.duckduckgo' => Icons.privacy_tip_outlined,
    'lock-in.extension.browser.jelly' => Icons.water_drop_outlined,
    'lock-in.extension.browser.linux' => Icons.terminal_outlined,
    'lock-in.extension.vision.adult' => Icons.center_focus_strong_outlined,
    'lock-in.extension.chrisalexanderpop.lychnikon' => Icons.menu_book_outlined,
    'lock-in.extension.health_connect' => Icons.monitor_heart_outlined,
    'lock-in.extension.wearable' => Icons.watch_outlined,
    'lock-in.extension.calendar' => Icons.calendar_month_outlined,
    'lock-in.extension.driving' => Icons.directions_car_outlined,
    'lock-in.extension.download_protection' =>
      Icons.download_for_offline_outlined,
    'lock-in.extension.com.msob7y.namida' => Icons.library_music_outlined,
    'lock-in.extension.list.abuse' => Icons.report_outlined,
    'lock-in.extension.list.ads' => Icons.campaign_outlined,
    'lock-in.extension.list.porn' => Icons.visibility_off_outlined,
    'lock-in.extension.list.crypto' => Icons.toll_outlined,
    'lock-in.extension.list.drugs' => Icons.medication_outlined,
    'lock-in.extension.list.facebook' => Icons.groups_outlined,
    'lock-in.extension.list.fraud' => Icons.gpp_bad_outlined,
    'lock-in.extension.list.gambling' => Icons.casino_outlined,
    'lock-in.extension.list.malware' => Icons.bug_report_outlined,
    'lock-in.extension.list.phishing' => Icons.mark_email_unread_outlined,
    'lock-in.extension.list.piracy' => Icons.theaters_outlined,
    'lock-in.extension.list.ransomware' => Icons.lock_outline,
    'lock-in.extension.list.redirect' => Icons.alt_route_outlined,
    'lock-in.extension.list.scam' => Icons.warning_amber_outlined,
    'lock-in.extension.list.tiktok' => Icons.music_note_outlined,
    'lock-in.extension.list.torrent' => Icons.downloading_outlined,
    'lock-in.extension.list.tracking' => Icons.my_location_outlined,
    'lock-in.extension.list.twitter' => Icons.tag_outlined,
    'lock-in.extension.list.basic' => Icons.shield_outlined,
    'lock-in.extension.list.smart-tv' => Icons.tv_outlined,
    'lock-in.extension.list.vaping' => Icons.air_outlined,
    'lock-in.extension.list.whatsapp' => Icons.chat_outlined,
    'lock-in.extension.list.streaming-sites' => Icons.movie_outlined,
    'lock-in.extension.list.anime-sites' => Icons.auto_awesome_outlined,
    'lock-in.extension.list.cartoon-sites' => Icons.theater_comedy_outlined,
    'lock-in.extension.list.tv-drama-sites' => Icons.live_tv_outlined,
    'lock-in.extension.list.live-tv-sports' => Icons.sports_soccer_outlined,
    'lock-in.extension.list.torrent-sites' => Icons.downloading_outlined,
    'lock-in.extension.list.download-sites' =>
      Icons.download_for_offline_outlined,
    'lock-in.extension.list.media' => Icons.video_library_outlined,
    _ => _fallbackIcon(id),
  };
}

IconData _fallbackIcon(String id) {
  if (id.startsWith('lock-in.extension.list.')) return Icons.list_alt_outlined;
  if (id.startsWith('lock-in.extension.browser.') || id.contains('.browser.')) {
    return Icons.language_outlined;
  }
  if (id.startsWith('lockin.builtin.')) return Icons.lock_outline;
  return Icons.widgets_outlined;
}
