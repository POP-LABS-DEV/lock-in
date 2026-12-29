import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/network_repo.dart';

/// Starts Lock-In networking directly unless another VPN app holds the VPN
/// slot, in which case the takeover warning sheet confirms first. Null when
/// dismissed.
Future<EditResult?> turnOnVpn(
  BuildContext context,
  NetworkRepo repo,
  String upstreamName,
) async {
  final otherActive = await repo.otherVpnActive();
  if (!context.mounted) return null;
  if (!otherActive) return repo.start();
  final confirmed = await showModalBottomSheet<bool>(
    context: context,
    backgroundColor: Colors.transparent,
    isScrollControlled: true,
    builder: (sheet) => VpnTakeoverSheet(
      upstreamName: upstreamName,
      onConfirm: () => Navigator.of(sheet).pop(true),
      onCancel: () => Navigator.of(sheet).pop(false),
    ),
  );
  if (confirmed != true) return null;
  return repo.start();
}

/// Host refusal codes as a sentence. Unknown codes are shown as they came.
String? networkNotice(EditResult result) {
  if (result.ok) return null;
  final status = result.commandStatus;
  if (status == 'pending' || status == 'accepted' || status == 'unspecified') {
    return null;
  }
  final reason = result.reason ?? '';
  final unresolved = RegExp(r'endpoint_unresolved:(\S+)').firstMatch(reason);
  if (unresolved != null) {
    return 'Could not look up ${unresolved.group(1)}. '
        'Check the connection and import again.';
  }
  if (reason.contains('no_active_tunnel')) {
    return 'Pick an upstream under Upstreams first.';
  }
  if (reason.contains('vpn_required_split')) {
    return 'App bypass is locked while Device Protection requires the VPN.';
  }
  if (reason.contains('vpn_required_lan_bypass')) {
    return 'LAN bypass is locked while Device Protection requires the VPN.';
  }
  if (reason.contains('vpn_required_mode')) {
    return 'Full VPN is required while Device Protection is on.';
  }
  if (reason.contains('vpn_required_on_demand')) {
    return 'Always-on demand cannot be weakened while Device Protection requires the VPN.';
  }
  if (reason.contains('vpn_required_domain_allow')) {
    return 'Allowed domains cannot be loosened while Device Protection requires the VPN.';
  }
  if (reason.contains('blocked_by_policy')) {
    return 'Lock-In’s network policy did not allow this change.';
  }
  if (reason.contains('blocked_by_os')) {
    return 'Android Always-on VPN keeps this connection on.';
  }
  if (reason.contains('duplicate_tunnel')) {
    return 'That config is already imported.';
  }
  if (reason.contains('bad_config')) {
    return 'That is not a WireGuard config Lock-In can read.';
  }
  if (reason.contains('edit_pending')) {
    return 'Another protected change is waiting. Finish or discard it first.';
  }
  return reason;
}
