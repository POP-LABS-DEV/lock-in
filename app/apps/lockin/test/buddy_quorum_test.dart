import 'fakes/repo_fakes.dart';

import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/buddy/buddy_provider.dart';
import 'package:lockin/buddy/ledger.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  group('neededApprovals', () {
    test('clamps zero and negative to 1 like Rust buddy_needed', () {
      expect(neededApprovals(_stack(0)), 1);
      expect(neededApprovals(_stack(-3)), 1);
      expect(neededApprovals(BarrierStack()), 1);
    });

    test('keeps a positive quorum', () {
      expect(neededApprovals(_stack(2)), 2);
    });

    test('takes the max across buddy paths including window buddy', () {
      final stack = BarrierStack(
        paths: [
          UnlockPath(id: 'a', buddy: BuddyPath(minApprovals: 1)),
          UnlockPath(
            id: 'b',
            window: WindowPath(buddy: BuddyPath(minApprovals: 3)),
          ),
          UnlockPath(id: 'c', buddy: BuddyPath(minApprovals: 0)),
        ],
      );
      expect(neededApprovals(stack), 3);
    });
  });

  group('setQuorum', () {
    test('stores at least one approval on every buddy path', () {
      final ledger = BuddyLedger.night();
      ledger.setQuorum(minApprovals: 0, partnershipIds: const ['p1']);
      expect(neededApprovals(ledger.stack), 1);
      for (final path in ledger.stack.paths) {
        final buddy = buddyOf(path);
        if (buddy == null) continue;
        expect(buddy.minApprovals, 1);
        expect(buddy.partnershipIds, ['p1']);
      }
    });
  });

  group('persistNightUnlock', () {
    test('writes ledger stack into the night plan unlock', () async {
      final plan = NightPlan(
        id: 'sleep',
        enabled: true,
        passes: PassBudget(
          unlock: BarrierStack(
            paths: [UnlockPath(id: 'buddy', buddy: BuddyPath(minApprovals: 1))],
          ),
        ),
      );
      final repo = FakePolicyRepo()
        ..bundle = PolicyBundle(nightPlans: [plan]).writeToBuffer();
      final stack = BarrierStack(
        paths: [
          UnlockPath(
            id: 'buddy',
            buddy: BuddyPath(minApprovals: 2, partnershipIds: ['alex']),
          ),
        ],
      );
      final result = await persistNightUnlock(repo, stack, planId: 'sleep');
      expect(result.ok, isTrue);
      final saved = PolicyBundle.fromBuffer(await repo.readBundle());
      expect(saved.nightPlans, hasLength(1));
      expect(neededApprovals(saved.nightPlans.first.passes.unlock), 2);
      expect(namedPartnerIds(saved.nightPlans.first.passes.unlock), ['alex']);
    });
  });
}

BarrierStack _stack(int minApprovals) {
  return BarrierStack(
    paths: [
      UnlockPath(
        id: 'buddy',
        buddy: BuddyPath(minApprovals: minApprovals),
      ),
    ],
  );
}
