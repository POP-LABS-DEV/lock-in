import 'dart:async';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_group.dart';
import '../../notice_banner.dart';
import '../../shown_error.dart';
import '../../type.dart';
import 'alarm_draft.dart';

/// Opens the sound sheet and returns the chosen uuid. Empty is the default tone.
/// Null means the sheet was dismissed without a choice.
Future<String?> showAlarmSoundSheet(
  BuildContext context, {
  required List<AlarmSoundChoice> sounds,
  required String selected,
  Future<AlarmSoundChoice?> Function()? onAdd,
  Future<bool> Function(String uuid)? onRemove,
  ValueChanged<List<AlarmSoundChoice>>? onSoundsChanged,
}) {
  return showModalBottomSheet<String>(
    context: context,
    backgroundColor: Colors.transparent,
    isScrollControlled: true,
    builder: (context) => AlarmSoundSheet(
      sounds: sounds,
      selected: selected,
      onAdd: onAdd,
      onRemove: onRemove,
      onSoundsChanged: onSoundsChanged,
    ),
  );
}

/// The ring picker. The built-in default tone, the user's sounds, and "Add a
/// sound...". Deleting a copy only takes it off this list: an alarm that uses it
/// falls back to the default tone and never goes silent.
class AlarmSoundSheet extends StatefulWidget {
  const AlarmSoundSheet({
    super.key,
    required this.sounds,
    required this.selected,
    this.onAdd,
    this.onRemove,
    this.onSoundsChanged,
  });

  final List<AlarmSoundChoice> sounds;

  /// The uuid the alarm stores. Empty is the default tone.
  final String selected;
  final Future<AlarmSoundChoice?> Function()? onAdd;
  final Future<bool> Function(String uuid)? onRemove;

  /// Fires with the library after an add or a delete, so the page that opened
  /// the sheet shows the same list the next time.
  final ValueChanged<List<AlarmSoundChoice>>? onSoundsChanged;

  @override
  State<AlarmSoundSheet> createState() => _AlarmSoundSheetState();
}

class _AlarmSoundSheetState extends State<AlarmSoundSheet> {
  late List<AlarmSoundChoice> _sounds = [...widget.sounds];
  late String _picked = widget.selected;
  String? _fault;
  bool _busy = false;

  String get _label {
    if (_picked.isEmpty) return 'Default tone';
    for (final sound in _sounds) {
      if (sound.uuid == _picked) return sound.name;
    }
    return 'Default tone';
  }

  Future<void> _add() async {
    final add = widget.onAdd;
    if (add == null || _busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    AlarmSoundChoice? added;
    try {
      added = await add();
    } catch (error) {
      added = null;
      if (mounted) setState(() => _fault = shownError(error));
    }
    if (!mounted) return;
    final chosen = added;
    setState(() {
      _busy = false;
      if (chosen == null) return;
      if (_sounds.any((sound) => sound.uuid == chosen.uuid)) return;
      _sounds = [..._sounds, chosen];
      _picked = chosen.uuid;
      widget.onSoundsChanged?.call(_sounds);
    });
  }

  Future<void> _remove(String uuid) async {
    final remove = widget.onRemove;
    if (remove == null || _busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    final gone = await remove(uuid);
    if (!mounted) return;
    setState(() {
      _busy = false;
      if (!gone) return;
      _sounds = [
        for (final sound in _sounds)
          if (sound.uuid != uuid) sound,
      ];
      // An alarm that used it falls back to the default tone. It still rings.
      if (_picked == uuid) _picked = '';
      widget.onSoundsChanged?.call(_sounds);
    });
  }

  void _choose(String uuid) {
    setState(() => _picked = uuid);
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fault = _fault;
    return Material(
      color: palette.surface,
      elevation: 8,
      borderRadius: const BorderRadius.vertical(top: Radius.circular(16)),
      child: SafeArea(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 16),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text('Ring', style: LockinType.title(palette)),
              const SizedBox(height: 12),
              if (fault != null) ...[
                NoticeBanner(tone: NoticeTone.warning, message: fault),
                const SizedBox(height: 12),
              ],
              Flexible(
                child: SingleChildScrollView(
                  child: LockinGroup(
                    children: [
                      _ToneRow(
                        title: 'Default tone',
                        subtitle: 'The phone alarm sound.',
                        on: _picked.isEmpty,
                        onTap: () => _choose(''),
                      ),
                      for (final sound in _sounds)
                        _ToneRow(
                          title: sound.name,
                          subtitle: 'Copied into this app.',
                          on: sound.uuid == _picked,
                          onTap: () => _choose(sound.uuid),
                          onRemove: widget.onRemove == null
                              ? null
                              : () => unawaited(_remove(sound.uuid)),
                        ),
                    ],
                  ),
                ),
              ),
              const SizedBox(height: 12),
              LockinButton(
                label: _busy ? 'Adding' : 'Add a sound...',
                kind: LockinButtonKind.secondary,
                icon: Icons.add_rounded,
                onPressed: _busy ? null : () => unawaited(_add()),
              ),
              const SizedBox(height: 8),
              SizedBox(
                width: double.infinity,
                child: LockinButton(
                  label: 'Use $_label',
                  onPressed: () => Navigator.of(context).pop(_picked),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ToneRow extends StatelessWidget {
  const _ToneRow({
    required this.title,
    required this.subtitle,
    required this.on,
    required this.onTap,
    this.onRemove,
  });

  final String title;
  final String subtitle;
  final bool on;
  final VoidCallback onTap;
  final VoidCallback? onRemove;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return GroupRow(
      title: title,
      subtitle: subtitle,
      trailing: onRemove == null
          ? Icon(
              on ? Icons.check_circle_rounded : Icons.circle_outlined,
              color: on ? palette.accent : palette.faint,
            )
          : Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  on ? Icons.check_circle_rounded : Icons.circle_outlined,
                  color: on ? palette.accent : palette.faint,
                ),
                const SizedBox(width: 8),
                LockinButton(
                  label: 'Delete',
                  kind: LockinButtonKind.quiet,
                  onPressed: onRemove,
                ),
              ],
            ),
      onTap: onTap,
    );
  }
}
