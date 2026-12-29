import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';

class SetupSlide extends StatelessWidget {
  const SetupSlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  Widget build(BuildContext context) {
    return LockinScaffold(
      title: 'Setup',
      onBack: nav.onBack,
      body: SlideList(
        children: [
          const NoticeBanner(
            message: 'You can write rules first. They will not hold until these are on.',
          ),
          const StageCard(
            index: 1,
            state: StageState.current,
            title: 'Let Lock-In own this phone',
            body: 'Device owner lets Lock-In guard uninstall and system settings.',
            actionLabel: 'Set up device owner',
            onAction: _noop,
          ),
          const StageCard(
            index: 2,
            state: StageState.waiting,
            title: 'Allow usage access',
            body: 'Without usage access, app timers and daily limits cannot measure time.',
          ),
          const StageCard(
            index: 3,
            state: StageState.waiting,
            title: 'Allow the block screen to draw on top',
            body:
                'Without that, the block screen cannot cover a restricted app.',
          ),
          const NoticeBanner(
            message: 'These permissions stay on the phone. Nothing here is sent off the device.',
          ),
        ],
      ),
    );
  }
}

void _noop() {}
