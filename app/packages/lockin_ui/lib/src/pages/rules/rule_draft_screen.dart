import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'draft_facts.dart';
import 'rule_draft.dart';

/// Pure UI screen for natural-language rule drafting with live simulation preview.
class RuleDraftScreen extends StatelessWidget {
  const RuleDraftScreen({
    super.key,
    this.controller,
    this.draft,
    this.draftTitle,
    this.draftDsl,
    this.simulatedVerdict,
    this.simulatedEffects = const [],
    this.simulationApplied = false,
    this.simulationWillBlock = false,
    this.hasExistingDraft = false,
    this.busy = false,
    this.saving = false,
    this.showPrompt = true,
    this.error,
    this.starterPrompts = defaultStarterPrompts,
    this.onBack,
    this.onDraft,
    this.onEdit,
    this.onEditCode,
    this.onSave,
    this.onSelectStarter,
  });

  static const defaultStarterPrompts = <String>[
    'Block social media after 10 PM on weekdays',
    'Limit YouTube to 30 minutes a day',
    'Warn then block Reddit during work hours',
    'Allow 15 min on games, then 30 min break',
  ];

  final TextEditingController? controller;
  final RuleDraft? draft;
  final String? draftTitle;
  final String? draftDsl;
  final String? simulatedVerdict;
  final List<String> simulatedEffects;
  final bool simulationApplied;
  final bool simulationWillBlock;
  final bool hasExistingDraft;
  final bool busy;
  final bool saving;
  final bool showPrompt;
  final String? error;
  final List<String> starterPrompts;
  final VoidCallback? onBack;
  final VoidCallback? onDraft;
  final VoidCallback? onEdit;
  final VoidCallback? onEditCode;
  final VoidCallback? onSave;
  final ValueChanged<String>? onSelectStarter;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fault = error;
    final current = draft;
    final verdict = simulatedVerdict;
    return LockinScaffold(
      title: 'Draft a Rule',
      onBack: onBack,
      body: LockinList(
        children: [
          if (showPrompt) ...[
            _promptCard(palette),
            if (!hasExistingDraft && starterPrompts.isNotEmpty) ...[
              const SectionLabel(text: 'Starter Prompts'),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final prompt in starterPrompts)
                    LockinChip(
                      dense: true,
                      fullWidth: true,
                      icon: Icons.bolt_rounded,
                      label: prompt,
                      onTap: onSelectStarter == null
                          ? null
                          : () => onSelectStarter!(prompt),
                    ),
                ],
              ),
            ],
          ],
          if (fault != null && fault.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: fault),
          if (current != null || (verdict != null && verdict.isNotEmpty))
            _previewCard(palette, current, verdict),
        ],
      ),
    );
  }

  Widget _promptCard(LockinPalette palette) {
    return LockinCard(
      glow: palette.accent,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              const IconBadge(
                icon: Icons.auto_awesome_rounded,
                tone: LockinTone.accent,
                tinted: true,
                size: 38,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Describe Your Rule',
                      style: LockinType.title(palette),
                    ),
                    const SizedBox(height: 2),
                    Text(
                      hasExistingDraft
                          ? 'Say what to change. Revise updates this draft.'
                          : 'Say what to block, when it applies, and any exceptions.',
                      style: LockinType.small(palette),
                    ),
                  ],
                ),
              ),
            ],
          ),
          const SizedBox(height: 14),
          LockinTextField(
            hint: 'What should this rule do?',
            controller: controller,
            minLines: 2,
            maxLines: 4,
          ),
          const SizedBox(height: 12),
          SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: hasExistingDraft
                  ? (busy ? 'Revising...' : 'Revise')
                  : (busy ? 'Drafting...' : 'Draft'),
              icon: Icons.auto_awesome_rounded,
              onPressed: busy || saving ? null : onDraft,
            ),
          ),
        ],
      ),
    );
  }

  Widget _previewCard(
    LockinPalette palette,
    RuleDraft? current,
    String? verdict,
  ) {
    final tone = simulationWillBlock ? LockinTone.danger : LockinTone.accent;
    final barColor = simulationWillBlock ? palette.danger : palette.accent;
    final summaryText = current?.summary.trim() ?? '';
    final candidateTitle = (draftTitle?.trim().isNotEmpty ?? false)
        ? draftTitle!.trim()
        : (current?.title.trim() ?? '');
    final heading = candidateTitle.isNotEmpty && candidateTitle != summaryText
        ? candidateTitle
        : 'Drafted Rule';
    final verdictColor = simulationWillBlock
        ? palette.danger
        : (simulationApplied ? palette.ok : palette.info);

    return LockinCard(
      sideBar: barColor,
      padding: const EdgeInsets.fromLTRB(18, 16, 16, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              IconBadge(
                icon: Icons.shield_outlined,
                tone: tone,
                tinted: true,
                size: 38,
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [Text(heading, style: LockinType.title(palette))],
                ),
              ),
            ],
          ),
          if (summaryText.isNotEmpty) ...[
            const SizedBox(height: 12),
            Text(summaryText, style: LockinType.body(palette)),
          ],
          if (current != null)
            for (final fact in draftFacts(current)) ...[
              const SizedBox(height: 10),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 64,
                    child: Text(fact.label, style: LockinType.small(palette)),
                  ),
                  Expanded(
                    child: Text(
                      fact.value,
                      style: LockinType.body(palette)
                          .copyWith(fontWeight: FontWeight.w600),
                    ),
                  ),
                ],
              ),
            ],
          if (verdict != null && verdict.isNotEmpty) ...[
            const SizedBox(height: 14),
            Divider(color: palette.line, height: 1),
            const SizedBox(height: 12),
            DecoratedBox(
              decoration: BoxDecoration(
                color: palette.tint(verdictColor, 0.12),
                borderRadius: BorderRadius.circular(LockinRadius.control),
                border: Border.all(color: verdictColor.withValues(alpha: 0.35)),
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 10,
                ),
                child: Row(
                  children: [
                    Icon(
                      simulationApplied
                          ? Icons.verified_rounded
                          : Icons.info_outline_rounded,
                      size: 18,
                      color: verdictColor,
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Text(
                        'Simulated Verdict: $verdict',
                        style: LockinType.small(palette).copyWith(
                          color: palette.text,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
            if (simulatedEffects.isNotEmpty) ...[
              const SizedBox(height: 10),
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final effect in simulatedEffects)
                    LockinPill(
                      label: effect,
                      icon: Icons.bolt_rounded,
                      tone: effect.contains('Block')
                          ? LockinTone.danger
                          : LockinTone.accent,
                    ),
                ],
              ),
            ],
          ],
          if (current != null) ...[
            if (draftDsl != null && draftDsl!.trim().isNotEmpty) ...[
              const SizedBox(height: 12),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: palette.background,
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: palette.line),
                ),
                child: SelectableText(
                  draftDsl!.trim(),
                  style: LockinType.small(palette).copyWith(
                    fontFamily: 'monospace',
                    fontSize: 12,
                    color: palette.text,
                    height: 1.45,
                  ),
                ),
              ),
            ],
            const SizedBox(height: 14),
            Text(
              'Save leaves this rule off.',
              style: LockinType.small(palette),
            ),
            const SizedBox(height: 10),
            if (onEditCode != null) ...[
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  key: const Key('draft-edit-code'),
                  label: 'Edit Code',
                  icon: Icons.code_rounded,
                  kind: LockinButtonKind.secondary,
                  onPressed: busy || saving ? null : onEditCode,
                ),
              ),
              const SizedBox(height: 8),
            ],
            if (onEdit != null) ...[
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  label: 'Edit Manually',
                  icon: Icons.edit_outlined,
                  kind: LockinButtonKind.secondary,
                  onPressed: busy || saving ? null : onEdit,
                ),
              ),
              const SizedBox(height: 8),
            ],
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: saving ? 'Saving...' : 'Save',
                onPressed: busy || saving ? null : onSave,
              ),
            ),
          ],
        ],
      ),
    );
  }
}
