import 'dart:async';

import 'package:file_picker/file_picker.dart';
import 'package:flutter/material.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../platform/capabilities.dart';
import '../settings/settings_page.dart';
import 'phone_owner/adb.dart';
import 'phone_owner/present.dart';
import 'phone_owner/report.dart';
import 'phone_owner/session.dart';
import 'phone_owner/shizuku.dart';

class PhoneOwnerPage extends StatefulWidget {
  const PhoneOwnerPage({super.key, this.session, this.shizuku});

  /// Tests pass a scripted session. The desktop app uses adb on this computer.
  final PhoneOwnerSession? session;
  final ShizukuSetup? shizuku;

  @override
  State<PhoneOwnerPage> createState() => _PhoneOwnerPageState();
}

class _PhoneOwnerPageState extends State<PhoneOwnerPage> {
  late final AdbTransport _adb = ProcessAdb();
  late final PhoneOwnerSession _session =
      widget.session ?? PhoneOwnerSession(_adb);
  late final ShizukuSetup _shizuku = widget.shizuku ?? ShizukuSetup(_adb);

  List<AdbPhone> _phones = const [];
  String? _selected;
  PhoneInspection? _inspection;
  ShizukuFacts? _shizukuFacts;
  PhoneOwnerRun? _run;
  String? _fault;
  bool _adbMissing = false;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    if (PlatformCapabilities.isLinux) unawaited(_look());
  }

  AdbPhone? get _current {
    for (final phone in _phones) {
      if (phone.serial == _selected) return phone;
    }
    return null;
  }

  Future<void> _look({bool clearRun = false}) async {
    setState(() {
      _busy = true;
      _fault = null;
      if (clearRun) _run = null;
    });
    try {
      final phones = await _session.scan();
      if (!mounted) return;
      setState(() {
        _phones = phones;
        _adbMissing = false;
        _selected = keepPhoneSelection(phones, _selected);
      });
      await _readSelected();
    } on AdbMissing {
      if (!mounted) return;
      setState(() {
        _adbMissing = true;
        _phones = const [];
        _inspection = null;
        _shizukuFacts = null;
        _busy = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = 'Could not talk to adb.';
      });
    }
  }

  Future<void> _readSelected() async {
    final phone = _current;
    if (phone == null) {
      if (!mounted) return;
      setState(() {
        _inspection = null;
        _shizukuFacts = null;
        _busy = false;
      });
      return;
    }
    try {
      final inspection = await _session.inspect(phone);
      if (!mounted) return;
      final facts = phone.ready ? await _shizuku.inspect(phone) : null;
      if (!mounted) return;
      setState(() {
        _inspection = inspection;
        _shizukuFacts = facts;
        _busy = false;
      });
    } on AdbMissing {
      if (!mounted) return;
      setState(() {
        _adbMissing = true;
        _busy = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = 'Could not read the phone.';
      });
    }
  }

  Future<void> _select(String serial) async {
    if (_busy) return;
    setState(() {
      _selected = serial;
      _run = null;
      _fault = null;
      _busy = true;
    });
    await _readSelected();
  }

  Future<void> _setOwner() async {
    final phone = _current;
    if (phone == null || _busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      final run = await _session.provision(phone);
      if (!mounted) return;
      setState(() => _run = run);
      await _readSelected();
    } on AdbMissing {
      if (!mounted) return;
      setState(() {
        _adbMissing = true;
        _busy = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = 'Could not set device owner.';
      });
    }
  }

  Future<void> _install() async {
    final phone = _current;
    if (phone == null || _busy) return;
    final picked = await FilePicker.pickFiles(
      type: FileType.custom,
      allowedExtensions: const ['apk'],
    );
    if (picked.isEmpty || !mounted) return;
    final path = picked.single.path;
    if (path == null) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      final run = await _session.install(phone, path);
      if (!mounted) return;
      setState(() => _run = run);
      await _readSelected();
    } on AdbMissing {
      if (!mounted) return;
      setState(() {
        _adbMissing = true;
        _busy = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = 'Could not install the APK.';
      });
    }
  }

  Future<void> _setupShizuku() async {
    final phone = _current;
    final facts = _shizukuFacts;
    if (phone == null || facts == null || _busy || facts.ready) return;
    String? apk;
    if (!facts.installed) {
      final picked = await FilePicker.pickFiles(
        type: FileType.custom,
        allowedExtensions: const ['apk'],
      );
      if (picked.isEmpty || !mounted) return;
      apk = picked.single.path;
      if (apk == null) return;
    }
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      final run = await _shizuku.setup(phone, apkPath: apk);
      if (!mounted) return;
      setState(() => _run = run);
      await _readSelected();
    } on AdbMissing {
      if (!mounted) return;
      setState(() {
        _adbMissing = true;
        _busy = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = 'Could not set up Shizuku.';
      });
    }
  }

  Future<void> _reboot() async {
    final phone = _current;
    if (phone == null || _busy) return;
    setState(() {
      _busy = true;
      _fault = null;
    });
    try {
      final run = await _session.reboot(phone);
      if (!mounted) return;
      setState(() => _run = run);
      await _look();
    } on AdbMissing {
      if (!mounted) return;
      setState(() {
        _adbMissing = true;
        _busy = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _fault = 'Could not reboot the phone.';
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!PlatformCapabilities.isLinux) {
      return LockinScaffold(
        title: 'Device Owner',
        onBack: () => settingsBack(context),
        body: Center(
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Text(
              PlatformCapabilities.isAndroid
                  ? 'Open Lock-In on the computer, plug this phone in, and set device owner there.'
                  : 'Device Owner setup is available from the Linux computer.',
            ),
          ),
        ),
      );
    }
    final inspection = _inspection;
    final facts = _shizukuFacts;
    final run = _run;
    final ready = inspection?.canSetOwner ?? false;
    final grant = inspection?.canGrant ?? false;
    final owned = inspection?.alreadyOwner ?? false;
    final showInstall =
        !_busy &&
        inspection != null &&
        inspection.phone.ready &&
        !inspection.installed &&
        !inspection.alreadyOwner &&
        !inspection.packageUnreadable;
    final showReboot = !_busy && (run?.suggestReboot ?? false);
    final notice = _fault ?? _runNotice(run);
    return PhoneOwnerScreen(
      onBack: () => settingsBack(context),
      status: _status(inspection),
      statusOk: owned || ready,
      adbMissing: _adbMissing,
      phones: [
        for (final phone in _phones)
          PhoneOwnerChoice(
            serial: phone.serial,
            label: phone.label,
            stateLabel: phoneStateLabel(phone),
            selected: phone.serial == _selected,
            ready: phone.ready,
          ),
      ],
      checks: inspection == null ? const [] : phoneOwnerChecks(inspection),
      log: [
        for (final step in run?.steps ?? const <PhoneOwnerStep>[])
          PhoneOwnerLogLine(
            title: step.title,
            ok: step.ok,
            detail: step.detail,
          ),
      ],
      notice: notice,
      buttonLabel: _buttonLabel(grant: grant, owned: owned),
      onSetOwner: _busy || (!ready && !grant)
          ? null
          : () => unawaited(_setOwner()),
      onRefresh: _busy ? null : () => unawaited(_look(clearRun: true)),
      onSelect: _busy ? null : (serial) => unawaited(_select(serial)),
      onInstall: showInstall ? () => unawaited(_install()) : null,
      onReboot: showReboot ? () => unawaited(_reboot()) : null,
      shizuku: facts == null ? const [] : shizukuChecks(facts),
      shizukuLabel: facts == null
          ? null
          : shizukuButtonLabel(facts, busy: _busy),
      onShizuku: _busy || facts == null || facts.ready
          ? null
          : () => unawaited(_setupShizuku()),
    );
  }

  String _buttonLabel({required bool grant, required bool owned}) {
    if (grant) return 'Grant accessibility repair';
    if (owned) return 'Device owner is set';
    return 'Set device owner';
  }

  String _status(PhoneInspection? inspection) {
    if (_adbMissing) return 'adb is not installed on this computer.';
    if (_phones.isEmpty) return 'No phone is plugged in.';
    if (inspection == null) return 'Reading the phone.';
    if (inspection.alreadyOwner) {
      return 'Lock-In is device owner on this phone.';
    }
    if (inspection.canSetOwner) return 'This phone is ready.';
    if (inspection.blockers.isNotEmpty) return inspection.blockers.first;
    return 'This phone is not ready.';
  }

  String? _runNotice(PhoneOwnerRun? run) {
    if (run == null) return null;
    if (run.suggestReboot || run.steps.any((step) => !step.ok)) {
      return run.message;
    }
    return null;
  }
}
