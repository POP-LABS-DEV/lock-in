import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../lockin_switch.dart';
import '../../lockin_tabs.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../type.dart';
import 'app_list_match.dart';
import 'app_lists_section.dart';
import 'rule_target.dart';
import 'target_icon.dart';

part 'app_list_edit_sections.dart';

/// Full-screen editor for one curated or custom app list.
class AppListEditScreen extends StatefulWidget {
  const AppListEditScreen({
    super.key,
    required this.installed,
    required this.onSave,
    this.existing,
    this.categories = const {},
    this.note,
    this.busy = false,
    this.onBack,
    this.onDelete,
  });

  final AppListDefinition? existing;
  final List<RuleTarget> installed;
  final Map<String, List<String>> categories;
  final String? note;
  final bool busy;
  final VoidCallback? onBack;
  final Future<String?> Function(AppListDefinition list) onSave;
  final Future<String?> Function()? onDelete;

  @override
  State<AppListEditScreen> createState() => _AppListEditScreenState();
}

class _AppListEditScreenState extends State<AppListEditScreen> {
  late final TextEditingController _title = TextEditingController(
    text: widget.existing?.title ?? '',
  );
  late final TextEditingController _description = TextEditingController(
    text: widget.existing?.description ?? '',
  );
  final TextEditingController _package = TextEditingController();
  late List<String> _appIds = [...?widget.existing?.appIds];
  late List<String> _excluded = [...?widget.existing?.excludedAppIds];
  late final Set<String> _categories = {...?widget.existing?.autoCategoryIds};
  late bool _auto = widget.existing?.autoMatchEnabled ?? true;
  int _filter = 0; // 0: Included, 1: Excluded, 2: Add
  bool _manualOpen = false;
  String _query = '';
  String? _error;

  @override
  void dispose() {
    _title.dispose();
    _description.dispose();
    _package.dispose();
    super.dispose();
  }

  bool get _builtin => widget.existing?.builtin ?? false;

  AppListDefinition get _draft => AppListDefinition(
    id: widget.existing?.id ?? '',
    title: _title.text,
    description: _description.text,
    builtin: _builtin,
    appIds: _appIds,
    excludedAppIds: _excluded,
    autoCategoryIds: _categories.toList(),
    autoMatchEnabled: _auto,
  );

  void _apply((List<String>, List<String>) next) => setState(() {
    _appIds = next.$1;
    _excluded = next.$2;
    _error = null;
  });

  bool _hits(RuleTarget t) {
    final needle = _query.trim().toLowerCase();
    return needle.isEmpty ||
        t.name.toLowerCase().contains(needle) ||
        t.id.toLowerCase().contains(needle);
  }

  Future<void> _save() async {
    final pending = _package.text.trim();
    if (pending.isNotEmpty) {
      _apply(includePackage(_appIds, _excluded, pending));
      _package.clear();
    }
    final title = _title.text.trim();
    if (title.isEmpty) {
      setState(() => _error = 'Give this app list a title.');
      return;
    }
    final existing = widget.existing;
    final slug = title
        .toLowerCase()
        .replaceAll(RegExp(r'[^a-z0-9]+'), '-')
        .replaceAll(RegExp(r'^-|-$'), '');
    final id = existing != null && existing.id.isNotEmpty
        ? existing.id
        : 'custom-${slug.isEmpty ? 'list' : slug}-${DateTime.now().millisecondsSinceEpoch}';
    final refusal = await widget.onSave(
      _draft.deepCopy()
        ..id = id
        ..title = title
        ..description = _description.text.trim(),
    );
    if (!mounted || refusal == null) return;
    setState(() => _error = refusal);
  }

  @override
  Widget build(BuildContext context) {
    final fault = _error ?? widget.note;
    final remove = widget.onDelete;
    final all = spotsFor(_draft, widget.installed, widget.categories);
    final included = [
      for (final s in all)
        if (s.matched && _hits(s.target)) s,
    ];
    final excluded = [
      for (final s in all)
        if (s.excluded && _hits(s.target)) s,
    ];
    final taken = {
      for (final s in all)
        if (s.matched || s.excluded) s.target.id,
    };
    final addable = [
      for (final a in widget.installed)
        if (!taken.contains(a.id) && _hits(a)) a,
    ];
    return LockinScaffold(
      title: widget.existing == null ? 'New App List' : 'Edit App List',
      onBack: widget.onBack,
      footer: SizedBox(
        width: double.infinity,
        child: LockinButton(
          label: widget.busy ? 'Saving' : 'Save',
          onPressed: widget.busy ? null : () => unawaited(_save()),
        ),
      ),
      body: LockinList(
        children: [
          if (fault != null && fault.isNotEmpty)
            NoticeBanner(tone: NoticeTone.warning, message: fault),
          _AppListHeaderCard(
            draft: _draft,
            titleController: _title,
            descriptionController: _description,
            builtin: _builtin,
            autoMatch: _auto,
            selectedCategories: _categories,
            installed: widget.installed,
            appCategories: widget.categories,
            onTitleChanged: () => setState(() {}),
            onAutoMatchChanged: (v) => setState(() => _auto = v),
            onToggleCategory: (id) => setState(() {
              if (!_categories.remove(id)) _categories.add(id);
            }),
          ),
          LockinSearchField(
            hint: 'Search apps',
            onChanged: (v) => setState(() => _query = v),
          ),
          LockinTabs(
            labels: [
              'Included (${included.length})',
              'Excluded (${excluded.length})',
              'Add (${addable.length})',
            ],
            selected: _filter,
            onSelected: (i) => setState(() => _filter = i),
          ),
          _AppListMemberTab(
            filter: _filter,
            query: _query,
            included: included,
            excluded: excluded,
            addable: addable,
            onInclude: (id) => _apply(includePackage(_appIds, _excluded, id)),
            onExclude: (id) => _apply(excludePackage(_appIds, _excluded, id)),
            onRemove: (id) => setState(() {
              _appIds = [
                for (final x in _appIds)
                  if (x != id) x,
              ];
            }),
            onRestore: (id) => setState(() {
              _excluded = [
                for (final x in _excluded)
                  if (x != id) x,
              ];
            }),
          ),
          _ManualPackageCard(
            open: _manualOpen,
            controller: _package,
            onToggleOpen: () => setState(() => _manualOpen = !_manualOpen),
            onExclude: () {
              final pkg = _package.text.trim();
              if (pkg.isEmpty) return;
              _apply(excludePackage(_appIds, _excluded, pkg));
              _package.clear();
            },
            onInclude: () {
              final pkg = _package.text.trim();
              if (pkg.isEmpty) return;
              _apply(includePackage(_appIds, _excluded, pkg));
              _package.clear();
            },
          ),
          if (remove != null && !_builtin)
            LockinButton(
              label: 'Delete list',
              kind: LockinButtonKind.quiet,
              onPressed: widget.busy
                  ? null
                  : () async {
                      final refusal = await remove();
                      if (!mounted || refusal == null) return;
                      setState(() => _error = refusal);
                    },
            ),
        ],
      ),
    );
  }
}
