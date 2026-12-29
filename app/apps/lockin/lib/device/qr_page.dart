import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/edit_result.dart';
import '../data/providers.dart';
import '../settings/clock.dart';
import '../settings/settings_page.dart';
import 'facts.dart';
import 'protection_facts.dart';

export 'qr_camera.dart';

/// Shows a QR key once, or scans one to turn protection off.
class QrKeyPage extends ConsumerStatefulWidget {
  const QrKeyPage({
    super.key,
    this.camera,
    this.targetLevelId = '',
    this.editId = '',
  });

  /// Built only while scanning. Goldens and tests leave this null.
  final Widget Function(ValueChanged<String> onCode)? camera;

  /// Empty lowers to Off. A named id lowers toward that level.
  final String targetLevelId;

  /// A queued edit. Scanning the code applies that edit and leaves the lock on.
  final String editId;

  @override
  ConsumerState<QrKeyPage> createState() => _QrKeyPageState();
}

class _QrKeyPageState extends ConsumerState<QrKeyPage> {
  var _ready = false;
  var _busy = false;
  var _on = false;
  var _payload = '';
  Widget? _scanner;
  QrKeyState _state = QrKeyState.missing;

  @override
  void initState() {
    super.initState();
    unawaited(_open());
  }

  int _now() => ref.read(settingsClockProvider)();

  Future<void> _retry() async {
    if (!mounted) return;
    setState(() => _scanner = null);
    await _open();
  }

  Future<void> _open() async {
    if (_busy) return;
    _busy = true;
    try {
      final repo = ref.read(commitmentRepoProvider);
      final commitment = decodeCommitment(await repo.read());
      if (!mounted) return;
      final on = protectionOn(commitment);
      _on = on;
      final level = on ? activeLevel(commitment) : deviceLockLevel(commitment);
      if (on) {
        if (qrRoutesAllMixed(level)) {
          setState(() {
            _ready = true;
            _state = QrKeyState.otherUnlock;
          });
          return;
        }
        if (qrOnly(level) || hasQrRoute(level)) {
          await _armScan();
          return;
        }
        setState(() {
          _ready = true;
          _state = QrKeyState.otherUnlock;
        });
        return;
      }
      if (_blocksEnroll(level)) {
        setState(() {
          _ready = true;
          _state = QrKeyState.otherUnlock;
        });
        return;
      }
      if (_payload.isEmpty) {
        _payload = await repo.mintQrText();
      }
      if (!mounted) return;
      setState(() {
        _ready = true;
        _state = QrKeyState.enroll;
      });
    } finally {
      _busy = false;
    }
  }

  Future<void> _armScan() async {
    final device = ref.read(deviceRepoProvider);
    var label = await device.cameraState();
    if (label == 'denied') label = await device.requestCamera();
    if (!mounted) return;
    if (label == 'missing') {
      setState(() {
        _ready = true;
        _scanner = null;
        _state = QrKeyState.missing;
      });
      return;
    }
    if (label != 'ready') {
      setState(() {
        _ready = true;
        _scanner = null;
        _state = QrKeyState.denied;
      });
      return;
    }
    final build = widget.camera;
    setState(() {
      _ready = true;
      _scanner = build?.call(_onCode);
      _state = QrKeyState.scan;
    });
  }

  Future<void> _confirm() async {
    if (_busy || _payload.isEmpty) return;
    _busy = true;
    final result = await ref
        .read(commitmentRepoProvider)
        .commitQr(_payload, _now());
    if (!mounted) return;
    _busy = false;
    if (!result.ok) {
      setState(() => _state = _refusal(result));
      return;
    }
    setState(() {
      _payload = '';
      _on = true;
      _state = QrKeyState.saved;
    });
    _leave();
  }

  Future<void> _onCode(String text) async {
    if (_busy) return;
    _busy = true;
    final result = widget.editId.isEmpty
        ? await ref
              .read(commitmentRepoProvider)
              .presentQr(text, _now(), targetLevelId: widget.targetLevelId)
        : await ref
              .read(policyRepoProvider)
              .completeEditQr(widget.editId, text, _now());
    if (!mounted) return;
    _busy = false;
    if (!result.ok && result.challengeId == null) {
      setState(() {
        _scanner = null;
        _state = _refusal(result);
      });
      return;
    }
    setState(() {
      _scanner = null;
      _on = widget.editId.isEmpty ? false : _on;
      _state = QrKeyState.unlocked;
    });
    _leave(widget.editId.isEmpty ? null : result);
  }

  void _leave([EditResult? edited]) {
    final router = GoRouter.maybeOf(context);
    if (router != null && router.canPop()) router.pop(edited);
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return LockinScaffold(
        title: 'QR code',
        onBack: () => settingsBack(context),
        body: const Center(child: Text('Reading this phone.')),
      );
    }
    final scanning = _state == QrKeyState.scan && _scanner != null;
    final finished =
        _state == QrKeyState.saved || _state == QrKeyState.unlocked;
    return QrKeyScreen(
      state: _state,
      payload: _state == QrKeyState.enroll ? _payload : '',
      protectionOn: _on,
      scanner: _scanner,
      onBack: () => settingsBack(context),
      onConfirm: _state == QrKeyState.enroll && !_busy
          ? () => unawaited(_confirm())
          : null,
      onSettings: _state == QrKeyState.denied
          ? () =>
                unawaited(ref.read(deviceRepoProvider).openPermission('camera'))
          : null,
      onRetry: scanning || finished || _state == QrKeyState.enroll || _busy
          ? null
          : () => unawaited(_retry()),
    );
  }
}

bool _blocksEnroll(CommitmentLevel? level) {
  if (level == null || !level.hasUnlock()) return false;
  final stack = level.unlock;
  if (stack.routes.isNotEmpty) return true;
  if (stack.paths.isEmpty) return false;
  return stack.paths.any((path) {
    final qr = path.hasQrKey() || (path.hasWindow() && path.window.hasQrKey());
    return !qr;
  });
}

QrKeyState _refusal(EditResult result) {
  final text = result.reason ?? '';
  if (text.contains('other_unlock') || text.contains('mixed_qr')) {
    return QrKeyState.otherUnlock;
  }
  if (text.contains('missing')) return QrKeyState.missing;
  return QrKeyState.wrong;
}
