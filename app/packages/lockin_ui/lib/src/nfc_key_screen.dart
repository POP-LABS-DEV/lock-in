import 'package:flutter/material.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_button.dart';
import 'lockin_list.dart';
import 'lockin_scaffold.dart';
import 'type.dart';

/// What the NFC screen is showing. The hardware session is not this widget.
enum NfcKeyState {
  missing,
  off,
  wrong,
  unwritable,
  otherUnlock,
  holdWrite,
  holdRead,
  written,
  unlocked,
}

class NfcKeyCopy {
  const NfcKeyCopy(this.headline, this.body);

  final String headline;
  final String body;
}

/// [protectionOn] changes the other-unlock line. A wrong tag always stays on.
NfcKeyCopy nfcKeyCopy(NfcKeyState state, {bool protectionOn = true}) {
  return switch (state) {
    NfcKeyState.missing => const NfcKeyCopy(
      'No NFC reader',
      'This phone has no NFC reader. Protection stays as it is.',
    ),
    NfcKeyState.off => const NfcKeyCopy(
      'NFC is off',
      'NFC is off. Protection stays as it is.',
    ),
    NfcKeyState.wrong => const NfcKeyCopy(
      'Wrong tag',
      'That tag is not the Lock-In tag. Protection stays on.',
    ),
    NfcKeyState.unwritable => const NfcKeyCopy(
      'Tag cannot be written',
      'This tag cannot be written. Protection stays off.',
    ),
    NfcKeyState.otherUnlock => NfcKeyCopy(
      'Another way is already set',
      protectionOn
          ? 'This level already has another way to turn protection off. Protection stays on.'
          : 'This level already has another way to turn protection off. Protection stays off.',
    ),
    NfcKeyState.holdWrite => const NfcKeyCopy(
      'Hold a tag here',
      'Lock-In writes a key onto the tag, then protection turns on.',
    ),
    NfcKeyState.holdRead => const NfcKeyCopy(
      'Hold the Lock-In tag',
      'Protection turns off when this tag matches. It stays on until then.',
    ),
    NfcKeyState.written => const NfcKeyCopy(
      'Tag written',
      'This tag now turns protection off. Protection is on.',
    ),
    NfcKeyState.unlocked => const NfcKeyCopy(
      'Protection is off',
      'The tag matched. Rules still run.',
    ),
  };
}

/// NFC enroll and tap-to-unlock. The phone session lives outside this widget.
class NfcKeyScreen extends StatelessWidget {
  const NfcKeyScreen({
    super.key,
    required this.state,
    this.protectionOn = true,
    this.onBack,
    this.onRetry,
  });

  final NfcKeyState state;
  final bool protectionOn;
  final VoidCallback? onBack;
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final copy = nfcKeyCopy(state, protectionOn: protectionOn);
    final retry = onRetry;
    return LockinScaffold(
      title: 'NFC tag',
      onBack: onBack,
      footer: retry == null
          ? null
          : LockinButton(
              label: 'Check again',
              kind: LockinButtonKind.secondary,
              onPressed: retry,
            ),
      body: LockinList(
        children: [
          const IconBadge(
            icon: Icons.nfc_rounded,
            tone: LockinTone.accent,
            tinted: true,
            size: 44,
          ),
          Text(copy.headline, style: LockinType.hero(palette)),
          Text(copy.body, style: LockinType.body(palette)),
        ],
      ),
    );
  }
}
