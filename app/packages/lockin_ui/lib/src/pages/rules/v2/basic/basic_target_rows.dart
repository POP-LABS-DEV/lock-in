part of 'basic_targets_card.dart';

class _CountMediaRow extends StatelessWidget {
  const _CountMediaRow({required this.onRemove});

  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.fromLTRB(14, 10, 6, 10),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          Icon(Icons.headphones_outlined, size: 18, color: p.accent),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Background playback counts',
                  style: LockinType.body(p)
                      .copyWith(fontWeight: FontWeight.w700),
                ),
                Text(
                  'Audio or video behind another app',
                  style: LockinType.small(p),
                ),
              ],
            ),
          ),
          IconButton(
            onPressed: onRemove,
            icon: Icon(Icons.close_rounded, size: 18, color: p.muted),
            constraints: const BoxConstraints.tightFor(width: 32, height: 32),
            padding: EdgeInsets.zero,
          ),
        ],
      ),
    );
  }
}

class _EveryAppRow extends StatelessWidget {
  const _EveryAppRow({required this.onRemove, required this.detail});

  final VoidCallback onRemove;
  final String detail;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: p.accent.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.accent.withValues(alpha: 0.4)),
      ),
      child: Row(
        children: [
          Icon(Icons.apps_rounded, size: 20, color: p.accent),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Every App',
                  style: LockinType.body(p)
                      .copyWith(fontWeight: FontWeight.w700),
                ),
                Text(detail, style: LockinType.small(p)),
              ],
            ),
          ),
          IconButton(
            onPressed: onRemove,
            icon: Icon(Icons.close_rounded, size: 18, color: p.muted),
            constraints: const BoxConstraints.tightFor(width: 32, height: 32),
            padding: EdgeInsets.zero,
          ),
        ],
      ),
    );
  }
}

class _TargetTile extends StatelessWidget {
  const _TargetTile({
    required this.target,
    required this.metadata,
    required this.onRemove,
    required this.onToggleSurface,
    this.leftOut = false,
    this.onInAppBlockingChanged,
    this.onSurfacesChanged,
  });

  final BasicTargetItem target;
  final bool leftOut;
  final RuleEditorMetadata metadata;
  final VoidCallback onRemove;
  final ValueChanged<String> onToggleSurface;
  final ValueChanged<bool>? onInAppBlockingChanged;
  final ValueChanged<List<String>>? onSurfacesChanged;

  List<SocialAppSurfaceChoice> get _choices {
    final pack = metadata.packForTarget(
      extensionId: target.extensionId,
      appId: target.id,
    );
    if (pack != null && pack.surfaces.isNotEmpty) return pack.surfaces;
    if (target.availableSurfaces.isEmpty && target.selectedSurfaces.isEmpty) {
      return const [];
    }
    final seen = <String>{};
    final choices = <SocialAppSurfaceChoice>[];
    for (final raw in [
      ...target.availableSurfaces,
      ...target.selectedSurfaces,
    ]) {
      if (raw.isEmpty || !seen.add(raw)) continue;
      choices.add(SocialAppSurfaceChoice(key: raw, label: raw, group: ''));
    }
    return choices;
  }

  bool _selected(SocialAppSurfaceChoice choice) =>
      target.selectedSurfaces.contains(choice.key) ||
      target.selectedSurfaces.contains(choice.label);

  void _toggle(SocialAppSurfaceChoice choice) {
    final selected = [...target.selectedSurfaces];
    final on = _selected(choice);
    selected.removeWhere(
      (stored) => stored == choice.key || stored == choice.label,
    );
    if (!on) selected.add(choice.key);
    final replace = onSurfacesChanged;
    if (replace != null) {
      replace(selected);
      return;
    }
    onToggleSurface(choice.key);
  }

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    final choices = _choices;
    final selectedCount = choices.where(_selected).length;
    final sub = leftOut
        ? 'Stays open'
        : choices.isNotEmpty
        ? (target.inAppBlocking
              ? (selectedCount == 0
                    ? 'Choose surfaces'
                    : '$selectedCount ${selectedCount == 1 ? 'surface' : 'surfaces'}')
              : 'Entire app')
        : (target.subtitle.isNotEmpty
              ? target.subtitle
              : switch (target.kind) {
                  'host' => 'Website',
                  'list' => 'Site list',
                  'app_list' => 'App List',
                  _ =>
                    target.platformLabel.isNotEmpty
                        ? target.platformLabel
                        : 'App',
                });

    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: p.surfaceHigh.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(14),
        border: Border.all(color: p.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              _TargetIcon(target: target),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      targetDisplayName(
                        kind: target.kind,
                        id: target.id,
                        label: target.label,
                        extensionId: target.extensionId,
                      ),
                      style: LockinType.body(
                        p,
                      ).copyWith(fontWeight: FontWeight.w700, fontSize: 15.5),
                    ),
                    const SizedBox(height: 1),
                    Text(sub, style: LockinType.small(p)),
                  ],
                ),
              ),
              IconButton(
                onPressed: onRemove,
                icon: Icon(Icons.close_rounded, size: 18, color: p.muted),
                constraints: const BoxConstraints.tightFor(
                  width: 32,
                  height: 32,
                ),
                padding: EdgeInsets.zero,
              ),
            ],
          ),
          if (choices.isNotEmpty) ...[
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: Text(
                    'In-app blocking',
                    style: LockinType.body(p)
                        .copyWith(fontWeight: FontWeight.w700, fontSize: 14),
                  ),
                ),
                LockinSwitch(
                  value: target.inAppBlocking,
                  onChanged: onInAppBlockingChanged,
                ),
              ],
            ),
            if (target.inAppBlocking) ...[
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final surface in choices)
                    LockinChip(
                      label: surface.label,
                      dense: true,
                      selected: _selected(surface),
                      onTap: () => _toggle(surface),
                    ),
                ],
              ),
            ],
          ],
        ],
      ),
    );
  }
}

class _TargetIcon extends StatelessWidget {
  const _TargetIcon({required this.target});

  final BasicTargetItem target;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    if (!target.suspectedNsfw &&
        target.iconBytes != null &&
        target.iconBytes!.isNotEmpty) {
      return ClipRRect(
        borderRadius: BorderRadius.circular(10),
        child: Image.memory(
          target.iconBytes!,
          width: 38,
          height: 38,
          fit: BoxFit.cover,
          errorBuilder: (_, _, _) => _fallback(p),
        ),
      );
    }
    return _fallback(p);
  }

  Widget _fallback(LockinPalette p) {
    final semanticIcon = targetIconFor(
      kind: target.kind,
      id: target.id,
      title: target.label,
      extensionId: target.extensionId ?? '',
      suspectedNsfw: target.suspectedNsfw,
    );
    final semanticTone = targetToneFor(
      kind: target.kind,
      id: target.id,
      title: target.label,
      extensionId: target.extensionId ?? '',
      suspectedNsfw: target.suspectedNsfw,
    );
    final accent = semanticTone == LockinTone.danger
        ? p.danger
        : target.badgeColor != null
        ? Color(target.badgeColor!)
        : p.accent;
    final letter = target.label.isEmpty ? '?' : target.label[0].toUpperCase();
    return Container(
      width: 38,
      height: 38,
      decoration: BoxDecoration(
        color: accent.withValues(alpha: 0.16),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: accent.withValues(alpha: 0.35)),
      ),
      alignment: Alignment.center,
      child: semanticIcon != Icons.apps_outlined
          ? Icon(semanticIcon, size: 19, color: accent)
          : Text(
              letter,
              style: TextStyle(
                fontSize: 16,
                fontWeight: FontWeight.w700,
                color: accent,
              ),
            ),
    );
  }
}

class _AddPill extends StatelessWidget {
  const _AddPill({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Material(
      color: p.accent.withValues(alpha: 0.14),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        side: BorderSide(color: p.accent.withValues(alpha: 0.45)),
      ),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          child: Text(
            label,
            style: LockinType.small(p)
                .copyWith(color: p.accent, fontWeight: FontWeight.w700),
          ),
        ),
      ),
    );
  }
}
