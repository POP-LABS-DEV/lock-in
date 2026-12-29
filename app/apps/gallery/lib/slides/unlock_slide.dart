import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';

class UnlockSlide extends StatefulWidget {
  const UnlockSlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  State<UnlockSlide> createState() => _UnlockSlideState();
}

class _UnlockSlideState extends State<UnlockSlide> {
  String _window = '30';

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Ask for an unlock',
      onBack: widget.nav.onBack,
      body: SlideList(
        children: [
          const NoticeBanner(
            message: 'Night blocks Instagram and TikTok from 9:00 pm to 7:00 am. This rule cannot be edited here.',
          ),
          const SectionLabel(text: 'How long'),
          SegmentedChoice(
            selectedId: _window,
            onSelected: (id) => setState(() => _window = id),
            options: const [
              SegmentOption(id: '15', label: '15m', caption: '15 minutes'),
              SegmentOption(id: '30', label: '30m', caption: '30 minutes'),
              SegmentOption(
                id: 'dawn',
                label: 'Dawn',
                caption: 'Until morning',
              ),
            ],
          ),
          const SectionLabel(text: 'Reason'),
          const LockinTextField(hint: 'What do you need it for?'),
          const PersonRow(
            initial: 'A',
            name: 'Test Buddy',
            status: 'Gets the rule and your reason',
          ),
          const SizedBox(
            width: double.infinity,
            child: LockinButton(label: 'Send to Test Buddy', onPressed: _noop),
          ),
          Text(
            'Test Buddy does not see your screen.',
            textAlign: TextAlign.center,
            style: LockinType.body(palette),
          ),
        ],
      ),
    );
  }
}

void _noop() {}
