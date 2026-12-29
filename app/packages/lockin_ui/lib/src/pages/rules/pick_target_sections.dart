part of 'pick_target_screen.dart';

class _TargetModeBar extends StatelessWidget {
  const _TargetModeBar({
    required this.selected,
    required this.counts,
    required this.onSelected,
  });

  final int selected;
  final List<int> counts;
  final ValueChanged<int> onSelected;

  static const _labels = ['All', 'Apps', 'Lists', 'Web'];

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: p.line),
      ),
      child: Row(
        children: [
          for (var i = 0; i < _labels.length; i++)
            Expanded(
              child: GestureDetector(
                onTap: () => onSelected(i),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 160),
                  padding: const EdgeInsets.symmetric(
                    vertical: 8,
                    horizontal: 6,
                  ),
                  decoration: BoxDecoration(
                    color: selected == i ? p.accent : Colors.transparent,
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                  ),
                  alignment: Alignment.center,
                  child: Text(
                    i > 0 && counts[i] > 0
                        ? '${_labels[i]} · ${counts[i]}'
                        : _labels[i],
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: LockinType.small(p).copyWith(
                      fontSize: 12.5,
                      fontWeight: FontWeight.w700,
                      color: selected == i ? p.onAccent : p.muted,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _AppRuleFilterBar extends StatelessWidget {
  const _AppRuleFilterBar({
    required this.selected,
    required this.unblockedCount,
    required this.ruledCount,
    required this.allCount,
    required this.onSelected,
  });

  final _AppFilter selected;
  final int unblockedCount;
  final int ruledCount;
  final int allCount;
  final ValueChanged<_AppFilter> onSelected;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            LockinChip(
              key: const Key('app-filter-unblocked'),
              label: 'Unblocked · $unblockedCount',
              selected: selected == _AppFilter.unblocked,
              onTap: () => onSelected(_AppFilter.unblocked),
            ),
            LockinChip(
              key: const Key('app-filter-all'),
              label: 'All · $allCount',
              selected: selected == _AppFilter.all,
              onTap: () => onSelected(_AppFilter.all),
            ),
            LockinChip(
              key: const Key('app-filter-ruled'),
              label: 'Has rule · $ruledCount',
              selected: selected == _AppFilter.ruled,
              onTap: () => onSelected(_AppFilter.ruled),
            ),
          ],
        ),
        if (selected == _AppFilter.unblocked && ruledCount > 0) ...[
          const SizedBox(height: 6),
          Text(
            'Hiding $ruledCount ${ruledCount == 1 ? 'app' : 'apps'} that already have an active rule.',
            style: LockinType.small(p).copyWith(fontSize: 12, color: p.faint),
          ),
        ],
      ],
    );
  }
}

class _SectionHeader extends StatelessWidget {
  const _SectionHeader({required this.title, this.trailing});

  final String title;
  final String? trailing;

  @override
  Widget build(BuildContext context) {
    final p = LockinPalette.of(context);
    return Row(
      children: [
        Expanded(
          child: Text(
            title,
            style: LockinType.caption(p)
                .copyWith(fontSize: 11.5, letterSpacing: 1.0, color: p.muted),
          ),
        ),
        if (trailing != null)
          Text(
            trailing!,
            style: LockinType.small(p)
                .copyWith(color: p.muted, fontWeight: FontWeight.w600),
          ),
      ],
    );
  }
}

class _SelectedTargetsCard extends StatelessWidget {
  const _SelectedTargetsCard({
    required this.count,
    required this.summary,
    required this.apps,
    required this.appLists,
    required this.surfaces,
    required this.lists,
    required this.categories,
    required this.domains,
    required this.onClearAll,
    required this.onRemoveApp,
    required this.onRemoveAppList,
    required this.onRemoveSurface,
    required this.onRemoveList,
    required this.onRemoveCategory,
    required this.onRemoveDomain,
  });

  final int count;
  final String summary;
  final List<RuleTarget> apps;
  final List<RuleTarget> appLists;
  final List<RuleTarget> surfaces;
  final List<RuleTarget> lists;
  final List<RuleTarget> categories;
  final List<RuleTarget> domains;
  final VoidCallback onClearAll;
  final ValueChanged<String> onRemoveApp;
  final ValueChanged<String> onRemoveAppList;
  final ValueChanged<String> onRemoveSurface;
  final ValueChanged<String> onRemoveList;
  final ValueChanged<String> onRemoveCategory;
  final ValueChanged<String> onRemoveDomain;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    Widget chip(
      RuleTarget t,
      ValueChanged<String> onRemove, {
      bool app = false,
      bool host = false,
    }) => Container(
      padding: const EdgeInsets.fromLTRB(8, 5, 6, 5),
      decoration: BoxDecoration(
        color: palette.surfaceHigh.withValues(alpha: 0.7),
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        border: Border.all(color: palette.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (app || (host && t.image != null && t.image!.isNotEmpty))
            TargetIcon(
              name: t.name,
              image: t.image,
              icon: t.icon,
              tone: targetToneFor(
                kind: host ? 'host' : t.kind,
                id: t.id,
                title: t.name,
                extensionId: t.extensionId,
              ),
              size: 18,
            )
          else
            Icon(
              (t.icon != Icons.apps_outlined &&
                      t.icon != Icons.shield_rounded &&
                      t.icon != Icons.category_rounded)
                  ? t.icon
                  : targetIconFor(
                      kind: host ? 'host' : t.kind,
                      id: t.id,
                      title: t.name,
                      extensionId: t.extensionId,
                    ),
              size: 14,
              color: () {
                final tone = targetToneFor(
                  kind: host ? 'host' : t.kind,
                  id: t.id,
                  title: t.name,
                  extensionId: t.extensionId,
                );
                if (tone == LockinTone.danger ||
                    t.icon == Icons.no_adult_content_rounded) {
                  return palette.danger;
                }
                return palette.accent;
              }(),
            ),
          const SizedBox(width: 6),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 160),
            child: Text(
              t.name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: LockinType.small(palette)
                  .copyWith(color: palette.text, fontWeight: FontWeight.w600),
            ),
          ),
          const SizedBox(width: 4),
          InkWell(
            borderRadius: BorderRadius.circular(LockinRadius.pill),
            onTap: () => onRemove(t.id),
            child: Padding(
              padding: const EdgeInsets.all(2),
              child: Icon(Icons.close_rounded, size: 14, color: palette.muted),
            ),
          ),
        ],
      ),
    );

    final chips = <Widget>[
      for (final t in apps) chip(t, onRemoveApp, app: true),
      for (final t in appLists) chip(t, onRemoveAppList),
      for (final t in surfaces) chip(t, onRemoveSurface),
      for (final t in lists) chip(t, onRemoveList),
      for (final t in categories) chip(t, onRemoveCategory),
      for (final t in domains) chip(t, onRemoveDomain, host: true),
    ];

    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: palette.accent.withValues(alpha: 0.38)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Text(
                'SELECTED',
                style: LockinType.caption(palette).copyWith(
                  fontSize: 11,
                  letterSpacing: 1.0,
                  color: palette.accent,
                ),
              ),
              const SizedBox(width: 8),
              LockinPill(label: '$count picked', tone: LockinTone.accent),
              const Spacer(),
              GestureDetector(
                onTap: onClearAll,
                child: Text(
                  'Clear',
                  style: LockinType.small(
                    palette,
                  ).copyWith(color: palette.muted, fontWeight: FontWeight.w600),
                ),
              ),
            ],
          ),
          if (chips.isNotEmpty) ...[
            const SizedBox(height: 10),
            Wrap(spacing: 6, runSpacing: 6, children: chips),
          ],
          const SizedBox(height: 10),
          Text(
            summary,
            style: LockinType.small(palette).copyWith(color: palette.muted),
          ),
        ],
      ),
    );
  }
}

class _CategoryTargetsSection extends StatelessWidget {
  const _CategoryTargetsSection({
    required this.categories,
    required this.selectedListIds,
    required this.selectedCategoryIds,
    required this.listAllows,
    required this.onToggleList,
    required this.onToggleCategory,
    required this.onEditList,
  });

  final List<RuleTarget> categories;
  final Set<String> selectedListIds;
  final Set<String> selectedCategoryIds;
  final Map<String, List<String>> listAllows;
  final ValueChanged<String> onToggleList;
  final ValueChanged<String> onToggleCategory;
  final ValueChanged<RuleTarget> onEditList;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final lists = categories.where((c) => c.kind == 'list').toList();
    final cats = categories.where((c) => c.kind == 'category').toList();
    if (lists.isEmpty && cats.isEmpty) return const SizedBox.shrink();

    String subtitle(RuleTarget target) {
      if (target.kind != 'list') return target.detail;
      final hosts = listAllows[target.id] ?? const <String>[];
      if (hosts.isEmpty) return target.detail;
      final shown = hosts.take(2).join(', ');
      final extra = hosts.length > 2 ? ' +${hosts.length - 2}' : '';
      return 'Except $shown$extra';
    }

    Widget row(RuleTarget t, bool active, ValueChanged<String> toggle) {
      final icon =
          (t.icon != Icons.apps_outlined &&
              t.icon != Icons.shield_rounded &&
              t.icon != Icons.category_rounded)
          ? t.icon
          : targetIconFor(
              kind: t.kind,
              id: t.id,
              title: t.name,
              extensionId: t.extensionId,
            );
      final semanticTone = targetToneFor(
        kind: t.kind,
        id: t.id,
        title: t.name,
        extensionId: t.extensionId,
      );
      return GroupRow(
        icon: icon,
        tone: active ? LockinTone.accent : (semanticTone ?? LockinTone.neutral),
        title: t.name,
        subtitle: subtitle(t),
        trailing: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (t.kind == 'list')
              TextButton(
                key: Key('list-exception-edit-${t.id}'),
                onPressed: () => onEditList(t),
                style: TextButton.styleFrom(
                  foregroundColor: palette.accent,
                  padding: const EdgeInsets.symmetric(horizontal: 8),
                  minimumSize: const Size(0, 32),
                  tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                ),
                child: Text(
                  'Edit',
                  style: LockinType.small(palette).copyWith(
                    color: palette.accent,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            LockinCheckbox(checked: active),
          ],
        ),
        onTap: () => toggle(t.id),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (lists.isNotEmpty) ...[
          const SizedBox(height: 18),
          _SectionHeader(
            title: 'SITE BLOCKLISTS',
            trailing:
                '${lists.where((l) => selectedListIds.contains(l.id)).length} picked',
          ),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              for (final l in lists)
                row(l, selectedListIds.contains(l.id), onToggleList),
            ],
          ),
        ],
        if (cats.isNotEmpty) ...[
          const SizedBox(height: 18),
          _SectionHeader(
            title: 'DETECTION CATEGORIES',
            trailing:
                '${cats.where((c) => selectedCategoryIds.contains(c.id)).length} picked',
          ),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              for (final c in cats)
                row(c, selectedCategoryIds.contains(c.id), onToggleCategory),
            ],
          ),
        ],
      ],
    );
  }
}

class _WebTargetsSection extends StatelessWidget {
  const _WebTargetsSection({
    required this.surfaces,
    this.domains = const [],
    required this.selectedSurfaceIds,
    required this.selectedDomainIds,
    required this.domainCatalog,
    required this.inputGeneration,
    required this.onToggleSurface,
    required this.onAddCatalogDomain,
    required this.onDomainChanged,
    required this.onAddDomain,
  });

  final List<RuleTarget> surfaces;
  final List<RuleTarget> domains;
  final Set<String> selectedSurfaceIds;
  final Set<String> selectedDomainIds;
  final DomainCatalog? domainCatalog;
  final int inputGeneration;
  final ValueChanged<String> onToggleSurface;
  final ValueChanged<DomainCatalogEntry> onAddCatalogDomain;
  final ValueChanged<String> onDomainChanged;
  final VoidCallback onAddDomain;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final catalog = domainCatalog;
    final pickedSurfaces = surfaces
        .where((s) => selectedSurfaceIds.contains(s.id))
        .length;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (surfaces.isNotEmpty) ...[
          _SectionHeader(
            title: 'WEB & APP SURFACES',
            trailing: '$pickedSurfaces picked',
          ),
          const SizedBox(height: 10),
          LockinGroup(
            children: [
              for (final s in surfaces)
                GroupRow(
                  icon: s.icon,
                  tone: selectedSurfaceIds.contains(s.id)
                      ? LockinTone.accent
                      : LockinTone.neutral,
                  title: s.name,
                  subtitle: s.detail,
                  trailing: LockinCheckbox(
                    checked: selectedSurfaceIds.contains(s.id),
                  ),
                  onTap: () => onToggleSurface(s.id),
                ),
            ],
          ),
          const SizedBox(height: 20),
        ],
        _SectionHeader(
          title: 'WEBSITES & URL PATTERNS',
          trailing: '${selectedDomainIds.length} picked',
        ),
        const SizedBox(height: 10),
        _ManualAddCard(
          title: 'Add a domain, wildcard, or path',
          subtitle: 'Examples: instagram.com, *anime*, *.casino, reddit.com/r/rust, youtube.com/shorts',
          fieldKey: ValueKey('domain_$inputGeneration'),
          hint: 'instagram.com',
          onChanged: onDomainChanged,
          onSubmit: onAddDomain,
        ),
        if (catalog != null && catalog.hasAnySection) ...[
          const SizedBox(height: 12),
          Container(
            decoration: BoxDecoration(
              color: palette.surface,
              borderRadius: BorderRadius.circular(18),
              border: Border.all(color: palette.line),
            ),
            clipBehavior: Clip.antiAlias,
            child: Theme(
              data: Theme.of(context)
                  .copyWith(dividerColor: Colors.transparent),
              child: Column(
                children: [
                  _catalogTile(
                    palette,
                    'Popular domains',
                    catalog.popular,
                    Icons.public_rounded,
                  ),
                  _catalogTile(
                    palette,
                    'Blocklist domains',
                    catalog.blocklists,
                    Icons.shield_outlined,
                  ),
                  _catalogTile(
                    palette,
                    'Site collections',
                    catalog.siteCollections,
                    Icons.video_library_outlined,
                  ),
                ],
              ),
            ),
          ),
        ],
      ],
    );
  }

  Widget _catalogTile(
    LockinPalette palette,
    String title,
    List<DomainCatalogEntry> entries,
    IconData icon,
  ) {
    if (entries.isEmpty) return const SizedBox.shrink();
    final byId = {for (final d in domains) d.id.toLowerCase(): d};
    return ExpansionTile(
      initiallyExpanded: false,
      tilePadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 2),
      childrenPadding: const EdgeInsets.fromLTRB(14, 0, 14, 14),
      iconColor: palette.muted,
      collapsedIconColor: palette.muted,
      leading: Icon(icon, size: 18, color: palette.accent),
      title: Text(
        title,
        style: LockinType.body(palette).copyWith(fontWeight: FontWeight.w600),
      ),
      subtitle: Text(
        '${entries.length} sites',
        style: LockinType.small(palette).copyWith(fontSize: 12),
      ),
      children: [
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final e in entries)
              _catalogChip(
                palette: palette,
                entry: e,
                target: byId[e.domain.toLowerCase()],
                selected: selectedDomainIds.contains(e.domain),
                onTap: () => onAddCatalogDomain(e),
              ),
          ],
        ),
      ],
    );
  }

  Widget _catalogChip({
    required LockinPalette palette,
    required DomainCatalogEntry entry,
    required RuleTarget? target,
    required bool selected,
    required VoidCallback onTap,
  }) {
    final image = target?.image;
    final resolvedIcon = target != null && target.icon != Icons.apps_outlined
        ? target.icon
        : targetIconFor(
            kind: entry.domain.contains(':') ? 'list' : 'host',
            id: entry.domain.contains(':')
                ? entry.domain.split(':').last
                : entry.domain,
            title: entry.displayName,
          );
    if (image != null && image.isNotEmpty) {
      return InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(LockinRadius.pill),
        child: Container(
          padding: const EdgeInsets.fromLTRB(7, 5, 10, 5),
          decoration: BoxDecoration(
            color: selected
                ? palette.accent.withValues(alpha: 0.18)
                : palette.surfaceHigh,
            borderRadius: BorderRadius.circular(LockinRadius.pill),
            border: Border.all(color: selected ? palette.accent : palette.line),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              TargetIcon(
                name: entry.displayName,
                image: image,
                icon: resolvedIcon,
                size: 16,
              ),
              const SizedBox(width: 6),
              Text(
                entry.displayName,
                style: LockinType.small(palette).copyWith(
                  color: selected ? palette.accent : palette.text,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ],
          ),
        ),
      );
    }
    return LockinChip(
      dense: true,
      label: entry.displayName,
      icon: resolvedIcon,
      selected: selected,
      onTap: onTap,
    );
  }
}

class _ManualAddCard extends StatelessWidget {
  const _ManualAddCard({
    required this.title,
    required this.subtitle,
    required this.fieldKey,
    required this.hint,
    required this.onChanged,
    required this.onSubmit,
  });

  final String title;
  final String subtitle;
  final Key fieldKey;
  final String hint;
  final ValueChanged<String> onChanged;
  final VoidCallback onSubmit;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(18),
        border: Border.all(color: palette.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            title,
            style: LockinType.body(palette)
                .copyWith(fontWeight: FontWeight.w600),
          ),
          const SizedBox(height: 3),
          Text(subtitle, style: LockinType.small(palette)),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: TextField(
                  key: fieldKey,
                  onChanged: onChanged,
                  onSubmitted: (_) => onSubmit(),
                  style: LockinType.body(palette),
                  decoration: InputDecoration(
                    hintText: hint,
                    hintStyle: LockinType.body(palette)
                        .copyWith(color: palette.faint),
                    filled: true,
                    fillColor: palette.background,
                    isDense: true,
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 12,
                    ),
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(12),
                      borderSide: BorderSide(color: palette.line),
                    ),
                    enabledBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(12),
                      borderSide: BorderSide(color: palette.line),
                    ),
                    focusedBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(12),
                      borderSide: BorderSide(color: palette.accent, width: 1.4),
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              LockinButton(
                label: 'Add',
                kind: LockinButtonKind.secondary,
                onPressed: onSubmit,
              ),
            ],
          ),
        ],
      ),
    );
  }
}
