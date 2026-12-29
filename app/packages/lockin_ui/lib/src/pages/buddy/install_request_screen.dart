import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_list.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_text_field.dart';
import '../../notice_banner.dart';
import '../../person_row.dart';
import '../../section_label.dart';
import '../../type.dart';

/// Clean, production screen for requesting buddy approval to install an app
/// while Hold New Installs is enabled.
class InstallRequestScreen extends StatelessWidget {
  const InstallRequestScreen({
    super.key,
    required this.appController,
    required this.reasonController,
    required this.partnerName,
    this.partnerAvatar,
    this.onBack,
    this.onSend,
    this.fault,
    this.busy = false,
  });

  final TextEditingController appController;
  final TextEditingController reasonController;
  final String partnerName;
  final Uint8List? partnerAvatar;
  final VoidCallback? onBack;
  final VoidCallback? onSend;
  final String? fault;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final name = partnerName.trim().isEmpty ? 'Buddy' : partnerName.trim();
    return LockinScaffold(
      title: 'Allow an Install',
      onBack: onBack,
      body: Padding(
        padding: EdgeInsets.only(
          bottom: MediaQuery.viewInsetsOf(context).bottom,
        ),
        child: LockinList(
          children: [
            NoticeBanner(
              message:
                  'New installs stay blocked until $name approves this package for a 15-minute window.',
            ),
            const SectionLabel(text: 'App or Package'),
            LockinTextField(
              hint: 'e.g. org.mozilla.firefox or app name',
              controller: appController,
            ),
            const SectionLabel(text: 'Reason'),
            LockinTextField(
              hint: 'Why do you need to install this app?',
              controller: reasonController,
              minLines: 3,
            ),
            const SectionLabel(text: 'Your Buddy'),
            PersonRow(
              initial: name[0].toUpperCase(),
              avatarBytes: partnerAvatar,
              name: name,
              status: 'Receives the app name and your reason',
            ),
            if (fault != null) ...[
              const SizedBox(height: 8),
              NoticeBanner(tone: NoticeTone.warning, message: fault!),
            ],
            const SizedBox(height: 8),
            SizedBox(
              width: double.infinity,
              child: LockinButton(
                label: busy ? 'Sending…' : 'Send Request to $name',
                onPressed: busy ? null : onSend,
              ),
            ),
            const SizedBox(height: 8),
            Text(
              '$name does not see your screen.',
              textAlign: TextAlign.center,
              style: LockinType.small(palette),
            ),
          ],
        ),
      ),
    );
  }
}
