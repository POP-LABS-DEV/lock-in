import 'package:flutter/material.dart';
import 'package:qr_flutter/qr_flutter.dart';

import 'colors.dart';
import 'icon_badge.dart';
import 'lockin_button.dart';
import 'lockin_list.dart';
import 'lockin_scaffold.dart';
import 'type.dart';

/// What the QR screen is showing. The camera widget is not built here.
enum QrKeyState {
  enroll,
  saved,
  denied,
  missing,
  wrong,
  otherUnlock,
  scan,
  unlocked,
}

class QrKeyCopy {
  const QrKeyCopy(this.headline, this.body);

  final String headline;
  final String body;
}

/// [protectionOn] changes the other-unlock line. A wrong code always stays on.
QrKeyCopy qrKeyCopy(QrKeyState state, {bool protectionOn = true}) {
  return switch (state) {
    QrKeyState.enroll => const QrKeyCopy(
      'Save this code',
      'This code turns protection off. It is shown once. Save it somewhere that is not this phone.',
    ),
    QrKeyState.saved => const QrKeyCopy(
      'Code saved',
      'This phone stores only a hash of the key. Protection is on.',
    ),
    QrKeyState.denied => const QrKeyCopy(
      'Camera is off',
      'Lock-In needs the camera to read the code. Protection stays on.',
    ),
    QrKeyState.missing => const QrKeyCopy(
      'No camera',
      'This phone has no camera. Protection stays as it is.',
    ),
    QrKeyState.wrong => const QrKeyCopy(
      'Wrong code',
      'That code is not the Lock-In code. Protection stays on.',
    ),
    QrKeyState.otherUnlock => QrKeyCopy(
      'Another way is already set',
      protectionOn
          ? 'This level already has another way to turn protection off. Protection stays on.'
          : 'This level already has another way to turn protection off. Protection stays off.',
    ),
    QrKeyState.scan => const QrKeyCopy(
      'Point the camera at the code',
      'Protection turns off when this code matches. It stays on until then.',
    ),
    QrKeyState.unlocked => const QrKeyCopy(
      'Protection is off',
      'The code matched. Rules still run.',
    ),
  };
}

/// Enrollment and the non-camera scan states.
///
/// [scanner] is the live camera. Goldens and tests leave it null, so this
/// widget never constructs a scanner.
class QrKeyScreen extends StatelessWidget {
  const QrKeyScreen({
    super.key,
    required this.state,
    this.payload = '',
    this.protectionOn = true,
    this.scanner,
    this.onBack,
    this.onConfirm,
    this.onSettings,
    this.onRetry,
  });

  final QrKeyState state;
  final String payload;
  final bool protectionOn;

  /// Shown only while [state] is [QrKeyState.scan]. Null keeps the copy only.
  final Widget? scanner;
  final VoidCallback? onBack;
  final VoidCallback? onConfirm;
  final VoidCallback? onSettings;
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final copy = qrKeyCopy(state, protectionOn: protectionOn);
    final confirm = onConfirm;
    final settings = onSettings;
    final retry = onRetry;
    final actions = <Widget>[
      if (confirm != null)
        LockinButton(label: 'I saved it', onPressed: confirm),
      if (settings != null)
        LockinButton(
          label: 'Open settings',
          kind: LockinButtonKind.secondary,
          onPressed: settings,
        ),
      if (retry != null)
        LockinButton(
          label: 'Check again',
          kind: LockinButtonKind.secondary,
          onPressed: retry,
        ),
    ];
    return LockinScaffold(
      title: 'QR code',
      onBack: onBack,
      footer: actions.isEmpty
          ? null
          : Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (var i = 0; i < actions.length; i++) ...[
                  if (i > 0) const SizedBox(height: 8),
                  actions[i],
                ],
              ],
            ),
      body: LockinList(
        children: [
          const IconBadge(
            icon: Icons.qr_code_rounded,
            tone: LockinTone.accent,
            tinted: true,
            size: 44,
          ),
          Text(copy.headline, style: LockinType.hero(palette)),
          Text(copy.body, style: LockinType.body(palette)),
          if (state == QrKeyState.enroll && payload.isNotEmpty)
            Semantics(
              label: 'QR code',
              child: Center(
                child: ColoredBox(
                  color: const Color(0xFFFFFFFF),
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: QrImageView(
                      data: payload,
                      size: 220,
                      backgroundColor: const Color(0xFFFFFFFF),
                      eyeStyle: const QrEyeStyle(
                        eyeShape: QrEyeShape.square,
                        color: Color(0xFF111214),
                      ),
                      dataModuleStyle: const QrDataModuleStyle(
                        dataModuleShape: QrDataModuleShape.square,
                        color: Color(0xFF111214),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          if (state == QrKeyState.scan && scanner != null)
            SizedBox(height: 280, child: scanner),
        ],
      ),
    );
  }
}
