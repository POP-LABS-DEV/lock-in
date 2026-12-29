import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../network/grant.dart';
import 'buddy_pages.dart';
import 'buddy_provider.dart';
import 'ledger.dart';

class BuddyGrantPage extends ConsumerWidget {
  const BuddyGrantPage({super.key, required this.kind, this.tunnelId = ''});

  final String kind;
  final String tunnelId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final session = ref.watch(buddySessionProvider);
    final name = ledger.activePartner.displayName;
    final open = ledger.openRequest;
    final upstream = tunnelId.trim().isNotEmpty;
    final mine =
        open != null &&
        ledger.owns(open.id) &&
        (upstream ? ledger.isUpstreamChange(open) : ledger.isLevelEdit(open));
    final waiting = mine && session != null;
    final shown = mine
        ? (upstream ? ledger.upstreamId(open) : ledger.editKind(open))
        : (upstream ? tunnelId.trim() : kind.trim());
    final live = upstream ? _liveUpstreamGrant(ledger, tunnelId.trim()) : null;
    final pending = ref.watch(pendingUpstreamProvider);
    if (live != null) {
      final bytes = Uint8List.fromList(live.writeToBuffer());
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!context.mounted) return;
        if (ref.read(heldUpstreamGrantProvider).bytes.isNotEmpty) return;
        ref.read(heldUpstreamGrantProvider).set(bytes);
        final repo = ref.read(networkRepoProvider);
        if (pending.text.isNotEmpty) {
          if (pending.replace) {
            repo.update(
              pending.tunnelId,
              pending.tunnelId,
              pending.text,
              grant: bytes,
            );
          } else {
            repo.importConfig(pending.text, grant: bytes);
            repo.activate(pending.tunnelId, grant: bytes);
          }
        } else {
          // Direct switch: grant stored, go back so user can tap again
          context.pop();
        }
        ref.read(pendingUpstreamProvider).clear();
      });
    }
    return GrantAskScreen(
      onBack: () {
        if (context.canPop()) {
          context.pop();
        } else {
          context.go('/buddy');
        }
      },
      kind: shown,
      partnerName: name.isEmpty ? 'Buddy' : name,
      partnerStatus: waiting ? 'Waiting' : 'Linked',
      askLabel: name.isEmpty ? 'Ask Buddy' : 'Ask $name',
      waiting: waiting,
      fault: ledger.fault,
      onAsk: shown.isEmpty || waiting
          ? null
          : () async {
              final request = upstream
                  ? ledger.requestUpstreamChange(
                      tunnelId: tunnelId.trim(),
                      nowMs: buddyNow(),
                    )
                  : ledger.requestLevelEdit(kind: shown, nowMs: buddyNow());
              if (request == null) return;
              await ref.read(buddySessionProvider)?.push();
            },
    );
  }
}

Grant? _liveUpstreamGrant(BuddyLedger ledger, String tunnelId) {
  for (final grant in ledger.grants.reversed) {
    if (!grant.hasScope()) continue;
    if (grant.scope.whichKind() != GrantScope_Kind.upstreamChange) continue;
    if (grant.scope.upstreamChange.upstreamId != tunnelId) continue;
    return grant;
  }
  return null;
}
