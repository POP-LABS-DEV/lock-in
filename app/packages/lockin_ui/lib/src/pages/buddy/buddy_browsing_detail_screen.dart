import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../lockin_group.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../type.dart';
import 'buddy_view_models.dart';

enum _BrowsingFilter { all, searches, pages, dns }

/// Searchable and filterable browsing, search query, and DNS log shared by a buddy.
class BuddyBrowsingDetailScreen extends StatefulWidget {
  const BuddyBrowsingDetailScreen({
    super.key,
    required this.partnerName,
    required this.items,
    this.onBack,
  });

  final String partnerName;
  final List<BuddyBrowsingItem> items;
  final VoidCallback? onBack;

  @override
  State<BuddyBrowsingDetailScreen> createState() =>
      _BuddyBrowsingDetailScreenState();
}

class _BuddyBrowsingDetailScreenState extends State<BuddyBrowsingDetailScreen> {
  final _search = TextEditingController();
  String _query = '';
  _BrowsingFilter _filter = _BrowsingFilter.all;

  @override
  void initState() {
    super.initState();
    _search.addListener(() {
      if (!mounted || _search.text == _query) return;
      setState(() => _query = _search.text);
    });
  }

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final q = _query.trim().toLowerCase();
    final filtered = [
      for (final item in widget.items)
        if (_matchesFilter(item) &&
            (q.isEmpty ||
                '${item.title} ${item.subtitle} ${item.deviceName}'
                    .toLowerCase()
                    .contains(q)))
          item,
    ];

    return LockinScaffold(
      title: '${widget.partnerName} · Browsing',
      onBack: widget.onBack,
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 4, 20, 10),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                LockinSearchField(
                  hint: 'Search queries, sites, or domains',
                  controller: _search,
                ),
                const SizedBox(height: 10),
                SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  child: Row(
                    children: [
                      for (final f in _BrowsingFilter.values) ...[
                        _FilterChipPill(
                          label: _filterLabel(f),
                          selected: _filter == f,
                          onTap: () => setState(() => _filter = f),
                        ),
                        const SizedBox(width: 8),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
          Expanded(
            child: filtered.isEmpty
                ? widget.items.isEmpty
                      ? const Padding(
                          padding: EdgeInsets.all(20),
                          child: LockinEmptyState(
                            icon: Icons.travel_explore_rounded,
                            title: 'No Browsing Entries Yet',
                            body: 'Visited pages, search queries, and DNS lookups will appear here.',
                          ),
                        )
                      : Center(
                          child: Text(
                            'No matching entries.',
                            style: LockinType.body(palette),
                          ),
                        )
                : ListView(
                    padding: const EdgeInsets.fromLTRB(20, 4, 20, 28),
                    children: [
                      LockinGroup(
                        children: [
                          for (final item in filtered)
                            GroupRow(
                              icon: item.isSearch
                                  ? Icons.search_rounded
                                  : item.kind == BuddyBrowsingKind.dns
                                  ? Icons.dns_outlined
                                  : Icons.public_rounded,
                              tone: item.isSearch
                                  ? LockinTone.accent
                                  : LockinTone.neutral,
                              title: item.title,
                              subtitle: [
                                if (item.subtitle.isNotEmpty) item.subtitle,
                                if (item.deviceName.isNotEmpty) item.deviceName,
                              ].join(' · '),
                              value: item.time.isEmpty ? null : item.time,
                            ),
                        ],
                      ),
                    ],
                  ),
          ),
        ],
      ),
    );
  }

  bool _matchesFilter(BuddyBrowsingItem item) {
    return switch (_filter) {
      _BrowsingFilter.all => true,
      _BrowsingFilter.searches =>
        item.isSearch || item.kind == BuddyBrowsingKind.search,
      _BrowsingFilter.pages =>
        !item.isSearch && item.kind == BuddyBrowsingKind.page,
      _BrowsingFilter.dns => item.kind == BuddyBrowsingKind.dns,
    };
  }

  String _filterLabel(_BrowsingFilter f) => switch (f) {
    _BrowsingFilter.all => 'All (${widget.items.length})',
    _BrowsingFilter.searches => 'Searches',
    _BrowsingFilter.pages => 'Pages',
    _BrowsingFilter.dns => 'DNS',
  };
}

class _FilterChipPill extends StatelessWidget {
  const _FilterChipPill({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return GestureDetector(
      onTap: onTap,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
        decoration: BoxDecoration(
          color: selected
              ? palette.tint(palette.accent, 0.16)
              : palette.surface,
          borderRadius: BorderRadius.circular(999),
          border: Border.all(
            color: selected ? palette.tint(palette.accent, 0.55) : palette.line,
          ),
        ),
        child: Text(
          label,
          style: LockinType.small(palette).copyWith(
            fontWeight: FontWeight.w600,
            color: selected ? palette.accent : palette.muted,
          ),
        ),
      ),
    );
  }
}
