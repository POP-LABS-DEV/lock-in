part of 'app_list_edit_screen.dart';

class _AppListHeaderCard extends StatelessWidget {
  const _AppListHeaderCard({
    required this.draft,
    required this.titleController,
    required this.descriptionController,
    required this.builtin,
    required this.autoMatch,
    required this.selectedCategories,
    required this.installed,
    required this.appCategories,
    required this.onTitleChanged,
    required this.onAutoMatchChanged,
    required this.onToggleCategory,
  });

  final AppListDefinition draft;
  final TextEditingController titleController;
  final TextEditingController descriptionController;
  final bool builtin;
  final bool autoMatch;
  final Set<String> selectedCategories;
  final List<RuleTarget> installed;
  final Map<String, List<String>> appCategories;
  final VoidCallback onTitleChanged;
  final ValueChanged<bool> onAutoMatchChanged;
  final ValueChanged<String> onToggleCategory;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          LockinTextField(
            hint: 'Title',
            label: 'Title',
            controller: titleController,
            minLines: 1,
            maxLines: 1,
            onChanged: builtin ? null : (_) => onTitleChanged(),
          ),
          const SizedBox(height: 12),
          LockinTextField(
            hint: 'What this list is for',
            label: 'Description',
            controller: descriptionController,
            minLines: 1,
            maxLines: 2,
          ),
          const SizedBox(height: 14),
          Divider(color: palette.line, height: 1),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Match apps by category',
                      style: LockinType.title(palette).copyWith(fontSize: 15),
                    ),
                    Text(
                      'Include installed apps matching chosen categories',
                      style: LockinType.small(palette),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 12),
              LockinSwitch(value: autoMatch, onChanged: onAutoMatchChanged),
            ],
          ),
          if (autoMatch) ...[
            const SizedBox(height: 12),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final cat in appListCategoryChoices)
                  LockinChip(
                    dense: true,
                    label:
                        '${cat.label} · ${appsInCategory(draft, cat.id, installed, appCategories)}',
                    selected: selectedCategories.contains(cat.id),
                    onTap: () => onToggleCategory(cat.id),
                  ),
              ],
            ),
          ],
        ],
      ),
    );
  }
}

class _AppListMemberTab extends StatelessWidget {
  const _AppListMemberTab({
    required this.filter,
    required this.query,
    required this.included,
    required this.excluded,
    required this.addable,
    required this.onInclude,
    required this.onExclude,
    required this.onRemove,
    required this.onRestore,
  });

  final int filter;
  final String query;
  final List<ListSpot> included;
  final List<ListSpot> excluded;
  final List<RuleTarget> addable;
  final ValueChanged<String> onInclude;
  final ValueChanged<String> onExclude;
  final ValueChanged<String> onRemove;
  final ValueChanged<String> onRestore;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    Widget empty(IconData icon, String text) => LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 18),
      child: Row(
        children: [
          Icon(icon, size: 20, color: palette.faint),
          const SizedBox(width: 12),
          Expanded(child: Text(text, style: LockinType.body(palette))),
        ],
      ),
    );
    if (filter == 0) {
      if (included.isEmpty) {
        return empty(Icons.apps_outlined, 'No apps on this list yet');
      }
      return LockinGroup(
        children: [
          for (final s in included)
            _appRow(
              palette,
              s.target,
              s.explicit
                  ? '${s.target.id} · Added'
                  : '${s.target.id} · Auto ${appListCategoryLabel(s.autoCategory ?? '')}',
              TextButton(
                onPressed: () => s.explicit && s.autoCategory == null
                    ? onRemove(s.target.id)
                    : onExclude(s.target.id),
                child: Text(
                  s.explicit && s.autoCategory == null ? 'Remove' : 'Exclude',
                ),
              ),
            ),
        ],
      );
    }
    if (filter == 1) {
      if (excluded.isEmpty) {
        return empty(Icons.block_rounded, 'Nothing excluded');
      }
      return LockinGroup(
        children: [
          for (final s in excluded)
            _appRow(
              palette,
              s.target,
              s.target.id,
              TextButton(
                onPressed: () => onRestore(s.target.id),
                child: const Text('Restore'),
              ),
            ),
        ],
      );
    }
    if (addable.isEmpty) {
      return empty(
        Icons.check_circle_outline_rounded,
        query.trim().isEmpty
            ? 'Every installed app is already on this list.'
            : 'No matching apps to add.',
      );
    }
    return LockinGroup(
      children: [
        for (final app in addable)
          _appRow(
            palette,
            app,
            app.id,
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                TextButton(
                  onPressed: () => onExclude(app.id),
                  child: const Text('Exclude'),
                ),
                TextButton(
                  onPressed: () => onInclude(app.id),
                  child: const Text('Include'),
                ),
              ],
            ),
            onTap: () => onInclude(app.id),
          ),
      ],
    );
  }

  Widget _appRow(
    LockinPalette palette,
    RuleTarget app,
    String subtitle,
    Widget action, {
    VoidCallback? onTap,
  }) => InkWell(
    onTap: onTap,
    child: Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      child: Row(
        children: [
          TargetIcon(
            name: app.name,
            image: app.image,
            icon: app.icon,
            size: 34,
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  app.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.title(palette).copyWith(fontSize: 15),
                ),
                Text(
                  subtitle,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: LockinType.small(palette),
                ),
              ],
            ),
          ),
          const SizedBox(width: 8),
          action,
        ],
      ),
    ),
  );
}

class _ManualPackageCard extends StatelessWidget {
  const _ManualPackageCard({
    required this.open,
    required this.controller,
    required this.onToggleOpen,
    required this.onExclude,
    required this.onInclude,
  });

  final bool open;
  final TextEditingController controller;
  final VoidCallback onToggleOpen;
  final VoidCallback onExclude;
  final VoidCallback onInclude;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: EdgeInsets.zero,
      child: Column(
        children: [
          GroupRow(
            icon: Icons.terminal_rounded,
            tone: LockinTone.neutral,
            title: 'Manual package ID',
            subtitle: 'Include or exclude an app by package name',
            trailing: Icon(
              open ? Icons.expand_less_rounded : Icons.expand_more_rounded,
              color: palette.faint,
            ),
            onTap: onToggleOpen,
          ),
          if (open) ...[
            Divider(color: palette.line, height: 1),
            Padding(
              padding: const EdgeInsets.all(14),
              child: Column(
                children: [
                  LockinTextField(
                    hint: 'com.example.app',
                    label: 'Package name',
                    controller: controller,
                    minLines: 1,
                    maxLines: 1,
                  ),
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Expanded(
                        child: LockinButton(
                          label: 'Exclude package',
                          kind: LockinButtonKind.secondary,
                          onPressed: onExclude,
                        ),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: LockinButton(
                          label: 'Include package',
                          kind: LockinButtonKind.secondary,
                          onPressed: onInclude,
                        ),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }
}
