import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/device_repo.dart';
import '../data/edit_result.dart';
import '../data/providers.dart';
import '../settings/clock.dart';
import '../settings/settings_page.dart';
import 'facts.dart';
import 'protection_facts.dart';

/// Writes a Lock-In NFC key, or turns protection off when that tag is tapped.
class NfcKeyPage extends ConsumerStatefulWidget {
  const NfcKeyPage({super.key, this.targetLevelId = '', this.editId = ''});

  /// Empty lowers to Off. A named id lowers toward that level.
  final String targetLevelId;

  /// A queued edit. Presenting the tag applies that edit and leaves the lock on.
  final String editId;

  @override
  ConsumerState<NfcKeyPage> createState() => _NfcKeyPageState();
}

class _NfcKeyPageState extends ConsumerState<NfcKeyPage> {
  var _ready = false;
  var _busy = false;
  var _on = false;
  NfcKeyState _state = NfcKeyState.missing;
  DeviceRepo? _devices;

  @override
  void initState() {
    super.initState();
    _devices = ref.read(deviceRepoProvider);
    unawaited(_open());
  }

  @override
  void dispose() {
    final devices = _devices;
    if (devices != null) unawaited(devices.cancelNfc());
    super.dispose();
  }

  int _now() => ref.read(settingsClockProvider)();

  Future<void> _retry() async {
    await ref.read(deviceRepoProvider).cancelNfc();
    if (!mounted) return;
    await _open();
  }

  Future<void> _open() async {
    if (_busy) return;
    _busy = true;
    try {
      final device = ref.read(deviceRepoProvider);
      final repo = ref.read(commitmentRepoProvider);
      final reader = await device.nfcReader();
      if (!mounted) return;
      if (reader == 'missing' || reader == 'off') {
        setState(() {
          _ready = true;
          _state = reader == 'missing' ? NfcKeyState.missing : NfcKeyState.off;
        });
        return;
      }
      final commitment = decodeCommitment(await repo.read());
      if (!mounted) return;
      final on = protectionOn(commitment);
      _on = on;
      if (on) {
        if (!nfcOnly(activeLevel(commitment))) {
          setState(() {
            _ready = true;
            _state = NfcKeyState.otherUnlock;
          });
          return;
        }
        setState(() {
          _ready = true;
          _state = NfcKeyState.holdRead;
        });
        final payload = await device.readNfcKey();
        final result = widget.editId.isEmpty
            ? await repo.presentNfc(
                payload,
                _now(),
                targetLevelId: widget.targetLevelId,
              )
            : await ref
                  .read(policyRepoProvider)
                  .completeEditNfc(widget.editId, payload, _now());
        if (!mounted) return;
        if (!result.ok && result.challengeId == null) {
          setState(() => _state = _refusal(result));
          return;
        }
        setState(() {
          _on = widget.editId.isEmpty ? false : _on;
          _state = NfcKeyState.unlocked;
        });
        _leave(widget.editId.isEmpty ? null : result);
        return;
      }
      if (levelHasOtherUnlock(deviceLockLevel(commitment))) {
        setState(() {
          _ready = true;
          _state = NfcKeyState.otherUnlock;
        });
        return;
      }
      setState(() {
        _ready = true;
        _state = NfcKeyState.holdWrite;
      });
      final payload = await repo.freshNfcPayload();
      await device.writeNfcKey(payload);
      final result = await repo.commitNfc(payload, _now());
      if (!mounted) return;
      if (!result.ok) {
        setState(() => _state = _refusal(result));
        return;
      }
      setState(() {
        _on = true;
        _state = NfcKeyState.written;
      });
      _leave();
    } on PlatformException catch (error) {
      if (!mounted) return;
      final next = _code(error.code);
      if (next == null) return;
      setState(() {
        _ready = true;
        _state = next;
      });
    } finally {
      _busy = false;
    }
  }

  void _leave([EditResult? edited]) {
    final router = GoRouter.maybeOf(context);
    if (router != null && router.canPop()) router.pop(edited);
  }

  @override
  Widget build(BuildContext context) {
    if (!_ready) {
      return LockinScaffold(
        title: 'NFC tag',
        onBack: () => settingsBack(context),
        body: const Center(child: Text('Reading this phone.')),
      );
    }
    final holding =
        _state == NfcKeyState.holdWrite || _state == NfcKeyState.holdRead;
    final finished =
        _state == NfcKeyState.written || _state == NfcKeyState.unlocked;
    return NfcKeyScreen(
      state: _state,
      protectionOn: _on,
      onBack: () => settingsBack(context),
      onRetry: holding || finished || _busy ? null : () => unawaited(_retry()),
    );
  }
}

NfcKeyState _refusal(EditResult result) {
  final text = result.reason ?? '';
  if (text.contains('other_unlock')) return NfcKeyState.otherUnlock;
  if (text.contains('unwritable')) return NfcKeyState.unwritable;
  if (text.contains('missing')) return NfcKeyState.missing;
  if (text.contains('nfc_required')) return NfcKeyState.holdRead;
  return NfcKeyState.wrong;
}

NfcKeyState? _code(String code) {
  final name = code.toLowerCase();
  if (name.contains('cancel') || name == 'waiting') return null;
  return switch (code) {
    'missing' => NfcKeyState.missing,
    'off' => NfcKeyState.off,
    'unwritable' => NfcKeyState.unwritable,
    'wrong' || 'rejected' => NfcKeyState.wrong,
    'other_unlock' => NfcKeyState.otherUnlock,
    _ => NfcKeyState.wrong,
  };
}
