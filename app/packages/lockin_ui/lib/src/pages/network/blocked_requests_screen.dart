import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_chip.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../lockin_tabs.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'blocked_request_widgets.dart';
import 'network_views.dart';

/// Inspect the full log and allow selected policy-blocked domains for either
/// the originating app only or any app (protection-gated).
class BlockedRequestsScreen extends StatefulWidget {
  const BlockedRequestsScreen({
    super.key,
    required this.requests,
    required this.allowedHosts,
    this.protectionActive = false,
    this.busy = false,
    this.notice,
    this.initialTab = 0,
    this.initialSelectedIds = const {},
    this.onBack,
    this.onRefresh,
    this.onClearLog,
    this.onAllow,
    this.onRevoke,
  });

  final List<BlockedRequestRow> requests;
  final List<AllowedHostRow> allowedHosts;
  final bool protectionActive;
  final bool busy;
  final String? notice;
  final int initialTab;
  final Set<String> initialSelectedIds;
  final VoidCallback? onBack;
  final VoidCallback? onRefresh;
  final VoidCallback? onClearLog;
  final ValueChanged<List<AllowHostSelection>>? onAllow;
  final ValueChanged<AllowedHostRow>? onRevoke;

  @override
  State<BlockedRequestsScreen> createState() => _BlockedRequestsScreenState();
}

class _BlockedRequestsScreenState extends State<BlockedRequestsScreen> {
  late int _tab = widget.initialTab.clamp(0, 1);
  late final Set<String> _selected = {...widget.initialSelectedIds};
  bool _thisAppOnly = true;
  BlockedRequestCause? _filter;
  String _query = '';
  final _manualHost = TextEditingController();

  @override
  void dispose() {
    _manualHost.dispose();
    super.dispose();
  }

  @override
  void didUpdateWidget(covariant BlockedRequestsScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final validIds = {
      for (final r in widget.requests)
        if (r.canAllow) r.id,
    };
    _selected.removeWhere((id) => !validIds.contains(id));
  }

  List<BlockedRequestRow> get _filteredRequests {
    final q = _query.trim().toLowerCase();
    return [
      for (final row in widget.requests)
        if ((_filter == null || row.cause == _filter) && _matchesQuery(row, q))
          row,
    ];
  }

  bool _matchesQuery(BlockedRequestRow row, String q) {
    if (q.isEmpty) return true;
    return row.destination.toLowerCase().contains(q) ||
        row.kindLabel.toLowerCase().contains(q) ||
        row.cause.label.toLowerCase().contains(q) ||
        row.appLabel.toLowerCase().contains(q) ||
        row.appId.toLowerCase().contains(q) ||
        row.binaryName.toLowerCase().contains(q) ||
        row.desktopId.toLowerCase().contains(q) ||
        row.detail.toLowerCase().contains(q) ||
        row.reasonDetail.toLowerCase().contains(q) ||
        row.badge.toLowerCase().contains(q) ||
        row.reason.toLowerCase().contains(q);
  }

  List<BlockedRequestRow> get _selectedRows => [
    for (final row in widget.requests)
      if (_selected.contains(row.id) && row.canAllow) row,
  ];

  void _toggle(String id) {
    setState(() {
      if (!_selected.remove(id)) _selected.add(id);
    });
  }

  void _selectAllVisible(List<BlockedRequestRow> visible) {
    final eligible = [
      for (final row in visible)
        if (row.canAllow) row.id,
    ];
    final allPicked =
        eligible.isNotEmpty && eligible.every((id) => _selected.contains(id));
    setState(() {
      if (allPicked) {
        _selected.removeAll(eligible);
      } else {
        _selected.addAll(eligible);
      }
    });
  }

  void _allowSelected() {
    final rows = _selectedRows;
    if (rows.isEmpty) return;
    final canApp = rows.any((r) => r.allowAppIds.isNotEmpty);
    final useAppScope = _thisAppOnly && canApp;
    final seen = <String>{};
    final selections = <AllowHostSelection>[];
    for (final row in rows) {
      final ids = useAppScope ? row.allowAppIds : const <String>[''];
      final scoped = ids.isEmpty ? const <String>[''] : ids;
      for (final scopeApp in scoped) {
        final key = '${row.host}|$scopeApp';
        if (seen.add(key)) {
          selections.add(AllowHostSelection(host: row.host, appId: scopeApp));
        }
      }
    }
    setState(_selected.clear);
    widget.onAllow?.call(selections);
  }

  void _addManualHost() {
    final host = _manualHost.text.trim().toLowerCase();
    if (host.isEmpty) return;
    _manualHost.clear();
    widget.onAllow?.call([AllowHostSelection(host: host)]);
  }

  @override
  Widget build(BuildContext context) {
    final selectedRows = _selectedRows;
    final canRestrict = selectedRows.any((r) => r.allowAppIds.isNotEmpty);
    final showFooter = _tab == 0 && selectedRows.isNotEmpty;

    return LockinScaffold(
      title: 'Blocked Requests',
      onBack: widget.onBack,
      footer: showFooter
          ? BatchAllowFooter(
              selectedRows: selectedRows,
              thisAppOnly: _thisAppOnly,
              canRestrictToApp: canRestrict,
              protectionActive: widget.protectionActive,
              busy: widget.busy,
              onScopeChanged: (value) => setState(() => _thisAppOnly = value),
              onAllow: _allowSelected,
            )
          : null,
      body: LockinList(
        children: [
          LockinTabs(
            labels: [
              'Log (${widget.requests.length})',
              'Allowed (${widget.allowedHosts.length})',
            ],
            selected: _tab,
            onSelected: (index) => setState(() => _tab = index),
          ),
          if (widget.notice != null && widget.notice!.isNotEmpty)
            NoticeBanner(message: widget.notice!, tone: NoticeTone.info),
          if (_tab == 0)
            ..._buildBlockedTab(context)
          else
            ..._buildAllowedTab(context),
        ],
      ),
    );
  }

  List<Widget> _buildBlockedTab(BuildContext context) {
    final palette = LockinPalette.of(context);
    final visible = _filteredRequests;
    final eligibleVisible = visible.where((r) => r.canAllow).toList();
    final allPicked =
        eligibleVisible.isNotEmpty &&
        eligibleVisible.every((r) => _selected.contains(r.id));
    final counts = <BlockedRequestCause, int>{};
    for (final row in widget.requests) {
      counts[row.cause] = (counts[row.cause] ?? 0) + 1;
    }

    return [
      LockinSearchField(
        hint: 'Search domain, app, or reason',
        onChanged: (value) => setState(() => _query = value),
      ),
      Wrap(
        spacing: 8,
        runSpacing: 8,
        children: [
          LockinChip(
            label: 'All (${widget.requests.length})',
            selected: _filter == null,
            onTap: () => setState(() => _filter = null),
          ),
          for (final cause in BlockedRequestCause.values)
            LockinChip(
              label: '${cause.filter} (${counts[cause] ?? 0})',
              selected: _filter == cause,
              onTap: () => setState(() => _filter = cause),
            ),
        ],
      ),
      if (widget.requests.isNotEmpty)
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 4),
          child: Row(
            children: [
              if (eligibleVisible.isNotEmpty)
                GestureDetector(
                  onTap: () => _selectAllVisible(visible),
                  child: Text(
                    allPicked ? 'Clear selection' : 'Select all',
                    style: LockinType.small(palette).copyWith(
                      color: palette.accent,
                      fontWeight: FontWeight.w600,
                      fontSize: 12.5,
                    ),
                  ),
                ),
              Expanded(
                child: Text(
                  'Hits include retries.',
                  textAlign: TextAlign.center,
                  style: LockinType.small(palette).copyWith(fontSize: 12),
                ),
              ),
              if (widget.onClearLog != null)
                GestureDetector(
                  onTap: widget.onClearLog,
                  child: Text(
                    'Clear log',
                    style: LockinType.small(palette)
                        .copyWith(color: palette.muted, fontSize: 12.5),
                  ),
                ),
            ],
          ),
        ),
      if (visible.isEmpty)
        LockinCard(
          padding: const EdgeInsets.all(20),
          child: Row(
            children: [
              const IconBadge(
                icon: Icons.verified_user_outlined,
                tone: LockinTone.ok,
                tinted: true,
                size: 40,
              ),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      widget.requests.isEmpty
                          ? 'No blocked requests yet'
                          : 'No requests match that filter',
                      style: LockinType.title(palette).copyWith(fontSize: 15),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      widget.requests.isEmpty
                          ? 'Policy blocks, network interruptions and inspection failures will appear here.'
                          : 'Try clearing the search or choosing another filter.',
                      style: LockinType.small(palette),
                    ),
                  ],
                ),
              ),
            ],
          ),
        )
      else
        for (final row in visible)
          BlockedRequestCard(
            row: row,
            selected: _selected.contains(row.id),
            onToggle: row.canAllow ? () => _toggle(row.id) : null,
          ),
    ];
  }

  List<Widget> _buildAllowedTab(BuildContext context) {
    final palette = LockinPalette.of(context);
    return [
      LockinCard(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              'Synced Domain Overrides',
              style: LockinType.title(palette).copyWith(fontSize: 15),
            ),
            const SizedBox(height: 4),
            Text(
              'Overrides site lists and network host blocks across your synced devices. Does not bypass app-level blocks.',
              style: LockinType.small(palette),
            ),
            if (widget.onAllow != null) ...[
              const SizedBox(height: 12),
              Row(
                children: [
                  Expanded(
                    child: LockinTextField(
                      controller: _manualHost,
                      hint: 'Add domain (any app)',
                      minLines: 1,
                      maxLines: 1,
                      onSubmitted: (_) => _addManualHost(),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Material(
                    color: palette.tint(palette.accent, 0.16),
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(LockinRadius.control),
                      side: BorderSide(
                        color: palette.accent.withValues(alpha: 0.45),
                      ),
                    ),
                    clipBehavior: Clip.antiAlias,
                    child: InkWell(
                      onTap: widget.busy ? null : _addManualHost,
                      child: Padding(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 14,
                          vertical: 14,
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              Icons.add_rounded,
                              size: 17,
                              color: palette.accent,
                            ),
                            const SizedBox(width: 4),
                            Text(
                              'Allow',
                              style: LockinType.small(palette).copyWith(
                                color: palette.accent,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ],
          ],
        ),
      ),
      SectionLabel(
        text: 'Allowed Domains',
        trailing: widget.allowedHosts.isEmpty
            ? 'None'
            : '${widget.allowedHosts.length}',
      ),
      if (widget.allowedHosts.isEmpty)
        LockinCard(
          padding: const EdgeInsets.all(18),
          child: Text(
            'No domain overrides yet. Select policy blocks in the log to allow domains for one app or any app.',
            style: LockinType.small(palette),
          ),
        )
      else
        for (final entry in widget.allowedHosts)
          AllowedHostCard(
            entry: entry,
            onRevoke: widget.onRevoke == null || widget.busy
                ? null
                : () => widget.onRevoke!(entry),
          ),
    ];
  }
}
