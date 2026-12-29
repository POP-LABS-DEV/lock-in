import 'package:flutter/material.dart';

import '../../colors.dart';

/// One profile row. [schedule] is the line under the name.
class ProfileView {
  const ProfileView({
    required this.id,
    required this.name,
    required this.status,
    required this.tone,
    required this.schedule,
    required this.rules,
    this.icon = Icons.layers_outlined,
    this.enabled = true,
    this.night = false,
    this.days = const {},
    this.startMinute,
    this.endMinute,
    this.hidden = false,
    this.deviceScope = 'all',
  });

  final String id;
  final String name;
  final String status;
  final LockinTone tone;
  final String schedule;
  final int rules;
  final IconData icon;
  final bool enabled;
  final bool night;

  /// Scheduled weekdays (0 = Mon .. 6 = Sun). Empty for manual/always-on.
  final Set<int> days;
  final int? startMinute;
  final int? endMinute;
  final bool hidden;
  final String deviceScope;
}
