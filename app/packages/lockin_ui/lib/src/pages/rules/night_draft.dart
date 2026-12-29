import 'allowed_app.dart';

/// Night plan the editor can change. Minutes are local minutes from midnight.
class NightDraft {
  const NightDraft({
    this.id = 'night',
    this.enabled = true,
    this.days = const {0, 1, 2, 3, 4, 5, 6},
    this.lightsOut = 21 * 60,
    this.wake = 7 * 60,
    this.windDown = 30,
    this.allowed = const [],
    this.passes = 0,
    this.passMinutes = 10,
    this.budgetMinutes = 0,
    this.deadMinutes = 0,
    this.rules = const [],
    this.profileId = '',
  });

  final String id;
  final bool enabled;
  final Set<int> days;
  final int lightsOut;
  final int wake;
  final int windDown;
  final List<AllowedApp> allowed;
  final int passes;
  final int passMinutes;

  /// 0 means no separate cap. A set budget is at least one pass.
  final int budgetMinutes;

  /// 0 means the next pass can start when the current one ends.
  final int deadMinutes;

  final List<String> rules;
  final String profileId;
}
