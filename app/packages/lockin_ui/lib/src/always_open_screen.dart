import 'dart:typed_data';

import 'package:flutter/material.dart';

import 'app_picker.dart';
import 'app_row.dart';
import 'colors.dart';
import 'lockin_button.dart';
import 'lockin_group.dart';
import 'lockin_list.dart';
import 'lockin_scaffold.dart';
import 'notice_banner.dart';
import 'pages/rules/target_icon.dart';
import 'section_label.dart';
import 'type.dart';

class AlwaysOpenApp {
  const AlwaysOpenApp({
    required this.packageName,
    required this.label,
    this.subtitle,
    this.image,
    this.locked = false,
    this.off = false,
  });

  final String packageName;
  final String label;
  final String? subtitle;
  final Uint8List? image;
  final bool locked;
  final bool off;
}

/// Apps a rule, a failed sensor, and hiding leave alone.
class AlwaysOpenScreen extends StatelessWidget {
  const AlwaysOpenScreen({
    super.key,
    required this.requiredApps,
    required this.defaults,
    required this.added,
    this.adding = false,
    this.pickerApps = const [],
    this.fault,
    this.onBack,
    this.onStartAdd,
    this.onCancelAdd,
    this.onPick,
    this.onRemove,
    this.onRestore,
  });

  final List<AlwaysOpenApp> requiredApps;
  final List<AlwaysOpenApp> defaults;
  final List<AlwaysOpenApp> added;
  final bool adding;
  final List<PickedApp> pickerApps;
  final String? fault;
  final VoidCallback? onBack;
  final VoidCallback? onStartAdd;
  final VoidCallback? onCancelAdd;
  final ValueChanged<PickedApp>? onPick;
  final ValueChanged<AlwaysOpenApp>? onRemove;
  final ValueChanged<AlwaysOpenApp>? onRestore;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final faultText = fault;
    final picking = adding;
    return LockinScaffold(
      title: picking ? 'Add an app' : 'Never Block',
      onBack: picking ? onCancelAdd : onBack,
      body: picking
          ? Padding(
              padding: const EdgeInsets.fromLTRB(20, 8, 20, 24),
              child: AppPicker(
                apps: pickerApps,
                onToggle: onPick,
                emptyLabel: 'No other app matches that.',
                maxHeight: 640,
              ),
            )
          : LockinList(
              children: [
                Text(
                  'Lock-In, the home app, and the wallet stay open. '
                  'A rule can still name the phone and messages.',
                  style: LockinType.body(palette),
                ),
                if (faultText != null && faultText.isNotEmpty)
                  NoticeBanner(message: faultText, tone: NoticeTone.warning),
                if (requiredApps.isNotEmpty) ...[
                  const SectionLabel(text: 'Required'),
                  LockinGroup(
                    children: [
                      for (final app in requiredApps)
                        _row(app, trailing: 'Locked'),
                    ],
                  ),
                ],
                if (defaults.isNotEmpty) ...[
                  const SectionLabel(text: 'On by default'),
                  LockinGroup(
                    children: [
                      for (final app in defaults)
                        _row(
                          app,
                          subtitle: app.off ? 'Off' : app.subtitle,
                          trailing: app.off ? 'Open' : 'Remove',
                          onTap: () => app.off
                              ? onRestore?.call(app)
                              : onRemove?.call(app),
                        ),
                    ],
                  ),
                ],
                if (added.isNotEmpty) ...[
                  const SectionLabel(text: 'Added by you'),
                  LockinGroup(
                    children: [
                      for (final app in added)
                        _row(
                          app,
                          trailing: 'Remove',
                          onTap: () => onRemove?.call(app),
                        ),
                    ],
                  ),
                ],
                LockinButton(
                  label: 'Add an app',
                  icon: Icons.add_rounded,
                  onPressed: onStartAdd,
                ),
              ],
            ),
    );
  }

  Widget _row(
    AlwaysOpenApp app, {
    String? subtitle,
    String? trailing,
    VoidCallback? onTap,
  }) {
    return AppRow(
      icon: TargetIcon.iconFor(app.packageName),
      leading: TargetIcon(
        name: app.label,
        image: app.image,
        icon: TargetIcon.iconFor(app.packageName),
      ),
      title: app.label,
      subtitle: subtitle ?? app.subtitle,
      trailing: trailing,
      onTap: onTap,
    );
  }
}
