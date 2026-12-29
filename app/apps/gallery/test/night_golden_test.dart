import 'package:lockin_ui/lockin_ui.dart';

import 'golden_slide.dart';

void main() {
  slideGolden(
    'night_saved_phone',
    NightEditorScreen(
      onBack: () {},
      notice: 'Night Contract saved.',
      onDismissNotice: () {},
      thisDevice: NightDevicePanel(
        hasSchedule: true,
        enabled: true,
        useLocalHours: false,
        lightsOut: 21 * 60,
        wake: 7 * 60,
        allowOnly: false,
        apps: const ['Discord'],
        sites: const ['youtube.com'],
        websiteFilteringAvailable: true,
        onEnabled: (_) {},
        onLocalHours: (_) {},
        onPickTime: (_) {},
        onAllowOnly: (_) {},
        onChoose: () {},
        onRemove: (_, _) {},
      ),
    ),
    width: 390,
    height: 844,
  );
  slideGolden(
    'night_saved_desktop',
    NightEditorScreen(
      onBack: () {},
      notice: 'Night Contract saved.',
      onDismissNotice: () {},
      thisDevice: NightDevicePanel(
        hasSchedule: true,
        enabled: true,
        useLocalHours: false,
        lightsOut: 21 * 60,
        wake: 7 * 60,
        allowOnly: false,
        apps: const ['Discord'],
        sites: const ['youtube.com'],
        websiteFilteringAvailable: true,
        onEnabled: (_) {},
        onLocalHours: (_) {},
        onPickTime: (_) {},
        onAllowOnly: (_) {},
        onChoose: () {},
        onRemove: (_, _) {},
      ),
    ),
    width: 1280,
    height: 844,
  );
}
