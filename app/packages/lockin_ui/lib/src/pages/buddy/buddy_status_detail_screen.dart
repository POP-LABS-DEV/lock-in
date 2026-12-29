import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../components/empty_state.dart';
import '../../icon_badge.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../section_label.dart';
import '../../type.dart';
import 'buddy_view_models.dart';

/// Per-device protection and network status shared by a linked buddy.
class BuddyStatusDetailScreen extends StatelessWidget {
  const BuddyStatusDetailScreen({
    super.key,
    required this.partnerName,
    required this.devices,
    this.onBack,
  });

  final String partnerName;
  final List<BuddyDeviceStatusView> devices;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinScaffold(
      title: '$partnerName · Status',
      onBack: onBack,
      body: devices.isEmpty
          ? Padding(
              padding: const EdgeInsets.all(20),
              child: LockinEmptyState(
                icon: Icons.monitor_heart_outlined,
                title: 'No Status Reports Yet',
                body:
                    '$partnerName has status sharing enabled. Device health will appear after their next sync.',
              ),
            )
          : LockinList(
              children: [
                for (final device in devices) ...[
                  SectionLabel(
                    text: device.deviceName,
                    trailing: device.updatedLabel.isEmpty
                        ? null
                        : device.updatedLabel,
                  ),
                  LockinCard(
                    padding: const EdgeInsets.all(14),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Row(
                          children: [
                            IconBadge(
                              icon: device.healthy
                                  ? Icons.verified_user_outlined
                                  : Icons.warning_amber_rounded,
                              tone: device.healthy
                                  ? LockinTone.ok
                                  : LockinTone.danger,
                              size: 36,
                            ),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    device.levelTitle,
                                    style: LockinType.title(palette),
                                  ),
                                  const SizedBox(height: 2),
                                  Text(
                                    device.healthy
                                        ? 'All protections active'
                                        : '${device.degraded.length} degraded check(s)',
                                    style: LockinType.small(palette),
                                  ),
                                ],
                              ),
                            ),
                            LockinPill(
                              label: device.healthy ? 'Healthy' : 'Degraded',
                              tone: device.healthy
                                  ? LockinTone.ok
                                  : LockinTone.danger,
                              dot: true,
                            ),
                          ],
                        ),
                        const SizedBox(height: 12),
                        LockinGroup(
                          children: [
                            GroupRow(
                              icon: Icons.vpn_lock_outlined,
                              tone: device.networkHealthy
                                  ? LockinTone.ok
                                  : LockinTone.danger,
                              title: 'Network & VPN',
                              value: device.networkLabel,
                            ),
                            GroupRow(
                              icon: Icons.admin_panel_settings_outlined,
                              tone: device.deviceOwner
                                  ? LockinTone.ok
                                  : LockinTone.neutral,
                              title: 'Device Protection',
                              value: device.deviceOwner ? 'Active' : 'Standard',
                            ),
                            GroupRow(
                              icon: Icons.accessibility_new_rounded,
                              tone: device.accessibilityEnabled
                                  ? LockinTone.ok
                                  : LockinTone.danger,
                              title: 'Enforcement Sensor',
                              value: device.accessibilityEnabled
                                  ? 'Running'
                                  : 'Off',
                            ),
                          ],
                        ),
                        if (device.degraded.isNotEmpty) ...[
                          const SizedBox(height: 10),
                          Wrap(
                            spacing: 6,
                            runSpacing: 6,
                            children: [
                              for (final flag in device.degraded)
                                LockinPill(
                                  label: flag,
                                  icon: Icons.warning_amber_rounded,
                                  tone: LockinTone.danger,
                                ),
                            ],
                          ),
                        ],
                      ],
                    ),
                  ),
                ],
              ],
            ),
    );
  }
}
