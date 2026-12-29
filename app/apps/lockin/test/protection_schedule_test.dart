import 'package:fixnum/fixnum.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin/relay/bundle_merge.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('a past activation time is refused in the copy', () {
    final now = DateTime(2026, 12, 8, 21);
    expect(
      activationTimeFault(now, now.millisecondsSinceEpoch),
      'Pick a time that has not passed.',
    );
    expect(
      activationTimeFault(
        now.add(const Duration(minutes: 1)),
        now.millisecondsSinceEpoch,
      ),
      isNull,
    );
  });

  test('the default time is 9:00 PM and still ahead', () {
    final morning = DateTime(2026, 12, 8, 8);
    final tonight = defaultActivation(morning.millisecondsSinceEpoch);
    expect(tonight, DateTime(2026, 12, 8, 21));
    final evening = DateTime(2026, 12, 8, 21);
    expect(
      defaultActivation(evening.millisecondsSinceEpoch),
      DateTime(2026, 12, 9, 21),
    );
  });

  test('the waiting label names the local moment', () {
    expect(activationWhen(DateTime(2026, 12, 8, 21)), 'Tue, Dec 8 at 9:00 PM');
  });

  test('a newer cancel beats an older schedule', () {
    Commitment commitment(String active, PendingActivation activation) {
      return Commitment(
        activeLevelId: active,
        levels: [
          CommitmentLevel(id: 'off', rank: 0),
          CommitmentLevel(id: 'device-lock', rank: 1),
        ],
        pendingActivation: activation,
      );
    }

    final local = PolicyBundle(
      revision: Int64(1),
      commitment: commitment(
        'off',
        PendingActivation(
          activateAtUnixMs: Int64(9000),
          updatedAtUnixMs: Int64(10),
          lowerDelayMinutes: 5,
        ),
      ),
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      commitment: commitment(
        'off',
        PendingActivation(
          activateAtUnixMs: Int64.ZERO,
          updatedAtUnixMs: Int64(20),
        ),
      ),
    );
    final merged = mergeBundles(local, remote);
    expect(merged.commitment.pendingActivation.activateAtUnixMs, Int64.ZERO);
    expect(merged.commitment.pendingActivation.updatedAtUnixMs, Int64(20));
  });

  test('an on level drops the schedule', () {
    final local = PolicyBundle(
      revision: Int64(3),
      commitment: Commitment(
        activeLevelId: 'device-lock',
        levels: [
          CommitmentLevel(id: 'off', rank: 0),
          CommitmentLevel(id: 'device-lock', rank: 1),
        ],
      ),
    );
    final remote = PolicyBundle(
      revision: Int64(4),
      commitment: Commitment(
        activeLevelId: 'off',
        levels: [
          CommitmentLevel(id: 'off', rank: 0),
          CommitmentLevel(id: 'device-lock', rank: 1),
        ],
        pendingActivation: PendingActivation(
          activateAtUnixMs: Int64(9000),
          updatedAtUnixMs: Int64(99),
        ),
      ),
    );
    local.clocks.add(
      ItemClock(
        itemId: activeLevelClockId,
        kind: ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
        lamport: Int64(1),
        originDeviceId: 'phone',
        updatedAtUnixMs: Int64(200),
      ),
    );
    remote.clocks.add(
      ItemClock(
        itemId: activeLevelClockId,
        kind: ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
        lamport: Int64(9),
        originDeviceId: 'desktop',
        updatedAtUnixMs: Int64(100),
      ),
    );
    final merged = mergeBundles(local, remote);
    expect(merged.commitment.activeLevelId, 'device-lock');
    expect(merged.commitment.hasPendingActivation(), isFalse);
  });

  test('an unstamped off loses to a stricter on', () {
    ItemClock stamp(int lamport, String origin) => ItemClock(
      itemId: activeLevelClockId,
      kind: ItemKind.ITEM_KIND_COMMITMENT_LEVEL,
      lamport: Int64(lamport),
      originDeviceId: origin,
    );
    Commitment level(String active) => Commitment(
      activeLevelId: active,
      levels: [
        CommitmentLevel(id: 'off', rank: 0),
        CommitmentLevel(id: 'device-lock', rank: 1),
      ],
    );
    final local = PolicyBundle(
      revision: Int64(4),
      commitment: level('device-lock'),
      clocks: [stamp(3, 'phone')],
    );
    final remote = PolicyBundle(
      revision: Int64(2),
      commitment: level('off'),
      clocks: [stamp(5, 'desktop')],
    );
    final merged = mergeBundles(local, remote);
    expect(merged.commitment.activeLevelId, 'device-lock');
    expect(merged.commitment.hasPending(), isFalse);
    expect(
      merged.clocks
          .firstWhere((clock) => clock.itemId == activeLevelClockId)
          .lamport,
      Int64(3),
    );
  });

  test('flow order alone does not bump the revision', () {
    Flow flow(String id) => Flow(id: id);
    final local = PolicyBundle(
      revision: Int64(3),
      flows: [flow('b'), flow('a')],
    );
    final remote = PolicyBundle(
      revision: Int64(9),
      flows: [flow('a'), flow('b')],
    );
    final merged = mergeBundles(local, remote);
    expect(merged.revision, Int64(9));
    final again = mergeBundles(merged.deepCopy(), merged.deepCopy());
    expect(again.revision, Int64(9));
  });
}
