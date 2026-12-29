import 'dart:typed_data';

import 'package:flutter/material.dart';

/// One app or in-app part the editor and the picker can show.
class RuleTarget {
  const RuleTarget({
    required this.name,
    this.package = '',
    this.detail = '',
    this.badge = '',
    this.icon = Icons.apps_outlined,
    this.image,
    this.kind = 'app',
    String? extensionId,
  }) : extensionId =
           extensionId ??
           (kind == 'host' || kind == 'surface'
               ? _webExtensionId
               : kind == 'list'
               ? '$_listExtensionPrefix$package'
               : kind == 'category'
               ? _detectExtensionId
               : _appsExtensionId);

  static const _appsExtensionId = 'lockin.builtin.apps';
  static const _webExtensionId = 'lockin.builtin.web';
  static const _detectExtensionId = 'lockin.builtin.detect';
  static const _listExtensionPrefix = 'lock-in.extension.list.';

  final String name;
  final String package;
  final String detail;

  /// Optional provenance tag (e.g. a remote device name like `cappx13` or `All devices`).
  final String badge;
  final IconData icon;

  /// Launcher icon PNG from the device. Null shows [icon] or a letter.
  final Uint8List? image;

  /// `app` or `surface`. Pack rows use the pack's own kind.
  final String kind;

  /// Extension that owns this selector. Inferred from [kind] when omitted.
  ///
  /// App targets use `lockin.builtin.apps`, web targets use
  /// `lockin.builtin.web`, and detection categories use
  /// `lockin.builtin.detect`.
  final String extensionId;

  String get id => package.isEmpty ? name : package;

  RuleTarget withImage(Uint8List? next) {
    return RuleTarget(
      name: name,
      package: package,
      detail: detail,
      badge: badge,
      icon: icon,
      image: next,
      kind: kind,
      extensionId: extensionId,
    );
  }
}
