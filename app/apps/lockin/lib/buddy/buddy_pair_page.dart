import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_provider.dart';
import 'session.dart';

class BuddyPairPage extends ConsumerStatefulWidget {
  const BuddyPairPage({super.key, this.addAnother = false});

  final bool addAnother;

  @override
  ConsumerState<BuddyPairPage> createState() => _BuddyPairPageState();
}

class _BuddyPairPageState extends ConsumerState<BuddyPairPage> {
  final _code = TextEditingController();
  final Set<String> _initialLinkedIds = {};
  String? _newlyLinkedId;
  String? _fault;
  String? _digits;
  var _busy = false;
  String? _askedSafetyForId;

  @override
  void initState() {
    super.initState();
    _code.addListener(_typed);
    if (widget.addAnother) {
      final ledger = ref.read(buddyLedgerProvider);
      for (final p in ledger.linkedPartners) {
        _initialLinkedIds.add(p.id);
      }
    }
  }

  void _typed() {
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _code.removeListener(_typed);
    _code.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final session = ref.watch(buddySessionProvider);
    final ledger = ref.watch(buddyLedgerProvider);
    if (session is BuddySession && session.linked) {
      if (widget.addAnother && _newlyLinkedId == null) {
        for (final p in ledger.linkedPartners) {
          if (!_initialLinkedIds.contains(p.id)) {
            _newlyLinkedId = p.id;
            break;
          }
        }
      }
      final showSafety = !widget.addAnother || _newlyLinkedId != null;
      if (showSafety) {
        final targetPartner = _newlyLinkedId != null
            ? (ledger.partnerFor(_newlyLinkedId) ?? ledger.activePartner)
            : ledger.activePartner;
        final targetId = targetPartner.id;
        if (_askedSafetyForId != targetId) {
          _askedSafetyForId = targetId;
          _digits = null;
          unawaited(_loadSafety(session, targetId));
        }
        final verified = targetPartner.partnership.safetyNumber.verified;
        return PairBuddyScreen(
          onBack: () => context.go('/buddy'),
          partnerName: targetPartner.displayName,
          code: '',
          instruction: 'Compare this number on both phones. It is not sent to the relay.',
          partnerStatus: 'Linked',
          linkLabel: 'Back',
          onLink: () => context.go('/buddy'),
          safetyDigits: _digits,
          safetyVerified: verified,
          onSafetyMatch: () => unawaited(_confirm(session, true, targetId)),
          onSafetyDiffer: () => unawaited(_confirm(session, false, targetId)),
          fault: _fault,
        );
      }
    }
    final name = widget.addAnother ? '' : ledger.partnership.partnerDisplayName;
    final shown = session?.code ?? '';
    final ready = shown.isNotEmpty;
    final theirs = _code.text.trim().isNotEmpty;
    final trimmed = name.trim();
    return PairBuddyScreen(
      onBack: () => context.go('/buddy'),
      partnerName: trimmed,
      code: shown,
      instruction: 'Share this code, or enter the code from their phone.',
      partnerStatus: 'Not linked yet',
      partnerTrailing: session == null
          ? 'In app'
          : (session.devServer ? 'Dev server' : 'On relay'),
      linkLabel: !ready && !theirs
          ? 'Show a code'
          : (trimmed.isEmpty ? 'Link buddy' : 'Link $trimmed'),
      onLink: session == null || _busy ? null : _go,
      entryController: _code,
      fault: _fault ?? ledger.fault,
    );
  }

  Future<void> _go() async {
    if (_code.text.trim().isNotEmpty) {
      await _enter();
      return;
    }
    final session = ref.read(buddySessionProvider);
    if ((session?.code ?? '').isEmpty) {
      await _show();
      return;
    }
    setState(() => _fault = 'Enter their code.');
  }

  Future<void> _show() async {
    final session = ref.read(buddySessionProvider);
    if (session == null) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      await session.showCode();
    } catch (_) {
      _fault = 'The relay did not give a code.';
    }
    if (mounted) setState(() => _busy = false);
  }

  Future<void> _enter() async {
    final session = ref.read(buddySessionProvider);
    if (session == null) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    var linkedNow = false;
    try {
      await session.enterCode(_code.text.replaceAll(RegExp(r'[^0-9]'), ''));
      linkedNow = true;
    } catch (_) {
      _fault = 'That code did not link.';
    }
    if (linkedNow) {
      try {
        await session.push();
      } catch (_) {
        _fault = 'Linked, but the first sync failed. It will retry.';
      }
    }
    if (mounted) setState(() => _busy = false);
  }

  Future<void> _loadSafety(BuddySession session, String partnershipId) async {
    try {
      final digits = await session.safetyDigits(partnershipId: partnershipId);
      if (mounted && _askedSafetyForId == partnershipId) {
        setState(() => _digits = digits);
      }
    } catch (_) {
      if (mounted) setState(() => _fault = 'The safety number was not ready.');
    }
  }

  Future<void> _confirm(
    BuddySession session,
    bool numbersMatch,
    String partnershipId,
  ) async {
    await session.confirmSafety(numbersMatch, partnershipId: partnershipId);
  }
}
