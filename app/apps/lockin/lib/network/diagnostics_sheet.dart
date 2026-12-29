import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'speed_probe.dart';

/// Opens the speed test from the bottom, the same way Flow Settings opens.
Future<void> showNetworkDiagnostics(
  BuildContext context,
  NetworkHomeView view,
) {
  return showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: Colors.transparent,
    builder: (context) => _DiagnosticsSession(view: view),
  );
}

class _DiagnosticsSession extends StatefulWidget {
  const _DiagnosticsSession({required this.view});

  final NetworkHomeView view;

  @override
  State<_DiagnosticsSession> createState() => _DiagnosticsSessionState();
}

class _DiagnosticsSessionState extends State<_DiagnosticsSession> {
  late SpeedReport _report;
  var _token = 0;

  @override
  void initState() {
    super.initState();
    _report = routeReport(widget.view);
  }

  @override
  void dispose() {
    _token++;
    super.dispose();
  }

  Future<void> _run() async {
    final token = ++_token;
    final probe = SpeedProbe();
    await probe.run(
      start: _report,
      stopped: () => !mounted || token != _token,
      onUpdate: (next) {
        if (!mounted || token != _token) return;
        setState(() => _report = next);
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    return VpnDiagnosticsSheet(
      report: _report,
      onRun: () => unawaited(_run()),
      onClose: () => Navigator.of(context).maybePop(),
    );
  }
}
