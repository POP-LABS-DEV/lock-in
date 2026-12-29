import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/save_night.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test(
    'nightFromDraft writes the ramp and the barrier, and drops a release',
    () {
      final saved = nightFromDraft(
        const NightDraft(windDown: 30, passes: 1, passMinutes: 10),
      );
      expect(saved.id, 'night');
      expect(saved.windDownMinutes, 30);
      expect(saved.ramp, hasLength(1));
      expect(saved.ramp.single.minutesBeforeLightsOut, 0);
      expect(saved.ramp.single.response.hasBlock(), isTrue);
      expect(saved.hasRelease(), isFalse);
      expect(saved.passes.passesPerNight, 1);
      expect(saved.passes.minutesPerPass, 10);
      expect(saved.passes.unlock.paths.single.buddy.partnershipIds, isEmpty);
      expect(saved.passes.unlock.offlineAfterMinutes, 15);
      expect(saved.passes.unlock.offline.paths[0].wait.minutes, 60);
      expect(
        saved.passes.unlock.offline.paths[1].typedText.custom,
        'I still want this open.',
      );

      final off = nightFromDraft(const NightDraft(windDown: 0));
      expect(off.ramp, hasLength(1));
      expect(off.ramp.single.minutesBeforeLightsOut, 0);
      expect(off.ramp.single.response.hasBlock(), isTrue);
      expect(off.hasRelease(), isFalse);
      expect(off.passes.minutesPerPass, 10);
      expect(off.passes.passesPerNight, 0);
      expect(off.passes.budgetMinutes, 0);
      expect(off.passes.deadMinutes, 0);

      final cleared = nightFromDraft(
        const NightDraft(),
        base: NightPlan(
          release: Gate(
            signal: SignalGate(
              extensionId: 'lockin.builtin.prayer',
              signalId: 'morning_done',
            ),
          ),
        ),
      );
      expect(cleared.hasRelease(), isFalse);

      final custom = BarrierStack(
        paths: [
          UnlockPath(
            id: 'buddy',
            buddy: BuddyPath(partnershipIds: ['sam'], minApprovals: 1),
          ),
        ],
      );
      final kept = nightFromDraft(
        const NightDraft(passes: 1, passMinutes: 10),
        base: NightPlan(
          id: 'night',
          passes: PassBudget(unlock: custom),
        ),
      );
      expect(kept.passes.unlock.paths.single.buddy.partnershipIds, ['sam']);
      expect(kept.ramp, hasLength(1));
    },
  );

  test(
    'odd times and the caps round trip, and a zero pass length stays 10',
    () {
      const odd = NightDraft(
        lightsOut: 22 * 60 + 17,
        wake: 6 * 60 + 41,
        windDown: 12,
        passes: 3,
        passMinutes: 7,
        budgetMinutes: 25,
        deadMinutes: 20,
      );
      final saved = nightFromDraft(odd);
      expect(saved.lightsOutMinute, 22 * 60 + 17);
      expect(saved.wakeMinute, 6 * 60 + 41);
      expect(saved.windDownMinutes, 12);
      expect(saved.passes.passesPerNight, 3);
      expect(saved.passes.minutesPerPass, 7);
      expect(saved.passes.budgetMinutes, 25);
      expect(saved.passes.deadMinutes, 20);
      expect(nightRefusal(odd), isNull);

      final drafted = nightDraftFrom(
        NightPlan(
          passes: PassBudget(
            passesPerNight: 2,
            minutesPerPass: 0,
            budgetMinutes: 40,
            deadMinutes: 15,
          ),
        ),
        PolicyBundle(),
      );
      expect(drafted.passMinutes, 10);
      expect(drafted.passes, 2);
      expect(drafted.budgetMinutes, 40);
      expect(drafted.deadMinutes, 15);
    },
  );

  test(
    'nightRefusal rejects a bad number and a wind down that reaches wake',
    () {
      expect(
        nightRefusal(const NightDraft(windDown: 181)),
        'Night was not saved. Wind down is 0 to 180 minutes.',
      );
      expect(
        nightRefusal(
          const NightDraft(lightsOut: 8 * 60, wake: 7 * 60, windDown: 60),
        ),
        'Night was not saved. Wind down reaches the previous wake.',
      );
      expect(
        nightRefusal(
          const NightDraft(lightsOut: 8 * 60, wake: 7 * 60, windDown: 59),
        ),
        isNull,
      );
      expect(
        nightRefusal(
          const NightDraft(lightsOut: 60, wake: 23 * 60, windDown: 120),
        ),
        'Night was not saved. Wind down reaches the previous wake.',
      );
      expect(
        nightRefusal(
          const NightDraft(lightsOut: 60, wake: 23 * 60, windDown: 119),
        ),
        isNull,
      );
      expect(nightRefusal(const NightDraft(passes: 9)), isNull);
      expect(
        nightRefusal(const NightDraft(passes: 16)),
        'Night was not saved. Passes are 0 to 15.',
      );
      expect(
        nightRefusal(const NightDraft(passMinutes: 4)),
        'Night was not saved. Pass length is 5 to 30 minutes.',
      );
      expect(
        nightRefusal(const NightDraft(passMinutes: 31)),
        'Night was not saved. Pass length is 5 to 30 minutes.',
      );
      expect(nightRefusal(const NightDraft(passMinutes: 5)), isNull);
      expect(
        nightRefusal(const NightDraft(budgetMinutes: 4)),
        'Night was not saved. The pass budget is off, or 5 to 180 minutes.',
      );
      expect(
        nightRefusal(const NightDraft(budgetMinutes: 181)),
        'Night was not saved. The pass budget is off, or 5 to 180 minutes.',
      );
      expect(
        nightRefusal(const NightDraft(budgetMinutes: 5, passMinutes: 10)),
        'Night was not saved. The pass budget is shorter than a pass.',
      );
      expect(
        nightRefusal(const NightDraft(budgetMinutes: 10, passMinutes: 10)),
        isNull,
      );
      expect(
        nightRefusal(const NightDraft(budgetMinutes: 0, passMinutes: 30)),
        isNull,
      );
      expect(
        nightRefusal(const NightDraft(deadMinutes: 61)),
        'Night was not saved. Dead time is 0 to 60 minutes.',
      );
      expect(nightRefusal(const NightDraft(deadMinutes: 0)), isNull);
      expect(
        nightRefusal(const NightDraft(lightsOut: 100, wake: 100)),
        'Night was not saved. Lights out and wake are the same time.',
      );
    },
  );
}
