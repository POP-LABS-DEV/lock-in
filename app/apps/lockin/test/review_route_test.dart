import 'package:flutter_test/flutter_test.dart';
import 'package:lockin/review_route.dart';

void main() {
  test(
    'external routes allow notification targets and block privileged settings',
    () {
      expect(allowedExternalLockinRoute('/rules/review'), '/rules/review');
      expect(allowedExternalLockinRoute('/buddy/ask'), '/buddy/ask');
      expect(
        allowedExternalLockinRoute('lockin_calendar_gap=1'),
        calendarQuickLogRoute,
      );
      expect(allowedExternalLockinRoute('/settings/decommission'), isNull);
      expect(allowedExternalLockinRoute('/settings/turn-off?to=1'), isNull);
      expect(
        allowedExternalLockinRoute('/buddy/grant?kind=FREEZE_INSTALLS'),
        isNull,
      );
    },
  );
}
