import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_pages.dart';
import 'buddy_provider.dart';
import 'ledger.dart';

class BuddyInstallPage extends ConsumerStatefulWidget {
  const BuddyInstallPage({super.key});

  @override
  ConsumerState<BuddyInstallPage> createState() => _BuddyInstallPageState();
}

class _BuddyInstallPageState extends ConsumerState<BuddyInstallPage> {
  final _app = TextEditingController();
  final _reason = TextEditingController();
  String? _fault;
  var _busy = false;

  @override
  void dispose() {
    _app.dispose();
    _reason.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ledger = ref.watch(buddyLedgerProvider);
    final name = ledger.activePartner.displayName;
    return InstallRequestScreen(
      appController: _app,
      reasonController: _reason,
      partnerName: name,
      partnerAvatar: ledger.partnerAvatar,
      onBack: () => context.canPop() ? context.pop() : context.go('/buddy'),
      onSend: _send,
      fault: _fault ?? ledger.fault,
      busy: _busy,
    );
  }

  Future<void> _send() async {
    final app = _app.text.trim();
    final reason = _reason.text.trim();
    if (app.isEmpty) {
      setState(() => _fault = 'Enter the app or package name to install.');
      return;
    }
    if (reason.isEmpty) {
      setState(() => _fault = 'Type a reason so your buddy can decide.');
      return;
    }
    setState(() {
      _busy = true;
      _fault = null;
    });
    final ledger = ref.read(buddyLedgerProvider);
    final session = ref.read(buddySessionProvider);
    final request = ledger.requestInstall(
      appId: app,
      reason: reason,
      nowMs: buddyNow(),
    );
    if (request == null) {
      if (mounted) setState(() => _busy = false);
      return;
    }
    if (session != null) await session.push();
    if (!mounted) return;
    context.go('/buddy/status');
  }
}
