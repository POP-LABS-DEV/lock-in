import 'dart:typed_data';

import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../lockin_group.dart';
import '../../lockin_list.dart';
import '../../lockin_pill.dart';
import '../../lockin_scaffold.dart';
import '../../lockin_text_field.dart';
import '../../meta_line.dart';
import '../../person_row.dart';
import '../../section_label.dart';
import '../../segmented_choice.dart';
import '../../type.dart';

/// One unlock request, approved or denied here.
class ReviewUnlockScreen extends StatefulWidget {
  const ReviewUnlockScreen({
    super.key,
    this.onBack,
    this.onApprove,
    this.onDeny,
    this.onDelay,
    required this.lead,
    this.accent = '',
    this.tail = '',
    required this.meta,
    required this.reason,
    this.askedMinutes = 30,
    this.windows,
    this.details,
    this.history,
    this.footnote = '',
    this.personName,
    this.personStatus,
    this.personAvatar,
    this.deviceName,
    this.showHistory = true,
  });

  final VoidCallback? onBack;
  final ValueChanged<int>? onApprove;
  final VoidCallback? onDeny;

  /// Unix milliseconds the buddy picked. There is no default length.
  final ValueChanged<int>? onDelay;
  final String lead;
  final String accent;
  final String tail;
  final String meta;
  final String reason;
  final int askedMinutes;
  final List<SegmentOption>? windows;
  final List<Widget>? details;
  final List<Widget>? history;
  final String footnote;
  final String? personName;
  final String? personStatus;
  final Uint8List? personAvatar;
  final String? deviceName;
  final bool showHistory;

  @override
  State<ReviewUnlockScreen> createState() => _ReviewUnlockScreenState();
}

class _ReviewUnlockScreenState extends State<ReviewUnlockScreen> {
  List<SegmentOption> _buildDefaultWindows() {
    final asked = widget.askedMinutes > 0 ? widget.askedMinutes : 15;
    final options = <SegmentOption>[];
    for (final minutes in [10, 15, asked]) {
      if (minutes <= 0 || minutes > asked) continue;
      if (options.any((option) => option.id == '$minutes')) continue;
      options.add(
        SegmentOption(
          id: '$minutes',
          label: '${minutes}m',
          caption: minutes == asked ? 'Asked for' : '$minutes minutes',
        ),
      );
    }
    return options;
  }

  late String _window;
  TextEditingController? _hold;

  @override
  void initState() {
    super.initState();
    _window = '${widget.askedMinutes}';
    if (widget.onDelay != null) _hold = TextEditingController();
  }

  @override
  void dispose() {
    _hold?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final minutes = int.tryParse(_window) ?? widget.askedMinutes;
    final approve = widget.onApprove;
    final heroStyle = LockinType.hero(palette);
    final person = widget.personName;
    final windows = widget.windows ?? _buildDefaultWindows();
    final details = widget.details;
    final history = widget.history;
    final reasonText = widget.reason.trim().isEmpty
        ? 'No reason provided'
        : widget.reason.trim();
    final footnoteText = widget.footnote.trim();
    return LockinScaffold(
      title: 'Unlock request',
      onBack: widget.onBack,
      footer: Row(
        children: [
          Expanded(
            child: LockinButton(
              label: 'Deny',
              kind: LockinButtonKind.secondary,
              onPressed: widget.onDeny,
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: LockinButton(
              label: 'Approve ${minutes}m',
              onPressed: approve == null ? null : () => approve(minutes),
            ),
          ),
        ],
      ),
      body: LockinList(
        children: [
          const Row(
            children: [
              LockinPill(
                label: 'Waiting for you',
                tone: LockinTone.info,
                dot: true,
              ),
            ],
          ),
          if (person != null)
            PersonRow(
              initial: person.isEmpty ? '?' : person[0].toUpperCase(),
              avatarBytes: widget.personAvatar,
              name: person,
              status: widget.personStatus ?? 'Asked for this',
              trailing:
                  widget.deviceName != null && widget.deviceName!.isNotEmpty
                  ? widget.deviceName
                  : null,
            ),
          Text.rich(
            TextSpan(
              style: heroStyle,
              children: [
                TextSpan(text: widget.lead),
                TextSpan(
                  text: widget.accent,
                  style: heroStyle.copyWith(color: palette.accent),
                ),
                TextSpan(text: widget.tail),
              ],
            ),
          ),
          MetaLine(icon: Icons.schedule, text: widget.meta),
          if (details != null && details.isNotEmpty) ...[
            const SectionLabel(text: 'Request'),
            LockinGroup(children: details),
          ],
          const SectionLabel(text: 'Reason'),
          LockinCard(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  Icons.format_quote_rounded,
                  size: 20,
                  color: palette.faint,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    reasonText,
                    style: LockinType.body(palette)
                        .copyWith(color: palette.text, fontSize: 15),
                  ),
                ),
              ],
            ),
          ),
          if (widget.showHistory && history != null && history.isNotEmpty) ...[
            const SectionLabel(text: 'This week'),
            LockinGroup(children: history),
          ],
          if (windows.isNotEmpty) ...[
            const SectionLabel(text: 'Approve for'),
            SegmentedChoice(
              options: windows,
              selectedId: _window,
              onSelected: (id) => setState(() => _window = id),
            ),
          ],
          if (footnoteText.isNotEmpty)
            Text(footnoteText, style: LockinType.small(palette)),
          if (_hold != null) ...[
            const SectionLabel(text: 'Hold until'),
            LockinTextField(
              hint: 'Unix milliseconds',
              controller: _hold,
              minLines: 1,
            ),
            LockinButton(
              label: 'Hold',
              kind: LockinButtonKind.secondary,
              onPressed: () {
                final until = int.tryParse(_hold!.text.trim());
                final delay = widget.onDelay;
                if (until == null || delay == null) return;
                delay(until);
              },
            ),
          ],
        ],
      ),
    );
  }
}
