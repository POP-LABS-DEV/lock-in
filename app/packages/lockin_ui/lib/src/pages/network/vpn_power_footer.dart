import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../type.dart';
import 'network_views.dart';

/// The one solid action on the network screens.
class VpnPowerFooter extends StatelessWidget {
  const VpnPowerFooter({
    super.key,
    required this.power,
    this.onTurnOn,
    this.onTurnOff,
  });

  final VpnPower power;
  final VoidCallback? onTurnOn;
  final VoidCallback? onTurnOff;

  @override
  Widget build(BuildContext context) {
    final action =
        power.action ??
        (power.running ? FooterAction.stop : FooterAction.start);
    if (action == FooterAction.none) return const SizedBox.shrink();
    final label = power.label.isNotEmpty ? power.label : _label(action);
    if (action == FooterAction.start) {
      return _start(context, label);
    }
    return SizedBox(
      width: double.infinity,
      child: LockinButton(
        label: label,
        icon: Icons.power_settings_new_rounded,
        kind: LockinButtonKind.secondary,
        onPressed: onTurnOff,
      ),
    );
  }

  Widget _start(BuildContext context, String label) {
    final palette = LockinPalette.of(context);
    final blocked = power.blocked;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LockinButton(
          label: label,
          icon: Icons.power_settings_new_rounded,
          onPressed: blocked.isEmpty ? onTurnOn : null,
        ),
        if (blocked.isNotEmpty) ...[
          const SizedBox(height: 10),
          Text(
            blocked,
            textAlign: TextAlign.center,
            style: LockinType.body(palette).copyWith(fontSize: 13),
          ),
        ],
      ],
    );
  }

  String _label(FooterAction action) {
    return switch (action) {
      FooterAction.cancel => 'Cancel',
      FooterAction.stop => 'Stop',
      FooterAction.start => 'Start networking',
      FooterAction.none => '',
    };
  }
}
