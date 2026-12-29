import 'package:flutter/material.dart';

import '../lockin_button.dart';
import '../lockin_card.dart';
import '../lockin_chip.dart';
import '../lockin_list.dart';
import '../lockin_scaffold.dart';
import '../lockin_text_field.dart';
import '../notice_banner.dart';
import '../section_label.dart';
import '../shown_error.dart';
import '../type.dart';
import '../colors.dart';

const calendarQuickLogChips = <String>[
  'Work',
  'Study',
  'Gym',
  'Food',
  'Commute',
  'Rest',
  'Social',
];

/// A blank stretch. [label] is already formatted, for example
/// `1:15 PM to 2:45 PM (1h 30m)`.
class CalendarGap {
  const CalendarGap({
    required this.startMs,
    required this.endMs,
    required this.label,
    this.planTitle,
  });

  final int startMs;
  final int endMs;
  final String label;
  final String? planTitle;
}

/// One block already on the Actuals calendar.
class CalendarActual {
  const CalendarActual({
    required this.eventId,
    required this.label,
    required this.title,
    this.note = '',
    this.startMs = 0,
    this.endMs = 0,
  });

  final String eventId;
  final String label;
  final String title;
  final String note;
  final int startMs;
  final int endMs;
}

/// A manual fill. The note is the optional specifics. It is not an auto marker.
class CalendarFill {
  const CalendarFill({
    required this.startMs,
    required this.endMs,
    required this.title,
    this.note = '',
  });

  final int startMs;
  final int endMs;
  final String title;
  final String note;
}

class CalendarQuickLogScreen extends StatelessWidget {
  const CalendarQuickLogScreen({
    super.key,
    this.gaps = const [],
    this.entries = const [],
    this.fault,
    this.onFill,
    this.onEdit,
    this.onRefresh,
    this.onBack,
  });

  final List<CalendarGap> gaps;
  final List<CalendarActual> entries;
  final String? fault;
  final Future<void> Function(CalendarFill fill)? onFill;
  final Future<void> Function(CalendarActual next)? onEdit;
  final VoidCallback? onRefresh;
  final VoidCallback? onBack;

  @override
  Widget build(BuildContext context) {
    final faultText = fault;
    return LockinScaffold(
      title: 'Log the day',
      onBack: onBack,
      body: LockinList(
        children: [
          if (faultText != null)
            NoticeBanner(message: faultText, tone: NoticeTone.warning),
          const SectionLabel(text: 'Unlogged'),
          if (gaps.isEmpty)
            const NoticeBanner(message: 'No unlogged gaps in the window.')
          else
            for (final gap in gaps) _GapCard(gap: gap, onFill: onFill),
          const SectionLabel(text: 'Actuals'),
          if (entries.isEmpty)
            const NoticeBanner(message: 'Nothing logged yet today.')
          else
            for (final entry in entries)
              _EntryCard(entry: entry, onEdit: onEdit),
          if (onRefresh != null)
            LockinButton(
              label: 'Refresh',
              kind: LockinButtonKind.secondary,
              onPressed: onRefresh,
            ),
        ],
      ),
    );
  }
}

class _GapCard extends StatefulWidget {
  const _GapCard({required this.gap, required this.onFill});

  final CalendarGap gap;
  final Future<void> Function(CalendarFill fill)? onFill;

  @override
  State<_GapCard> createState() => _GapCardState();
}

class _GapCardState extends State<_GapCard> {
  final _specifics = TextEditingController();
  var _busy = false;
  String? _fault;

  @override
  void dispose() {
    _specifics.dispose();
    super.dispose();
  }

  Future<void> _fill(String title) async {
    final write = widget.onFill;
    if (write == null || _busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      await write(
        CalendarFill(
          startMs: widget.gap.startMs,
          endMs: widget.gap.endMs,
          title: title,
          note: _specifics.text.trim(),
        ),
      );
    } catch (error) {
      if (mounted) setState(() => _fault = shownError(error));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final plan = widget.gap.planTitle;
    final fault = _fault;
    return LockinCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(widget.gap.label, style: LockinType.title(palette)),
          const SizedBox(height: 10),
          if (plan != null && plan.isNotEmpty) ...[
            Row(
              children: [
                Expanded(
                  child: LockinChip(
                    label: 'Followed plan: $plan',
                    icon: Icons.event_available_outlined,
                    fullWidth: true,
                    onTap: _busy ? null : () => _fill(plan),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
          ],
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final chip in calendarQuickLogChips)
                LockinChip(
                  label: chip,
                  onTap: _busy ? null : () => _fill(chip),
                ),
            ],
          ),
          const SizedBox(height: 10),
          LockinTextField(
            controller: _specifics,
            hint: 'Optional specifics',
            label: 'Specifics',
            minLines: 1,
            maxLines: 2,
          ),
          if (fault != null) ...[
            const SizedBox(height: 8),
            Text(fault, style: LockinType.small(palette)),
          ],
        ],
      ),
    );
  }
}

class _EntryCard extends StatefulWidget {
  const _EntryCard({required this.entry, required this.onEdit});

  final CalendarActual entry;
  final Future<void> Function(CalendarActual next)? onEdit;

  @override
  State<_EntryCard> createState() => _EntryCardState();
}

class _EntryCardState extends State<_EntryCard> {
  var _open = false;
  var _busy = false;
  String? _fault;
  late final TextEditingController _title = TextEditingController(
    text: widget.entry.title,
  );
  late final TextEditingController _note = TextEditingController(
    text: widget.entry.note,
  );

  @override
  void didUpdateWidget(covariant _EntryCard oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.entry.title != widget.entry.title &&
        _title.text == oldWidget.entry.title) {
      _title.text = widget.entry.title;
    }
    if (oldWidget.entry.note != widget.entry.note &&
        _note.text == oldWidget.entry.note) {
      _note.text = widget.entry.note;
    }
  }

  @override
  void dispose() {
    _title.dispose();
    _note.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    final edit = widget.onEdit;
    if (edit == null || _busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      await edit(
        CalendarActual(
          eventId: widget.entry.eventId,
          label: widget.entry.label,
          title: _title.text.trim().isEmpty
              ? widget.entry.title
              : _title.text.trim(),
          note: _note.text.trim(),
          startMs: widget.entry.startMs,
          endMs: widget.entry.endMs,
        ),
      );
      if (mounted) setState(() => _open = false);
    } catch (error) {
      if (mounted) setState(() => _fault = shownError(error));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final fault = _fault;
    return LockinCard(
      onTap: _open ? null : () => setState(() => _open = true),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(widget.entry.title, style: LockinType.title(palette)),
          const SizedBox(height: 4),
          Text(widget.entry.label, style: LockinType.body(palette)),
          if (widget.entry.note.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(widget.entry.note, style: LockinType.small(palette)),
          ],
          if (_open) ...[
            const SizedBox(height: 10),
            LockinTextField(
              controller: _title,
              hint: 'Title',
              label: 'Title',
              minLines: 1,
              maxLines: 1,
            ),
            const SizedBox(height: 8),
            LockinTextField(
              controller: _note,
              hint: 'Specifics',
              label: 'Specifics',
              minLines: 1,
              maxLines: 3,
            ),
            const SizedBox(height: 8),
            LockinButton(
              label: _busy ? 'Saving' : 'Save specifics',
              onPressed: _busy ? null : () => _save(),
            ),
          ],
          if (fault != null) ...[
            const SizedBox(height: 8),
            Text(fault, style: LockinType.small(palette)),
          ],
        ],
      ),
    );
  }
}
