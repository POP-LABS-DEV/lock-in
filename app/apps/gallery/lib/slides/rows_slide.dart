import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../gallery_chrome.dart';

class RowsSlide extends StatefulWidget {
  const RowsSlide({super.key, required this.nav});

  final GalleryNav nav;

  @override
  State<RowsSlide> createState() => _RowsSlideState();
}

class _RowsSlideState extends State<RowsSlide> {
  String _response = 'block';
  bool _shareRules = true;

  @override
  Widget build(BuildContext context) {
    return LockinScaffold(
      title: 'Rows',
      onBack: widget.nav.onBack,
      body: SlideList(
        children: [
          const StatusBanner(
            title: 'Protection on',
            badge: 'Active',
            stats: [
              StatusStat(label: 'Device status', value: 'Device owner on'),
              StatusStat(
                label: 'Active shields',
                value: '4 rules active',
                highlight: true,
              ),
            ],
            footerIcon: Icons.nightlight_outlined,
            footer: 'Night starts at 9:00 pm',
            footerTrailing: 'Scheduled',
          ),
          const SectionLabel(text: 'Settings'),
          const SettingsRow(
            icon: Icons.shield_outlined,
            title: 'Protection',
            subtitle: 'Settings blocked, installs frozen',
            chevron: true,
            onTap: _noop,
          ),
          SettingsRow(
            icon: Icons.visibility_outlined,
            title: 'Which rules are on',
            subtitle: 'Test Buddy hears when a rule is active',
            switchValue: _shareRules,
            onSwitch: (value) => setState(() => _shareRules = value),
          ),
          const SettingsRow(
            icon: Icons.key_off_outlined,
            title: 'Sites you opened',
            subtitle: 'Sites and searches stay on this phone',
            badge: 'Private',
            switchValue: false,
          ),
          const SectionLabel(text: 'Apps'),
          const AppRow(
            icon: Icons.phone_outlined,
            title: 'Phone',
            subtitle: 'Always allowed',
            trailing: 'Default',
          ),
          const AppRow(
            icon: Icons.map_outlined,
            title: 'Maps',
            subtitle: 'Allowed at night',
            trailing: 'Navigation',
          ),
          const SizedBox(
            width: double.infinity,
            child: LockinButton(
              label: 'Add app',
              icon: Icons.add,
              kind: LockinButtonKind.secondary,
              onPressed: _noop,
            ),
          ),
          const SectionLabel(text: 'What happens'),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                child: ChoiceTile(
                  icon: Icons.back_hand_outlined,
                  title: 'Block at launch',
                  subtitle: 'The app closes and the block screen shows.',
                  selected: _response == 'block',
                  onTap: () => setState(() => _response = 'block'),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: ChoiceTile(
                  icon: Icons.visibility_off_outlined,
                  title: 'Hide a part',
                  subtitle: 'Shorts and reels stay hidden.',
                  selected: _response == 'hide',
                  onTap: () => setState(() => _response = 'hide'),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

void _noop() {}
