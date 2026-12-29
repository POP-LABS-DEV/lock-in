import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_search_field.dart';
import '../../type.dart';

class TamperRowView {
  const TamperRowView({
    required this.what,
    required this.rule,
    required this.when,
  });

  final String what;
  final String rule;
  final String when;
}

class TamperLogScreen extends StatefulWidget {
  const TamperLogScreen({super.key, required this.rows, this.onBack});

  final List<TamperRowView> rows;
  final VoidCallback? onBack;

  @override
  State<TamperLogScreen> createState() => _TamperLogScreenState();
}

class _TamperLogScreenState extends State<TamperLogScreen> {
  final TextEditingController _search = TextEditingController();
  String _query = '';

  @override
  void initState() {
    super.initState();
    _search.addListener(_onSearch);
  }

  @override
  void dispose() {
    _search.removeListener(_onSearch);
    _search.dispose();
    super.dispose();
  }

  void _onSearch() {
    final next = _search.text;
    if (!mounted || next == _query) return;
    setState(() => _query = next);
  }

  bool _matches(TamperRowView row) {
    final query = _query.trim().toLowerCase();
    if (query.isEmpty) return true;
    final haystack = '${row.what}\n${row.rule}\n${row.when}'.toLowerCase();
    return haystack.contains(query);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final rows = widget.rows.where(_matches).toList();
    final message = widget.rows.isEmpty
        ? 'No tamper records.'
        : 'Nothing matches.';
    return LockinScaffold(
      title: 'Tamper log',
      onBack: widget.onBack,
      body: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(20, 4, 20, 0),
            child: LockinSearchField(hint: 'Search', controller: _search),
          ),
          Expanded(
            child: rows.isEmpty
                ? Center(child: Text(message, style: LockinType.body(palette)))
                : ListView(
                    padding: const EdgeInsets.fromLTRB(20, 18, 20, 32),
                    children: [
                      for (var i = 0; i < rows.length; i++) ...[
                        if (i > 0) const SizedBox(height: 12),
                        _TamperRow(row: rows[i]),
                      ],
                    ],
                  ),
          ),
        ],
      ),
    );
  }
}

class _TamperRow extends StatelessWidget {
  const _TamperRow({required this.row});

  final TamperRowView row;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final body = LockinType.body(palette);
    return LockinCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(row.what, style: LockinType.title(palette)),
          const SizedBox(height: 6),
          Text('Rule: ${row.rule}', style: body),
          const SizedBox(height: 2),
          Text('When: ${row.when}', style: body),
        ],
      ),
    );
  }
}
