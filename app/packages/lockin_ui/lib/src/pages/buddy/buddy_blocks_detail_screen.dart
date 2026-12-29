import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../lockin_group.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../notice_banner.dart';
import '../../type.dart';
import 'buddy_view_models.dart';

/// Searchable list of buddy-visible blocks (time, rule, app — never screenshots).
class BuddyBlocksDetailScreen extends StatefulWidget {
  const BuddyBlocksDetailScreen({
    super.key,
    required this.partnerName,
    required this.blocks,
    this.onBack,
  });

  final String partnerName;
  final List<BuddyBlockItemView> blocks;
  final VoidCallback? onBack;

  @override
  State<BuddyBlocksDetailScreen> createState() =>
      _BuddyBlocksDetailScreenState();
}

class _BuddyBlocksDetailScreenState extends State<BuddyBlocksDetailScreen> {
  final _search = TextEditingController();
  String _query = '';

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
      for (final b in widget.blocks)
        if (q.isEmpty ||
            '${b.ruleTitle} ${b.appLabel} ${b.deviceName}'
                .toLowerCase()
                .contains(q))
          b,
    ];

    return LockinScaffold(
      title: '${widget.partnerName} · Blocks',
      onBack: widget.onBack,
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 4, 20, 10),
            child: Column(
              children: [
                const NoticeBanner(
                  message: 'Only rules marked buddy-visible appear here. Screenshots are never sent.',
                ),
                const SizedBox(height: 10),
                LockinSearchField(
                  hint: 'Filter by rule, app, or device',
                  controller: _search,
                ),
              ],
            ),
          ),
          Expanded(
            child: filtered.isEmpty
                ? widget.blocks.isEmpty
                      ? const Padding(
                          padding: EdgeInsets.all(20),
                          child: LockinEmptyState(
                            icon: Icons.block_rounded,
                            title: 'No Buddy-Visible Blocks',
                            body: 'When a buddy-visible rule fires, the time, rule, and app show up here.',
                          ),
                        )
                      : Center(
                          child: Text(
                            'No matching blocks.',
                            style: LockinType.body(palette),
                          ),
                        )
                : ListView(
                    padding: const EdgeInsets.fromLTRB(20, 4, 20, 28),
                    children: [
                      LockinGroup(
                        children: [
                          for (final b in filtered)
                            GroupRow(
                              icon: Icons.block_rounded,
                              tone: LockinTone.accent,
                              title: b.ruleTitle,
                              subtitle: [
                                b.appLabel,
                                if (b.deviceName.isNotEmpty) b.deviceName,
                                if (b.sourceLabel.isNotEmpty) b.sourceLabel,
                              ].join(' · '),
                              value: b.timeLabel,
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
}
