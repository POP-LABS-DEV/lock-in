import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../person_row.dart';
import '../../section_label.dart';
import '../../segmented_choice.dart';
import '../../type.dart';

/// One selectable target on [AskUnlockScreen] (e.g. a Rule, App/Website,
/// Profile, Night Pass, Install, or Protection Edit).
class UnlockTargetOption {
  const UnlockTargetOption({
    required this.id,
    required this.title,
    required this.subtitle,
    required this.icon,
    this.tone = LockinTone.accent,
  });

  final String id;
  final String title;
  final String subtitle;
  final IconData icon;
  final LockinTone tone;
}

/// Ask the linked buddy for an unlock (rules, apps/sites, profiles, night,
/// installs, or protection edits).
class AskUnlockScreen extends StatelessWidget {
  const AskUnlockScreen({
    super.key,
    this.onBack,
    this.title = 'Unlock With Your Buddy',
    required this.notice,
    this.targets = const [],
    this.selectedTargetId = '',
    this.onTargetSelected,
    this.customTargetLabel,
    this.customTargetHint,
    this.customTargetController,
    required this.options,
    required this.selectedId,
    required this.onSelected,
    required this.reason,
    required this.partnerName,
    this.partnerAvatar,
    this.partnerStatus = 'Gets the target, duration, and your reason',
    required this.sendLabel,
    this.onSend,
    this.onAlternativeAction,
    this.alternativeLabel,
    this.footnote,
    this.fault,
  });

  final VoidCallback? onBack;
  final String title;
  final String notice;
  final List<UnlockTargetOption> targets;
  final String selectedTargetId;
  final ValueChanged<String>? onTargetSelected;
  final String? customTargetLabel;
  final String? customTargetHint;
  final TextEditingController? customTargetController;
  final List<SegmentOption> options;
  final String selectedId;
  final ValueChanged<String> onSelected;
  final TextEditingController reason;
  final String partnerName;
  final Uint8List? partnerAvatar;
  final String partnerStatus;
  final String sendLabel;
  final VoidCallback? onSend;
  final VoidCallback? onAlternativeAction;
  final String? alternativeLabel;
  final String? footnote;
  final String? fault;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final name = partnerName.trim().isEmpty ? 'Buddy' : partnerName.trim();
    final problem = fault;
    final note = footnote ?? '$name does not see your screen.';
    final unavailable = options.isEmpty && targets.isEmpty;

    return LockinScaffold(
      title: title,
      onBack: onBack,
      body: Padding(
        padding: EdgeInsets.only(
          bottom: MediaQuery.viewInsetsOf(context).bottom,
        ),
        child: unavailable
            ? LockinList(
                children: [
                  NoticeBanner(message: notice),
                  const SizedBox(height: 8),
                  LockinEmptyState(
                    icon: Icons.lock_open_rounded,
                    title: 'Nothing To Unlock',
                    body:
                        'Add a rule, night plan, or protection in Rules before asking $name for an unlock.',
                    actionLabel: alternativeLabel,
                    onAction: onAlternativeAction,
                  ),
                ],
              )
            : LockinList(
                children: [
                  NoticeBanner(message: notice),
                  if (targets.isNotEmpty) ...[
                    const SectionLabel(text: 'What To Unlock'),
                    LockinGroup(
                      children: [
                        for (final t in targets)
                          _TargetRow(
                            option: t,
                            selected: t.id == selectedTargetId,
                            onTap: onTargetSelected == null
                                ? null
                                : () => onTargetSelected!(t.id),
                          ),
                      ],
                    ),
                  ],
                  if (customTargetController != null) ...[
                    SectionLabel(text: customTargetLabel ?? 'App or Website'),
                    LockinTextField(
                      hint: customTargetHint ?? 'e.g. youtube.com or Instagram',
                      controller: customTargetController!,
                    ),
                  ],
                  if (options.isNotEmpty) ...[
                    const SectionLabel(text: 'How Long'),
                    SegmentedChoice(
                      options: options,
                      selectedId: selectedId,
                      onSelected: onSelected,
                    ),
                  ],
                  const SectionLabel(text: 'Reason'),
                  LockinTextField(
                    hint: 'What do you need it for?',
                    controller: reason,
                    minLines: 3,
                  ),
                  const SectionLabel(text: 'Your Buddy'),
                  PersonRow(
                    initial: name[0].toUpperCase(),
                    avatarBytes: partnerAvatar,
                    name: name,
                    status: partnerStatus,
                  ),
                  if (problem != null) ...[
                    const SizedBox(height: 12),
                    NoticeBanner(tone: NoticeTone.warning, message: problem),
                  ],
                  const SizedBox(height: 8),
                  SizedBox(
                    width: double.infinity,
                    child: LockinButton(label: sendLabel, onPressed: onSend),
                  ),
                  const SizedBox(height: 8),
                  Text(
                    note,
                    textAlign: TextAlign.center,
                    style: LockinType.small(palette),
                  ),
                ],
              ),
      ),
    );
  }
}

class _TargetRow extends StatelessWidget {
  const _TargetRow({required this.option, required this.selected, this.onTap});

  final UnlockTargetOption option;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return InkWell(
      onTap: onTap,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
        child: Row(
          children: [
            IconBadge(
              icon: option.icon,
              tone: selected ? LockinTone.accent : option.tone,
              size: 34,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    option.title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.title(palette).copyWith(
                      fontSize: 14.5,
                      color: selected ? palette.accent : palette.text,
                    ),
                  ),
                  if (option.subtitle.isNotEmpty) ...[
                    const SizedBox(height: 1),
                    Text(
                      option.subtitle,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.small(palette),
                    ),
                  ],
                ],
              ),
            ),
            const SizedBox(width: 8),
            Icon(
              selected
                  ? Icons.radio_button_checked_rounded
                  : Icons.radio_button_unchecked_rounded,
              size: 20,
              color: selected ? palette.accent : palette.faint,
            ),
          ],
        ),
      ),
    );
  }
}
