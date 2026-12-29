import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/rules/present.dart';
import 'package:lockin/rules/save_profile.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test('date labels, equality, and sorted de-duplicated ranges round-trip', () {
    final christmas = ProfileDateOff(start: DateTime(2026, 12, 25, 15));
    final span = ProfileDateOff(
      start: DateTime(2026, 12, 26),
      end: DateTime(2026, 12, 24, 9),
    );
    expect(christmas.label, 'Dec 25, 2026');
    expect(normalizeProfileDateOff(span).label, 'Dec 24 – Dec 26, 2026');
    expect(
      christmas,
      ProfileDateOff(
        start: DateTime(2026, 12, 25),
        end: DateTime(2026, 12, 25),
      ),
    );

    final saved = profileFromDraft(
      ProfileDraft(
        id: 'holiday',
        name: 'Holiday',
        disabledDates: [
          ProfileDateOff(start: DateTime(2026, 12, 26)),
          christmas,
          christmas,
          ProfileDateOff(
            start: DateTime(2026, 12, 24),
            end: DateTime(2026, 12, 26),
          ),
        ],
      ),
    );
    expect(
      saved.disabledDates.map(
        (range) => '${range.startYyyymmdd}-${range.endYyyymmdd}',
      ),
      ['20261224-20261226', '20261225-20261225', '20261226-20261226'],
    );

    final draft = profileDraftFrom(saved, PolicyBundle());
    expect(draft.disabledDates.map((date) => date.label), [
      'Dec 24 – Dec 26, 2026',
      'Dec 25, 2026',
      'Dec 26, 2026',
    ]);

    final cleared = profileFromDraft(
      const ProfileDraft(id: 'holiday', name: 'Holiday'),
      base: saved,
    );
    expect(cleared.disabledDates, isEmpty);
  });

  testWidgets('days off show in the editor and can be removed', (tester) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    ProfileDraft? saved;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ProfileEditorScreen(
          draft: ProfileDraft(
            name: 'Holiday',
            disabledDates: [
              ProfileDateOff(start: DateTime(2026, 12, 25)),
              ProfileDateOff(
                start: DateTime(2026, 12, 24),
                end: DateTime(2026, 12, 26),
              ),
            ],
          ),
          onSave: (draft) => saved = draft,
        ),
      ),
    );
    await tester.pump();

    expect(find.text('Days off'), findsOneWidget);
    expect(find.text('2 days off'), findsOneWidget);
    expect(find.textContaining('2 days off are set.'), findsOneWidget);
    expect(find.text('Dec 25, 2026'), findsOneWidget);
    expect(find.text('Dec 24 – Dec 26, 2026'), findsOneWidget);
    expect(find.text('Add day off'), findsOneWidget);
    expect(find.text('Add date range'), findsOneWidget);

    await tester.tap(find.byTooltip('Remove Dec 25, 2026'));
    await tester.pump();
    expect(find.text('Dec 25, 2026'), findsNothing);
    expect(find.text('1 day off'), findsOneWidget);

    await tester.tap(find.text('Save profile'));
    await tester.pump();
    expect(saved?.disabledDates.map((date) => date.label), [
      'Dec 24 – Dec 26, 2026',
    ]);
  });

  test(
    'all-day profiles follow dayStartsMinute and migrate legacy 0..1439',
    () {
      final monToSat = [
        DayOfWeek.DAY_OF_WEEK_MONDAY,
        DayOfWeek.DAY_OF_WEEK_TUESDAY,
        DayOfWeek.DAY_OF_WEEK_WEDNESDAY,
        DayOfWeek.DAY_OF_WEEK_THURSDAY,
        DayOfWeek.DAY_OF_WEEK_FRIDAY,
        DayOfWeek.DAY_OF_WEEK_SATURDAY,
      ];
      final legacy = Profile(
        id: 'exams',
        title: 'Exams',
        enabled: true,
        active: [WeeklyWindow(days: monToSat, startMinute: 0, endMinute: 1439)],
      );
      final bundle = PolicyBundle(
        profiles: [legacy],
        settings: LockinSettings(dayStartsMinute: 240),
      );

      final draft = profileDraftFrom(legacy, bundle);
      expect(draft.scheduled, isTrue);
      expect(draft.allDay, isTrue);
      expect(draft.dayStartsMinute, 240);
      expect(profileRefusal(draft), isNull);

      final saved = profileFromDraft(draft, base: legacy);
      expect(saved.active.single.allDay, isTrue);
      expect(saved.active.single.startMinute, 0);
      expect(saved.active.single.endMinute, 1440);

      // Mon 2026-12-14 00:05 is still Sunday's usage day before 4:00 am -> Scheduled (not On now).
      final beforeRollover = profileView(
        legacy,
        bundle,
        now: DateTime(2026, 12, 14, 0, 5),
      );
      expect(beforeRollover.status, 'Scheduled');
      expect(beforeRollover.schedule, contains('all day'));

      // Mon 2026-12-14 04:00 begins Monday's usage day -> On now.
      final afterRollover = profileView(
        legacy,
        bundle,
        now: DateTime(2026, 12, 14, 4, 0),
      );
      expect(afterRollover.status, 'On now');

      // Sun 2026-12-13 01:30 is still Saturday's usage day -> On now.
      final satLateNight = profileView(
        legacy,
        bundle,
        now: DateTime(2026, 12, 13, 1, 30),
      );
      expect(satLateNight.status, 'On now');
    },
  );

  testWidgets('all-day toggle hides clock pickers and shows day start hint', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 1400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    ProfileDraft? saved;
    await tester.pumpWidget(
      MaterialApp(
        theme: LockinTheme.dark(),
        home: ProfileEditorScreen(
          draft: const ProfileDraft(
            name: 'Exams',
            scheduled: true,
            allDay: true,
            dayStartsMinute: 240,
            days: {0, 1, 2, 3, 4, 5},
          ),
          onSave: (draft) => saved = draft,
        ),
      ),
    );
    await tester.pump();

    expect(find.text('All day'), findsWidgets);
    expect(find.text('Follows your 4:00 am day start'), findsOneWidget);
    expect(find.text('Starts'), findsNothing);

    await tester.tap(find.text('Save profile'));
    await tester.pump();
    expect(saved?.allDay, isTrue);
    expect(saved?.scheduled, isTrue);
  });
}
