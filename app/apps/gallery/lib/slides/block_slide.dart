import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';

class BlockSlide extends StatelessWidget {
  const BlockSlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Blocked',
      pill: 'Night',
      onBack: nav.onBack,
      body: SlideList(
        children: [
          const BlockCard(
            title: 'Instagram is blocked.',
            explanation: 'Night blocks Instagram and TikTok from 9:00 pm to 7:00 am. It ends at 7:00 am.',
            until: '7:00 am',
          ),
          const SectionLabel(text: 'Scope'),
          const AppRow(
            icon: Icons.photo_camera_outlined,
            title: 'Instagram',
            trailing: 'Entire app',
          ),
          const AppRow(
            icon: Icons.music_note_outlined,
            title: 'TikTok',
            trailing: 'Entire app',
          ),
          const AppRow(
            icon: Icons.play_circle_outline,
            title: 'YouTube Shorts',
            trailing: 'Partial',
          ),
          const MetaLine(
            icon: Icons.schedule,
            text: 'Access returns at 7:00 am',
          ),
          const SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Ask Test Buddy',
              icon: Icons.chat_bubble_outline,
              onPressed: _noop,
            ),
          ),
          const SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Close',
              kind: LockinButtonKind.secondary,
              onPressed: _noop,
            ),
          ),
          Text(
            'Test Buddy sees the request, not your screen.',
            textAlign: TextAlign.center,
            style: LockinType.body(palette),
          ),
        ],
      ),
    );
  }
}

void _noop() {}
