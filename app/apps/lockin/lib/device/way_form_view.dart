import 'dart:async';

import 'package:flutter/material.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'protection_facts.dart';
import 'way_form.dart';

/// Shared multi-way card & summary helpers used by ProtectPage and DeviceOwnerProtectionPage.
String waysSummaryLine(
  List<WayForm> ways, {
  required bool linked,
  required int delayMinutes,
}) {
  final live = [
    for (final way in ways)
      if (way.nonempty(linked)) way,
  ];
  if (live.length > 1) return waysSummary(delayMinutes);
  if (live.length == 1) {
    final way = live.first;
    return setupSummary(
      passphrase: way.passphrase,
      sentence: way.sentence,
      random: way.random,
      biometric: way.biometric,
      buddy: way.buddy && linked,
      delayMinutes: delayMinutes,
      passphraseWindow: way.passphrase && way.passphraseWindow,
      buddyWindow: way.buddy && linked && way.buddyWindow,
    );
  }
  return setupSummary(
    passphrase: false,
    buddy: false,
    delayMinutes: delayMinutes,
  );
}

Widget buildUnlockWayCard({
  required BuildContext context,
  required WayForm way,
  required int index,
  required bool canRemove,
  required VoidCallback onRemove,
  required bool linked,
  required String? buddyName,
  required VoidCallback onRefresh,
}) {
  return UnlockWayCard(
    title: 'Way ${index + 1}',
    onRemove: canRemove ? onRemove : null,
    chips: [
      for (final kind in UnlockWayKind.values)
        UnlockWayChipSpec(
          kind: kind,
          selected: _waySelected(way, kind, linked),
          onTap: () {
            if (kind == UnlockWayKind.buddy && !linked) {
              unawaited(context.push('/buddy/pair'));
              return;
            }
            _toggleWayKind(way, kind);
            onRefresh();
          },
        ),
    ],
    body: _wayFields(
      context: context,
      way: way,
      linked: linked,
      buddyName: buddyName,
      onRefresh: onRefresh,
    ),
  );
}

bool _waySelected(WayForm way, UnlockWayKind kind, bool linked) {
  return switch (kind) {
    UnlockWayKind.passphrase => way.passphrase,
    UnlockWayKind.sentence => way.sentence,
    UnlockWayKind.random => way.random,
    UnlockWayKind.buddy => way.buddy && linked,
    UnlockWayKind.biometric => way.biometric,
  };
}

void _toggleWayKind(WayForm way, UnlockWayKind kind) {
  switch (kind) {
    case UnlockWayKind.passphrase:
      way.passphrase = !way.passphrase;
    case UnlockWayKind.sentence:
      way.sentence = !way.sentence;
    case UnlockWayKind.random:
      way.random = !way.random;
    case UnlockWayKind.buddy:
      way.buddy = !way.buddy;
    case UnlockWayKind.biometric:
      way.biometric = !way.biometric;
  }
}

Widget? _wayFields({
  required BuildContext context,
  required WayForm way,
  required bool linked,
  required String? buddyName,
  required VoidCallback onRefresh,
}) {
  final palette = LockinPalette.of(context);
  void toggleDay(Set<int> days, int day) {
    if (days.contains(day)) {
      days.remove(day);
    } else {
      days.add(day);
    }
    onRefresh();
  }

  final children = <Widget>[
    if (way.passphrase) ...[
      Text('Passphrase', style: LockinType.title(palette)),
      const SizedBox(height: 2),
      Text(
        'Hashed on this phone (at least 8 characters)',
        style: LockinType.small(palette).copyWith(color: palette.muted),
      ),
      const SizedBox(height: 6),
      LockinSecretField(
        hint: 'Enter passphrase (8+ characters)',
        controller: way.pass,
      ),
      const SizedBox(height: 10),
      LockinSecretField(
        hint: 'Confirm passphrase',
        controller: way.passAgain,
        error: way.passError(),
      ),
      const SizedBox(height: 10),
      _windowSwitch(
        title: 'Only during a window',
        on: way.passphraseWindow,
        onChanged: (value) {
          way.passphraseWindow = value;
          onRefresh();
        },
      ),
      if (way.passphraseWindow)
        ProtectionWindowEditor(
          start: way.passStart,
          end: way.passEnd,
          days: way.passDays,
          onStart: (value) {
            way.passStart = value;
            onRefresh();
          },
          onEnd: (value) {
            way.passEnd = value;
            onRefresh();
          },
          onDay: (day) => toggleDay(way.passDays, day),
        ),
    ],
    if (way.sentence) ...[
      Text('Custom Text', style: LockinType.title(palette)),
      const SizedBox(height: 2),
      Text(
        'Saved on this phone so you can type it back (12 to 3000 characters)',
        style: LockinType.small(palette).copyWith(color: palette.muted),
      ),
      const SizedBox(height: 6),
      LockinTextField(
        hint: 'Enter custom text (12–3000 characters)',
        controller: way.sentenceText,
        minLines: 1,
        maxLength: 3000,
        buildCounter:
            (
              context, {
              required currentLength,
              required maxLength,
              required isFocused,
            }) => Text(
              '$currentLength / $maxLength',
              style: LockinType.small(palette).copyWith(color: palette.muted),
            ),
        error: way.sentenceError(),
      ),
    ],
    if (way.random) ...[
      Text('Random String Length', style: LockinType.title(palette)),
      const SizedBox(height: 2),
      Text(
        'A fresh mixed-case string of this length is generated when unlocking',
        style: LockinType.small(palette).copyWith(color: palette.muted),
      ),
      const SizedBox(height: 6),
      ValuePicker<int>(
        values: const [64, 128, 256, 512, 1024, 1536, 2048, 2560, 3072],
        selected: (int.tryParse(way.length.text.trim()) ?? 64).clamp(64, 3072),
        label: (v) => '$v chars',
        onChanged: (v) {
          way.length.text = '$v';
          onRefresh();
        },
      ),
      if (way.lengthError() != null) ...[
        const SizedBox(height: 6),
        Text(
          way.lengthError()!,
          style: LockinType.small(palette).copyWith(color: palette.danger),
        ),
      ],
    ],
    if (way.buddy && linked) ...[
      Text(
        '${buddyName ?? 'Your buddy'} approves this way.',
        style: LockinType.body(palette),
      ),
      const SizedBox(height: 10),
      _windowSwitch(
        title: 'Buddy only during a window',
        on: way.buddyWindow,
        onChanged: (value) {
          way.buddyWindow = value;
          onRefresh();
        },
      ),
      if (way.buddyWindow)
        ProtectionWindowEditor(
          start: way.buddyStart,
          end: way.buddyEnd,
          days: way.buddyDays,
          onStart: (value) {
            way.buddyStart = value;
            onRefresh();
          },
          onEnd: (value) {
            way.buddyEnd = value;
            onRefresh();
          },
          onDay: (day) => toggleDay(way.buddyDays, day),
        ),
    ],
  ];
  if (children.isEmpty) return null;
  return Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: children,
  );
}

Widget _windowSwitch({
  required String title,
  required bool on,
  required ValueChanged<bool> onChanged,
}) {
  return Row(
    children: [
      Expanded(child: Text(title)),
      LockinSwitch(value: on, onChanged: onChanged),
    ],
  );
}
