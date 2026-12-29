import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/data/commitment_repo.dart';
import 'package:lockin/device/facts.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('levelsByRank puts a higher rank first', () {
    final commitment = Commitment(
      levels: [
        CommitmentLevel(id: offLevelId, title: 'Off'),
        CommitmentLevel(id: 'level-abcdef01', title: 'Night', rank: 2),
        CommitmentLevel(id: deviceLockLevelId, title: 'Device lock', rank: 1),
      ],
    );
    expect(levelsByRank(commitment).map((level) => level.id).toList(), [
      'level-abcdef01',
      deviceLockLevelId,
      offLevelId,
    ]);
  });
}
