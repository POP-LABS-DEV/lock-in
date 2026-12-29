import 'dart:typed_data';

import '../device_api.g.dart';
import 'edit_result.dart';

abstract class NetworkRepo {
  Future<Uint8List> state();

  /// Encoded NetworkRuntimeState. Empty when the coordinator has not published one.
  Future<Uint8List> runtime();

  /// Encoded BlockedRequests recorded by the active VPN session.
  Future<Uint8List> blockedRequests();

  /// Clears recorded blocked requests in the active VPN session.
  Future<void> clearBlockedRequests();

  Future<EditResult> importConfig(String text, {Uint8List? grant});

  Future<EditResult> importFiles(List<WgFile> files, {Uint8List? grant});

  /// Imports an OpenVPN config from raw .ovpn text.
  Future<EditResult> importOpenVpn(String rawOvpn, {Uint8List? grant});

  Future<EditResult> activate(String id, {Uint8List? grant});

  Future<EditResult> deactivate({Uint8List? grant});

  Future<EditResult> remove(String id, {Uint8List? grant});

  /// Renames a stored tunnel. No grant required.
  Future<EditResult> rename(String id, String name);

  /// Updates a stored tunnel's config. Requires grant when guard_upstreams is on.
  Future<EditResult> update(
    String id,
    String name,
    String text, {
    Uint8List? grant,
  });

  /// Returns the stored wg-quick config text for a tunnel id, or empty if not found.
  Future<String> config(String id);

  /// Turns on the Lock-In VPN. Android may ask for consent first.
  Future<EditResult> start();

  Future<EditResult> stop();

  /// True when another VPN app currently holds Android's active VPN transport.
  Future<bool> otherVpnActive();

  Future<EditResult> setSplit(List<String> included, List<String> excluded);

  Future<EditResult> setDomainAllow(bool enabled, List<String> names);

  Future<EditResult> setLanBypass(bool enabled);

  Future<EditResult> setHops(List<String> tunnelIds);

  Future<EditResult> setOnDemand(Uint8List rules);

  /// `true` is DNS-only. `false` is full VPN.
  Future<EditResult> setMode(bool dnsOnly);

  /// Whether Lock-In forces Android's single VPN slot.
  Future<bool> forceSlot();

  Future<EditResult> setForceSlot(bool on);

  /// Whether Linux Coexist Layer-1 pass-through mode is active. Always false on Android.
  Future<bool> coexist();

  Future<EditResult> setCoexist(bool on);
}

class DeviceNetworkRepo implements NetworkRepo {
  DeviceNetworkRepo(this._api);

  final DeviceApi _api;

  @override
  Future<Uint8List> state() => _api.netState();

  @override
  Future<Uint8List> runtime() => _api.netRuntime();

  @override
  Future<Uint8List> blockedRequests() => _api.netBlockedRequests();

  @override
  Future<void> clearBlockedRequests() => _api.netClearBlockedRequests();

  @override
  Future<EditResult> importConfig(String text, {Uint8List? grant}) =>
      _edit(() => _api.netImport(text, grant ?? Uint8List(0)));

  @override
  Future<EditResult> importFiles(List<WgFile> files, {Uint8List? grant}) =>
      _edit(() => _api.netImportFiles(files, grant ?? Uint8List(0)));

  @override
  Future<EditResult> importOpenVpn(String rawOvpn, {Uint8List? grant}) =>
      _edit(() => _api.netImportOpenvpn(rawOvpn, grant ?? Uint8List(0)));

  @override
  Future<EditResult> activate(String id, {Uint8List? grant}) =>
      _command(() => _api.netActivate(id, grant ?? Uint8List(0)));

  @override
  Future<EditResult> deactivate({Uint8List? grant}) =>
      _command(() => _api.netDeactivate(grant ?? Uint8List(0)));

  @override
  Future<EditResult> remove(String id, {Uint8List? grant}) =>
      _command(() => _api.netRemove(id, grant ?? Uint8List(0)));

  @override
  Future<EditResult> rename(String id, String name) =>
      _edit(() => _api.netRename(id, name));

  @override
  Future<EditResult> update(
    String id,
    String name,
    String text, {
    Uint8List? grant,
  }) => _command(() => _api.netUpdate(id, name, text, grant ?? Uint8List(0)));

  @override
  Future<String> config(String id) async => _api.netTunnelConfig(id);

  @override
  Future<EditResult> start() => _command(_api.netStart);

  @override
  Future<EditResult> stop() => _command(_api.netStop);

  @override
  Future<bool> otherVpnActive() => _api.netOtherVpnActive();

  @override
  Future<EditResult> setSplit(List<String> included, List<String> excluded) =>
      _edit(() => _api.netSetSplit(included, excluded));

  @override
  Future<EditResult> setDomainAllow(bool enabled, List<String> names) =>
      _edit(() => _api.netSetDomainAllow(enabled, names));

  @override
  Future<EditResult> setLanBypass(bool enabled) =>
      _edit(() => _api.netSetLanBypass(enabled));

  @override
  Future<EditResult> setHops(List<String> tunnelIds) =>
      _edit(() => _api.netSetHops(tunnelIds));

  @override
  Future<EditResult> setOnDemand(Uint8List rules) =>
      _edit(() => _api.netSetOnDemand(rules));

  @override
  Future<EditResult> setMode(bool dnsOnly) =>
      _edit(() => _api.netSetMode(dnsOnly));

  @override
  Future<bool> forceSlot() => _api.netSetForceSlot(null);

  @override
  Future<EditResult> setForceSlot(bool on) => _edit(() async {
    await _api.netSetForceSlot(on);
  });

  @override
  Future<bool> coexist() => _api.netSetCoexist(null);

  @override
  Future<EditResult> setCoexist(bool on) => _edit(() async {
    await _api.netSetCoexist(on);
  });
}

/// The host returns the coordinator status token. A finished call is not
/// [EditResult.ok].
Future<EditResult> _command(Future<String> Function() call) async {
  try {
    return EditResult.command(await call());
  } catch (error) {
    return EditResult.from(error);
  }
}

/// Import, split, domain allow, LAN bypass, hops, on-demand, and mode do not
/// return a [NetworkCommandResult]. There is no status to thread, so this
/// stops at that boundary instead of inventing one.
Future<EditResult> _edit(Future<void> Function() call) async {
  try {
    await call();
    return const EditResult.ok();
  } catch (error) {
    return EditResult.from(error);
  }
}
