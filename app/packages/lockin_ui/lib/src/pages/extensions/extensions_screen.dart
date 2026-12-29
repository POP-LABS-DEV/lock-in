import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../components/segmented_bar.dart';
import '../../extension_kind.dart';
import '../../extension_row.dart';
import '../../lockin_chip.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import 'extension_card.dart';
import 'extension_detail_sheet.dart';
import 'extension_precision_sheet.dart';
import 'extension_remove_sheet.dart';
import 'extension_site_list_group.dart';

/// Which tab starts active in [ExtensionsScreen].
enum ExtensionDesk { installed, browse }

/// Installed extensions and the browseable catalog with category filters and search.
class ExtensionsScreen extends StatefulWidget {
  const ExtensionsScreen({
    super.key,
    this.installed = const [],
    this.available = const [],
    this.desk = ExtensionDesk.installed,
    this.categoryId,
    this.inspectingId,
    this.confirming,
    this.fault,
    this.onBack,
    this.onInstall,
    this.onAskRemove,
    this.onConfirmRemove,
    this.onCancelRemove,
    this.onWalk,
    this.onNamidaBlockAll,
    this.onOpenSettings,
    this.onCreateRule,
    this.choosing,
    this.chosenPrecision,
    this.replacing = false,
    this.onPickPrecision,
    this.onDownload,
    this.onCancelChoose,
    this.onChangePrecision,
  });

  final List<ExtensionRow> installed;
  final List<ExtensionRow> available;
  final ExtensionDesk desk;

  /// Pre-selects a category filter chip on the first frame.
  final String? categoryId;

  /// Pre-opens the detail sheet for this extension id (used in tests/previews).
  final String? inspectingId;

  /// Pack named in the remove sheet. Null leaves the sheet down.
  final ExtensionRow? confirming;
  final String? fault;
  final VoidCallback? onBack;
  final ValueChanged<String>? onInstall;
  final ValueChanged<String>? onAskRemove;
  final VoidCallback? onConfirmRemove;
  final VoidCallback? onCancelRemove;
  final ValueChanged<String>? onWalk;
  final ValueChanged<String>? onNamidaBlockAll;
  final ValueChanged<String>? onOpenSettings;
  final ValueChanged<String>? onCreateRule;

  /// Adult screen check id while the precision sheet is up.
  final String? choosing;
  final String? chosenPrecision;
  final bool replacing;
  final ValueChanged<String>? onPickPrecision;
  final VoidCallback? onDownload;
  final VoidCallback? onCancelChoose;
  final ValueChanged<String>? onChangePrecision;

  @override
  State<ExtensionsScreen> createState() => _ExtensionsScreenState();
}

class _ExtensionsScreenState extends State<ExtensionsScreen> {
  late ExtensionDesk _desk;
  String? _category;
  String? _infoId;
  late final TextEditingController _searchController;
  var _query = '';

  @override
  void initState() {
    super.initState();
    _desk = widget.desk;
    _category = widget.categoryId;
    _infoId = widget.inspectingId;
    _searchController = TextEditingController();
  }

  @override
  void dispose() {
    _searchController.dispose();
    super.dispose();
  }

  List<ExtensionRow> _unlocked(List<ExtensionRow> source) {
    return [
      for (final row in source)
        if (!extensionLocked(row)) row,
    ];
  }

  bool _matchesQuery(ExtensionRow row, String query) {
    if (query.isEmpty) return true;
    final kindLabel = extensionKind(row)?.label.toLowerCase() ?? '';
    return row.name.toLowerCase().contains(query) ||
        row.description.toLowerCase().contains(query) ||
        kindLabel.contains(query);
  }

  void _selectDesk(ExtensionDesk next) {
    if (_desk == next) return;
    setState(() {
      _desk = next;
      _category = null;
    });
  }

  void _clearSearch() {
    _searchController.clear();
    setState(() => _query = '');
  }

  ({ExtensionRow row, bool installed})? _infoEntry() {
    final id = _infoId;
    if (id == null) return null;
    for (final row in widget.installed) {
      if (row.id == id && !extensionLocked(row)) {
        return (row: row, installed: true);
      }
    }
    for (final row in widget.available) {
      if (row.id == id && !extensionLocked(row)) {
        return (row: row, installed: false);
      }
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final installedRows = _unlocked(widget.installed);
    final availableRows = _unlocked(widget.available);
    final query = _query.trim().toLowerCase();
    final searching = query.isNotEmpty;
    final activeSource = _desk == ExtensionDesk.installed
        ? installedRows
        : availableRows;
    final kinds = extensionKindsIn(activeSource);
    final selectedCategory =
        _category != null && kinds.any((kind) => kind.id == _category)
        ? _category
        : null;
    final counts = <String, int>{};
    for (final row in activeSource) {
      final id = extensionKind(row)?.id;
      if (id != null) counts[id] = (counts[id] ?? 0) + 1;
    }

    final fault = widget.fault;
    final confirming = widget.confirming;
    final info = _infoEntry();

    return Stack(
      fit: StackFit.expand,
      children: [
        LockinScaffold(
          title: 'Extensions',
          onBack: widget.onBack,
          body: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 4, 20, 10),
                child: Column(
                  children: [
                    if (fault != null && fault.isNotEmpty) ...[
                      NoticeBanner(tone: NoticeTone.warning, message: fault),
                      const SizedBox(height: LockinSpace.md),
                    ],
                    LockinSegmentedBar(
                      selectedId: _desk == ExtensionDesk.installed
                          ? 'installed'
                          : 'browse',
                      onSelected: (id) => _selectDesk(
                        id == 'installed'
                            ? ExtensionDesk.installed
                            : ExtensionDesk.browse,
                      ),
                      tabs: [
                        SegmentTab(
                          id: 'installed',
                          key: const ValueKey('tab-installed'),
                          label: 'Installed',
                          count: installedRows.length,
                        ),
                        SegmentTab(
                          id: 'browse',
                          key: const ValueKey('tab-browse'),
                          label: 'Browse',
                          count: availableRows.length,
                        ),
                      ],
                    ),
                    const SizedBox(height: LockinSpace.md),
                    LockinSearchField(
                      key: const ValueKey('extension-search'),
                      controller: _searchController,
                      hint: 'Search extensions',
                      showClear: searching,
                      onClear: _clearSearch,
                      onChanged: (value) => setState(() => _query = value),
                    ),
                  ],
                ),
              ),
              if (!searching && kinds.isNotEmpty)
                SizedBox(
                  width: double.infinity,
                  height: 44,
                  child: SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
                    child: Row(
                      children: [
                        LockinChip(
                          key: const ValueKey('category-all'),
                          label: 'All',
                          selected: selectedCategory == null,
                          onTap: () => setState(() => _category = null),
                        ),
                        for (final kind in kinds) ...[
                          const SizedBox(width: 8),
                          LockinChip(
                            key: ValueKey('category-${kind.id}'),
                            icon: kind.icon,
                            label: '${kind.label} (${counts[kind.id] ?? 0})',
                            selected: selectedCategory == kind.id,
                            onTap: () => setState(() {
                              _category = selectedCategory == kind.id
                                  ? null
                                  : kind.id;
                            }),
                          ),
                        ],
                      ],
                    ),
                  ),
                ),
              Expanded(
                child: ListView(
                  padding: const EdgeInsets.fromLTRB(20, 6, 20, 28),
                  children: searching
                      ? _searchResults(installedRows, availableRows, query)
                      : _tabBody(
                          activeSource,
                          installed: _desk == ExtensionDesk.installed,
                          selectedCategory: selectedCategory,
                        ),
                ),
              ),
            ],
          ),
        ),
        if (widget.choosing != null)
          ExtensionPrecisionSheet(
            replacing: widget.replacing,
            chosen: widget.chosenPrecision,
            installed: widget.installed
                .where((row) => row.id == widget.choosing)
                .firstOrNull
                ?.precision,
            onPick: widget.onPickPrecision,
            onDownload: widget.onDownload,
            onCancel: widget.onCancelChoose,
          )
        else if (confirming != null)
          ExtensionRemoveSheet(
            name: confirming.name,
            onConfirm: widget.onConfirmRemove,
            onCancel: widget.onCancelRemove,
          )
        else if (info != null)
          ExtensionDetailSheet(
            row: info.row,
            installed: info.installed,
            onClose: () => setState(() => _infoId = null),
            onInstall: !info.installed && widget.onInstall != null
                ? () => widget.onInstall!(info.row.id)
                : null,
            onRemove: info.installed && info.row.removable
                ? () => widget.onAskRemove?.call(info.row.id)
                : null,
            onWalk: info.installed && info.row.walkOn != null
                ? () => widget.onWalk?.call(info.row.id)
                : null,
            onNamidaBlockAll: info.installed && info.row.namidaBlockAll != null
                ? () => widget.onNamidaBlockAll?.call(info.row.id)
                : null,
            onChangePrecision: info.installed && info.row.precision.isNotEmpty
                ? () => widget.onChangePrecision?.call(info.row.id)
                : null,
            onOpenSettings: info.installed && info.row.hasSettings
                ? () => widget.onOpenSettings?.call(info.row.id)
                : null,
            onCreateRule:
                info.installed &&
                    info.row.classLabel == 'Social' &&
                    widget.onCreateRule != null
                ? () => widget.onCreateRule!(info.row.id)
                : null,
          ),
      ],
    );
  }

  List<Widget> _searchResults(
    List<ExtensionRow> installedRows,
    List<ExtensionRow> availableRows,
    String query,
  ) {
    final installedHits = [
      for (final row in installedRows)
        if (_matchesQuery(row, query)) row,
    ];
    final availableHits = [
      for (final row in availableRows)
        if (_matchesQuery(row, query)) row,
    ];
    if (installedHits.isEmpty && availableHits.isEmpty) {
      return [
        LockinEmptyState(
          icon: Icons.search_off_rounded,
          tone: LockinTone.neutral,
          title: 'No Matching Extensions',
          body: 'Try another name, category, or keyword.',
          actionLabel: 'Clear Search',
          actionIcon: Icons.close_rounded,
          onAction: _clearSearch,
        ),
      ];
    }
    return [
      if (installedHits.isNotEmpty) ...[
        SectionLabel(text: 'Installed', trailing: '${installedHits.length}'),
        const SizedBox(height: 10),
        ..._groupedRows(
          installedHits,
          installed: true,
          showCategoryHeaders: false,
        ),
      ],
      if (installedHits.isNotEmpty && availableHits.isNotEmpty)
        const SizedBox(height: 20),
      if (availableHits.isNotEmpty) ...[
        SectionLabel(text: 'Available', trailing: '${availableHits.length}'),
        const SizedBox(height: 10),
        ..._groupedRows(
          availableHits,
          installed: false,
          showCategoryHeaders: true,
        ),
      ],
    ];
  }

  List<Widget> _tabBody(
    List<ExtensionRow> rows, {
    required bool installed,
    required String? selectedCategory,
  }) {
    if (rows.isEmpty) {
      return [
        if (installed)
          LockinEmptyState(
            icon: Icons.extension_outlined,
            tone: LockinTone.accent,
            title: 'No Extensions Installed',
            body: 'Add companions, browser checks, vision models, or curated site lists from the catalog.',
            actionLabel: 'Browse Catalog',
            actionIcon: Icons.explore_outlined,
            onAction: () => _selectDesk(ExtensionDesk.browse),
          )
        else
          const LockinEmptyState(
            icon: Icons.check_circle_outline_rounded,
            tone: LockinTone.ok,
            title: 'Catalog Complete',
            body: 'Every available extension is already installed.',
          ),
      ];
    }
    final filtered = selectedCategory == null
        ? rows
        : [
            for (final row in rows)
              if (extensionKind(row)?.id == selectedCategory) row,
          ];
    return _groupedRows(
      filtered,
      installed: installed,
      showCategoryHeaders: selectedCategory == null,
    );
  }

  List<Widget> _groupedRows(
    List<ExtensionRow> rows, {
    required bool installed,
    required bool showCategoryHeaders,
  }) {
    final byKind = <String, List<ExtensionRow>>{};
    final loose = <ExtensionRow>[];
    for (final row in rows) {
      final kind = extensionKind(row);
      if (kind == null) {
        loose.add(row);
      } else {
        byKind.putIfAbsent(kind.id, () => []).add(row);
      }
    }
    final widgets = <Widget>[];
    final kinds = extensionKindsIn(rows);
    for (final kind in kinds) {
      final group = byKind[kind.id] ?? const <ExtensionRow>[];
      if (group.isEmpty) continue;
      if (widgets.isNotEmpty) widgets.add(const SizedBox(height: 20));
      if (showCategoryHeaders) {
        widgets.add(
          SectionLabel(text: kind.label, trailing: '${group.length}'),
        );
        widgets.add(const SizedBox(height: 10));
      }
      if (kind.id == ExtensionKind.siteLists.id) {
        widgets.add(
          ExtensionSiteListGroup(
            rows: group,
            installed: installed,
            onInspect: (row) => setState(() => _infoId = row.id),
            onInstall: !installed ? widget.onInstall : null,
            onRemove: installed ? widget.onAskRemove : null,
          ),
        );
      } else {
        for (var i = 0; i < group.length; i++) {
          if (i > 0) widgets.add(const SizedBox(height: 10));
          widgets.add(_card(group[i], installed: installed));
        }
      }
    }
    if (loose.isNotEmpty) {
      if (widgets.isNotEmpty) widgets.add(const SizedBox(height: 20));
      for (var i = 0; i < loose.length; i++) {
        if (i > 0) widgets.add(const SizedBox(height: 10));
        widgets.add(_card(loose[i], installed: installed));
      }
    }
    return widgets;
  }

  Widget _card(ExtensionRow row, {required bool installed}) {
    return ExtensionCard(
      row: row,
      installed: installed,
      onInspect: () => setState(() => _infoId = row.id),
      onInstall: !installed && widget.onInstall != null
          ? () => widget.onInstall!(row.id)
          : null,
      onRemove: installed && row.removable && widget.onAskRemove != null
          ? () => widget.onAskRemove!(row.id)
          : null,
      onWalk: installed && row.walkOn != null && widget.onWalk != null
          ? () => widget.onWalk!(row.id)
          : null,
      onNamidaBlockAll:
          installed &&
              row.namidaBlockAll != null &&
              widget.onNamidaBlockAll != null
          ? () => widget.onNamidaBlockAll!(row.id)
          : null,
      onChangePrecision:
          installed &&
              row.precision.isNotEmpty &&
              widget.onChangePrecision != null
          ? () => widget.onChangePrecision!(row.id)
          : null,
      onOpenSettings:
          installed && row.hasSettings && widget.onOpenSettings != null
          ? () => widget.onOpenSettings!(row.id)
          : null,
    );
  }
}
