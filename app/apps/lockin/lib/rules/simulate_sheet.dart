import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/policy_repo.dart';
import 'v2_simulate.dart';

/// Opens on the Simulate tap and fills in once the replay returns.
///
/// The replay used to run before any sheet existed, so a long Advanced Flow
/// preview looked like the button did nothing.
class LiveSimulateSheet extends StatefulWidget {
  const LiveSimulateSheet({
    super.key,
    required this.load,
    required this.rough,
    this.allowRough = true,
    this.onClose,
    this.onApply,
  });

  final Future<SimulateImpactData> Function() load;
  final Future<SimulateImpactData> Function() rough;

  /// Assistant proposals stay on the real replay. A rough estimate would
  /// look like a finished result.
  final bool allowRough;
  final VoidCallback? onClose;
  final VoidCallback? onApply;

  @override
  State<LiveSimulateSheet> createState() => _LiveSimulateSheetState();
}

class _LiveSimulateSheetState extends State<LiveSimulateSheet> {
  SimulateImpactData? _data;
  var _settled = false;
  Timer? _roughTimer;

  @override
  void initState() {
    super.initState();
    if (widget.allowRough) {
      _roughTimer = Timer(const Duration(seconds: 6), () {
        unawaited(_showRough());
      });
    }
    unawaited(_showFull());
  }

  @override
  void dispose() {
    _roughTimer?.cancel();
    super.dispose();
  }

  Future<void> _showFull() async {
    try {
      final data = await widget.load();
      _roughTimer?.cancel();
      if (!mounted) return;
      setState(() {
        _settled = true;
        _data = data;
      });
    } catch (_) {
      _roughTimer?.cancel();
      if (!mounted) return;
      if (widget.allowRough) {
        await _showRough();
        return;
      }
      setState(() {
        _settled = true;
        _data = const SimulateImpactData.unavailable(
          ruleTitle: 'Draft Rule',
          reason: 'Lock-In could not replay this draft against your usage.',
        );
      });
    }
  }

  Future<void> _showRough() async {
    if (!mounted || _settled) return;
    try {
      final data = await widget.rough();
      if (!mounted || _settled) return;
      setState(() => _data = data);
    } catch (_) {
      if (!mounted || _settled) return;
      setState(() {
        _data = const SimulateImpactData.unavailable(
          ruleTitle: 'Draft Rule',
          reason: 'Lock-In could not replay this draft against your usage.',
        );
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final data = _data;
    if (data != null) {
      return SimulateImpactSheet(
        data: data,
        onClose: widget.onClose,
        onApply: widget.onApply,
      );
    }
    final palette = LockinPalette.of(context);
    return Material(
      color: palette.background,
      child: Column(
        children: [
          SafeArea(
            bottom: false,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(12, 12, 20, 6),
              child: Row(
                children: [
                  if (widget.onClose != null)
                    IconButton(
                      onPressed: widget.onClose,
                      icon: Icon(Icons.close_rounded, color: palette.text),
                      constraints: const BoxConstraints.tightFor(
                        width: 40,
                        height: 40,
                      ),
                    ),
                  const SizedBox(width: 4),
                  Expanded(
                    child: Text(
                      'Simulate Impact',
                      style: LockinType.hero(palette).copyWith(fontSize: 22),
                    ),
                  ),
                ],
              ),
            ),
          ),
          const Expanded(child: LockinBusy(label: 'Simulating this rule.')),
        ],
      ),
    );
  }
}

Future<ActivityLog> _readLog(PolicyRepo policyRepo) async {
  try {
    final bytes = await policyRepo.readActivity();
    if (bytes.isNotEmpty) return ActivityLog.fromBuffer(bytes);
  } catch (_) {}
  return ActivityLog();
}

/// Local estimate from the activity log. Does not call the policy replay.
Future<SimulateImpactData> roughSimulateImpact({
  required PolicyRepo policyRepo,
  required PolicyBundle bundle,
  required Flow flow,
}) async {
  final log = await _readLog(policyRepo);
  final settings = bundle.hasSettings() ? bundle.settings : LockinSettings();
  return computeSimulateImpact(flow: flow, log: log, settings: settings);
}

/// Real 7-day replay. May take a while for an Advanced Flow that matches
/// every usage sample.
Future<SimulateImpactData> fullSimulateImpact({
  required PolicyRepo policyRepo,
  required PolicyBundle bundle,
  required Flow flow,
  required String replaceFlowId,
  required bool requireReplay,
}) async {
  final log = await _readLog(policyRepo);
  return computeSimulateImpactViaReplay(
    policyRepo: policyRepo,
    bundle: bundle,
    flow: flow,
    log: log,
    replaceFlowId: replaceFlowId,
    requireReplay: requireReplay,
  );
}
