import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../enforcer_provider.dart';
import 'settings_page.dart';

/// Live Settings → Alarm Sounds page for uploading, previewing, and deleting
/// custom alarm audio files stored in Lock-In's private alarm sound store.
class AlarmSoundsPage extends ConsumerStatefulWidget {
  const AlarmSoundsPage({super.key});

  @override
  ConsumerState<AlarmSoundsPage> createState() => _AlarmSoundsPageState();
}

class _AlarmSoundsPageState extends ConsumerState<AlarmSoundsPage> {
  List<AlarmSoundItem> _sounds = const [];
  bool _busy = false;
  String? _playingId;
  int _previewVolume = 80;
  String? _notice;
  String? _error;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    if (_playingId != null) {
      unawaited(ref.read(enforcerProvider).stopAlarmPreview());
    }
    super.dispose();
  }

  Future<void> _load() async {
    try {
      final stored = await ref.read(policyRepoProvider).listAlarmSounds();
      if (!mounted) return;
      setState(() {
        _sounds = [
          for (final s in stored)
            if ((s.uuid ?? '').isNotEmpty)
              AlarmSoundItem(
                id: s.uuid!,
                name: (s.name ?? '').isNotEmpty ? s.name! : s.uuid!,
                ext: s.ext ?? '',
              ),
        ];
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _error = 'Could not load saved alarm sounds.');
    }
  }

  String _soundRefusal(String reason) {
    if (reason.contains('sound_too_big')) {
      return 'That file is over 10 MB. Pick a shorter sound.';
    }
    if (reason.contains('bad_sound_ext')) {
      return 'That file has no supported sound extension. Pick an audio file.';
    }
    return reason.isEmpty ? 'Could not upload that audio file.' : reason;
  }

  Future<void> _upload() async {
    setState(() {
      _busy = true;
      _error = null;
      _notice = null;
    });
    try {
      final picked = await FilePicker.pickFiles(type: FileType.audio);
      if (picked.isEmpty) {
        if (mounted) setState(() => _busy = false);
        return;
      }
      final file = picked.first;
      final bytes = await file.readAsBytes();
      if (bytes.isEmpty) {
        if (mounted) {
          setState(() {
            _busy = false;
            _error = 'Selected audio file was empty.';
          });
        }
        return;
      }
      final ext = (file.extension ?? '').toLowerCase();
      final name = file.name;
      await ref
          .read(policyRepoProvider)
          .addAlarmSound(bytes, ext: ext, name: name);
      await _load();
      if (!mounted) return;
      setState(() {
        _busy = false;
        _notice = 'Added "$name" to your alarm sounds.';
      });
    } on PlatformException catch (error) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _error = _soundRefusal(error.message ?? '');
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _error = 'Could not upload that audio file.';
      });
    }
  }

  Future<void> _preview(String soundId) async {
    setState(() {
      _error = null;
      _playingId = soundId;
    });
    try {
      await ref.read(enforcerProvider).previewAlarm(soundId, _previewVolume);
    } on PlatformException catch (error) {
      if (!mounted) return;
      setState(() {
        _playingId = null;
        _error = error.message ?? 'That alarm sound did not play.';
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _playingId = null;
        _error = 'That alarm sound did not play.';
      });
    }
  }

  void _stopPreview() {
    setState(() => _playingId = null);
    unawaited(ref.read(enforcerProvider).stopAlarmPreview());
  }

  Future<void> _remove(String id) async {
    if (_playingId == id) _stopPreview();
    setState(() {
      _error = null;
      _notice = null;
    });
    try {
      await ref.read(policyRepoProvider).removeAlarmSound(id);
      await _load();
      if (!mounted) return;
      setState(() => _notice = 'Removed alarm sound.');
    } catch (_) {
      if (!mounted) return;
      setState(() => _error = 'Could not remove that sound.');
    }
  }

  @override
  Widget build(BuildContext context) {
    return AlarmSoundsScreen(
      sounds: _sounds,
      onBack: () => settingsBack(context),
      onTab: (tab) => settingsTab(context, tab),
      onUpload: () => unawaited(_upload()),
      onPreview: (id) => unawaited(_preview(id)),
      onStopPreview: _stopPreview,
      onRemove: (id) => unawaited(_remove(id)),
      playingId: _playingId,
      previewVolume: _previewVolume,
      onPreviewVolumeChanged: (v) => setState(() => _previewVolume = v),
      busy: _busy,
      notice: _notice,
      error: _error,
    );
  }
}
