import 'package:flutter/material.dart';

import '../../colors.dart';
import '../../lockin_button.dart';
import '../../lockin_card.dart';
import '../../type.dart';

/// One line in the speed test sheet.
enum SpeedMark { pending, ok, fail, note }

class SpeedCheck {
  const SpeedCheck({
    required this.title,
    this.detail = '',
    this.mark = SpeedMark.pending,
    this.millis = 0,
  });

  final String title;
  final String detail;
  final SpeedMark mark;
  final int millis;

  SpeedCheck copyWith({String? detail, SpeedMark? mark, int? millis}) {
    return SpeedCheck(
      title: title,
      detail: detail ?? this.detail,
      mark: mark ?? this.mark,
      millis: millis ?? this.millis,
    );
  }
}

/// Live readout for [VpnDiagnosticsSheet].
class SpeedReport {
  const SpeedReport({
    this.checks = const [],
    this.latencyMs,
    this.downBps,
    this.upBps,
    this.running = false,
  });

  final List<SpeedCheck> checks;
  final int? latencyMs;
  final double? downBps;
  final double? upBps;
  final bool running;

  SpeedReport copyWith({
    List<SpeedCheck>? checks,
    int? latencyMs,
    double? downBps,
    double? upBps,
    bool? running,
    bool clearRates = false,
  }) {
    return SpeedReport(
      checks: checks ?? this.checks,
      latencyMs: clearRates ? latencyMs : (latencyMs ?? this.latencyMs),
      downBps: clearRates ? downBps : (downBps ?? this.downBps),
      upBps: clearRates ? upBps : (upBps ?? this.upBps),
      running: running ?? this.running,
    );
  }

  SpeedReport replace(String title, SpeedCheck next) {
    return copyWith(
      checks: [
        for (final check in checks)
          if (check.title == title) next else check,
      ],
    );
  }
}

/// Bottom sheet for a speed test and the checks that passed or failed.
class VpnDiagnosticsSheet extends StatelessWidget {
  const VpnDiagnosticsSheet({
    super.key,
    required this.report,
    required this.onRun,
    this.onClose,
  });

  final SpeedReport report;
  final VoidCallback? onRun;
  final VoidCallback? onClose;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final media = MediaQuery.of(context);
    final maxHeight = (media.size.height - media.viewPadding.top - 48).clamp(
      360.0,
      780.0,
    );
    return Padding(
      padding: EdgeInsets.only(top: media.viewPadding.top + 32),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxHeight: maxHeight),
        child: Material(
          color: palette.surface,
          shape: RoundedRectangleBorder(
            borderRadius: const BorderRadius.vertical(top: Radius.circular(26)),
            side: BorderSide(color: palette.line),
          ),
          clipBehavior: Clip.antiAlias,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Center(
                child: Container(
                  width: 36,
                  height: 4,
                  margin: const EdgeInsets.only(top: 10, bottom: 4),
                  decoration: BoxDecoration(
                    color: palette.faint.withValues(alpha: 0.5),
                    borderRadius: BorderRadius.circular(LockinRadius.pill),
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 8, 8, 12),
                child: Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Speed Test',
                            style: LockinType.hero(palette)
                                .copyWith(fontSize: 20),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            'Through the current route',
                            style: LockinType.small(palette),
                          ),
                        ],
                      ),
                    ),
                    IconButton(
                      tooltip: 'Close',
                      onPressed:
                          onClose ?? () => Navigator.of(context).maybePop(),
                      icon: Icon(Icons.close_rounded, color: palette.muted),
                    ),
                  ],
                ),
              ),
              Divider(height: 1, color: palette.line),
              Flexible(
                child: ListView(
                  padding: const EdgeInsets.fromLTRB(20, 16, 20, 12),
                  children: [
                    Row(
                      children: [
                        Expanded(
                          child: _RateTile(
                            label: 'Latency',
                            value: _latency(report.latencyMs),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: _RateTile(
                            label: 'Download',
                            value: _rate(report.downBps),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: _RateTile(
                            label: 'Upload',
                            value: _rate(report.upBps),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 16),
                    for (final check in report.checks) ...[
                      _CheckRow(check: check),
                      const SizedBox(height: 8),
                    ],
                  ],
                ),
              ),
              Padding(
                padding: EdgeInsets.fromLTRB(
                  20,
                  8,
                  20,
                  16 + media.padding.bottom,
                ),
                child: LockinButton(
                  label: report.running ? 'Running' : 'Run',
                  icon: report.running
                      ? Icons.hourglass_top_rounded
                      : Icons.play_arrow_rounded,
                  onPressed: report.running ? null : onRun,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _RateTile extends StatelessWidget {
  const _RateTile({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    return LockinCard(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(label, style: LockinType.small(palette)),
          const SizedBox(height: 4),
          Text(
            value,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: LockinType.title(palette).copyWith(
              fontSize: 16,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          ),
        ],
      ),
    );
  }
}

class _CheckRow extends StatelessWidget {
  const _CheckRow({required this.check});

  final SpeedCheck check;

  @override
  Widget build(BuildContext context) {
    final palette = LockinPalette.of(context);
    final (icon, color) = switch (check.mark) {
      SpeedMark.ok => (Icons.check_circle_rounded, palette.ok),
      SpeedMark.fail => (Icons.cancel_rounded, palette.danger),
      SpeedMark.pending => (Icons.schedule_rounded, palette.faint),
      SpeedMark.note => (Icons.info_outline_rounded, palette.muted),
    };
    final detail = check.detail;
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Icon(icon, size: 18, color: color),
        const SizedBox(width: 10),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                check.title,
                style: LockinType.title(palette).copyWith(fontSize: 14),
              ),
              if (detail.isNotEmpty) ...[
                const SizedBox(height: 2),
                Text(detail, style: LockinType.small(palette)),
              ],
            ],
          ),
        ),
        if (check.millis > 0)
          Text(
            '${check.millis} ms',
            style: LockinType.small(palette)
                .copyWith(fontFeatures: const [FontFeature.tabularFigures()]),
          ),
      ],
    );
  }
}

String _latency(int? millis) => millis == null ? '—' : '$millis ms';

String _rate(double? bps) {
  if (bps == null || bps <= 0) return '—';
  final mega = bps / 1000000;
  if (mega >= 100) return '${mega.round()} Mb/s';
  if (mega >= 10) return '${mega.toStringAsFixed(0)} Mb/s';
  return '${mega.toStringAsFixed(1)} Mb/s';
}
