import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../../app_picker.dart';
import '../../colors.dart';
import '../../domain_catalog.dart';
import '../../lockin_button.dart';
import '../../lockin_checkbox.dart';
import '../../lockin_chip.dart';
import '../../lockin_group.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../notice_banner.dart';
import '../../type.dart';
import 'app_lists_section.dart';
import 'rule_target.dart';
import 'site_list_exceptions_sheet.dart';
import 'target_icon.dart';
import 'target_icons.dart';

part 'pick_target_sections.dart';

List<RuleTarget> _unique(Iterable<RuleTarget> targets) {
  final seen = <(String, String)>{};
  return [
    for (final t in targets)
      if (seen.add((t.kind, t.id))) t,
  ];
}

class PickTargetScreen extends StatefulWidget {
  const PickTargetScreen({
    super.key,
    this.apps = const [],
    this.surfaces = const [],
    this.categories = const [],
    this.domains = const [],
    this.appLists = const [],
    this.selectedAppIds = const {},
    this.selectedSurfaceIds = const {},
    this.selectedListIds = const {},
    this.selectedCategoryIds = const {},
    this.selectedDomainIds = const {},
    this.selectedAppListIds = const {},
    this.custom = const [],
    this.packageField = false,
    this.loadNote,
    this.onBack,
    this.onSave,
    this.domainCatalog,
    this.appCategories = const {},
    this.onManageLists,
    this.listAllows = const {},
    this.onListAllows,
    this.onDomainAdded,
    this.ruledAppIds = const {},
    this.filterUnblockedByDefault,
  });

  final List<RuleTarget> apps;
  final List<RuleTarget> surfaces;
  final List<RuleTarget> categories;
  final List<RuleTarget> domains;
  final List<AppListDefinition> appLists;
  final Set<String> selectedAppIds;
  final Set<String> selectedSurfaceIds;
  final Set<String> selectedListIds;
  final Set<String> selectedCategoryIds;
  final Set<String> selectedDomainIds;
  final Set<String> selectedAppListIds;
  final List<RuleTarget> custom;
  final bool packageField;
  final String? loadNote;
  final VoidCallback? onBack;
  final void Function(
    List<RuleTarget> apps,
    List<RuleTarget> surfaces,
    List<RuleTarget> lists,
    List<RuleTarget> categories,
    List<RuleTarget> domains,
  )?
  onSave;
  final DomainCatalog? domainCatalog;
  final Map<String, List<String>> appCategories;
  final VoidCallback? onManageLists;

  /// Allowed hosts keyed by site-list id. A domain covers its subdomains.
  final Map<String, List<String>> listAllows;

  /// Saves exceptions for one site list. True means they are stored now.
  final Future<bool> Function(RuleTarget list, List<String> hosts)?
  onListAllows;

  /// Optional hook when a user adds a custom website domain (to resolve safe favicons/NSFW gate).
  final ValueChanged<String>? onDomainAdded;

  /// App IDs that already have an enabled rule (matches Review's `hasRule`).
  final Set<String> ruledAppIds;

  /// Defaults to `true` when [ruledAppIds] is non-empty and [selectedAppIds] is empty.
  final bool? filterUnblockedByDefault;

  @override
  State<PickTargetScreen> createState() => _PickTargetScreenState();
}

enum _AppFilter { unblocked, all, ruled }

class _PickTargetScreenState extends State<PickTargetScreen> {
  late final Set<String> _apps = {...widget.selectedAppIds};
  late final Set<String> _surfaces = {...widget.selectedSurfaceIds};
  late final Set<String> _lists = {...widget.selectedListIds};
  late final Set<String> _categories = {...widget.selectedCategoryIds};
  late final Set<String> _domains = {...widget.selectedDomainIds};
  late final Set<String> _selectedAppLists = {...widget.selectedAppListIds};
  late List<AppListDefinition> _appLists = [
    for (final l in widget.appLists) l.deepCopy(),
  ];
  late final List<RuleTarget> _custom = _unique(widget.custom);
  late Map<String, List<String>> _listAllows = {
    for (final entry in widget.listAllows.entries)
      entry.key: List<String>.from(entry.value),
  };
  late _AppFilter _appFilter = _initialAppFilter();
  bool _userPickedAppFilter = false;
  int _tab = 0;
  String _packageText = '';
  String _domainText = '';
  int _inputGen = 0;

  _AppFilter _initialAppFilter() {
    if (widget.ruledAppIds.isEmpty) return _AppFilter.all;
    final defaultUnblocked =
        widget.filterUnblockedByDefault ?? widget.selectedAppIds.isEmpty;
    return defaultUnblocked ? _AppFilter.unblocked : _AppFilter.all;
  }

  @override
  void didUpdateWidget(PickTargetScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.appLists != widget.appLists) {
      _appLists = [for (final l in widget.appLists) l.deepCopy()];
    }
    if (!mapEquals(oldWidget.listAllows, widget.listAllows)) {
      _listAllows = {
        for (final entry in widget.listAllows.entries)
          entry.key: List<String>.from(entry.value),
      };
    }
    if (!_userPickedAppFilter &&
        !setEquals(oldWidget.ruledAppIds, widget.ruledAppIds)) {
      _appFilter = _initialAppFilter();
    }
  }

  Future<void> _editList(RuleTarget list) async {
    final current = _listAllows[list.id] ?? const <String>[];
    final next = await showSiteListExceptionsSheet(
      context,
      name: list.name,
      hosts: current,
    );
    if (next == null || !mounted || listEquals(next, current)) return;
    final save = widget.onListAllows;
    final wrote = save == null || await save(list, next);
    if (!mounted || !wrote) return;
    setState(() => _listAllows[list.id] = next);
  }

  List<RuleTarget> get _pickedApps => _unique([
    for (final a in [...widget.apps, ..._custom])
      if (_apps.contains(a.id)) a,
  ]);
  List<RuleTarget> get _pickedSurfaces => _unique([
    for (final s in widget.surfaces)
      if (_surfaces.contains(s.id)) s,
  ]);
  List<RuleTarget> get _pickedLists => _unique([
    for (final c in widget.categories)
      if (c.kind == 'list' && _lists.contains(c.id)) c,
    for (final extra in _custom)
      if (extra.kind == 'list' && _lists.contains(extra.id)) extra,
  ]);
  List<RuleTarget> get _pickedCategories => _unique([
    for (final c in widget.categories)
      if (c.kind == 'category' && _categories.contains(c.id)) c,
  ]);
  List<RuleTarget> get _pickedDomains => _unique([
    for (final d in widget.domains)
      if (_domains.contains(d.id)) d,
    for (final e in _custom)
      if (_domains.contains(e.id) && e.kind == 'host') e,
  ]);
  List<RuleTarget> get _pickedAppLists => _unique([
    for (final l in _appLists)
      if (_selectedAppLists.contains(l.id)) appListTarget(l),
    for (final e in _custom)
      if (_selectedAppLists.contains(e.id) && e.kind == 'app_list') e,
  ]);

  String get _summary {
    String join(List<String> names) => names.length == 1
        ? names.first
        : '${names.sublist(0, names.length - 1).join(', ')} and ${names.last}';
    final apps = [
      ..._pickedApps,
      ..._pickedAppLists,
    ].map((t) => t.name).toList();
    final surfaces = _pickedSurfaces.map((s) => s.name).toList();
    final lists = _pickedLists.map((l) => l.name).toList();
    final cats = _pickedCategories.map((c) => c.name).toList();
    final domains = _pickedDomains.map((d) => d.name).toList();
    final clauses = <String>[
      if (apps.isNotEmpty) 'blocks ${join(apps)}',
      if (surfaces.isNotEmpty) 'hides ${join(surfaces)}',
      if (lists.isNotEmpty) 'blocks ${join(lists)} (blocklists)',
      if (cats.isNotEmpty) 'detects ${join(cats)}',
      if (domains.isNotEmpty) 'blocks ${join(domains)}',
    ];
    if (clauses.isEmpty) return 'Select apps, websites, or lists below.';
    final text = clauses.join(', and ');
    return '${text[0].toUpperCase()}${text.substring(1)}.';
  }

  List<PickedApp> get _pickerApps {
    final seen = <(String, String)>{};
    return [
      for (final t in [...widget.apps, ..._custom])
        if ((t.kind.isEmpty || t.kind == 'app') && seen.add((t.kind, t.id)))
          PickedApp(
            packageName: t.id,
            label: t.name,
            icon: t.icon,
            image: t.image,
            badge: t.badge.isNotEmpty
                ? t.badge
                : (widget.ruledAppIds.contains(t.id) ? 'Has rule' : null),
          ),
    ];
  }

  List<PickedApp> _applyAppFilter(List<PickedApp> all) {
    if (widget.ruledAppIds.isEmpty) return all;
    return switch (_appFilter) {
      _AppFilter.unblocked => [
        for (final app in all)
          if (!widget.ruledAppIds.contains(app.packageName)) app,
      ],
      _AppFilter.ruled => [
        for (final app in all)
          if (widget.ruledAppIds.contains(app.packageName)) app,
      ],
      _AppFilter.all => all,
    };
  }

  void _toggle(Set<String> bucket, String id) =>
      setState(() => bucket.remove(id) ? null : bucket.add(id));

  void _clearAll() => setState(() {
    _apps.clear();
    _surfaces.clear();
    _lists.clear();
    _categories.clear();
    _domains.clear();
    _selectedAppLists.clear();
  });

  void _addManual(
    String raw,
    String kind,
    Set<String> bucket,
    List<RuleTarget> known,
    VoidCallback clear,
  ) {
    final name = raw.trim();
    if (name.isEmpty) return;
    setState(() {
      if (!known.any((t) => t.id == name) &&
          !_custom.any((t) => t.id == name && t.kind == kind)) {
        _custom.add(
          RuleTarget(
            name: name,
            package: name,
            detail: name,
            kind: kind,
            icon: targetIconFor(kind: kind, id: name, title: name),
          ),
        );
      }
      bucket.add(name);
      clear();
      _inputGen += 1;
    });
    if (kind == 'host') {
      widget.onDomainAdded?.call(name);
    }
  }

  void _addCatalogDomain(DomainCatalogEntry entry) {
    final domain = entry.domain;
    if (domain.startsWith('blocklist:') ||
        domain.startsWith('fmhy:') ||
        domain.startsWith('site_list:')) {
      return;
    }
    setState(() {
      if (!widget.domains.any((d) => d.id == domain) &&
          !_custom.any((d) => d.id == domain && d.kind == 'host')) {
        _custom.add(
          RuleTarget(
            name: entry.displayName,
            package: domain,
            detail: entry.source,
            kind: 'host',
            icon: targetIconFor(
              kind: 'host',
              id: domain,
              title: entry.displayName,
            ),
          ),
        );
      }
      if (_domains.contains(domain)) {
        _domains.remove(domain);
      } else {
        _domains.add(domain);
      }
    });
  }

  void _save() => widget.onSave?.call(
    [..._pickedApps, ..._pickedAppLists],
    _pickedSurfaces,
    _pickedLists,
    _pickedCategories,
    _pickedDomains,
  );

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final appsCount = _pickedApps.length;
    final listsCount =
        _pickedAppLists.length + _pickedLists.length + _pickedCategories.length;
    final webCount = _pickedSurfaces.length + _pickedDomains.length;
    final count = appsCount + listsCount + webCount;
    final note = widget.loadNote;
    final pickerApps = _pickerApps;
    final ruledCount = pickerApps
        .where((a) => widget.ruledAppIds.contains(a.packageName))
        .length;
    final unblockedCount = pickerApps.length - ruledCount;
    final filteredApps = _applyAppFilter(pickerApps);
    final showAppsBlock =
        _tab == 1 ||
        (_tab == 0 && (pickerApps.isNotEmpty || widget.packageField));

    return LockinScaffold(
      title: 'Pick Targets',
      onBack: widget.onBack,
      footer: Container(
        decoration: BoxDecoration(
          border: Border(top: BorderSide(color: palette.line)),
        ),
        padding: const EdgeInsets.only(top: 10),
        child: SizedBox(
          width: double.infinity,
          child: LockinButton(
            label: count == 1 ? 'Save 1 target' : 'Save $count targets',
            onPressed: count == 0 ? null : _save,
          ),
        ),
      ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 28),
        children: [
          if (note != null && note.isNotEmpty) ...[
            NoticeBanner(tone: NoticeTone.warning, message: note),
            const SizedBox(height: 12),
          ],
          _TargetModeBar(
            selected: _tab,
            counts: [count, appsCount, listsCount, webCount],
            onSelected: (i) => setState(() => _tab = i),
          ),
          if (count > 0) ...[
            const SizedBox(height: 14),
            _SelectedTargetsCard(
              count: count,
              summary: _summary,
              apps: _pickedApps,
              appLists: _pickedAppLists,
              surfaces: _pickedSurfaces,
              lists: _pickedLists,
              categories: _pickedCategories,
              domains: _pickedDomains,
              onClearAll: _clearAll,
              onRemoveApp: (id) => _toggle(_apps, id),
              onRemoveAppList: (id) => _toggle(_selectedAppLists, id),
              onRemoveSurface: (id) => _toggle(_surfaces, id),
              onRemoveList: (id) => _toggle(_lists, id),
              onRemoveCategory: (id) => _toggle(_categories, id),
              onRemoveDomain: (id) => _toggle(_domains, id),
            ),
          ],
          if (_tab == 0 || _tab == 2)
            _CategoryTargetsSection(
              categories: widget.categories,
              selectedListIds: _lists,
              selectedCategoryIds: _categories,
              listAllows: _listAllows,
              onToggleList: (id) => _toggle(_lists, id),
              onToggleCategory: (id) => _toggle(_categories, id),
              onEditList: (list) => unawaited(_editList(list)),
            ),
          if (showAppsBlock) ...[
            const SizedBox(height: 18),
            _SectionHeader(
              title: widget.apps.any((a) => a.badge.isNotEmpty)
                  ? 'APPS ACROSS DEVICES'
                  : 'INSTALLED APPS',
              trailing: _apps.isEmpty
                  ? '${filteredApps.length}'
                  : '${_apps.length} picked',
            ),
            if (widget.ruledAppIds.isNotEmpty) ...[
              const SizedBox(height: 10),
              _AppRuleFilterBar(
                selected: _appFilter,
                unblockedCount: unblockedCount,
                ruledCount: ruledCount,
                allCount: pickerApps.length,
                onSelected: (next) => setState(() {
                  _userPickedAppFilter = true;
                  _appFilter = next;
                }),
              ),
            ],
            const SizedBox(height: 10),
            AppPicker(
              apps: filteredApps,
              selected: _apps,
              maxHeight: _tab == 1 ? 520 : 340,
              emptyLabel: switch (_appFilter) {
                _AppFilter.unblocked when widget.ruledAppIds.isNotEmpty =>
                  'No unblocked app matches that.',
                _AppFilter.ruled when widget.ruledAppIds.isNotEmpty =>
                  'No ruled app matches that.',
                _ => 'No app matches that.',
              },
              onToggle: (app) => _toggle(_apps, app.packageName),
            ),
            if (widget.packageField) ...[
              const SizedBox(height: 12),
              _ManualAddCard(
                title: 'Add by package name',
                subtitle:
                    'Include an app not listed above by exact package ID.',
                fieldKey: ValueKey('pkg_$_inputGen'),
                hint: 'com.example.app',
                onChanged: (v) => _packageText = v,
                onSubmit: () => _addManual(
                  _packageText,
                  'app',
                  _apps,
                  widget.apps,
                  () => _packageText = '',
                ),
              ),
            ],
          ],
          if (_tab == 0 || _tab == 2) ...[
            if (_appLists.isNotEmpty || widget.onManageLists != null) ...[
              const SizedBox(height: 20),
              AppListsSection(
                appLists: _appLists,
                selectedIds: _selectedAppLists,
                installed: widget.apps,
                categories: widget.appCategories,
                onToggle: (id) => _toggle(_selectedAppLists, id),
                onManage: widget.onManageLists,
              ),
            ],
          ],
          if (_tab == 0 || _tab == 3) ...[
            const SizedBox(height: 20),
            _WebTargetsSection(
              surfaces: widget.surfaces,
              domains: [
                ...widget.domains,
                ..._custom.where((t) => t.kind == 'host'),
              ],
              selectedSurfaceIds: _surfaces,
              selectedDomainIds: _domains,
              domainCatalog: widget.domainCatalog,
              inputGeneration: _inputGen,
              onToggleSurface: (id) => _toggle(_surfaces, id),
              onAddCatalogDomain: _addCatalogDomain,
              onDomainChanged: (v) => _domainText = v,
              onAddDomain: () => _addManual(
                _domainText,
                'host',
                _domains,
                widget.domains,
                () => _domainText = '',
              ),
            ),
          ],
        ],
      ),
    );
  }
}
