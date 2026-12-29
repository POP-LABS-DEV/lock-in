import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Asset symlink to `catalog/popular-targets.json`.
const popularTargetsAsset = 'assets/popular-targets.json';

/// One row from the popular-targets catalog.
class PopularTarget {
  const PopularTarget({
    required this.id,
    required this.label,
    this.host = '',
    this.package = '',
    this.icon = '',
    this.aliases = const [],
  });

  final String id;
  final String label;
  final String host;
  final String package;
  final String icon;
  final List<String> aliases;

  bool get hasHost => host.isNotEmpty;
  bool get hasPackage => package.isNotEmpty;
}

/// Single source for popular hosts, packages, and kit icons.
class PopularTargets {
  PopularTargets._();

  static List<PopularTarget>? _entries;

  static List<PopularTarget> get entries {
    _entries ??= _fromDisk() ?? const [];
    return _entries!;
  }

  static List<PopularTarget> get hosts => [
    for (final entry in entries)
      if (entry.hasHost) entry,
  ];

  static List<PopularTarget> get apps => [
    for (final entry in entries)
      if (entry.hasPackage && entry.aliases.isNotEmpty) entry,
  ];

  static IconData iconFor(String package) {
    for (final entry in entries) {
      if (entry.package == package && entry.icon.isNotEmpty) {
        return iconNamed(entry.icon);
      }
    }
    return Icons.apps_outlined;
  }

  static Future<void> ensureLoaded() async {
    if (_entries != null && _entries!.isNotEmpty) return;
    final disk = _fromDisk();
    if (disk != null) {
      _entries = disk;
      return;
    }
    try {
      _entries = parse(await rootBundle.loadString(popularTargetsAsset));
    } on Object {
      _entries ??= const [];
    }
  }

  /// Test helper: replace the cache.
  @visibleForTesting
  static void bind(List<PopularTarget> rows) => _entries = rows;

  @visibleForTesting
  static void reset() => _entries = null;

  static List<PopularTarget> parse(String text) {
    final decoded = jsonDecode(text);
    if (decoded is! Map) return const [];
    final rows = decoded['entries'];
    if (rows is! List) return const [];
    return [
      for (final row in rows)
        if (row is Map) _entry(Map<String, dynamic>.from(row)),
    ];
  }

  static List<PopularTarget>? _fromDisk() {
    for (final path in const [
      '../../../catalog/popular-targets.json',
      'catalog/popular-targets.json',
      '../../../../catalog/popular-targets.json',
    ]) {
      final file = File(path);
      if (!file.existsSync()) continue;
      return parse(file.readAsStringSync());
    }
    return null;
  }

  static PopularTarget _entry(Map<String, dynamic> row) {
    final aliases = row['aliases'];
    return PopularTarget(
      id: _text(row['id']),
      label: _text(row['label']),
      host: _text(row['host']),
      package: _text(row['package']),
      icon: _text(row['icon']),
      aliases: aliases is List
          ? [for (final alias in aliases) alias.toString()]
          : const [],
    );
  }

  static String _text(Object? value) => value is String ? value : '';

  static IconData iconNamed(String name) {
    return switch (name) {
      'camera_alt_outlined' || 'camera_alt' => Icons.camera_alt_outlined,
      'music_note_outlined' => Icons.music_note_outlined,
      'alternate_email_rounded' => Icons.alternate_email_rounded,
      'forum_outlined' => Icons.forum_outlined,
      'groups_outlined' => Icons.groups_outlined,
      'play_circle' => Icons.play_circle,
      'web' => Icons.web,
      'shopping_bag' => Icons.shopping_bag,
      'message' => Icons.message,
      'facebook' => Icons.facebook,
      'bolt_rounded' => Icons.bolt_rounded,
      'subscriptions_outlined' => Icons.subscriptions_outlined,
      _ => Icons.apps_outlined,
    };
  }
}
