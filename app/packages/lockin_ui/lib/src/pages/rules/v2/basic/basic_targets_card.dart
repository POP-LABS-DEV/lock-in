import 'package:flutter/material.dart';

import '../../../../adult_screen_weights.dart';
import '../../../../colors.dart';
import '../../../../lockin_button.dart';
import '../../../../lockin_card.dart';
import '../../../../lockin_chip.dart';
import '../../../../lockin_switch.dart';
import '../../../../notice_banner.dart';
import '../../../../section_label.dart';
import '../../../../type.dart';
import '../../social_app_pack.dart';
import '../../target_icons.dart';
import '../browser_keyword_mode.dart';
import '../models/basic_rule_model.dart';
import '../models/rule_editor_metadata.dart';
import '../models/site_list_label.dart';

part 'basic_target_rows.dart';

String _everyAppDetail(BasicRuleModel model) {
  final names = [
    for (final target in model.targets)
      if (target.wholeApp && target.label.isNotEmpty) target.label,
  ];
  const stay = 'Lock-In and system Settings stay reachable';
  if (names.isEmpty) return stay;
  final shown = names.take(3).join(', ');
  final extra = names.length > 3 ? ' +${names.length - 3}' : '';
  return 'Except $shown$extra. $stay';
}

/// Card 1 of Basic Mode: Targets, Instagram Surfaces, Every App, Vision & Keywords.
class BasicTargetsCard extends StatefulWidget {
  const BasicTargetsCard({
    super.key,
    required this.model,
    required this.metadata,
    this.onAddTarget,
    required this.onRemoveTarget,
    required this.onToggleSurface,
    this.onInAppBlockingChanged,
    this.onSurfacesChanged,
    required this.onModelChanged,
  });

  final BasicRuleModel model;
  final RuleEditorMetadata metadata;
  final VoidCallback? onAddTarget;
  final ValueChanged<String> onRemoveTarget;
  final void Function(String targetId, String surface) onToggleSurface;
  final void Function(String targetId, bool enabled)? onInAppBlockingChanged;
  final void Function(String targetId, List<String> surfaces)?
  onSurfacesChanged;
  final ValueChanged<BasicRuleModel> onModelChanged;

  @override
  State<BasicTargetsCard> createState() => _BasicTargetsCardState();
}

class _BasicTargetsCardState extends State<BasicTargetsCard> {
  final TextEditingController _kwCtrl = TextEditingController();
  final FocusNode _kwFocus = FocusNode();
  bool _showKeywords = false;

  @override
  void initState() {
    super.initState();
    _showKeywords = widget.model.keywords.isNotEmpty;
  }

  @override
  void dispose() {
    _kwCtrl.dispose();
    _kwFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final model = widget.model;
    final meta = widget.metadata;
    final weights = AdultScreenWeights.fromWire(meta.visionPrecision);
    final hasVision =
        weights != null ||
        meta.hasExtension('lock-in.extension.vision.adult') ||
        model.screenWatch;

    return LockinCard(
      padding: const EdgeInsets.all(18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              const Expanded(child: SectionLabel(text: 'Targets & Detection')),
              if (widget.onAddTarget != null)
                _AddPill(label: '+ Add', onTap: widget.onAddTarget!),
            ],
          ),
          const SizedBox(height: 12),
          if (model.targets.isEmpty &&
              !model.everythingMode &&
              !model.screenWatch &&
              model.keywords.isEmpty)
            Container(
              width: double.infinity,
              padding: const EdgeInsets.all(14),
              decoration: BoxDecoration(
                color: p.surfaceHigh.withValues(alpha: 0.35),
                borderRadius: BorderRadius.circular(14),
                border: Border.all(color: p.line),
              ),
              child: Text(
                model.targetsOptional
                    ? 'Optional for Ring Alarm — add apps or sites only if you want this alarm tied to opening them.'
                    : 'Tap + Add to pick apps, websites, site lists, or curated packs.',
                style: LockinType.small(p)
                    .copyWith(fontSize: 13.5, height: 1.4),
              ),
            )
          else ...[
            if (model.everythingMode) ...[
              _EveryAppRow(
                detail: _everyAppDetail(model),
                onRemove: () => widget.onModelChanged(
                  model.copyWith(everythingMode: false),
                ),
              ),
              const SizedBox(height: 10),
            ],
            for (var i = 0; i < model.targets.length; i++) ...[
              if (i > 0) const SizedBox(height: 10),
              _TargetTile(
                target: model.targets[i],
                leftOut: model.everythingMode && model.targets[i].wholeApp,
                metadata: meta,
                onRemove: () => widget.onRemoveTarget(model.targets[i].id),
                onToggleSurface: (s) =>
                    widget.onToggleSurface(model.targets[i].id, s),
                onInAppBlockingChanged: widget.onInAppBlockingChanged == null
                    ? null
                    : (value) => widget.onInAppBlockingChanged!(
                        model.targets[i].id,
                        value,
                      ),
                onSurfacesChanged: widget.onSurfacesChanged == null
                    ? null
                    : (surfaces) => widget.onSurfacesChanged!(
                        model.targets[i].id,
                        surfaces,
                      ),
              ),
            ],
          ],
          const SizedBox(height: 16),
          Wrap(
            spacing: 10,
            runSpacing: 10,
            children: [
              LockinChip(
                label: 'Every App',
                comfortable: true,
                icon: Icons.apps_rounded,
                selected: model.everythingMode,
                onTap: () => widget.onModelChanged(
                  model.copyWith(everythingMode: !model.everythingMode),
                ),
              ),
              if (hasVision)
                LockinChip(
                  label: 'Screen Check',
                  comfortable: true,
                  icon: Icons.visibility_outlined,
                  selected: model.screenWatch,
                  onTap: () => widget.onModelChanged(
                    model.copyWith(screenWatch: !model.screenWatch),
                  ),
                ),
              LockinChip(
                label: model.keywords.isEmpty
                    ? 'Keywords'
                    : 'Keywords (${model.keywords.length})',
                comfortable: true,
                icon: Icons.text_fields_rounded,
                selected: _showKeywords || model.keywords.isNotEmpty,
                onTap: () => setState(() => _showKeywords = !_showKeywords),
              ),
            ],
          ),
          if (model.countMedia) ...[
            const SizedBox(height: 14),
            _CountMediaRow(
              onRemove: () =>
                  widget.onModelChanged(model.copyWith(countMedia: false)),
            ),
          ],
          if (model.screenWatch) ...[
            const SizedBox(height: 12),
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: p.info.withValues(alpha: 0.08),
                borderRadius: BorderRadius.circular(14),
                border: Border.all(color: p.info.withValues(alpha: 0.35)),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      Icon(Icons.visibility_outlined, size: 16, color: p.info),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          'On-Device Screen Check${weights != null ? ' · ${weights.label}' : ''}',
                          style: LockinType.small(p).copyWith(
                            color: p.info,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 6,
                    runSpacing: 6,
                    children: [
                      for (final c in [
                        ('adult', 'Adult content'),
                        for (final vc in meta.viceCategories)
                          if (vc.id != 'adult')
                            (vc.id, '${vc.displayName} (WIP)'),
                      ])
                        LockinChip(
                          label: c.$2,
                          dense: true,
                          selected: model.visionCategories.contains(c.$1),
                          onTap: () {
                            final next = {...model.visionCategories};
                            if (next.contains(c.$1) && next.length > 1) {
                              next.remove(c.$1);
                            } else {
                              next.add(c.$1);
                            }
                            widget.onModelChanged(
                              model.copyWith(visionCategories: next),
                            );
                          },
                        ),
                    ],
                  ),
                  if (model.visionCategories.any((id) => id != 'adult')) ...[
                    const SizedBox(height: 10),
                    const NoticeBanner(
                      tone: NoticeTone.warning,
                      message:
                          'WIP — Non-adult visual categories are uncalibrated '
                          'and untested on real screens. They will most likely '
                          'not work and can cause dangerous bugs (false '
                          'lockouts or missed blocks). Do not enable unless '
                          'you know what you are doing.',
                    ),
                  ],
                ],
              ),
            ),
          ],
          if (_showKeywords || model.keywords.isNotEmpty) ...[
            const SizedBox(height: 12),
            Row(
              children: [
                Expanded(
                  child: TextField(
                    controller: _kwCtrl,
                    focusNode: _kwFocus,
                    textInputAction: TextInputAction.done,
                    style: LockinType.body(p),
                    decoration: InputDecoration(
                      hintText: 'Add word or phrase...',
                      hintStyle: LockinType.small(p).copyWith(color: p.faint),
                      filled: true,
                      fillColor: p.surfaceHigh.withValues(alpha: 0.45),
                      isDense: true,
                      border: OutlineInputBorder(
                        borderRadius: BorderRadius.circular(12),
                        borderSide: BorderSide(color: p.line),
                      ),
                    ),
                    // Default completion unfocuses the field. Stay put so the
                    // next term can be typed without clicking back in.
                    onEditingComplete: () => _addKeyword(_kwCtrl.text),
                  ),
                ),
                const SizedBox(width: 8),
                TextFieldTapRegion(
                  child: LockinButton(
                    label: 'Add',
                    kind: LockinButtonKind.secondary,
                    onPressed: () => _addKeyword(_kwCtrl.text),
                  ),
                ),
              ],
            ),
            if (model.keywords.isNotEmpty) ...[
              const SizedBox(height: 8),
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  for (final kw in model.keywords)
                    Container(
                      padding: const EdgeInsets.fromLTRB(10, 5, 6, 5),
                      decoration: BoxDecoration(
                        color: p.surfaceHigh.withValues(alpha: 0.65),
                        borderRadius: BorderRadius.circular(LockinRadius.pill),
                        border: Border.all(color: p.line),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            kw,
                            style: LockinType.small(p).copyWith(color: p.text),
                          ),
                          const SizedBox(width: 4),
                          InkWell(
                            onTap: () => widget.onModelChanged(
                              model.copyWith(
                                keywords: [...model.keywords]..remove(kw),
                              ),
                            ),
                            child: Icon(
                              Icons.close_rounded,
                              size: 14,
                              color: p.muted,
                            ),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            ],
            const SizedBox(height: 16),
            BrowserKeywordMode(
              smartFilter: model.smartFilter,
              onChanged: (smart) =>
                  widget.onModelChanged(model.copyWith(smartFilter: smart)),
            ),
          ],
        ],
      ),
    );
  }

  void _addKeyword(String raw) {
    final trimmed = raw.trim();
    if (trimmed.isNotEmpty && !widget.model.keywords.contains(trimmed)) {
      _kwCtrl.clear();
      widget.onModelChanged(
        widget.model.copyWith(keywords: [...widget.model.keywords, trimmed]),
      );
    }
    _kwFocus.requestFocus();
  }
}
