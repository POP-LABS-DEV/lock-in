import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../lockin_card.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import '../rule_editor_screen.dart';
import 'action_card.dart';
import 'apps_sites_card.dart';
import 'conditions_card.dart';
import 'escalation_card.dart';
import 'extras_card.dart';
import 'keywords_card.dart';
import 'rule_editor_controller.dart';
import 'schedule_card.dart';
import 'screen_checks_card.dart';
import 'web_card.dart';

/// Composes the rule editor section cards in order with Basic/Advanced gating.
class EditorLayout extends StatelessWidget {
  const EditorLayout({
    super.key,
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  /// Direct `LockinList` items preserving lazy scrolling for tests and sheets.
  static List<Widget> buildItems(
    BuildContext context, {
    required RuleEditorController controller,
    required RuleEditorScreen screen,
  }) {
    final isAdvanced = controller.mode == EditorMode.advanced;
    final showScreenChecks =
        screen.visionPrecision != null && controller.screenWatch;
    final showKeywords = isAdvanced || controller.keywords.isNotEmpty;
    final showWeb =
        isAdvanced ||
        controller.showDomainOptions ||
        controller.domainAllowlistMode ||
        controller.domainExceptions.isNotEmpty ||
        controller.hasWebTargets();
    final showEscalation =
        isAdvanced ||
        controller.laterAction.isNotEmpty ||
        controller.lockoutRestOfDay ||
        controller.suspendPackage;
    final showExtras =
        isAdvanced ||
        screen.onDelete != null ||
        controller.pause ||
        controller.stopMedia ||
        controller.abandonAudioFocus ||
        controller.buddy ||
        controller.profileId.isNotEmpty;

    if (!isAdvanced) {
      return [
        ...AppsSitesCard.buildItems(
          context,
          controller: controller,
          screen: screen,
        ),
        ScheduleCard(controller: controller, screen: screen),
        ActionCard(controller: controller, screen: screen),
        _AdvancedDisclosureRow(controller: controller, screen: screen),
        ...ConditionsCard.buildItems(controller: controller, screen: screen),
        if (showScreenChecks)
          ScreenChecksCard(controller: controller, screen: screen),
        if (showKeywords) KeywordsCard(controller: controller, screen: screen),
        if (showWeb) WebCard(controller: controller, screen: screen),
        if (showEscalation)
          EscalationCard(controller: controller, screen: screen),
        if (showExtras) ExtrasCard(controller: controller, screen: screen),
      ];
    }

    return [
      const _FlowStageHeader(
        step: '1',
        stageLabel: 'TRIGGER',
        title: 'Apps, Sites & Activity',
        subtitle: 'What this rule watches for',
        icon: Icons.track_changes_rounded,
        tone: LockinTone.info,
      ),
      ...AppsSitesCard.buildItems(
        context,
        controller: controller,
        screen: screen,
      ),
      const _FlowWireConnector(label: 'WHEN', tone: LockinTone.accent),
      const _FlowStageHeader(
        step: '2',
        stageLabel: 'CONDITION FLOW',
        title: 'Block Flow Canvas',
        subtitle: 'Chain schedules, limits & signals with logic blocks',
        icon: Icons.account_tree_outlined,
        tone: LockinTone.accent,
      ),
      ScheduleCard(controller: controller, screen: screen),
      const _FlowWireConnector(label: 'THEN', tone: LockinTone.ok),
      const _FlowStageHeader(
        step: '3',
        stageLabel: 'RESPONSE & ESCALATION',
        title: 'Enforcement Ladder',
        subtitle: 'Primary intervention & repeat follow-up',
        icon: Icons.bolt_rounded,
        tone: LockinTone.ok,
      ),
      ActionCard(controller: controller, screen: screen),
      if (showEscalation) ...[
        const _FlowWireConnector(
          label: 'IF REPEATED',
          tone: LockinTone.accent,
          compact: true,
        ),
        EscalationCard(controller: controller, screen: screen),
      ],
      const SectionLabel(text: 'Fine-tuning & Companions'),
      ...ConditionsCard.buildItems(controller: controller, screen: screen),
      if (showScreenChecks)
        ScreenChecksCard(controller: controller, screen: screen),
      if (showKeywords) KeywordsCard(controller: controller, screen: screen),
      if (showWeb) WebCard(controller: controller, screen: screen),
      if (showExtras) ExtrasCard(controller: controller, screen: screen),
    ];
  }

  static double _gapBefore(List<Widget> items, int index) {
    if (items[index] is _FlowWireConnector ||
        items[index - 1] is _FlowWireConnector) {
      return 2;
    }
    if (items[index] is SectionLabel) return 18;
    if (items[index - 1] is SectionLabel) return 8;
    if (items[index] is _FlowStageHeader) return 8;
    if (items[index - 1] is _FlowStageHeader) return 6;
    return 10;
  }

  @override
  Widget build(BuildContext context) {
    final items = buildItems(context, controller: controller, screen: screen);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (var i = 0; i < items.length; i++) ...[
          if (i > 0) SizedBox(height: _gapBefore(items, i)),
          items[i],
        ],
      ],
    );
  }
}

class _FlowStageHeader extends StatelessWidget {
  const _FlowStageHeader({
    required this.step,
    required this.stageLabel,
    required this.title,
    required this.subtitle,
    required this.icon,
    this.tone = LockinTone.accent,
  });

  final String step, stageLabel, title, subtitle;
  final IconData icon;
  final LockinTone tone;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.tone(tone);
    return Row(
      children: [
        Container(
          width: 26,
          height: 26,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: palette.tint(color, 0.16),
            shape: BoxShape.circle,
            border: Border.all(color: color.withValues(alpha: 0.5)),
          ),
          child: Text(
            step,
            style: LockinType.small(palette).copyWith(
              color: color,
              fontSize: 11.5,
              fontWeight: FontWeight.w700,
            ),
          ),
        ),
        const SizedBox(width: 8),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(icon, size: 13, color: color),
                  const SizedBox(width: 4),
                  Text(
                    stageLabel,
                    style: LockinType.caption(
                      palette,
                    ).copyWith(color: color, fontSize: 10, letterSpacing: 1.15),
                  ),
                  const SizedBox(width: 6),
                  Expanded(
                    child: Text(
                      title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: LockinType.title(
                        palette,
                      ).copyWith(fontSize: 13.5, fontWeight: FontWeight.w700),
                    ),
                  ),
                ],
              ),
              Text(
                subtitle,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: LockinType.small(palette).copyWith(fontSize: 11.5),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _FlowWireConnector extends StatelessWidget {
  const _FlowWireConnector({
    required this.label,
    this.tone = LockinTone.accent,
    this.compact = false,
  });

  final String label;
  final LockinTone tone;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final color = palette.tone(tone);
    final stemH = compact ? 10.0 : 16.0;
    return Padding(
      padding: const EdgeInsets.only(left: 12),
      child: Row(
        children: [
          SizedBox(
            width: 14,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Container(
                  width: 5,
                  height: 5,
                  decoration: BoxDecoration(
                    color: color.withValues(alpha: 0.75),
                    shape: BoxShape.circle,
                  ),
                ),
                Container(
                  width: 2,
                  height: stemH,
                  color: color.withValues(alpha: 0.55),
                ),
                Icon(
                  Icons.arrow_drop_down_rounded,
                  size: 14,
                  color: color.withValues(alpha: 0.85),
                ),
              ],
            ),
          ),
          const SizedBox(width: 6),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
            decoration: BoxDecoration(
              color: palette.tint(color, 0.14),
              borderRadius: BorderRadius.circular(LockinRadius.pill),
              border: Border.all(color: color.withValues(alpha: 0.4)),
            ),
            child: Text(
              label,
              style: LockinType.caption(palette)
                  .copyWith(fontSize: 9.5, color: color, letterSpacing: 1.1),
            ),
          ),
        ],
      ),
    );
  }
}

class _AdvancedDisclosureRow extends StatelessWidget {
  const _AdvancedDisclosureRow({
    required this.controller,
    required this.screen,
  });

  final RuleEditorController controller;
  final RuleEditorScreen screen;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final count = controller.advancedCount;
    final label = count > 0
        ? '$count advanced setting${count == 1 ? '' : 's'} active · Show'
        : (!screen.whenEditable
              ? 'Advanced condition active · Show'
              : 'Advanced conditions & options · Show');
    return LockinCard(
      key: const Key('show-advanced-cards'),
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 7),
      onTap: () => controller.setMode(EditorMode.advanced),
      child: Row(
        children: [
          Icon(
            Icons.tune_rounded,
            size: 18,
            color: count > 0 ? palette.accent : palette.muted,
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              label,
              style: LockinType.small(palette).copyWith(
                color: count > 0 ? palette.accent : palette.muted,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          Icon(Icons.chevron_right_rounded, size: 18, color: palette.muted),
        ],
      ),
    );
  }
}
