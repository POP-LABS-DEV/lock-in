import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/device/protection_facts.dart';
import 'package:lockin_proto/lockin_proto.dart';

void main() {
  const monday = 1704067200000;

  int at(int day, int minute) => monday + (day * 24 * 60 + minute) * 60000;

  test('the offset moves Monday night the same way the core does', () {
    final night = WeeklyWindow(
      days: [DayOfWeek.DAY_OF_WEEK_MONDAY],
      startMinute: 23 * 60,
      endMinute: 7 * 60,
    );
    expect(inWeeklyWindow(night, at(0, 23 * 60 + 30), 0), isTrue);
    expect(inWeeklyWindow(night, at(1, 6 * 60), 0), isTrue);
    expect(inWeeklyWindow(night, at(1, 7 * 60), 0), isFalse);
    expect(inWeeklyWindow(night, at(1, 60), -300), isFalse);
    expect(inWeeklyWindow(night, at(1, 4 * 60 + 30), -300), isTrue);
  });

  test('a window with no method does not pass', () {
    final path = UnlockPath(
      id: 'window',
      window: WindowPath(
        windows: [
          WeeklyWindow(
            days: [DayOfWeek.DAY_OF_WEEK_MONDAY],
            startMinute: 9 * 60,
            endMinute: 17 * 60,
          ),
        ],
      ),
    );
    expect(unlockPathClosed(path, at(0, 10 * 60), 0), isTrue);
    expect(
      unlockPathClosed(
        UnlockPath(
          id: 'window',
          window: WindowPath(password: PasswordPath()),
        ),
        at(0, 10 * 60),
        0,
      ),
      isTrue,
    );
  });

  test('setup copy covers passphrase and buddy windows', () {
    expect(waitChoices.map((choice) => choice.id), [
      '0',
      '5',
      '15',
      '30',
      '60',
      '120',
      '240',
      '720',
      '1440',
    ]);
    expect(
      setupSummary(
        passphrase: true,
        buddy: true,
        delayMinutes: 60,
        passphraseWindow: true,
        buddyWindow: true,
      ),
      'Off will take your passphrase during its window, then buddy approval during its window, then a 1 hour wait.',
    );
  });
}
