part of 'ledger.dart';

const levelEditMinutes = 30;

const _levelEditPrefix = 'Allow a change to ';

String levelEditSentence(String kind) => '$_levelEditPrefix$kind.';

String? kindFromLevelEditReason(String reason) {
  if (!reason.startsWith(_levelEditPrefix) || !reason.endsWith('.')) {
    return null;
  }
  final kind = reason.substring(_levelEditPrefix.length, reason.length - 1);
  if (kind.isEmpty) return null;
  return kind;
}

extension LevelEditBuddy on BuddyLedger {
  bool isLevelEdit(GrantRequest request) {
    return request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.levelEdit;
  }

  String editKind(GrantRequest request) {
    final saved = _editKinds[request.id];
    if (saved != null && saved.isNotEmpty) return saved;
    return kindFromLevelEditReason(request.reason) ?? '';
  }

  GrantRequest? requestLevelEdit({required String kind, required int nowMs}) {
    fault = null;
    final trimmed = kind.trim();
    if (trimmed.isEmpty) {
      fault = 'a level edit needs a kind';
      _changed();
      return null;
    }
    if (partnership.status != PartnershipStatus.PARTNERSHIP_STATUS_ACTIVE) {
      fault = 'buddy is not linked';
      _changed();
      return null;
    }
    if (openRequest != null) {
      fault = 'a request is already open';
      _changed();
      return null;
    }
    final request = GrantRequest(
      id: _nextRequestId(nowMs),
      scope: GrantScope(levelEdit: LevelEditGrant()),
      reason: levelEditSentence(trimmed),
      length: GrantLength.GRANT_LENGTH_CUSTOM,
      customMinutes: levelEditMinutes,
      requestedAtUnixMs: Int64(nowMs),
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING,
    );
    _editKinds[request.id] = trimmed;
    requests.add(request);
    _send(
      AccountabilityPayload(
        atUnixMs: Int64(nowMs),
        fromDeviceId: _deviceId,
        grantRequest: request.deepCopy(),
      ),
    );
    _changed();
    return request;
  }

  Grant? applyLevelEditGrant(
    GrantRequest request,
    GrantDecision decision,
    int nowMs, {
    List<String> pathIds = const ['buddy'],
  }) {
    final approvals = decisions
        .where(
          (item) =>
              item.requestId == request.id &&
              item.status == GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED,
        )
        .length;
    if (approvals < neededApprovals(stack)) return null;
    final asked = request.customMinutes;
    var minutes = decision.approvedMinutes;
    if (minutes <= 0) minutes = asked;
    if (asked > 0 && minutes > asked) minutes = asked;
    if (minutes <= 0) {
      fault = 'approval needs minutes';
      return null;
    }
    final grant = mintedLevelEdit(
      request: request,
      minutes: minutes,
      nowMs: nowMs,
      pathIds: pathIds,
    );
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
    grants.add(grant);
    onGrant?.call(grant);
    return grant;
  }
}

Grant mintedLevelEdit({
  required GrantRequest request,
  required int minutes,
  required int nowMs,
  required List<String> pathIds,
}) {
  return Grant(
    id: 'grant-${request.id}',
    scope: GrantScope(levelEdit: LevelEditGrant()),
    startsAtUnixMs: Int64(nowMs),
    endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
    passedPathIds: pathIds,
    reason: request.reason,
    requestId: request.id,
  );
}
