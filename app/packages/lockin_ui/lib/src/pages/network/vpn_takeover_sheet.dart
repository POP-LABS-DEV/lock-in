import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../icon_badge.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../type.dart';

/// Shown before Turn on. Android holds one VPN at a time, so this one
/// replaces whatever VPN app is connected now.
class VpnTakeoverSheet extends StatelessWidget {
  const VpnTakeoverSheet({
    super.key,
    this.upstreamName = '',
    this.onConfirm,
    this.onCancel,
  });

  final String upstreamName;
  final VoidCallback? onConfirm;
  final VoidCallback? onCancel;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final through = upstreamName.isEmpty
        ? 'Local networking and DNS start. No WireGuard server is selected.'
        : 'Traffic goes through $upstreamName.';
    return DecoratedBox(
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: const BorderRadius.vertical(top: Radius.circular(24)),
        border: Border(top: BorderSide(color: palette.line)),
      ),
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(20, 10, 20, 16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Center(
                child: Container(
                  width: 36,
                  height: 4,
                  decoration: BoxDecoration(
                    color: palette.line,
                    borderRadius: BorderRadius.circular(2),
                  ),
                ),
              ),
              const SizedBox(height: 20),
              Row(
                children: [
                  const IconBadge(
                    icon: Icons.vpn_lock_outlined,
                    tone: LockinTone.info,
                    tinted: true,
                  ),
                  const SizedBox(width: LockinSpace.md),
                  Expanded(
                    child: Text(
                      'Start networking?',
                      style: LockinType.title(palette).copyWith(fontSize: 18),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 14),
              Text(
                'Android runs one VPN at a time. $through',
                style: LockinType.body(palette),
              ),
              const SizedBox(height: 16),
              const LockinGroup(
                children: [
                  GroupRow(
                    icon: Icons.link_off_rounded,
                    tone: LockinTone.danger,
                    title: 'The VPN on now disconnects',
                    subtitle: 'WireGuard, Surfshark, or any other VPN app',
                  ),
                  GroupRow(
                    icon: Icons.file_download_outlined,
                    title: 'Keep using that server',
                    subtitle:
                        'Import its WireGuard config under Upstreams. '
                        'Lock-In then carries it.',
                  ),
                ],
              ),
              const SizedBox(height: 20),
              LockinButton(
                label: 'Start networking',
                icon: Icons.power_settings_new_rounded,
                onPressed: onConfirm,
              ),
              const SizedBox(height: 4),
              LockinButton(
                label: 'Not now',
                kind: LockinButtonKind.quiet,
                onPressed: onCancel,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
