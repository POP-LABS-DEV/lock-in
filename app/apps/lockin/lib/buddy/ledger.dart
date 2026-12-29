import 'dart:typed_data';

import 'package:fixnum/fixnum.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../settings/clock.dart';
import 'buddy_stack.dart';
import 'partner_state.dart';
import 'pass_engine.dart';
import 'sharing.dart';

export 'buddy_stack.dart'
    show
        buddyOf,
        namedPartnerIds,
        neededApprovals,
        nightOfflinePhrase,
        nightPassOpen;
export 'partner_state.dart';

part 'install_ledger.dart';
part 'level_ledger.dart';
part 'night_ledger.dart';
part 'proof.dart';
part 'upstream_ledger.dart';

const _minuteMs = 60 * 1000;

enum BuddyPathMode { buddy, offline, waiting }

/// In-app buddy approvals for a night pass, including the offline stack.
///
/// A night pass is a [NightPassGrant]. It never carries a device grant.
/// While the relay is down, records stay in [outbox]. After
/// [BarrierStack.offlineAfterMinutes] the offline stack (wait, then typed
/// text) can grant the pass without a live approval. With no offline stack
/// the request waits for the relay.
///
/// [deviceId] defaults to this phone. A request this phone created still
/// applies here, so a local approval longer than the ask is cut back.
/// [ingest] stores a partner's request or decision and does not send it
/// again. A partner approval is not a grant until [commitMinted].
class BuddyLedger extends ChangeNotifier {
  BuddyLedger({
    required this.stack,
    required Partnership partnership,
    required this.passesPerNight,
    required this.minutesPerPass,
    this.planId = nightPlanId,
    this.deviceId = 'this-phone',
    this.relayReachable = true,
    this.relayLostAtUnixMs = 0,
    this.onGrant,
    this.passEngine,
  }) : _unlinkedState = BuddyPartnerState(partnership: partnership) {
    if (partnership.id.isNotEmpty) {
      partners[partnership.id] = _unlinkedState;
      _activePartnershipId = partnership.id;
    }
  }

  factory BuddyLedger.night({
    PassEngine? passEngine,
    Partnership? partnership,
  }) {
    return BuddyLedger(
      partnership: partnership ?? nightPartnership(),
      passesPerNight: 2,
      minutesPerPass: 30,
      planId: nightPlanId,
      stack: nightBarrierStack(),
      passEngine: passEngine,
    );
  }

  BarrierStack stack;
  final Map<String, BuddyPartnerState> partners = {};
  BuddyPartnerState _unlinkedState;
  String _activePartnershipId = '';
  int passesPerNight;
  int minutesPerPass;
  String planId;
  final String deviceId;
  String deviceName = '';
  void Function(Grant grant)? onGrant;

  BuddyPartnerState get activePartner {
    if (_activePartnershipId.isNotEmpty &&
        partners.containsKey(_activePartnershipId)) {
      return partners[_activePartnershipId]!;
    }
    if (partners.isNotEmpty) {
      _activePartnershipId = partners.keys.first;
      return partners[_activePartnershipId]!;
    }
    return _unlinkedState;
  }

  List<BuddyPartnerState> get linkedPartners => [
    for (final state in partners.values)
      if (state.id.isNotEmpty && partnershipOpen(state.partnership)) state,
  ];

  BuddyPartnerState? partnerFor(String? partnershipId) {
    if (partnershipId != null && partnershipId.isNotEmpty) {
      return partners[partnershipId];
    }
    return activePartner;
  }

  String partnerDisplayNameFor(String partnershipId) {
    final state = partners[partnershipId];
    if (state == null) return partnershipId;
    return state.displayName;
  }

  void selectPartner(String partnershipId) {
    if (!partners.containsKey(partnershipId)) return;
    if (_activePartnershipId == partnershipId) return;
    _activePartnershipId = partnershipId;
    notifyListeners();
  }

  Partnership get partnership => activePartner.partnership;
  set partnership(Partnership value) {
    if (value.id.isNotEmpty) {
      final existing = partners[value.id];
      if (existing != null) {
        existing.partnership = value;
      } else {
        partners[value.id] = BuddyPartnerState(partnership: value);
      }
      _activePartnershipId = value.id;
    } else {
      _unlinkedState.partnership = value;
      _activePartnershipId = '';
    }
  }

  /// Auto-shared partner profile avatar & device names received over E2EE buddy channel.
  Uint8List? get partnerAvatar => activePartner.avatar;
  set partnerAvatar(Uint8List? value) => activePartner.avatar = value;

  String get partnerAvatarSha256 => activePartner.avatarSha256;
  set partnerAvatarSha256(String value) => activePartner.avatarSha256 = value;

  Map<String, String> get partnerDeviceNames => activePartner.deviceNames;
  SharingPolicy? get partnerSharing => activePartner.partnerSharing;
  Map<String, PartnerStatusEntry> get deviceStatuses =>
      activePartner.deviceStatuses;
  List<PartnerTamperEntry> get tampers => activePartner.tampers;
  List<DailyRollup> get dailyRollups => activePartner.sortedRollups;
  Insights? get latestInsights => activePartner.latestInsights;
  List<PartnerBlockEntry> get blockEntries => activePartner.blockEntries;
  Review? get latestReview => activePartner.latestReview;
  List<PartnerBrowsingEntry> get browsingEntries =>
      activePartner.browsingEntries;
  Map<String, PartnerMetricsEntry> get deviceMetrics =>
      activePartner.deviceMetrics;
  List<PartnerMetricsEntry> get metricsHistory => activePartner.metricsHistory;

  final Map<String, String> _requestDeviceNames = {};
  final Map<String, String> _requestPartnershipIds = {};
  final Map<String, String> _requestScopeTitles = {};

  /// Human-readable device name for a buddy request (e.g. "Pixel 11 Pro" or "Arch Desktop").
  String deviceNameForRequest(String requestId) =>
      _requestDeviceNames[requestId] ?? '';

  String partnershipIdForRequest(String requestId) =>
      _requestPartnershipIds[requestId] ?? '';

  String scopeTitleForRequest(String requestId) =>
      _requestScopeTitles[requestId] ?? '';

  /// Sorted unique names of the linked buddy's devices.
  List<String> get partnerDeviceLabels => activePartner.deviceLabels;

  /// Applies a restored partner profile (name, avatar, device names) from local storage or BuddyVault.
  void applyPartnerProfile({
    String? partnershipId,
    String? displayName,
    List<int>? avatarBytes,
    String? avatarSha256,
    Map<String, String>? deviceNames,
    SharingPolicy? partnerSharing,
    int partnerSharingUpdatedAtMs = 0,
  }) {
    final target = partnerFor(partnershipId) ?? activePartner;
    var changed = false;
    final trimmed = displayName?.trim() ?? '';
    if (trimmed.isNotEmpty &&
        target.partnership.partnerDisplayName != trimmed) {
      target.partnership.partnerDisplayName = trimmed;
      changed = true;
    }
    if (avatarBytes != null && avatarBytes.isNotEmpty) {
      target.avatar = Uint8List.fromList(avatarBytes);
      target.avatarSha256 = avatarSha256 ?? '';
      changed = true;
    }
    if (deviceNames != null && deviceNames.isNotEmpty) {
      for (final entry in deviceNames.entries) {
        if (target.recordDeviceName(entry.key, entry.value)) changed = true;
      }
    }
    if (partnerSharing != null) {
      if (target.applyPartnerSharing(
        partnerSharing,
        partnerSharingUpdatedAtMs,
      )) {
        changed = true;
      }
    }
    if (changed) notifyListeners();
  }

  /// The native night pass engine. Null means passes are refused, not counted here.
  final PassEngine? passEngine;

  String get _deviceId => deviceId;

  bool relayReachable;
  int relayLostAtUnixMs;

  final List<GrantRequest> requests = [];
  final List<GrantDecision> decisions = [];
  final List<GrantDecision> heldDecisions = [];
  final Map<String, Uint8List> _signers = {};
  final List<Grant> grants = [];
  final Set<String> _localIds = {};
  final Map<String, String> _editKinds = {};
  final List<AccountabilityPayload> outbox = [];
  final List<AccountabilityPayload> delivered = [];

  List<StatusSnapshot> get statuses => activePartner.statuses;
  List<BlockRecord> get blocks => activePartner.blocks;
  List<BrowsingRecord> get browsingHistory => activePartner.browsingHistory;

  int outboxOverflowCount = 0;
  String? fault;
  int _seq = 0;

  /// The editor saved [plan]. A disabled plan drops its grants from the side file.
  void applySaved(NightPlan plan) {
    applyNightSave(this, plan);
    notifyListeners();
  }

  bool get deviceLockHeld => !grants.any(
    (grant) =>
        grant.hasScope() && grant.scope.whichKind() == GrantScope_Kind.device,
  );

  GrantRequest? get openRequest {
    final activeId = activePartner.id;
    if (activeId.isNotEmpty) {
      for (final request in requests.reversed) {
        if (!_isWaiting(request.status)) continue;
        final pid = _requestPartnershipIds[request.id];
        if (pid == null || pid.isEmpty || pid == activeId) return request;
      }
    }
    for (final request in requests.reversed) {
      if (_isWaiting(request.status)) return request;
    }
    return null;
  }

  GrantRequest? openRequestFor(String partnershipId) {
    for (final request in requests.reversed) {
      if (!_isWaiting(request.status)) continue;
      final pid = _requestPartnershipIds[request.id];
      if (pid == partnershipId ||
          (pid == null && partnershipId == activePartner.id)) {
        return request;
      }
    }
    return null;
  }

  bool hasWaitingRequest(String partnershipId) =>
      openRequestFor(partnershipId) != null;

  /// The most recent request created by this device (open or finished).
  GrantRequest? get latestOwnedRequest {
    for (final request in requests.reversed) {
      if (_localIds.contains(request.id)) return request;
    }
    return null;
  }

  /// The request this phone asked for and has not finished.
  GrantRequest? ownedWaiting() {
    for (final request in requests.reversed) {
      if (!_localIds.contains(request.id)) continue;
      if (_isWaiting(request.status)) return request;
    }
    return null;
  }

  int get offlineWaitMinutes =>
      stack.hasOffline() ? (waitMinutes(stack.offline) ?? 0) : 0;

  String get offlinePhrase => offlinePhraseOf(stack);

  BuddyPathMode pathAt(int nowMs) {
    nowMs = stampMs(nowMs);
    if (relayReachable) return BuddyPathMode.buddy;
    if (!stack.hasOffline()) return BuddyPathMode.waiting;
    final openAt = relayLostAtUnixMs + stack.offlineAfterMinutes * _minuteMs;
    if (nowMs >= openAt) return BuddyPathMode.offline;
    return BuddyPathMode.waiting;
  }

  int offlineWaitLeftMs(int nowMs) {
    nowMs = stampMs(nowMs);
    final openAt = relayLostAtUnixMs + stack.offlineAfterMinutes * _minuteMs;
    final doneAt = openAt + offlineWaitMinutes * _minuteMs;
    final left = doneAt - nowMs;
    return left < 0 ? 0 : left;
  }

  void relayDown(int nowMs) {
    nowMs = stampMs(nowMs);
    fault = null;
    if (!relayReachable) return;
    relayReachable = false;
    relayLostAtUnixMs = nowMs;
    notifyListeners();
  }

  Future<void> relayUp(int nowMs) async {
    nowMs = stampMs(nowMs);
    fault = null;
    relayReachable = true;
    final queued = List<AccountabilityPayload>.of(outbox);
    outbox.clear();
    for (final payload in queued) {
      delivered.add(payload);
      if (payload.whichKind() != AccountabilityPayload_Kind.grantDecision) {
        continue;
      }
      final decision = payload.grantDecision;
      if (!_localIds.contains(decision.requestId)) continue;
      final request = _find(decision.requestId);
      // Partner-proof kinds wait for settle → crypto.mint → commitMinted.
      if (request != null && _needsPartnerProof(request)) continue;
      await _applyDecision(decision, nowMs);
    }
    notifyListeners();
  }

  GrantRequest? requestNightPass({
    required String reason,
    required int minutes,
    required int nowMs,
  }) {
    nowMs = stampMs(nowMs);
    fault = null;
    if (!partnershipOpen(partnership)) {
      fault = 'buddy is not linked';
      notifyListeners();
      return null;
    }
    if (openRequest != null) {
      fault = 'a request is already open';
      notifyListeners();
      return null;
    }
    if (stack.paths.isEmpty) {
      fault = 'night pass has no unlock';
      notifyListeners();
      return null;
    }
    if (passesPerNight <= 0) {
      fault = 'no night passes left';
      notifyListeners();
      return null;
    }
    if (minutes <= 0 || minutes > minutesPerPass) {
      fault = 'a night pass is $minutesPerPass minutes';
      notifyListeners();
      return null;
    }
    final trimmed = reason.trim();
    if (trimmed.isEmpty) {
      fault = 'a request needs a reason';
      notifyListeners();
      return null;
    }
    final request = GrantRequest(
      id: _nextRequestId(nowMs),
      scope: GrantScope(nightPass: NightPassGrant(nightPlanId: planId)),
      reason: trimmed,
      length: GrantLength.GRANT_LENGTH_CUSTOM,
      customMinutes: minutes,
      requestedAtUnixMs: Int64(nowMs),
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING,
    );
    requests.add(request);
    _send(
      AccountabilityPayload(
        atUnixMs: Int64(nowMs),
        fromDeviceId: _deviceId,
        grantRequest: request.deepCopy(),
      ),
    );
    notifyListeners();
    return request;
  }

  GrantRequest? requestRuleUnlock({
    required String flowId,
    required String flowTitle,
    required String reason,
    required int minutes,
    required int nowMs,
  }) {
    return _requestScopedUnlock(
      scope: GrantScope(flow: FlowGrant(flowId: flowId.trim())),
      scopeTitle: flowTitle.trim().isNotEmpty
          ? flowTitle.trim()
          : flowId.trim(),
      reason: reason,
      minutes: minutes,
      nowMs: nowMs,
      emptyTargetFault: 'choose a rule to unlock',
      targetPresent: flowId.trim().isNotEmpty,
    );
  }

  GrantRequest? requestProfileUnlock({
    required String profileId,
    required String profileTitle,
    required String reason,
    required int minutes,
    required int nowMs,
  }) {
    return _requestScopedUnlock(
      scope: GrantScope(profile: ProfileGrant(profileId: profileId.trim())),
      scopeTitle: profileTitle.trim().isNotEmpty
          ? profileTitle.trim()
          : profileId.trim(),
      reason: reason,
      minutes: minutes,
      nowMs: nowMs,
      emptyTargetFault: 'choose a profile to unlock',
      targetPresent: profileId.trim().isNotEmpty,
    );
  }

  GrantRequest? requestGeneralPass({
    String packageName = '',
    String domain = '',
    required String reason,
    required int minutes,
    required int nowMs,
  }) {
    final pkg = packageName.trim();
    final dom = domain.trim();
    final label = dom.isNotEmpty ? dom : pkg;
    return _requestScopedUnlock(
      scope: GrantScope(
        generalPass: GeneralPassGrant(packageName: pkg, domain: dom),
      ),
      scopeTitle: label,
      reason: reason,
      minutes: minutes,
      nowMs: nowMs,
      emptyTargetFault: 'enter an app or website to unlock',
      targetPresent: label.isNotEmpty,
    );
  }

  GrantRequest? _requestScopedUnlock({
    required GrantScope scope,
    required String scopeTitle,
    required String reason,
    required int minutes,
    required int nowMs,
    required String emptyTargetFault,
    required bool targetPresent,
  }) {
    nowMs = stampMs(nowMs);
    fault = null;
    if (!partnershipOpen(partnership)) {
      fault = 'buddy is not linked';
      notifyListeners();
      return null;
    }
    if (openRequest != null) {
      fault = 'a request is already open';
      notifyListeners();
      return null;
    }
    if (!targetPresent) {
      fault = emptyTargetFault;
      notifyListeners();
      return null;
    }
    if (minutes <= 0 || minutes > 240) {
      fault = 'choose an unlock length up to 4 hours';
      notifyListeners();
      return null;
    }
    final trimmed = reason.trim();
    if (trimmed.isEmpty) {
      fault = 'a request needs a reason';
      notifyListeners();
      return null;
    }
    final request = GrantRequest(
      id: _nextRequestId(nowMs),
      scope: scope,
      reason: trimmed,
      length: GrantLength.GRANT_LENGTH_CUSTOM,
      customMinutes: minutes,
      requestedAtUnixMs: Int64(nowMs),
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING,
    );
    if (scopeTitle.isNotEmpty) {
      _requestScopeTitles[request.id] = scopeTitle;
    }
    requests.add(request);
    _send(
      AccountabilityPayload(
        atUnixMs: Int64(nowMs),
        fromDeviceId: _deviceId,
        grantRequest: request.deepCopy(),
      ),
    );
    notifyListeners();
    return request;
  }

  Future<Grant?> approve({
    required String requestId,
    required int minutes,
    required int nowMs,
  }) async {
    nowMs = stampMs(nowMs);
    fault = null;
    final pending = _answerable(requestId);
    if (pending == null) {
      fault = 'no open request';
      notifyListeners();
      return null;
    }
    // Install / level / upstream mint only after settle → crypto.mint → commitMinted.
    // A local approve on an owned request must not mint unsigned grant bytes.
    if (_localIds.contains(requestId) && _needsPartnerProof(pending)) {
      fault = _partnerProofFault(pending);
      notifyListeners();
      return null;
    }
    final decision = _decision(
      requestId: requestId,
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED,
      minutes: minutes,
      nowMs: nowMs,
      note: '',
    );
    decisions.add(decision);
    _send(_decisionPayload(decision, nowMs));
    final Grant? grant;
    if (_localIds.contains(requestId)) {
      grant = relayReachable ? await _applyDecision(decision, nowMs) : null;
    } else {
      // Clear the reviewer's pending state without minting a local grant.
      pending.status = GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
      grant = null;
    }
    notifyListeners();
    return grant;
  }

  void deny({required String requestId, required int nowMs}) {
    nowMs = stampMs(nowMs);
    fault = null;
    final pending = _answerable(requestId);
    if (pending == null) {
      fault = 'no open request';
      notifyListeners();
      return;
    }
    final decision = _decision(
      requestId: requestId,
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED,
      minutes: 0,
      nowMs: nowMs,
      note: '',
    );
    decisions.add(decision);
    _send(_decisionPayload(decision, nowMs));
    if (_localIds.contains(requestId)) {
      if (relayReachable) _applyDecision(decision, nowMs);
    } else {
      pending.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED;
    }
    notifyListeners();
  }

  void cancel({required String requestId, required int nowMs}) {
    nowMs = stampMs(nowMs);
    fault = null;
    final request = _answerable(requestId);
    if (request == null) {
      fault = 'no open request';
      notifyListeners();
      return;
    }
    final wasQueuedOnly = outbox.any(
      (payload) =>
          payload.whichKind() == AccountabilityPayload_Kind.grantRequest &&
          payload.grantRequest.id == requestId,
    );
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED;
    outbox.removeWhere(
      (payload) =>
          payload.whichKind() == AccountabilityPayload_Kind.grantRequest &&
          payload.grantRequest.id == requestId,
    );
    if (!wasQueuedOnly && _localIds.contains(requestId)) {
      final decision = _decision(
        requestId: requestId,
        status: GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED,
        minutes: 0,
        nowMs: nowMs,
        note: '',
      );
      _send(_decisionPayload(decision, nowMs));
    }
    notifyListeners();
  }

  Future<Grant?> completeOffline({
    required String requestId,
    required String typed,
    required int nowMs,
  }) async {
    nowMs = stampMs(nowMs);
    fault = null;
    if (pathAt(nowMs) != BuddyPathMode.offline) {
      fault = 'offline path is not open';
      notifyListeners();
      return null;
    }
    final request = _answerable(requestId);
    if (request == null) {
      fault = 'no open request';
      notifyListeners();
      return null;
    }
    if (isInstallRequest(request) || isLevelEdit(request)) {
      fault = isLevelEdit(request)
          ? 'offline path cannot change a level'
          : 'offline path cannot allow an install';
      notifyListeners();
      return null;
    }
    if (!_offlineShapeOk()) {
      notifyListeners();
      return null;
    }
    if (offlineWaitLeftMs(nowMs) > 0) {
      fault = 'offline wait has not finished';
      notifyListeners();
      return null;
    }
    if (typed != offlinePhrase) {
      fault = 'typed text does not match';
      notifyListeners();
      return null;
    }
    final decision = _decision(
      requestId: requestId,
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED,
      minutes: minutesPerPass,
      nowMs: nowMs,
      note: 'offline path',
    );
    decisions.add(decision);
    final grant = await _applyDecision(
      decision,
      nowMs,
      pathIds: [for (final path in stack.offline.paths) path.id],
      offlineTyped: typed,
    );
    if (grant != null) _send(_decisionPayload(decision, nowMs));
    notifyListeners();
    return grant;
  }

  void _changed() {
    notifyListeners();
  }

  void notifyChanged() => notifyListeners();

  String _nextRequestId(int nowMs) {
    _seq += 1;
    final raw = _deviceId.trim().replaceAll(RegExp(r'[^a-zA-Z0-9_-]'), '');
    final prefix = raw.isEmpty
        ? 'local'
        : (raw.length > 8 ? raw.substring(0, 8) : raw);
    final stamp = nowMs > 0 ? '$nowMs-' : '';
    return 'req-$prefix-$stamp$_seq';
  }

  GrantDecision _decision({
    required String requestId,
    required GrantRequestStatus status,
    required int minutes,
    required int nowMs,
    required String note,
  }) {
    nowMs = stampMs(nowMs);
    final targetPid = _requestPartnershipIds[requestId];
    return GrantDecision(
      requestId: requestId,
      status: status,
      approvedMinutes: minutes,
      note: note,
      decidedAtUnixMs: Int64(nowMs),
      partnershipId: targetPid != null && targetPid.isNotEmpty
          ? targetPid
          : partnership.id,
    );
  }

  AccountabilityPayload _decisionPayload(GrantDecision decision, int nowMs) {
    nowMs = stampMs(nowMs);
    return AccountabilityPayload(
      atUnixMs: Int64(nowMs),
      fromDeviceId: _deviceId,
      grantDecision: decision.deepCopy(),
    );
  }

  void _send(AccountabilityPayload payload) {
    if (payload.whichKind() == AccountabilityPayload_Kind.grantRequest) {
      _localIds.add(payload.grantRequest.id);
      _drainHeld(payload.grantRequest.id);
    }
    if (relayReachable) {
      delivered.add(payload);
    } else {
      outbox.add(payload);
    }
  }

  bool owns(String requestId) => _localIds.contains(requestId);

  void linkPartner({
    required String id,
    required String name,
    SharingPolicy? sharing,
    bool select = true,
  }) {
    final existing = partners[id];
    final nextSharing = sharing != null
        ? sharing.deepCopy()
        : existing != null
        ? carriedSharing(existing.partnership)
        : carriedSharing(_unlinkedState.partnership);
    final nextPartnership = Partnership(
      id: id,
      partnerDisplayName: name,
      status: PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE,
      sharing: nextSharing,
      safetyNumber: existing != null && existing.partnership.hasSafetyNumber()
          ? existing.partnership.safetyNumber.deepCopy()
          : _unlinkedState.partnership.hasSafetyNumber()
          ? _unlinkedState.partnership.safetyNumber.deepCopy()
          : null,
    );
    if (existing != null) {
      existing.partnership = nextPartnership;
    } else {
      partners[id] = BuddyPartnerState(partnership: nextPartnership);
    }
    if (select || _activePartnershipId.isEmpty) {
      _activePartnershipId = id;
    }
    notifyListeners();
  }

  void setSharing(SharingPolicy sharing, {String? partnershipId}) {
    final target = partnerFor(partnershipId) ?? activePartner;
    target.partnership.sharing = sharing.deepCopy();
    if (partners.isEmpty) {
      _unlinkedState.partnership.sharing = sharing.deepCopy();
    }
    notifyListeners();
  }

  void setQuorum({
    required int minApprovals,
    required List<String> partnershipIds,
  }) {
    // Matches Rust buddy_step / buddy_needed: 0 still means one.
    final quorum = minApprovals <= 0 ? 1 : minApprovals;
    for (final path in stack.paths) {
      final buddy = buddyOf(path);
      if (buddy == null) continue;
      buddy
        ..minApprovals = quorum
        ..partnershipIds.clear()
        ..partnershipIds.addAll(partnershipIds);
    }
    notifyListeners();
  }

  void applyLink({
    required bool unlinked,
    required int eligibleAtUnixMs,
    required int nowMs,
  }) {
    nowMs = stampMs(nowMs);
    partnership
      ..status = mappedStatus(
        unlinked: unlinked,
        eligibleAtUnixMs: eligibleAtUnixMs,
        nowMs: nowMs,
      )
      ..unlinkEligibleAtUnixMs = Int64(eligibleAtUnixMs);
    notifyListeners();
  }

  void confirmSafety({
    required String digits,
    required bool numbersMatch,
    String? partnershipId,
  }) {
    final target = partnerFor(partnershipId) ?? activePartner;
    target.partnership.safetyNumber = SafetyNumber(
      digits: digits,
      verified: numbersMatch,
    );
    notifyListeners();
  }

  void delay({
    required String requestId,
    required int untilMs,
    required int nowMs,
  }) {
    nowMs = stampMs(nowMs);
    fault = null;
    final request = _find(requestId);
    if (request == null || !_isWaiting(request.status)) {
      fault = 'no open request';
      notifyListeners();
      return;
    }
    final decision = _decision(
      requestId: requestId,
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED,
      minutes: 0,
      nowMs: nowMs,
      note: '',
    )..delayUntilUnixMs = Int64(untilMs);
    decisions.add(decision);
    _send(_decisionPayload(decision, nowMs));
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
    notifyListeners();
  }

  void noteFault(String message) {
    fault = message;
    notifyListeners();
  }

  /// The Ed25519 key that signed [decision], kept when the relay envelope arrived.
  void rememberSigner(GrantDecision decision, List<int> publicKey) {
    if (publicKey.length != 32) return;
    _signers[_signerKey(decision)] = Uint8List.fromList(publicKey);
    notifyListeners();
  }

  Uint8List? signerFor(GrantDecision decision) =>
      _signers[_signerKey(decision)];

  String _signerKey(GrantDecision decision) =>
      '${decision.requestId}:${decision.decidedAtUnixMs}:${decision.signature.join(',')}';

  void ingest(AccountabilityPayload payload, {String? partnershipId}) {
    final target = partnerFor(partnershipId) ?? activePartner;
    final senderName = payload.fromDeviceName.trim();
    if (payload.fromDeviceId.isNotEmpty &&
        payload.fromDeviceId != deviceId &&
        senderName.isNotEmpty) {
      target.recordDeviceName(payload.fromDeviceId, senderName);
    }
    final kind = payload.whichKind();
    final atMs = payload.atUnixMs.toInt();
    if (kind == AccountabilityPayload_Kind.grantRequest) {
      _ingestRequest(payload, target);
    } else if (kind == AccountabilityPayload_Kind.grantDecision) {
      _ingestDecision(payload.grantDecision);
    } else if (kind == AccountabilityPayload_Kind.sharingPolicy) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.applyPartnerSharing(payload.sharingPolicy, atMs)) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.status) {
      if (payload.fromDeviceId == deviceId) return;
      target.recordStatus(
        deviceId: payload.fromDeviceId,
        deviceName: senderName,
        atMs: atMs,
        snapshot: payload.status,
      );
      notifyListeners();
    } else if (kind == AccountabilityPayload_Kind.tamper) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.recordTamper(
        deviceId: payload.fromDeviceId,
        deviceName: senderName,
        record: payload.tamper,
      )) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.dailyRollup) {
      if (payload.fromDeviceId == deviceId) return;
      target.recordDailyRollup(payload.dailyRollup);
      notifyListeners();
    } else if (kind == AccountabilityPayload_Kind.insights) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.recordInsights(payload.insights, atMs)) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.block) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.recordBlock(
        deviceId: payload.fromDeviceId,
        deviceName: senderName,
        record: payload.block,
      )) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.review) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.recordReview(payload.review, atMs)) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.browsing) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.recordBrowsing(
        deviceId: payload.fromDeviceId,
        deviceName: senderName,
        record: payload.browsing,
      )) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.metrics) {
      if (payload.fromDeviceId == deviceId) return;
      if (target.recordMetrics(
        deviceId: payload.fromDeviceId,
        deviceName: senderName,
        atMs: atMs,
        snapshot: payload.metrics,
      )) {
        notifyListeners();
      }
    } else if (kind == AccountabilityPayload_Kind.profile) {
      if (payload.fromDeviceId == deviceId) return;
      final incoming = payload.profile;
      final at = incoming.updatedAtUnixMs.toInt();
      if (at > 0 && at < target.profileUpdatedAtMs) return;
      if (at > 0) target.profileUpdatedAtMs = at;
      final trimmed = incoming.displayName.trim();
      if (trimmed.isNotEmpty) {
        target.partnership.partnerDisplayName = trimmed;
      }
      if (incoming.avatarBytes.isEmpty) {
        target.avatar = null;
        target.avatarSha256 = '';
      } else {
        target.avatar = Uint8List.fromList(incoming.avatarBytes);
        target.avatarSha256 = incoming.avatarSha256;
      }
      for (final entry in incoming.deviceNames.entries) {
        target.recordDeviceName(entry.key, entry.value);
      }
      notifyListeners();
    }
  }

  void markDenied(String requestId) {
    final request = _answerable(requestId);
    if (request == null || !_localIds.contains(requestId)) return;
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED;
    fault = null;
    notifyListeners();
  }

  Future<Grant?> commitMinted({
    required String requestId,
    required int minutes,
    required int nowMs,
  }) async {
    nowMs = stampMs(nowMs);
    fault = null;
    final request = _answerable(requestId);
    if (request == null || !_localIds.contains(requestId)) {
      notifyListeners();
      return null;
    }
    final asked = request.customMinutes;
    if (minutes <= 0 || (asked > 0 && minutes > asked)) {
      fault = minutes <= 0
          ? 'approval needs minutes'
          : 'approved minutes are longer than the request';
      notifyListeners();
      return null;
    }
    if (isInstallRequest(request) || isFlowUnlock(request)) {
      return _commit(
        request,
        Grant(
          id: 'grant-${request.id}',
          scope: GrantScope(flow: FlowGrant(flowId: request.scope.flow.flowId)),
          startsAtUnixMs: Int64(nowMs),
          endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
          passedPathIds: const ['buddy'],
          reason: request.reason,
          requestId: request.id,
        ),
      );
    }
    if (isProfileUnlock(request)) {
      return _commit(
        request,
        Grant(
          id: 'grant-${request.id}',
          scope: GrantScope(
            profile: ProfileGrant(profileId: request.scope.profile.profileId),
          ),
          startsAtUnixMs: Int64(nowMs),
          endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
          passedPathIds: const ['buddy'],
          reason: request.reason,
          requestId: request.id,
        ),
      );
    }
    if (isGeneralPassRequest(request)) {
      return _commit(
        request,
        Grant(
          id: 'grant-${request.id}',
          scope: GrantScope(generalPass: request.scope.generalPass.deepCopy()),
          startsAtUnixMs: Int64(nowMs),
          endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
          passedPathIds: const ['buddy'],
          reason: request.reason,
          requestId: request.id,
        ),
      );
    }
    if (isLevelEdit(request)) {
      return _commit(
        request,
        mintedLevelEdit(
          request: request,
          minutes: minutes,
          nowMs: nowMs,
          pathIds: const ['buddy'],
        ),
      );
    }
    if (isUpstreamChange(request)) {
      return _commit(
        request,
        Grant(
          id: 'grant-${request.id}',
          scope: GrantScope(
            upstreamChange: UpstreamChangeGrant(
              upstreamId: upstreamId(request),
            ),
          ),
          startsAtUnixMs: Int64(nowMs),
          endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
          passedPathIds: const ['buddy'],
          reason: request.reason,
          requestId: request.id,
        ),
      );
    }
    return _mintNight(request, pathIds: const ['buddy'], minutes: minutes);
  }

  bool _needsPartnerProof(GrantRequest request) {
    return isInstallRequest(request) ||
        isLevelEdit(request) ||
        isUpstreamChange(request);
  }

  String _partnerProofFault(GrantRequest request) {
    if (isInstallRequest(request)) return 'a buddy has to allow this install';
    if (isUpstreamChange(request)) {
      return 'a buddy has to allow this upstream change';
    }
    return 'a buddy has to allow this level edit';
  }

  Grant _commit(GrantRequest request, Grant grant) {
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
    grants.add(grant);
    onGrant?.call(grant);
    notifyListeners();
    return grant;
  }

  void _ingestRequest(AccountabilityPayload payload, BuddyPartnerState target) {
    if (payload.fromDeviceId == deviceId) return;
    final request = payload.grantRequest.deepCopy();
    if (request.id.isEmpty || _find(request.id) != null) return;
    final devName = target.deviceLabel(
      payload.fromDeviceId,
      payload.fromDeviceName,
    );
    if (devName.isNotEmpty) {
      _requestDeviceNames[request.id] = devName;
    }
    if (target.id.isNotEmpty) {
      _requestPartnershipIds[request.id] = target.id;
    }
    requests.add(request);
    _drainHeld(request.id);
    notifyListeners();
  }

  void _ingestDecision(GrantDecision incoming) {
    final decision = incoming.deepCopy();
    if (decision.requestId.isEmpty || _known(decision)) return;
    final request = _find(decision.requestId);
    if (request == null) {
      heldDecisions.add(decision);
      notifyListeners();
      return;
    }
    decisions.add(decision);
    _syncStatusFromDecision(request, decision);
    notifyListeners();
  }

  void _syncStatusFromDecision(GrantRequest request, GrantDecision decision) {
    if (_localIds.contains(request.id)) {
      // Owned requests only transition to APPROVED/DENIED after settle() verifies
      // the partner signature. A DELAYED notice may update PENDING immediately.
      if (decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED &&
          request.status == GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING) {
        request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
      }
      return;
    }
    if (!_isWaiting(request.status)) return;
    if (decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_CANCELLED ||
        decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED ||
        decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED) {
      request.status = decision.status;
    } else if (decision.status ==
            GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED &&
        request.status == GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING) {
      request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
    }
  }

  void _drainHeld(String requestId) {
    final waiting = [
      for (final decision in heldDecisions)
        if (decision.requestId == requestId) decision,
    ];
    if (waiting.isEmpty) return;
    heldDecisions.removeWhere((decision) => decision.requestId == requestId);
    final request = _find(requestId);
    for (final decision in waiting) {
      if (!_known(decision)) {
        decisions.add(decision);
        if (request != null) _syncStatusFromDecision(request, decision);
      }
    }
  }

  bool _known(GrantDecision decision) {
    for (final item in decisions) {
      if (_sameDecision(item, decision)) return true;
    }
    for (final item in heldDecisions) {
      if (_sameDecision(item, decision)) return true;
    }
    return false;
  }

  bool _sameDecision(GrantDecision left, GrantDecision right) {
    return left.requestId == right.requestId &&
        left.status == right.status &&
        left.approvedMinutes == right.approvedMinutes &&
        left.decidedAtUnixMs == right.decidedAtUnixMs &&
        _sameBytes(left.signature, right.signature);
  }

  bool _sameBytes(List<int> left, List<int> right) {
    if (left.length != right.length) return false;
    for (var index = 0; index < left.length; index++) {
      if (left[index] != right[index]) return false;
    }
    return true;
  }

  Future<Grant?> _applyDecision(
    GrantDecision decision,
    int nowMs, {
    List<String> pathIds = const ['buddy'],
    String offlineTyped = '',
  }) async {
    nowMs = stampMs(nowMs);
    final request = _find(decision.requestId);
    if (request == null) return null;
    if (!_isWaiting(request.status)) return null;
    if (decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED) {
      request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
      return null;
    }
    if (decision.status == GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED) {
      request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_DENIED;
      return null;
    }
    if (decision.status != GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED) {
      return null;
    }
    if (isInstallRequest(request) || isFlowUnlock(request)) {
      return applyInstallGrant(request, decision, nowMs);
    }
    if (isProfileUnlock(request) || isGeneralPassRequest(request)) {
      final asked = request.customMinutes;
      var minutes = decision.approvedMinutes;
      if (minutes <= 0) minutes = asked;
      if (asked > 0 && minutes > asked) minutes = asked;
      if (minutes <= 0) {
        fault = 'approval needs minutes';
        return null;
      }
      return _commit(
        request,
        Grant(
          id: 'grant-${request.id}',
          scope: request.scope.deepCopy(),
          startsAtUnixMs: Int64(nowMs),
          endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
          passedPathIds: pathIds,
          reason: request.reason,
          requestId: request.id,
        ),
      );
    }
    if (isLevelEdit(request)) {
      return applyLevelEditGrant(request, decision, nowMs, pathIds: pathIds);
    }
    if (isUpstreamChange(request)) {
      return applyUpstreamGrant(request, decision, nowMs, pathIds: pathIds);
    }
    final asked = request.customMinutes;
    var approved = decision.approvedMinutes;
    if (approved <= 0) approved = asked;
    if (asked > 0 && approved > asked) approved = asked;
    if (approved > minutesPerPass) approved = minutesPerPass;
    if (approved <= 0) {
      fault = 'approval needs minutes';
      return null;
    }
    return _mintNight(
      request,
      pathIds: pathIds,
      offlineTyped: offlineTyped,
      minutes: approved,
    );
  }

  /// Mints a night pass through the native engine. The engine verifies the proof,
  /// the plan, the budget, and the offline wait. This method counts nothing.
  Future<Grant?> _mintNight(
    GrantRequest request, {
    required List<String> pathIds,
    String offlineTyped = '',
    int? minutes,
  }) async {
    final engine = passEngine;
    if (engine == null) {
      fault = 'the night pass engine is not running';
      notifyListeners();
      return null;
    }
    final proof = offlineTyped.isEmpty
        ? buddyProofFor(this, request)
        : Uint8List(0);
    final PassLease lease;
    try {
      lease = await engine.requestLease(
        planId: planId,
        buddyProof: proof,
        requestedMinutes: minutes ?? _askedMinutes(request),
        reason: request.reason,
        offlineTyped: offlineTyped,
      );
    } catch (error) {
      fault = _passFault(error);
      notifyListeners();
      return null;
    }
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
    final grant = Grant(
      id: lease.grantId,
      scope: GrantScope(nightPass: NightPassGrant(nightPlanId: planId)),
      startsAtUnixMs: lease.startsAtUnixMs,
      endsAtUnixMs: lease.endsAtUnixMs,
      passedPathIds: pathIds,
      reason: request.reason,
      requestId: request.id,
    );
    grants.add(grant);
    onGrant?.call(grant);
    notifyListeners();
    return grant;
  }

  int _askedMinutes(GrantRequest request) =>
      request.customMinutes > 0 ? request.customMinutes : minutesPerPass;

  String _passFault(Object error) {
    final text = error is PlatformException
        ? (error.message ?? error.code)
        : '$error';
    for (final entry in _passFaults.entries) {
      if (text.contains(entry.key)) return entry.value;
    }
    return 'the night pass was refused';
  }

  bool _offlineShapeOk() {
    final problem = offlineShapeFault(stack);
    if (problem == null) return true;
    fault = problem;
    return false;
  }

  bool _isWaiting(GrantRequestStatus status) {
    return status == GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING ||
        status == GrantRequestStatus.GRANT_REQUEST_STATUS_DELAYED;
  }

  GrantRequest? _answerable(String requestId) {
    final request = _find(requestId);
    if (request == null || !_isWaiting(request.status)) return null;
    return request;
  }

  GrantRequest? _find(String requestId) {
    for (final request in requests) {
      if (request.id == requestId) return request;
    }
    return null;
  }
}

/// Refusal tokens from the native pass engine, as the user reads them.
const _passFaults = {
  'no_approval': 'the buddy approval did not verify',
  'already_used': 'that approval already made a pass',
  'wrong_plan': 'that approval is for another night',
  'budget': 'that is past the night pass budget',
  'dead_window': 'the next pass is not open yet',
  'no_passes': 'no night passes left',
  'night_off': 'night is off',
  'no_clock': 'the trusted clock is not set yet',
  'no_plan': 'there is no saved night plan',
  'no_offline': 'the offline path is not set',
  'offline_shape': 'the offline path must be a wait and typed text',
  'relay_up': 'the relay is up',
  'offline_not_open': 'the offline path is not open',
  'offline_wait': 'offline wait has not finished',
  'wrong_typed': 'typed text does not match',
  'minutes': 'approval needs minutes',
};
