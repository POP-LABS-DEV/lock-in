import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/settings/calendar_bridge.dart';
import 'package:lockin/settings/calendar_config.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

void main() {
  test(
    'settings round trip keeps places and turns zero durations into defaults',
    () {
      final previous = CalendarConfig(
        mergeGapMinutes: 0,
        scatteredLabel: '',
        buckets: [
          ActivityBucket(
            id: 'gym',
            label: 'Gym',
            packageIds: ['old.gym'],
            placeIds: ['place-gym'],
          ),
        ],
      );
      final saved = calendarConfigFromSettings(
        const CalendarSettings(
          actualsCalendarId: '9',
          planCalendarId: '3',
          dayStartMinute: 8 * 60,
          graceMinutes: 0,
          minBlockMinutes: 0,
          bucketApps: {
            'Gym': {'app.gym'},
          },
        ),
        previous,
      );
      expect(saved.actualsCalendarId, '9');
      expect(saved.planCalendarId, '3');
      expect(saved.graceMinutes, 30);
      expect(saved.minBlockMinutes, 15);
      expect(saved.mergeGapMinutes, 5);
      expect(saved.logScatteredPhone, isTrue);
      expect(saved.scatteredLabel, 'Scattered');
      expect(saved.buckets, hasLength(1));
      expect(saved.buckets.single.packageIds, ['app.gym']);
      expect(saved.buckets.single.placeIds, ['place-gym']);
      expect(saved.buckets.single.autoLog, isTrue);

      final shown = settingsFromCalendar(saved);
      expect(shown.actualsCalendarId, '9');
      expect(shown.appsIn('Gym'), {'app.gym'});
      expect(shown.graceMinutes, 30);
    },
  );

  test('a manual note drops the auto marker', () {
    expect(
      manualCalendarNote('YouTube 40m\n[lockin:auto]\nsource=phone\nlab'),
      'YouTube 40m\nlab',
    );
  });
}
