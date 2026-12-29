import 'dart:typed_data';

import '../device_api.g.dart';
import 'edit_result.dart';

abstract class LinkRepo {
  Future<Uint8List> pending();

  Future<EditResult> open(String appId, String url, {required bool privateTab});
}

class OpenedLink {
  const OpenedLink({
    required this.appId,
    required this.url,
    required this.privateTab,
  });

  final String appId;
  final String url;
  final bool privateTab;
}

class HostLinkRepo implements LinkRepo {
  HostLinkRepo(this._api);

  final DeviceApi _api;

  @override
  Future<Uint8List> pending() => _api.pendingLink();

  @override
  Future<EditResult> open(
    String appId,
    String url, {
    required bool privateTab,
  }) {
    return _edit(() => _api.openLink(appId, url, privateTab));
  }
}

Future<EditResult> _edit(Future<void> Function() call) async {
  try {
    await call();
    return const EditResult.ok();
  } catch (error) {
    return EditResult.from(error);
  }
}
