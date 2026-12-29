import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../stage_card.dart';
import '../../type.dart';

class SetupStep {
  const SetupStep({
    required this.title,
    required this.body,
    required this.state,
    this.actionLabel,
    this.command,
  });

  final String title;
  final String body;
  final StageState state;
  final String? actionLabel;
  final String? command;
}

class SetupScreen extends StatelessWidget {
  const SetupScreen({
    super.key,
    required this.steps,
    this.title = 'Setup',
    this.notice =
        'You can write rules first. They will not hold until these are on.',
    this.footnote = 'These permissions stay on this device. Nothing here is sent off the device.',
    this.onBack,
    this.onStep,
    this.onOwnerHelp,
    this.onEmergency,
  });

  final List<SetupStep> steps;
  final String title;
  final String notice;
  final String footnote;
  final VoidCallback? onBack;
  final ValueChanged<int>? onStep;

  /// Opens the device owner helper. Shown while Lock-In is not the owner.
  final VoidCallback? onOwnerHelp;
  final VoidCallback? onEmergency;

  @override
  Widget build(BuildContext context) {
    final ownerHelp = onOwnerHelp;
    final emergency = onEmergency;
    return LockinScaffold(
      title: title,
      onBack: onBack,
      body: LockinList(
        children: [
          NoticeBanner(message: notice),
          for (var i = 0; i < steps.length; i++) ...[
            StageCard(
              index: i + 1,
              title: steps[i].title,
              body: steps[i].body,
              state: steps[i].state,
              actionLabel: steps[i].actionLabel,
              onAction: onStep == null ? null : () => onStep!(i),
            ),
            if (steps[i].command != null &&
                steps[i].state == StageState.current)
              CommandCard(command: steps[i].command!),
          ],
          if (ownerHelp != null)
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Set up device owner',
                icon: Icons.admin_panel_settings_outlined,
                kind: LockinButtonKind.secondary,
                onPressed: ownerHelp,
              ),
            ),
          if (emergency != null)
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Emergency code',
                kind: LockinButtonKind.quiet,
                onPressed: emergency,
              ),
            ),
          NoticeBanner(message: footnote),
        ],
      ),
    );
  }
}

/// Breaks after the verb so no long package, receiver, or permission name is
/// split across lines or shrunk to fit.
String _readableCommand(String command) {
  for (final verb in const ['set-device-owner ', 'pm grant ']) {
    final at = command.indexOf(verb);
    if (at < 0) continue;
    final head = command.substring(0, at + verb.length - 1);
    final arg = command.substring(at + verb.length);
    final slash = arg.indexOf('/');
    if (slash < 0) return '$head\n$arg';
    return '$head\n${arg.substring(0, slash + 1)}\n${arg.substring(slash + 1)}';
  }
  return command;
}

class CommandCard extends StatelessWidget {
  const CommandCard({super.key, required this.command});

  final String command;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text('Run from a computer', style: LockinType.small(palette)),
          const SizedBox(height: 8),
          FittedBox(
            fit: BoxFit.scaleDown,
            alignment: Alignment.centerLeft,
            child: Text(
              _readableCommand(command),
              softWrap: false,
              style: LockinType.body(palette)
                  .copyWith(color: palette.text, fontWeight: FontWeight.w500),
            ),
          ),
        ],
      ),
    );
  }
}
