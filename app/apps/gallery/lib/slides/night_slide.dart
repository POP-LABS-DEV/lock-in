import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';
import 'mock_app_icons.dart';

final _steamIcon = mockAppIconPng(bgR: 27, bgG: 40, bgB: 56, shape: 'play');
final _discordIcon = mockAppIconPng(bgR: 88, bgG: 101, bgB: 242, shape: 'chat');

class NightSlide extends StatelessWidget {
  const NightSlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  Widget build(BuildContext context) {
    return NightEditorScreen(
      onBack: nav.onBack,
      onSave: (_) {},
      statusBanner: const NightStatusCard(
        status: 'Night Contract is on until 7:00 am',
        onEnd: _noop,
      ),
      thisDevice: NightDevicePanel(
        hasSchedule: true,
        enabled: true,
        useLocalHours: true,
        lightsOut: 22 * 60,
        wake: 7 * 60,
        allowOnly: false,
        apps: const ['Steam', 'Discord'],
        appItems: [
          NightTargetChip(id: 'steam', label: 'Steam', image: _steamIcon),
          NightTargetChip(
            id: 'com.discord',
            label: 'Discord',
            image: _discordIcon,
          ),
        ],
        sites: const ['youtube.com'],
        websiteFilteringAvailable: false,
        onEnabled: (_) {},
        onLocalHours: (_) {},
        onPickTime: (_) {},
        onAllowOnly: (_) {},
        onChoose: _noop,
        onRemove: (_, _) {},
      ),
    );
  }
}

void _noop() {}
