import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_pages.dart';
import 'buddy_provider.dart';
import 'ledger.dart';

class BuddyOfflinePage extends ConsumerStatefulWidget {
  const BuddyOfflinePage({super.key});

  @override
  ConsumerState<BuddyOfflinePage> createState() => _BuddyOfflinePageState();
}

class _BuddyOfflinePageState extends ConsumerState<BuddyOfflinePage> {
  final _typed = TextEditingController();
  String? _result;

  @override
  void dispose() {
    _typed.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ledger = ref.watch(buddyLedgerProvider);
    final now = buddyNow();
    final request = ledger.openRequest;
    final result = _result;
    final leftMs = ledger.offlineWaitLeftMs(now);
    final waiting = leftMs > 0;
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Offline path',
      onBack: () => context.go('/buddy'),
      footer: result != null
          ? null
          : LockinButton(
              label: 'Continue',
              onPressed: request == null || waiting ? null : _continue,
            ),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
        children: [
          if (result != null)
            Text(result, style: LockinType.title(palette))
          else ...[
            Text(
              waiting
                  ? '${(leftMs / 60000).ceil()} minutes left on the wait. Night stays on.'
                  : 'Type the line, then continue. Night stays on. The device lock stays.',
              style: LockinType.body(palette),
            ),
            const SizedBox(height: 12),
            Text(ledger.offlinePhrase, style: LockinType.title(palette)),
            const SizedBox(height: 12),
            LockinTextField(
              hint: 'Type the line',
              controller: _typed,
              minLines: 2,
            ),
            if (ledger.fault != null) ...[
              const SizedBox(height: 12),
              Text(ledger.fault!, style: LockinType.small(palette)),
            ],
          ],
        ],
      ),
    );
  }

  Future<void> _continue() async {
    final ledger = ref.read(buddyLedgerProvider);
    final request = ledger.openRequest;
    if (request == null) return;
    final grant = await ledger.completeOffline(
      requestId: request.id,
      typed: _typed.text,
      nowMs: buddyNow(),
    );
    setState(() {
      _result = grant == null ? ledger.fault : nightPassOpen;
    });
  }
}
