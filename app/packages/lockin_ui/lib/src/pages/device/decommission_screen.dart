import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';

enum DecommissionKind { unavailable, confirm, waiting }

/// Confirm a device-owner removal or show a wait.
class DecommissionScreen extends StatelessWidget {
  const DecommissionScreen({
    super.key,
    required this.kind,
    this.waitLabel = '',
    this.waitBreakdown = '',
    this.protectionSummary = '',
    this.remaining = '',
    this.onBack,
    this.onConfirm,
    this.onCancel,
    this.fault,
  });

  final DecommissionKind kind;
  final String waitLabel;
  final String waitBreakdown;
  final String protectionSummary;
  final String remaining;
  final VoidCallback? onBack;
  final VoidCallback? onConfirm;
  final VoidCallback? onCancel;
  final String? fault;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final waiting = kind == DecommissionKind.waiting;
    final confirm = kind == DecommissionKind.confirm;
    final problem = fault;
    return LockinScaffold(
      title: 'Remove device owner',
      onBack: onBack,
      footer: confirm
          ? SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: waitLabel == 'No wait'
                    ? 'Remove device owner'
                    : 'Start the wait',
                onPressed: onConfirm,
              ),
            )
          : waiting
          ? SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: 'Cancel',
                kind: LockinButtonKind.secondary,
                onPressed: onCancel,
              ),
            )
          : null,
      body: LockinList(
        children: [
          Text(_headline(), style: LockinType.hero(palette)),
          const SizedBox(height: 8),
          Text(_body(), style: LockinType.body(palette)),
          if (confirm) ...[
            const SizedBox(height: 18),
            const SectionLabel(text: 'Wait'),
            Text(waitLabel, style: LockinType.numeral(palette)),
            if (waitBreakdown.isNotEmpty) ...[
              const SizedBox(height: 4),
              Text(waitBreakdown, style: LockinType.small(palette)),
            ],
            if (protectionSummary.isNotEmpty) ...[
              const SizedBox(height: 16),
              const SectionLabel(text: 'Protection Barrier'),
              const SizedBox(height: 8),
              LockinCard(
                padding: const EdgeInsets.all(16),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const IconBadge(
                      icon: Icons.admin_panel_settings_outlined,
                      tone: LockinTone.accent,
                      size: 38,
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Text(
                        protectionSummary,
                        style: LockinType.body(palette),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ],
          if (waiting) ...[
            const SizedBox(height: 18),
            const SectionLabel(text: 'Time left'),
            Text(remaining, style: LockinType.numeral(palette)),
          ],
          if (problem != null) ...[
            const SizedBox(height: 12),
            NoticeBanner(message: problem, tone: NoticeTone.warning),
          ],
          const SizedBox(height: 16),
          NoticeBanner(message: _note()),
        ],
      ),
    );
  }

  String _headline() {
    return switch (kind) {
      DecommissionKind.unavailable => 'Removal is unavailable',
      DecommissionKind.confirm =>
        waitLabel == 'No wait'
            ? 'Drops device owner immediately'
            : 'This waits, then drops device owner',
      DecommissionKind.waiting => 'Device owner stays until the wait ends',
    };
  }

  String _body() {
    return switch (kind) {
      DecommissionKind.unavailable => 'This phone is not the device owner. Nothing is saved from this screen.',
      DecommissionKind.confirm => 'By default, device owner removal follows your general protection level. Rules, history, buddy links, and levels stay.',
      DecommissionKind.waiting =>
        'Cancel before the deadline and the owner stays in place.',
    };
  }

  String _note() {
    return switch (kind) {
      DecommissionKind.unavailable =>
        'Device owner stays optional. This screen does not open setup.',
      DecommissionKind.confirm =>
        waitLabel == 'No wait'
            ? 'Device owner drops as soon as any required unlock step passes.'
            : 'Starting the wait does not remove device owner yet.',
      DecommissionKind.waiting => 'When the wait ends, Lock-In drops device owner if it still is the owner.',
    };
  }
}
