import 'dart:async';

import 'package:flutter/material.dart' hide Flow;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:lockin_proto/lockin_proto.dart';
import 'package:lockin_ui/lockin_ui.dart';

import '../data/providers.dart';
import '../device/protection_facts.dart';
import '../rules/decode.dart';
import '../settings/account_provider.dart';
import 'buddy_feed_mapper.dart';
import 'buddy_provider.dart';
import 'ledger.dart';
import 'session.dart';
import 'sharing.dart';

int buddyNow() => DateTime.now().millisecondsSinceEpoch;

/// Lengths inside the saved cap. Dawn is not a night pass.
List<SegmentOption> _passLengths(int cap) {
  if (cap <= 0) return const [];
  final lengths = <int>[
    for (final minutes in [10, 15, 30])
      if (minutes < cap) minutes,
    cap,
  ];
  return [
    for (final minutes in lengths)
      SegmentOption(
        id: '$minutes',
        label: '${minutes}m',
        caption: '$minutes minutes',
      ),
  ];
}

const _generalLengths = <SegmentOption>[
  SegmentOption(id: '10', label: '10m', caption: '10 min'),
  SegmentOption(id: '15', label: '15m', caption: '15 min'),
  SegmentOption(id: '30', label: '30m', caption: '30 min'),
  SegmentOption(id: '60', label: '1h', caption: '1 hour'),
  SegmentOption(id: '120', label: '2h', caption: '2 hours'),
];

String _formatClock(int atMs) {
  final time = DateTime.fromMillisecondsSinceEpoch(atMs);
  return '${time.hour.toString().padLeft(2, '0')}:'
      '${time.minute.toString().padLeft(2, '0')}';
}

/// Address and time of the last dial, so a dead relay says what it tried.
String? _lastTry() {
  final address = BuddySession.lastAddress;
  final at = BuddySession.lastAttemptMs;
  if (address == null || at == null) return null;
  return 'Tried $address at ${_formatClock(at)}';
}

class BuddyHomePage extends ConsumerWidget {
  const BuddyHomePage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final live = ref.watch(buddyLiveProvider);
    final session = ref.watch(buddySessionProvider);
    final relayDown = live && session == null;
    final lastTry = relayDown ? _lastTry() : null;
    final ledger = ref.watch(buddyLedgerProvider);
    final now = buddyNow();
    final path = ledger.pathAt(now);
    final pending = ledger.openRequest;
    final linked = session == null
        ? ledger.partnership.id.isNotEmpty ||
              partnershipOpen(ledger.partnership)
        : session.linked;
    final buddy = session is BuddySession ? session : null;
    final active = ledger.activePartner;
    final name = linked ? active.displayName : 'No buddy yet';
    final owned = pending != null && session != null && ledger.owns(pending.id);
    final canReview = pending != null && path == BuddyPathMode.buddy && !owned;
    final identity = ref.watch(accountIdentityProvider);
    final pendingDevice = pending == null
        ? null
        : ledger.deviceNameForRequest(pending.id);
    final mySharing = sharingMap(ledger.partnership.sharing);
    final mySharingCount = mySharing.values.where((v) => v).length;
    final linkedList = ledger.linkedPartners;
    final partnerChips = [
      for (final p in linkedList)
        BuddyPartnerChipView(
          id: p.id,
          name: p.displayName,
          avatarBytes: p.avatar,
          hasPendingRequest: ledger.hasWaitingRequest(p.id),
          selected: p.id == active.id,
        ),
    ];
    final feed = buildBuddyFeedSnapshot(
      active,
      pastDecisionsCount: ledger.decisions.length,
    );

    return LockinAvatarAction(
      onAvatar: () => context.push('/settings/account'),
      avatarLabel: identity.avatarInitial,
      avatarBytes: identity.avatarBytes,
      child: BuddyHomeScreen(
        personName: name,
        personStatus: _personStatus(ledger, linked),
        initial: linked ? null : '?',
        partnerAvatar: linked ? ledger.partnerAvatar : null,
        partnerDevices: linked ? ledger.partnerDeviceLabels : const [],
        partners: partnerChips,
        onSelectPartner: linkedList.length > 1
            ? (id) => ledger.selectPartner(id)
            : null,
        onAddBuddy: buddy != null && linked
            ? () => context.push('/buddy/pair?add=1')
            : null,
        trailing: !linked
            ? null
            : session == null
            ? 'In app'
            : (session.devServer ? 'Dev server' : 'On relay'),
        summary: pending == null
            ? (relayDown
                  ? (lastTry == null
                        ? 'The relay is not reachable.'
                        : 'The relay is not reachable. $lastTry')
                  : (linked
                        ? _pathLine(path, name)
                        : 'Link an accountability buddy to share live status, rules, and unlock approvals.'))
            : null,
        pendingTitle: pending == null
            ? null
            : ledger.isLevelEdit(pending)
            ? grantPhrase(ledger.editKind(pending))
            : ledger.pendingTitle(pending),
        pendingMeta: pending == null ? null : 'Waiting',
        pendingDeviceName: pendingDevice != null && pendingDevice.isNotEmpty
            ? pendingDevice
            : null,
        pendingDetail: pending == null || ledger.isLevelEdit(pending)
            ? null
            : pending.reason,
        onTab: (tab) => _tab(context, tab),
        onLink: linked ? null : () => context.push('/buddy/pair'),
        onAsk: pending == null && linked
            ? () => context.push('/buddy/ask')
            : null,
        askLabel: 'Request unlock',
        onMySharing: () => context.push('/buddy/sharing'),
        mySharingCount: mySharingCount,
        onReview: canReview ? () => context.push('/buddy/review') : null,
        onStatus: pending != null && path != BuddyPathMode.offline
            ? () => context.push('/buddy/status')
            : null,
        onOffline: pending != null && path == BuddyPathMode.offline
            ? () => context.push('/buddy/offline')
            : null,
        feed: feed,
        onOpenCategory: (category) => _openCategory(context, category),
      ),
    );
  }

  void _openCategory(BuildContext context, BuddyCategory category) {
    switch (category) {
      case BuddyCategory.status:
        context.push('/buddy/feed/status');
      case BuddyCategory.tamper:
        context.push('/buddy/feed/tamper');
      case BuddyCategory.dailyRollup:
      case BuddyCategory.insights:
        context.push('/buddy/feed/usage');
      case BuddyCategory.buddyVisibleBlocks:
        context.push('/buddy/feed/blocks');
      case BuddyCategory.weeklyReview:
        context.push('/buddy/feed/review');
      case BuddyCategory.browsingAndSearches:
        context.push('/buddy/feed/browsing');
      case BuddyCategory.dailyMetrics:
        context.push('/buddy/feed/metrics');
      case BuddyCategory.grantRequests:
        context.push('/buddy/status');
    }
  }

  void _tab(BuildContext context, LockinTab tab) {
    if (tab == LockinTab.rules) context.go('/');
    if (tab == LockinTab.settings) context.go('/settings');
  }

  String _personStatus(BuddyLedger ledger, bool linked) {
    return switch (ledger.partnership.status) {
      PartnershipStatus.PARTNERSHIP_STATUS_UNLINKING => 'Unlinking',
      PartnershipStatus.PARTNERSHIP_STATUS_UNLINKED => 'Unlinked',
      _ => linked ? 'Linked' : 'Not linked',
    };
  }

  String _pathLine(BuddyPathMode path, String name) {
    return switch (path) {
      BuddyPathMode.buddy => '$name can approve unlocks and rule exceptions.',
      BuddyPathMode.waiting =>
        'The relay is down. This request waits here until it comes back.',
      BuddyPathMode.offline =>
        'The relay has been down long enough. The offline path is open.',
    };
  }
}

class BuddyAskPage extends ConsumerStatefulWidget {
  const BuddyAskPage({super.key});

  @override
  ConsumerState<BuddyAskPage> createState() => _BuddyAskPageState();
}

class _BuddyAskPageState extends ConsumerState<BuddyAskPage> {
  final _reason = TextEditingController();
  final _customTarget = TextEditingController();
  List<Flow> _flows = const [];
  List<Profile> _profiles = const [];
  String? _selectedTarget;
  String? _selectedDuration;
  String? _fault;

  @override
  void initState() {
    super.initState();
    unawaited(_loadTargets());
  }

  Future<void> _loadTargets() async {
    try {
      final raw = await ref.read(policyRepoProvider).readBundle();
      if (raw.isEmpty || !mounted) return;
      final bundle = decodeBundle(raw);
      setState(() {
        _flows = [
          for (final f in bundle.flows)
            if (f.enabled && f.id.isNotEmpty && !f.tags.contains(guardTag)) f,
        ];
        _profiles = [
          for (final p in bundle.profiles)
            if (p.id.isNotEmpty) p,
        ];
      });
    } catch (_) {}
  }

  @override
  void dispose() {
    _reason.dispose();
    _customTarget.dispose();
    super.dispose();
  }

  List<UnlockTargetOption> _buildTargets(BuddyLedger ledger) {
    final hasNight = ledger.minutesPerPass > 0 && ledger.passesPerNight > 0;
    return [
      if (hasNight)
        UnlockTargetOption(
          id: 'night',
          title: 'Night Pass',
          subtitle:
              'Temporary break during Night (up to ${ledger.minutesPerPass}m)',
          icon: Icons.nightlight_outlined,
          tone: LockinTone.accent,
        ),
      for (final f in _flows)
        UnlockTargetOption(
          id: 'flow:${f.id}',
          title: f.title.trim().isNotEmpty ? f.title.trim() : f.id,
          subtitle: 'Pause this blocking rule temporarily',
          icon: Icons.shield_outlined,
          tone: LockinTone.info,
        ),
      for (final p in _profiles)
        UnlockTargetOption(
          id: 'profile:${p.id}',
          title: p.title.trim().isNotEmpty ? p.title.trim() : p.id,
          subtitle: 'Pause all rules in this profile',
          icon: Icons.layers_outlined,
          tone: LockinTone.info,
        ),
      const UnlockTargetOption(
        id: 'general_pass',
        title: 'App or Website',
        subtitle: 'Request a timed pass for a specific app or domain',
        icon: Icons.apps_rounded,
        tone: LockinTone.accent,
      ),
      const UnlockTargetOption(
        id: 'install',
        title: 'Allow an Install',
        subtitle: '15-minute window to install a new app',
        icon: Icons.install_mobile_rounded,
        tone: LockinTone.neutral,
      ),
      const UnlockTargetOption(
        id: 'level_edit',
        title: 'Protection & Rule Edit',
        subtitle: '30-minute window to change locked settings or rules',
        icon: Icons.tune_rounded,
        tone: LockinTone.neutral,
      ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final ledger = ref.watch(buddyLedgerProvider);
    final session = ref.watch(buddySessionProvider);
    final linked = session == null
        ? ledger.partnership.id.isNotEmpty ||
              partnershipOpen(ledger.partnership)
        : session.linked;
    if (!linked) {
      return LockinScaffold(
        title: 'Request Unlock',
        onBack: () => context.canPop() ? context.pop() : context.go('/buddy'),
        body: LockinList(
          children: [
            LockinEmptyState(
              icon: Icons.handshake_outlined,
              title: 'No Buddy Linked',
              body: 'Link an accountability buddy to request unlocks from a block screen.',
              actionLabel: 'Link a Buddy',
              onAction: () => context.push('/buddy/pair'),
            ),
          ],
        ),
      );
    }
    final name = ledger.activePartner.displayName;
    final targets = _buildTargets(ledger);
    final targetId =
        _selectedTarget != null && targets.any((t) => t.id == _selectedTarget)
        ? _selectedTarget!
        : targets.first.id;

    final options = _optionsFor(targetId, ledger);
    final selectedDuration =
        _selectedDuration != null &&
            options.any((o) => o.id == _selectedDuration)
        ? _selectedDuration!
        : (options.isEmpty ? '' : options.last.id);

    final needsCustomTarget =
        targetId == 'general_pass' || targetId == 'install';
    final customLabel = targetId == 'install'
        ? 'App or Package to Install'
        : 'App or Website';
    final customHint = targetId == 'install'
        ? 'e.g. org.mozilla.firefox or app name'
        : 'e.g. youtube.com or com.instagram.android';

    return AskUnlockScreen(
      onBack: () => context.canPop() ? context.pop() : context.go('/buddy'),
      title: 'Unlock With $name',
      notice: _noticeFor(targetId, ledger),
      targets: targets,
      selectedTargetId: targetId,
      onTargetSelected: (id) => setState(() {
        _selectedTarget = id;
        _selectedDuration = null;
        _fault = null;
      }),
      customTargetController: needsCustomTarget ? _customTarget : null,
      customTargetLabel: customLabel,
      customTargetHint: customHint,
      options: options,
      selectedId: selectedDuration,
      onSelected: (id) => setState(() => _selectedDuration = id),
      reason: _reason,
      partnerName: name,
      partnerAvatar: ledger.partnerAvatar,
      sendLabel: 'Request unlock',
      onSend: () => unawaited(_send(targetId, options, selectedDuration)),
      footnote: '$name does not see your screen.',
      fault: _fault ?? ledger.fault,
    );
  }

  List<SegmentOption> _optionsFor(String targetId, BuddyLedger ledger) {
    if (targetId == 'night') return _passLengths(ledger.minutesPerPass);
    if (targetId == 'install' || targetId == 'level_edit') return const [];
    return _generalLengths;
  }

  String _noticeFor(String targetId, BuddyLedger ledger) {
    if (targetId == 'night') {
      return 'A night unlock is up to ${ledger.minutesPerPass} minutes. Night resumes automatically when it ends.';
    }
    if (targetId == 'install') {
      return 'New installs stay blocked until your buddy approves a 15-minute install window.';
    }
    if (targetId == 'level_edit') {
      return 'Device protection stays locked until your buddy approves a 30-minute edit window.';
    }
    return 'Pick what you need unlocked and for how long. Blocking resumes automatically when time expires.';
  }

  Future<void> _send(
    String targetId,
    List<SegmentOption> options,
    String selectedDuration,
  ) async {
    final ledger = ref.read(buddyLedgerProvider);
    final session = ref.read(buddySessionProvider);
    final now = buddyNow();
    final reasonText = _reason.text.trim();
    if (reasonText.isEmpty && targetId != 'level_edit') {
      setState(() => _fault = 'Type a reason so your buddy can decide.');
      return;
    }
    final minutes = int.tryParse(selectedDuration) ?? 30;
    GrantRequest? request;

    if (targetId == 'night') {
      request = ledger.requestNightPass(
        reason: reasonText,
        minutes: minutes,
        nowMs: now,
      );
    } else if (targetId.startsWith('flow:')) {
      final flowId = targetId.substring('flow:'.length);
      final title = _flows
          .where((f) => f.id == flowId)
          .map((f) => f.title)
          .firstOrNull;
      request = ledger.requestRuleUnlock(
        flowId: flowId,
        flowTitle: title ?? flowId,
        reason: reasonText,
        minutes: minutes,
        nowMs: now,
      );
    } else if (targetId.startsWith('profile:')) {
      final profileId = targetId.substring('profile:'.length);
      final title = _profiles
          .where((p) => p.id == profileId)
          .map((p) => p.title)
          .firstOrNull;
      request = ledger.requestProfileUnlock(
        profileId: profileId,
        profileTitle: title ?? profileId,
        reason: reasonText,
        minutes: minutes,
        nowMs: now,
      );
    } else if (targetId == 'general_pass') {
      final rawTarget = _customTarget.text.trim();
      if (rawTarget.isEmpty) {
        setState(() => _fault = 'Enter the app or website you want to unlock.');
        return;
      }
      final looksLikeDomain =
          rawTarget.contains('.') &&
          !rawTarget.startsWith('com.') &&
          !rawTarget.startsWith('org.') &&
          !rawTarget.startsWith('net.') &&
          !rawTarget.startsWith('dev.') &&
          !rawTarget.startsWith('io.');
      request = ledger.requestGeneralPass(
        packageName: looksLikeDomain ? '' : rawTarget,
        domain: looksLikeDomain ? rawTarget : '',
        reason: reasonText,
        minutes: minutes,
        nowMs: now,
      );
    } else if (targetId == 'install') {
      final app = _customTarget.text.trim();
      if (app.isEmpty) {
        setState(() => _fault = 'Enter the app or package name to install.');
        return;
      }
      request = ledger.requestInstall(
        appId: app,
        reason: reasonText,
        nowMs: now,
      );
    } else if (targetId == 'level_edit') {
      request = ledger.requestLevelEdit(
        kind: reasonText.isEmpty ? protectionGrantKind : reasonText,
        nowMs: now,
      );
    }

    if (request == null || !mounted) return;
    if (session != null) await session.push();
    if (!mounted) return;
    final next =
        targetId == 'night' && ledger.pathAt(now) == BuddyPathMode.offline
        ? '/buddy/offline'
        : '/buddy/status';
    context.go(next);
  }
}

class BuddyStatusPage extends ConsumerWidget {
  const BuddyStatusPage({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ledger = ref.watch(buddyLedgerProvider);
    final request = ledger.openRequest ?? ledger.latestOwnedRequest;
    if (request == null) {
      return LockinScaffold(
        title: 'Unlock Request',
        onBack: () => context.go('/buddy'),
        body: const Center(child: Text('No unlock request yet')),
      );
    }
    final status = request.status;
    final isWaiting =
        status == GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING ||
        status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
    if (isWaiting && ledger.pathAt(buddyNow()) == BuddyPathMode.waiting) {
      return LockinScaffold(
        title: 'Unlock Request',
        onBack: () => context.go('/buddy'),
        body: ListView(
          padding: const EdgeInsets.fromLTRB(20, 4, 20, 24),
          children: const [
            Text('Queued until the relay is back. Blocking stays active.'),
          ],
        ),
      );
    }
    final reqPid = ledger.partnershipIdForRequest(request.id);
    final partner = reqPid.isNotEmpty
        ? (ledger.partnerFor(reqPid) ?? ledger.activePartner)
        : ledger.activePartner;
    final name = partner.displayName;
    final sentClock = formatBuddyRelativeOrClock(
      request.requestedAtUnixMs.toInt(),
    );
    final sentLabel = sentClock.isNotEmpty ? 'Sent $sentClock' : 'Sent';
    final reasonText = ledger.isLevelEdit(request)
        ? grantPhrase(ledger.editKind(request))
        : (request.reason.trim().isEmpty
              ? 'No reason provided'
              : request.reason.trim());
    final (waitingLabel, pillTone) = switch (status) {
      GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED => (
        'Approved by $name',
        LockinTone.ok,
      ),
      GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED => (
        'Denied by $name',
        LockinTone.danger,
      ),
      GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED => (
        'Cancelled',
        LockinTone.neutral,
      ),
      GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED => (
        'Held by $name',
        LockinTone.accent,
      ),
      _ => ('Waiting for $name', LockinTone.info),
    };
    return UnlockStatusScreen(
      onBack: () => context.go('/buddy'),
      onCancel: isWaiting
          ? () async {
              ledger.cancel(requestId: request.id, nowMs: buddyNow());
              await ref.read(buddySessionProvider)?.push();
              if (context.mounted) context.go('/buddy');
            }
          : () => context.go('/buddy'),
      actionLabel: isWaiting ? 'Cancel request' : 'Done',
      partnerName: name,
      headline: _headline(ledger, request, name),
      detail: _detail(ledger, request, name),
      sentLabel: sentLabel,
      waitingLabel: waitingLabel,
      pillTone: pillTone,
      steps: _steps(ledger, request, name),
      rows: [
        GroupRow(
          icon: Icons.timer_outlined,
          tone: LockinTone.neutral,
          title: 'How long',
          value: '${request.customMinutes} minutes',
        ),
        GroupRow(
          icon: Icons.format_quote_rounded,
          tone: LockinTone.neutral,
          title: 'Reason',
          subtitle: reasonText,
        ),
      ],
    );
  }

  String _headline(BuddyLedger ledger, GrantRequest request, String name) {
    final status = request.status;
    final isLevel = ledger.isLevelEdit(request);
    final isInstall = ledger.isInstallRequest(request);
    final isScoped =
        ledger.isFlowUnlock(request) ||
        ledger.isProfileUnlock(request) ||
        ledger.isGeneralPassRequest(request);
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED) {
      if (isLevel) return '$name allowed the edit window.';
      if (isInstall) return '$name allowed the install window.';
      if (isScoped) return '$name approved the unlock.';
      return '$name approved the night pass.';
    }
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED) {
      if (isLevel) return '$name denied it. Protection stays as it is.';
      if (isInstall) return '$name denied it. The install stays blocked.';
      if (isScoped) return '$name denied it. Blocking stays active.';
      return '$name denied it. Night stays on.';
    }
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED) {
      return 'Request cancelled.';
    }
    if (isLevel) {
      return 'Sent to $name. The level stays as it is.';
    }
    if (isInstall) {
      return 'Sent to $name. The install stays blocked.';
    }
    if (isScoped) {
      return 'Sent to $name. Blocking stays active.';
    }
    return 'Sent to $name. Night stays on.';
  }

  String _detail(BuddyLedger ledger, GrantRequest request, String name) {
    final status = request.status;
    final isLevel = ledger.isLevelEdit(request);
    final isInstall = ledger.isInstallRequest(request);
    final isScoped =
        ledger.isFlowUnlock(request) ||
        ledger.isProfileUnlock(request) ||
        ledger.isGeneralPassRequest(request);
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED) {
      if (isLevel) return 'Protection resumes when the window expires.';
      if (isInstall) return 'Install blocking resumes when the window expires.';
      if (isScoped) return 'Blocking resumes automatically when time runs out.';
      return 'Night resumes automatically when the pass ends.';
    }
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED) {
      if (isLevel) return 'Your protection settings were not changed.';
      return 'Your active block stays in place.';
    }
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED) {
      return 'Your active block stayed in place.';
    }
    if (status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED) {
      return '$name put this request on hold before deciding.';
    }
    if (isLevel) {
      return '${grantPhrase(ledger.editKind(request))} It stays until $name answers.';
    }
    if (isInstall) {
      return 'New installs stay blocked until $name answers.';
    }
    if (isScoped) {
      return 'The rule stays active until $name approves your request.';
    }
    return 'Night stays on until $name answers.';
  }

  List<TimelineStep> _steps(
    BuddyLedger ledger,
    GrantRequest request,
    String name,
  ) {
    final status = request.status;
    final waiting =
        status == GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING ||
        status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
    final approved = status == GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
    final cancelled =
        status == GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED;
    final answer = status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED
        ? '$name placed this request on hold.'
        : waiting
        ? 'Waiting for $name to approve or deny.'
        : approved
        ? '$name approved it.'
        : cancelled
        ? 'Cancelled before a decision.'
        : '$name denied it.';
    final openTitle = ledger.isLevelEdit(request)
        ? 'The edit opens'
        : ledger.isInstallRequest(request)
        ? 'Install window opens'
        : (ledger.isFlowUnlock(request) ||
              ledger.isProfileUnlock(request) ||
              ledger.isGeneralPassRequest(request))
        ? 'Unlock opens'
        : 'Night opens';
    final openDetail = ledger.isLevelEdit(request)
        ? 'For a short window if allowed. The device lock stays.'
        : ledger.isInstallRequest(request)
        ? 'For ${request.customMinutes} minutes if approved.'
        : (ledger.isFlowUnlock(request) ||
              ledger.isProfileUnlock(request) ||
              ledger.isGeneralPassRequest(request))
        ? 'For ${request.customMinutes} minutes if approved. Blocking resumes after.'
        : 'For ${request.customMinutes} minutes if approved. Night comes back after.';
    return [
      TimelineStep(
        title: 'Sent',
        detail: '$name got the request and your reason.',
        state: StageState.done,
      ),
      TimelineStep(
        title: 'Answer',
        detail: answer,
        state: waiting ? StageState.current : StageState.done,
      ),
      TimelineStep(
        title: openTitle,
        detail: openDetail,
        state: approved ? StageState.done : StageState.waiting,
      ),
    ];
  }
}
