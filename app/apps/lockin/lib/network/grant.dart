import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/legacy.dart';
import 'package:go_router/go_router.dart';

import '../data/edit_result.dart';

class HeldGrant extends ChangeNotifier {
  Uint8List bytes = Uint8List(0);

  void set(Uint8List next) {
    bytes = next;
    notifyListeners();
  }
}

final heldUpstreamGrantProvider = ChangeNotifierProvider<HeldGrant>(
  (ref) => HeldGrant(),
);

class PendingUpstream extends ChangeNotifier {
  String text = '';
  String tunnelId = '';
  bool replace = false;

  void hold(String nextText, String nextId, {bool nextReplace = false}) {
    text = nextText;
    tunnelId = nextId;
    replace = nextReplace;
    notifyListeners();
  }

  void clear() {
    text = '';
    tunnelId = '';
    replace = false;
    notifyListeners();
  }
}

final pendingUpstreamProvider = ChangeNotifierProvider<PendingUpstream>(
  (ref) => PendingUpstream(),
);

/// Buddy handoff. The grant page itself is another pass.
bool leaveForGrant(BuildContext context, EditResult result) {
  final kind = result.kind;
  if (kind == null) return false;
  final tunnel = result.tunnelId;
  final target = tunnel == null || tunnel.isEmpty
      ? '/buddy/grant?kind=$kind'
      : '/buddy/grant?kind=$kind&tunnel=${Uri.encodeQueryComponent(tunnel)}';
  context.go(target);
  return true;
}
