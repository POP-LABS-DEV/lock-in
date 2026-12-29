import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_tabs.dart';
import '../../notice_banner.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'legal_content.dart';

enum LegalTab { privacy, terms, licenses }

/// Release-ready Privacy Policy, Terms of Use, and Open-Source Licenses view.
class LegalScreen extends StatefulWidget {
  const LegalScreen({
    super.key,
    this.initialTab = LegalTab.privacy,
    this.appVersion = '2.0.0',
    this.onOpenSecurity,
    this.onShowThirdPartyLicenses,
    this.onBack,
  });

  final LegalTab initialTab;
  final String appVersion;
  final VoidCallback? onOpenSecurity;
  final VoidCallback? onShowThirdPartyLicenses;
  final VoidCallback? onBack;

  @override
  State<LegalScreen> createState() => _LegalScreenState();
}

class _LegalScreenState extends State<LegalScreen> {
  late LegalTab _tab = widget.initialTab;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: 'Privacy & Legal',
      onBack: widget.onBack,
      body: LockinList(
        children: [
          LockinTabs(
            labels: const ['Privacy Policy', 'Terms', 'Licenses'],
            selected: _tab.index,
            onSelected: (index) =>
                setState(() => _tab = LegalTab.values[index]),
          ),
          if (_tab == LegalTab.privacy) ...[
            const NoticeBanner(
              message:
                  'At a glance: no ads, no analytics trackers, and no email '
                  'or phone number required. Enforcement runs on your device, '
                  'and relay sync is end-to-end encrypted.',
            ),
            if (widget.onOpenSecurity != null)
              LockinGroup(
                children: [
                  GroupRow(
                    icon: Icons.verified_user_outlined,
                    tone: LockinTone.ok,
                    title: 'How the Relay & Encryption Work',
                    subtitle: 'Plain-English guide and how to verify it',
                    chevron: true,
                    onTap: widget.onOpenSecurity,
                  ),
                ],
              ),
            const SectionLabel(
              text: 'Privacy Policy',
              trailing: 'Effective $legalEffectiveDate',
            ),
            for (final section in privacyPolicySections)
              _LegalSectionCard(section: section),
          ] else if (_tab == LegalTab.terms) ...[
            const NoticeBanner(
              tone: NoticeTone.warning,
              message:
                  'Lock-In is a voluntary self-commitment tool. Wait delays, '
                  'challenges, Device Owner, and root shields are designed to '
                  'be hard to bypass once turned on.',
            ),
            const SectionLabel(
              text: 'Terms of Use',
              trailing: 'Effective $legalEffectiveDate',
            ),
            for (final section in termsOfUseSections)
              _LegalSectionCard(section: section),
          ] else ...[
            LockinCard(
              glow: palette.accent,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Wrap(
                    spacing: LockinSpace.sm,
                    runSpacing: LockinSpace.xs,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      const LockinPill(
                        label: 'GNU AGPL v3.0',
                        tone: LockinTone.accent,
                      ),
                      Text(
                        'Version ${widget.appVersion}',
                        style: LockinType.small(palette),
                      ),
                    ],
                  ),
                  const SizedBox(height: LockinSpace.md),
                  Text(
                    'Free and Open-Source Software',
                    style: LockinType.title(palette),
                  ),
                  const SizedBox(height: LockinSpace.xs),
                  Text(
                    'Lock-In (client apps, policy core, cryptography crates, '
                    'browser extensions, and blind relay) is licensed under '
                    'the GNU Affero General Public License v3.0. You are free '
                    'to inspect, audit, modify, and self-host the code under '
                    'the terms of AGPL-3.0.',
                    style: LockinType.body(palette),
                  ),
                ],
              ),
            ),
            const SectionLabel(text: 'Core Components'),
            LockinGroup(
              children: [
                for (final entry in coreLicenseEntries)
                  GroupRow(
                    icon: Icons.description_outlined,
                    tone: LockinTone.neutral,
                    title: entry.name,
                    subtitle: entry.detail,
                    extras: [
                      LockinPill(
                        label: entry.license,
                        tone: LockinTone.neutral,
                      ),
                    ],
                  ),
              ],
            ),
            if (widget.onShowThirdPartyLicenses != null) ...[
              const SectionLabel(text: 'Third-Party Notices'),
              LockinGroup(
                children: [
                  GroupRow(
                    icon: Icons.library_books_outlined,
                    tone: LockinTone.info,
                    title: 'Open-Source Package Licenses',
                    subtitle:
                        'Browse full notices for bundled Flutter packages',
                    chevron: true,
                    onTap: widget.onShowThirdPartyLicenses,
                  ),
                ],
              ),
            ],
          ],
        ],
      ),
    );
  }
}

class _LegalSectionCard extends StatelessWidget {
  const _LegalSectionCard({required this.section});

  final LegalSection section;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(section.title, style: LockinType.title(palette)),
          for (final paragraph in section.paragraphs) ...[
            const SizedBox(height: LockinSpace.sm),
            Text(paragraph, style: LockinType.body(palette)),
          ],
          if (section.bullets.isNotEmpty) ...[
            const SizedBox(height: LockinSpace.sm),
            for (var i = 0; i < section.bullets.length; i++) ...[
              if (i > 0) const SizedBox(height: 6),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Padding(
                    padding: const EdgeInsets.only(top: 7),
                    child: Container(
                      width: 5,
                      height: 5,
                      decoration: BoxDecoration(
                        color: palette.accent,
                        shape: BoxShape.circle,
                      ),
                    ),
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      section.bullets[i],
                      style: LockinType.body(palette),
                    ),
                  ),
                ],
              ),
            ],
          ],
        ],
      ),
    );
  }
}
