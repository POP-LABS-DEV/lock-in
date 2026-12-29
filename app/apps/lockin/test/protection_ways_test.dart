import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  test('a password that only lives on a route still counts', () {
    final level = CommitmentLevel(
      lowerDelayMinutes: 60,
      unlock: BarrierStack(
        routes: [
          UnlockRoute(
            id: 'way-1',
            steps: [
              UnlockPath(id: 'way-1.passphrase', password: PasswordPath()),
            ],
          ),
        ],
      ),
    );
    expect(needsPassphrase(level), isTrue);
    expect(needsBuddy(level), isFalse);
    expect(
      unlockSummary(level),
      'Turning it off takes your passphrase, then a 1 hour wait.',
    );
  });

  test('several routes are one of these ways, then the level wait', () {
    final level = CommitmentLevel(
      lowerDelayMinutes: 15,
      unlock: BarrierStack(
        routes: [
          UnlockRoute(
            id: 'way-1',
            steps: [
              UnlockPath(id: 'way-1.passphrase', password: PasswordPath()),
              UnlockPath(id: 'buddy', buddy: BuddyPath(minApprovals: 1)),
            ],
          ),
          UnlockRoute(
            id: 'way-2',
            steps: [
              UnlockPath(
                id: 'way-2.trusted',
                trustedPerson: TrustedPersonPath(),
              ),
            ],
          ),
        ],
      ),
    );
    expect(needsPassphrase(level), isTrue);
    expect(
      unlockSummary(level),
      'Turning it off takes one of these ways, then a 15 minute wait.',
    );
    expect(routeWayLabel(level.unlock.routes.first), 'Passphrase and Buddy');
  });

  test('an empty route does not count as a passphrase', () {
    final level = CommitmentLevel(
      unlock: BarrierStack(routes: [UnlockRoute(id: 'way-1')]),
    );
    expect(needsPassphrase(level), isFalse);
    expect(unlockSummary(level), 'Turning it off is instant.');
  });

  test('paths stay an ordered and when routes is empty', () {
    final level = CommitmentLevel(
      unlock: BarrierStack(
        paths: [
          UnlockPath(id: 'passphrase', password: PasswordPath()),
          UnlockPath(id: 'buddy', buddy: BuddyPath(minApprovals: 1)),
        ],
      ),
    );
    expect(needsPassphrase(level), isTrue);
    expect(needsBuddy(level), isTrue);
    expect(
      unlockSummary(level),
      'Turning it off takes your passphrase, then buddy approval.',
    );
  });
}
