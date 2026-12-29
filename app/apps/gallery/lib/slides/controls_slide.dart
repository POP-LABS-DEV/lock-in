import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';

class ControlsSlide extends StatefulWidget {
  const ControlsSlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  State<ControlsSlide> createState() => _ControlsSlideState();
}

class _ControlsSlideState extends State<ControlsSlide> {
  bool _on = true;
  String _filter = 'All';
  String _window = '30';
  final Set<int> _days = {0, 1, 2, 3, 4};

  @override
  Widget build(BuildContext context) {
    return LockinScaffold(
      title: 'Controls',
      onBack: widget.nav.onBack,
      body: SlideList(
        children: [
          const SectionLabel(text: 'Buttons'),
          const SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Create rule',
              icon: Icons.add,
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
          const Center(
            child: LockinButton(
              label: 'Advanced settings',
              kind: LockinButtonKind.quiet,
              onPressed: _noop,
            ),
          ),
          const SectionLabel(text: 'Switch'),
          SettingsRow(
            icon: Icons.shield_outlined,
            title: 'Rule is on',
            subtitle: 'Same switch on every screen',
            switchValue: _on,
            onSwitch: (value) => setState(() => _on = value),
          ),
          const SectionLabel(text: 'Chips'),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final label in ['All', 'Work', 'Night'])
                LockinChip(
                  label: label,
                  selected: _filter == label,
                  onTap: () => setState(() => _filter = label),
                ),
              LockinChip(
                label: 'Instagram',
                icon: Icons.photo_camera_outlined,
                onRemove: () {},
              ),
            ],
          ),
          const SectionLabel(text: 'Fields'),
          const LockinSearchField(hint: 'Search settings'),
          const LockinTextField(hint: 'What do you need it for?'),
          const SectionLabel(text: 'Choices'),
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
          WeekdayStrip(
            selected: _days,
            onToggle: (day) => setState(() {
              if (_days.contains(day)) {
                _days.remove(day);
              } else {
                _days.add(day);
              }
            }),
          ),
        ],
      ),
    );
  }
}

void _noop() {}
