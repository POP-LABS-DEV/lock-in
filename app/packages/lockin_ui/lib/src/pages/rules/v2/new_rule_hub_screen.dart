import 'package:flutter/material.dart';

import '../../../colors.dart';
import '../../../icon_badge.dart';
import '../../../lockin_card.dart';
import '../../../lockin_chip.dart';
import '../../../lockin_pill.dart';
import '../../../lockin_scaffold.dart';
import '../../../section_label.dart';
import '../../../type.dart';
import 'models/rule_template.dart';

/// Creation Hub opened from `+ Create rule`, unifying Basic, Advanced Flow,
/// Draft From a Sentence, and installed-extension Templates.
class NewRuleHubScreen extends StatefulWidget {
  const NewRuleHubScreen({
    super.key,
    required this.templates,
    required this.installedExtensionIds,
    this.onBack,
    this.onCreateBasic,
    this.onCreateFlow,
    this.onDraftFromSentence,
    this.onSelectTemplate,
  });

  final List<RuleTemplate> templates;
  final Set<String> installedExtensionIds;
  final VoidCallback? onBack;
  final VoidCallback? onCreateBasic;
  final VoidCallback? onCreateFlow;
  final VoidCallback? onDraftFromSentence;
  final ValueChanged<RuleTemplate>? onSelectTemplate;

  @override
  State<NewRuleHubScreen> createState() => _NewRuleHubScreenState();
}

class _NewRuleHubScreenState extends State<NewRuleHubScreen> {
  static const _filterAll = '__all__';
  static const _filterBasic = '__basic__';
  static const _filterFlow = '__flow__';

  String _filter = _filterAll;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final available = filterTemplatesForExtensions(
      widget.templates,
      widget.installedExtensionIds,
    );

    final extLabels = <String>[];
    final seenLabels = <String>{};
    for (final t in available) {
      final label = t.extensionLabel;
      if (label != null && label.isNotEmpty && seenLabels.add(label)) {
        extLabels.add(label);
      }
    }

    final visible = available.where((t) {
      if (_filter == _filterAll) return true;
      if (_filter == _filterBasic) return t.mode == RuleTemplateMode.basic;
      if (_filter == _filterFlow) return t.mode == RuleTemplateMode.flow;
      return t.extensionLabel == _filter;
    }).toList();

    return LockinScaffold(
      title: 'New Rule',
      onBack: widget.onBack,
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 8, 20, 28),
        children: [
          const SectionLabel(text: 'Start From Scratch'),
          const SizedBox(height: 10),
          IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Expanded(
                  child: _HeroStartCard(
                    icon: Icons.shield_outlined,
                    tone: LockinTone.accent,
                    title: 'Basic Rule',
                    subtitle:
                        'Block, limit, or ring an alarm on apps & conditions.',
                    onTap: widget.onCreateBasic,
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: _HeroStartCard(
                    icon: Icons.account_tree_outlined,
                    tone: LockinTone.info,
                    title: 'Advanced Flow',
                    subtitle: 'Connect separate detection, logic & punishment blocks.',
                    onTap: widget.onCreateFlow,
                  ),
                ),
              ],
            ),
          ),
          if (widget.onDraftFromSentence != null) ...[
            const SizedBox(height: 12),
            LockinCard(
              onTap: widget.onDraftFromSentence,
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
              child: Row(
                children: [
                  const IconBadge(
                    icon: Icons.auto_fix_high_rounded,
                    tone: LockinTone.accent,
                    size: 40,
                  ),
                  const SizedBox(width: 14),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Draft From a Sentence',
                          style: LockinType.title(palette),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          'Describe what you want in plain English',
                          style: LockinType.body(palette)
                              .copyWith(fontSize: 13.5),
                        ),
                      ],
                    ),
                  ),
                  Icon(
                    Icons.chevron_right_rounded,
                    color: palette.muted,
                    size: 22,
                  ),
                ],
              ),
            ),
          ],
          const SizedBox(height: 24),
          const SectionLabel(text: 'Templates From Your Extensions'),
          const SizedBox(height: 12),
          SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: Row(
              children: [
                LockinChip(
                  label: 'All',
                  selected: _filter == _filterAll,
                  onTap: () => setState(() => _filter = _filterAll),
                ),
                const SizedBox(width: 8),
                LockinChip(
                  label: 'Basic',
                  selected: _filter == _filterBasic,
                  onTap: () => setState(() => _filter = _filterBasic),
                ),
                const SizedBox(width: 8),
                LockinChip(
                  label: 'Flow',
                  selected: _filter == _filterFlow,
                  onTap: () => setState(() => _filter = _filterFlow),
                ),
                for (final label in extLabels) ...[
                  const SizedBox(width: 8),
                  LockinChip(
                    label: label,
                    selected: _filter == label,
                    onTap: () => setState(() => _filter = label),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(height: 14),
          if (visible.isEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 20),
              child: Text(
                'No templates match this filter.',
                style: LockinType.body(palette),
              ),
            )
          else
            for (var i = 0; i < visible.length; i++) ...[
              if (i > 0) const SizedBox(height: 12),
              _TemplateCard(
                template: visible[i],
                onTap: () => widget.onSelectTemplate?.call(visible[i]),
              ),
            ],
        ],
      ),
    );
  }
}

class _HeroStartCard extends StatelessWidget {
  const _HeroStartCard({
    required this.icon,
    required this.tone,
    required this.title,
    required this.subtitle,
    this.onTap,
  });

  final IconData icon;
  final LockinTone tone;
  final String title;
  final String subtitle;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final accent = palette.tone(tone);
    return LockinCard(
      onTap: onTap,
      glow: accent,
      borderColor: accent.withValues(alpha: 0.34),
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          IconBadge(icon: icon, tone: tone, size: 42),
          const SizedBox(height: 14),
          Text(
            title,
            style: LockinType.title(palette)
                .copyWith(fontSize: 16.5, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 6),
          Text(
            subtitle,
            style: LockinType.body(palette)
                .copyWith(fontSize: 13.5, height: 1.38),
          ),
        ],
      ),
    );
  }
}

class _TemplateCard extends StatelessWidget {
  const _TemplateCard({required this.template, this.onTap});

  final RuleTemplate template;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final badgeTone = template.mode == RuleTemplateMode.flow
        ? LockinTone.info
        : template.tone;
    return LockinCard(
      onTap: onTap,
      sideBar: palette.tone(badgeTone),
      padding: const EdgeInsets.fromLTRB(18, 14, 16, 15),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              LockinPill(label: template.modeLabel, tone: badgeTone, dot: true),
              if (template.extensionLabel != null) ...[
                const SizedBox(width: 8),
                Text(
                  template.extensionLabel!,
                  style: LockinType.small(palette)
                      .copyWith(fontSize: 12.5, color: palette.faint),
                ),
              ],
              const Spacer(),
              Icon(template.icon, size: 18, color: palette.muted),
            ],
          ),
          const SizedBox(height: 9),
          Text(
            template.title,
            style: LockinType.title(palette)
                .copyWith(fontSize: 16.5, fontWeight: FontWeight.w700),
          ),
          const SizedBox(height: 4),
          Text(
            template.subtitle,
            style: LockinType.body(palette)
                .copyWith(fontSize: 13.5, height: 1.38),
          ),
        ],
      ),
    );
  }
}
