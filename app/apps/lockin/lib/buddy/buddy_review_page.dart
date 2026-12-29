import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import 'buddy_feed_mapper.dart';
import 'buddy_pages.dart';
import 'buddy_provider.dart';
import 'ledger.dart';
import 'session.dart';

class BuddyReviewPage extends ConsumerStatefulWidget {
  const BuddyReviewPage({super.key});

  @override
  ConsumerState<BuddyReviewPage> createState() => _BuddyReviewPageState();
}

class _BuddyReviewPageState extends ConsumerState<BuddyReviewPage> {
  String? _result;
  var _busy = false;

  @override
  Widget build(BuildContext context) {
    final ledger = ref.watch(buddyLedgerProvider);
    final session = ref.watch(buddySessionProvider);
    final request = ledger.openRequest;
    final result = _result;
    final reqPid = request == null
        ? ''
        : ledger.partnershipIdForRequest(request.id);
    final partner = reqPid.isNotEmpty
        ? (ledger.partnerFor(reqPid) ?? ledger.activePartner)
        : ledger.activePartner;
    final name = partner.displayName;
    if (session != null && request != null && ledger.owns(request.id)) {
      final isScoped =
          ledger.isInstallRequest(request) ||
          ledger.isFlowUnlock(request) ||
          ledger.isProfileUnlock(request) ||
          ledger.isGeneralPassRequest(request);
      final waiting = ledger.isLevelEdit(request)
          ? 'Waiting for $name.'
          : isScoped
          ? 'Waiting for $name. Blocking stays active.'
          : 'Waiting for $name. Night stays on.';
      return LockinScaffold(
        title: 'Unlock request',
        onBack: () => context.go('/buddy'),
        body: Center(child: Text(waiting)),
      );
    }
    if (result != null) {
      return LockinScaffold(
        title: 'Unlock request',
        onBack: () => context.go('/buddy'),
        body: Center(child: Text(result)),
      );
    }
    if (request == null) {
      return LockinScaffold(
        title: 'Unlock request',
        onBack: () => context.go('/buddy'),
        body: const Center(child: Text('No request waiting')),
      );
    }
    final minutes = request.customMinutes;
    final level = ledger.isLevelEdit(request);
    final install = ledger.isInstallRequest(request);
    final flowUnlock = ledger.isFlowUnlock(request);
    final profileUnlock = ledger.isProfileUnlock(request);
    final generalPass = ledger.isGeneralPassRequest(request);
    final phrase = level ? grantPhrase(ledger.editKind(request)) : null;
    final fromDevice = ledger.deviceNameForRequest(request.id);
    final scopeName = install
        ? ledger.installAppOf(request)
        : flowUnlock
        ? (ledger.scopeTitleForRequest(request.id).isNotEmpty
              ? ledger.scopeTitleForRequest(request.id)
              : request.scope.flow.flowId)
        : profileUnlock
        ? (ledger.scopeTitleForRequest(request.id).isNotEmpty
              ? ledger.scopeTitleForRequest(request.id)
              : request.scope.profile.profileId)
        : generalPass
        ? ledger.generalPassTargetOf(request)
        : 'Night';
    final statusLabel = level
        ? 'Asked for a protection edit'
        : install
        ? 'Asked to allow an install'
        : flowUnlock
        ? 'Asked to pause a rule'
        : profileUnlock
        ? 'Asked to pause a profile'
        : generalPass
        ? 'Asked for an app or site pass'
        : 'Asked for a night pass';
    final leadText = level
        ? phrase!
        : install
        ? '$name wants to install '
        : flowUnlock || profileUnlock || generalPass
        ? '$name wants $minutes minutes for '
        : '$name wants $minutes minutes during ';
    final metaClock = formatBuddyRelativeOrClock(
      request.requestedAtUnixMs.toInt(),
    );
    final metaLabel =
        request.status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED
        ? (metaClock.isNotEmpty ? 'Held · Asked $metaClock' : 'Held')
        : (metaClock.isNotEmpty ? 'Waiting · Asked $metaClock' : 'Waiting');
    return ReviewUnlockScreen(
      onBack: () => context.go('/buddy'),
      personName: name,
      personAvatar: partner.avatar,
      deviceName: fromDevice.isNotEmpty ? fromDevice : null,
      personStatus: statusLabel,
      lead: leadText,
      accent: level ? '' : scopeName,
      tail: level ? '' : '.',
      meta: metaLabel,
      reason: level ? phrase! : request.reason,
      askedMinutes: minutes,
      windows: _windows(minutes),
      details: [
        GroupRow(
          icon: level
              ? Icons.tune
              : install
              ? Icons.install_mobile_rounded
              : flowUnlock
              ? Icons.shield_outlined
              : profileUnlock
              ? Icons.layers_outlined
              : generalPass
              ? Icons.apps_rounded
              : Icons.nightlight_outlined,
          tone: LockinTone.neutral,
          title: level
              ? 'Protection edit'
              : install
              ? 'Install app'
              : flowUnlock
              ? 'Rule'
              : profileUnlock
              ? 'Profile'
              : generalPass
              ? 'App or website'
              : 'Night',
          subtitle: level ? phrase : scopeName,
        ),
        GroupRow(
          icon: Icons.timer_outlined,
          tone: LockinTone.neutral,
          title: 'How long',
          value: '$minutes minutes',
        ),
      ],
      history: [
        GroupRow(title: 'Unlocks approved', value: '${ledger.grants.length}'),
        GroupRow(title: 'Denied', value: '${_denied(ledger)}'),
      ],
      onDelay: _busy
          ? null
          : (until) async {
              setState(() => _busy = true);
              try {
                final live = ref.read(buddySessionProvider);
                if (live is BuddySession) {
                  await live.delay(requestId: request.id, untilMs: until);
                } else {
                  ledger.delay(
                    requestId: request.id,
                    untilMs: until,
                    nowMs: buddyNow(),
                  );
                }
                if (!mounted) return;
                setState(() => _result = 'Held until $until.');
              } catch (_) {
                if (mounted) {
                  setState(
                    () => _result = 'Could not send hold. Try again shortly.',
                  );
                }
              } finally {
                if (mounted) setState(() => _busy = false);
              }
            },
      footnote: _footnoteFor(
        level: level,
        install: install,
        scoped: flowUnlock || profileUnlock || generalPass,
      ),
      onDeny: _busy
          ? null
          : () async {
              setState(() => _busy = true);
              try {
                final live = ref.read(buddySessionProvider);
                if (live != null) {
                  await live.deny(requestId: request.id);
                } else {
                  ledger.deny(requestId: request.id, nowMs: buddyNow());
                }
                if (!mounted) return;
                setState(() {
                  _result = _deniedLine(
                    level: level,
                    install: install,
                    scoped: flowUnlock || profileUnlock || generalPass,
                  );
                });
              } catch (_) {
                if (mounted) {
                  setState(
                    () =>
                        _result = 'Could not send decision. Try again shortly.',
                  );
                }
              } finally {
                if (mounted) setState(() => _busy = false);
              }
            },
      onApprove: _busy
          ? null
          : (approved) async {
              setState(() => _busy = true);
              try {
                final live = ref.read(buddySessionProvider);
                if (live != null) {
                  await live.approve(requestId: request.id, minutes: approved);
                  if (!mounted) return;
                  setState(() {
                    _result =
                        ledger.fault ??
                        _sentLine(
                          level: level,
                          install: install,
                          scoped: flowUnlock || profileUnlock || generalPass,
                          owns: ledger.owns(request.id),
                        );
                  });
                  return;
                }
                final grant = await ledger.approve(
                  requestId: request.id,
                  minutes: approved,
                  nowMs: buddyNow(),
                );
                if (!mounted) return;
                setState(() {
                  _result = grant == null
                      ? (ledger.fault ?? 'Not approved')
                      : _approvedLocalLine(
                          level: level,
                          install: install,
                          scoped: flowUnlock || profileUnlock || generalPass,
                        );
                });
              } catch (_) {
                if (mounted) {
                  setState(
                    () =>
                        _result = 'Could not send approval. Try again shortly.',
                  );
                }
              } finally {
                if (mounted) setState(() => _busy = false);
              }
            },
    );
  }

  String _footnoteFor({
    required bool level,
    required bool install,
    required bool scoped,
  }) {
    if (level) return 'The level stays as it is until this window ends.';
    if (install) return 'Install blocking resumes when this window ends.';
    if (scoped) return 'Blocking resumes automatically when the time runs out.';
    return 'Night comes back on its own when the time runs out.';
  }

  String _deniedLine({
    required bool level,
    required bool install,
    required bool scoped,
  }) {
    if (level) return 'Denied. The level stays as it is.';
    if (install) return 'Denied. The install stays blocked.';
    if (scoped) return 'Denied. Blocking stays active.';
    return 'Denied. Night stays on.';
  }

  String _approvedLocalLine({
    required bool level,
    required bool install,
    required bool scoped,
  }) {
    if (level) return 'Allowed. The device lock stays.';
    if (install) return 'Allowed. Install window is open.';
    if (scoped) return 'Approved. Unlock is open.';
    return nightPassOpen;
  }

  String _sentLine({
    required bool level,
    required bool install,
    required bool scoped,
    required bool owns,
  }) {
    if (owns) {
      return _approvedLocalLine(level: level, install: install, scoped: scoped);
    }
    if (level) return 'Sent. The level stays as it is until they sync.';
    if (install) return 'Sent. The install stays blocked until they sync.';
    if (scoped) return 'Sent. Blocking stays active until they sync.';
    return 'Sent. Night stays on for them until they sync.';
  }

  int _denied(BuddyLedger ledger) {
    var count = 0;
    for (final decision in ledger.decisions) {
      if (decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED) {
        count += 1;
      }
    }
    return count;
  }

  List<SegmentOption> _windows(int asked) {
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
}
