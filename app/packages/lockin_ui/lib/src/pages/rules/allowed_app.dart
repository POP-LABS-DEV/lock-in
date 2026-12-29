import 'dart:typed_data';

import 'package:flutter/material.dart';

/// An app that stays open during night.
class AllowedApp {
  const AllowedApp({
    required this.name,
    this.reason = '',
    this.package = '',
    this.tag,
    this.icon = Icons.apps_outlined,
    this.image,
  });

  final String name;
  final String reason;
  final String package;
  final String? tag;
  final IconData icon;

  /// Launcher icon PNG from the device.
  final Uint8List? image;
}
