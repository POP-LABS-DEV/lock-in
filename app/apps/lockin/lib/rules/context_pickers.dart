import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import 'decode.dart';

/// Opens a sheet to add Wi-Fi SSIDs (observed or manual) or Cellular/SIM entries
/// into [PolicyBundle.context.networks] and returns the newly selected network ID.
Future<String?> showAddNetworkSheet(BuildContext context, WidgetRef ref) async {
  final device = ref.read(deviceRepoProvider);
  final observed = await device.observedWifiSsids();
  final subs = await device.cellularSubscriptions();
  final hasPhoneState = await device.hasContextPermission('phone_state');
  if (!context.mounted) return null;

  final manualController = TextEditingController();
  final picked = await showModalBottomSheet<SavedNetwork>(
    context: context,
    isScrollControlled: true,
    builder: (sheetCtx) {
      final palette = LockinPalette.of(sheetCtx);
      return Padding(
        padding: EdgeInsets.fromLTRB(
          16,
          16,
          16,
          MediaQuery.of(sheetCtx).viewInsets.bottom + 24,
        ),
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Add Network', style: LockinType.title(palette)),
              const SizedBox(height: 12),
              Row(
                children: [
                  Expanded(
                    child: LockinTextField(
                      controller: manualController,
                      label: 'Wi-Fi SSID',
                      hint: 'Exact network name',
                      minLines: 1,
                      maxLines: 1,
                    ),
                  ),
                  const SizedBox(width: 8),
                  LockinButton(
                    label: 'Add',
                    onPressed: () {
                      final ssid = manualController.text.trim();
                      if (ssid.isEmpty) return;
                      Navigator.of(sheetCtx).pop(
                        SavedNetwork(
                          id: 'wifi:$ssid',
                          name: ssid,
                          ssid: ssid,
                          kind: NetworkKind.NETWORK_KIND_WIFI,
                        ),
                      );
                    },
                  ),
                ],
              ),
              const SizedBox(height: 12),
              LockinGroup(
                children: [
                  GroupRow(
                    icon: Icons.signal_cellular_alt_rounded,
                    title: 'Any Cellular Data',
                    subtitle: 'Matches whenever mobile data is active',
                    onTap: () => Navigator.of(sheetCtx).pop(
                      SavedNetwork(
                        id: 'cellular:any',
                        name: 'Cellular (Any)',
                        kind: NetworkKind.NETWORK_KIND_CELLULAR_ANY,
                      ),
                    ),
                  ),
                  for (final sub in subs)
                    GroupRow(
                      icon: sub.isEmbedded
                          ? Icons.sim_card_download_outlined
                          : Icons.sim_card_outlined,
                      title: sub.displayName,
                      subtitle: sub.isEmbedded
                          ? 'eSIM'
                          : 'SIM ${sub.simSlotIndex + 1}',
                      onTap: () => Navigator.of(sheetCtx).pop(
                        SavedNetwork(
                          id: 'cellular:${sub.subscriptionId}',
                          name: sub.displayName,
                          kind: NetworkKind.NETWORK_KIND_CELLULAR_SUBSCRIPTION,
                          subscriptionId: sub.subscriptionId,
                          simSlotIndex: sub.simSlotIndex,
                          isEmbedded: sub.isEmbedded,
                        ),
                      ),
                    ),
                  if (!hasPhoneState)
                    GroupRow(
                      icon: Icons.perm_phone_msg_outlined,
                      title: 'Allow Phone State for per-SIM rules',
                      subtitle:
                          'Optional: lets you pick a specific SIM or eSIM',
                      onTap: () {
                        unawaited(device.openPermission('phone_state'));
                        Navigator.of(sheetCtx).pop();
                      },
                    ),
                  for (final ssid in observed)
                    GroupRow(
                      icon: Icons.wifi_rounded,
                      title: ssid,
                      subtitle: 'Observed Wi-Fi',
                      onTap: () => Navigator.of(sheetCtx).pop(
                        SavedNetwork(
                          id: 'wifi:$ssid',
                          name: ssid,
                          ssid: ssid,
                          kind: NetworkKind.NETWORK_KIND_WIFI,
                        ),
                      ),
                    ),
                ],
              ),
            ],
          ),
        ),
      );
    },
  );
  manualController.dispose();
  if (picked == null) return null;

  final repo = ref.read(policyRepoProvider);
  final bundle = decodeBundle(await repo.readBundle());
  final ctx = bundle.hasContext() ? bundle.context.deepCopy() : ContextConfig();
  if (!ctx.networks.any((n) => n.id == picked.id)) {
    ctx.networks.add(picked);
    bundle.context = ctx;
    await repo.restoreBundle(bundle.writeToBuffer());
  }
  return picked.id;
}

/// Opens a sheet to pick a bonded classic Bluetooth device and persists it into
/// [PolicyBundle.context.bluetooth].
Future<String?> showAddBluetoothSheet(
  BuildContext context,
  WidgetRef ref,
) async {
  final device = ref.read(deviceRepoProvider);
  final hasBt = await device.hasContextPermission('bluetooth');
  if (!hasBt) {
    await device.openPermission('bluetooth');
  }
  final bonded = await device.bondedBluetoothDevices();
  if (!context.mounted) return null;

  final picked = await showModalBottomSheet<SavedBluetoothDevice>(
    context: context,
    builder: (sheetCtx) {
      final palette = LockinPalette.of(sheetCtx);
      return Padding(
        padding: const EdgeInsets.fromLTRB(16, 16, 16, 24),
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                'Pick Paired Bluetooth Device',
                style: LockinType.title(palette),
              ),
              const SizedBox(height: 12),
              if (bonded.isEmpty)
                Text(
                  'No paired Bluetooth devices found. Pair your car or headphones in Android Settings and grant Nearby Devices permission.',
                  style: LockinType.body(palette),
                )
              else
                LockinGroup(
                  children: [
                    for (final dev in bonded)
                      GroupRow(
                        icon: Icons.bluetooth_rounded,
                        title: dev.name,
                        subtitle: dev.address,
                        onTap: () => Navigator.of(sheetCtx).pop(
                          SavedBluetoothDevice(
                            id: dev.id,
                            name: dev.name,
                            address: dev.address,
                          ),
                        ),
                      ),
                  ],
                ),
            ],
          ),
        ),
      );
    },
  );
  if (picked == null) return null;

  final repo = ref.read(policyRepoProvider);
  final bundle = decodeBundle(await repo.readBundle());
  final ctx = bundle.hasContext() ? bundle.context.deepCopy() : ContextConfig();
  if (!ctx.bluetooth.any((b) => b.id == picked.id)) {
    ctx.bluetooth.add(picked);
    bundle.context = ctx;
    await repo.restoreBundle(bundle.writeToBuffer());
  }
  return picked.id;
}
