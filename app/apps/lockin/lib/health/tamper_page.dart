import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'readout.dart';

class TamperLogPage extends ConsumerStatefulWidget {
  const TamperLogPage({super.key});

  @override
  ConsumerState<TamperLogPage> createState() => _TamperLogPageState();
}

class _TamperLogPageState extends ConsumerState<TamperLogPage> {
  Future<List<TamperRowView>>? _rows;

  Future<List<TamperRowView>> _load() async {
    final health = await ref.read(healthRepoProvider).snapshot();
    return tamperRows(health);
  }

  void _back() {
    if (context.canPop()) {
      context.pop();
      return;
    }
    context.go('/health');
  }

  @override
  Widget build(BuildContext context) {
    final rows = _rows ??= _load();
    return FutureBuilder<List<TamperRowView>>(
      future: rows,
      builder: (context, snapshot) {
        final loaded = snapshot.data;
        if (snapshot.connectionState != ConnectionState.done ||
            loaded == null) {
          final failed = snapshot.hasError;
          return LockinScaffold(
            title: 'Tamper log',
            onBack: _back,
            body: Center(
              child: Text(failed ? 'Could not read the log.' : 'Checking.'),
            ),
          );
        }
        return TamperLogScreen(rows: loaded, onBack: _back);
      },
    );
  }
}
