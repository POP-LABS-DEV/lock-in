import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_scaffold.dart';
import '../../type.dart';

/// The locked app. End tonight is offered here so Night cannot trap the device.
class AppLockScreen extends StatelessWidget {
  const AppLockScreen({
    super.key,
    required this.ask,
    this.nightLine,
    this.canEnd = false,
    this.confirming = false,
    this.busy = false,
    this.unlocking = false,
    this.error,
    this.onEnd,
    this.onCancel,
    this.onUnlock,
  });

  final String ask;
  final String? nightLine;
  final bool canEnd;
  final bool confirming;
  final bool busy;
  final bool unlocking;
  final String? error;
  final VoidCallback? onEnd;
  final VoidCallback? onCancel;
  final VoidCallback? onUnlock;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final line = nightLine;
    final fault = error;
    return LockinScaffold(
      title: 'Lock-In',
      body: Center(
        child: SingleChildScrollView(
          padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 24),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                const IconBadge(
                  icon: Icons.lock_outline_rounded,
                  tone: LockinTone.info,
                  tinted: true,
                  size: 48,
                ),
                const SizedBox(height: 16),
                Text('Lock-In Is Locked', style: LockinType.hero(palette)),
                const SizedBox(height: 8),
                Text(
                  ask,
                  textAlign: TextAlign.center,
                  style: LockinType.body(palette),
                ),
                if (line != null) ...[
                  const SizedBox(height: 20),
                  Text(
                    line,
                    textAlign: TextAlign.center,
                    style: LockinType.title(palette),
                  ),
                ],
                if (confirming) ...[
                  const SizedBox(height: 8),
                  Text(
                    'Night ends on this device until wake. Other rules stay on.',
                    textAlign: TextAlign.center,
                    style: LockinType.body(palette),
                  ),
                ],
                if (fault != null && fault.isNotEmpty) ...[
                  const SizedBox(height: 8),
                  Text(
                    fault,
                    textAlign: TextAlign.center,
                    style: LockinType.small(palette)
                        .copyWith(color: palette.danger),
                  ),
                ],
                if (canEnd) ...[
                  const SizedBox(height: 16),
                  SizedBox(
                    width: double.infinity,
                    child: LockinButton(
                      label: 'End tonight',
                      onPressed: busy ? null : onEnd,
                    ),
                  ),
                  if (confirming) ...[
                    const SizedBox(height: 4),
                    SizedBox(
                      width: double.infinity,
                      child: LockinButton(
                        label: 'Cancel',
                        kind: LockinButtonKind.quiet,
                        onPressed: busy ? null : onCancel,
                      ),
                    ),
                  ],
                ],
                const SizedBox(height: 12),
                SizedBox(
                  width: double.infinity,
                  child: LockinButton(
                    label: unlocking ? 'Unlocking' : 'Unlock Lock-In',
                    icon: Icons.fingerprint_rounded,
                    kind: canEnd
                        ? LockinButtonKind.secondary
                        : LockinButtonKind.primary,
                    onPressed: unlocking ? null : onUnlock,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
