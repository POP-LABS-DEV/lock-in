import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'buddy_provider.dart';
import 'buddy_stack.dart';
import 'session.dart';

/// Empty selection means any linked partner. Count matches Rust `buddy_needed`.
class BuddyQuorumPage extends ConsumerWidget {
  const BuddyQuorumPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final session = ref.watch(buddySessionProvider);
    final min = neededApprovals(ledger.stack);
    final named = namedPartnerIds(ledger.stack);
    final ids = session is BuddySession
        ? [for (final link in session.phone.links) link.partnershipId]
        : [
            for (final p in ledger.linkedPartners) p.id,
            for (final id in namedPartnerIds(ledger.stack))
              if (ledger.partnerFor(id) == null) id,
          ];
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Who Must Approve',
      onBack: () => context.canPop() ? context.pop() : context.go('/buddy'),
      body: LockinList(
        children: [
          const NoticeBanner(
            message: 'Choose how many buddies must approve an unlock. Leave everyone unchecked to allow any linked buddy.',
          ),
          const SectionLabel(text: 'Required Approvals'),
          LockinCard(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(
                  'Approvals needed: $min',
                  style: LockinType.title(palette),
                ),
                const SizedBox(height: 12),
                Row(
                  children: [
                    Expanded(
                      child: LockinButton(
                        label: 'Fewer',
                        kind: LockinButtonKind.secondary,
                        onPressed: min <= 1
                            ? null
                            : () => unawaited(
                                _save(ref, min - 1, named, session),
                              ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                      child: LockinButton(
                        label: 'More',
                        onPressed: () =>
                            unawaited(_save(ref, min + 1, named, session)),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
          const SectionLabel(text: 'Allowed Approvers'),
          if (ids.isEmpty)
            const LockinEmptyState(
              icon: Icons.people_outline_rounded,
              title: 'No Linked Buddies',
              body: 'Link a buddy first to configure approval quorum.',
            )
          else
            LockinGroup(
              children: [
                for (final id in ids)
                  () {
                    final partner = ledger.partnerFor(id);
                    final label = partner != null
                        ? partner.displayName
                        : ledger.partnerDisplayNameFor(id);
                    final devices = partner?.deviceLabels ?? const <String>[];
                    final shortId = id.length > 8 ? id.substring(0, 8) : id;
                    final sub = devices.isNotEmpty
                        ? devices.join(' · ')
                        : 'Link $shortId';
                    return GroupRow(
                      icon: Icons.person_outline_rounded,
                      tone: named.contains(id)
                          ? LockinTone.accent
                          : LockinTone.neutral,
                      title: label,
                      subtitle: sub,
                      trailing: LockinSwitch(
                        value: named.contains(id),
                        onChanged: (on) {
                          final next = [...named];
                          if (on) {
                            if (!next.contains(id)) next.add(id);
                          } else {
                            next.remove(id);
                          }
                          unawaited(_save(ref, min, next, session));
                        },
                      ),
                    );
                  }(),
              ],
            ),
        ],
      ),
    );
  }

  Future<void> _save(
    WidgetRef ref,
    int minApprovals,
    List<String> partnershipIds,
    Object? session,
  ) async {
    final ledger = ref.read(buddyLedgerProvider);
    ledger.setQuorum(
      minApprovals: minApprovals,
      partnershipIds: partnershipIds,
    );
    if (session is BuddySession) await session.remember();
    await persistNightUnlock(
      ref.read(policyRepoProvider),
      ledger.stack,
      planId: ledger.planId,
    );
  }
}
