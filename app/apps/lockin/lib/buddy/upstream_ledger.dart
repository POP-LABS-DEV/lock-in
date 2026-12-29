part of 'ledger.dart';

const _upstreamPrefix = 'Allow a change to tunnel ';

extension UpstreamBuddy on BuddyLedger {
  bool isUpstreamChange(GrantRequest request) {
    return request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.upstreamChange;
  }

  String upstreamId(GrantRequest request) {
    if (!isUpstreamChange(request)) return '';
    return request.scope.upstreamChange.upstreamId;
  }

  GrantRequest? requestUpstreamChange({
    required String tunnelId,
    required int nowMs,
  }) {
    fault = null;
    final id = tunnelId.trim();
    if (id.isEmpty) {
      fault = 'an upstream change needs a tunnel';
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
      scope: GrantScope(upstreamChange: UpstreamChangeGrant(upstreamId: id)),
      reason: '$_upstreamPrefix$id.',
      length: GrantLength.GRANT_LENGTH_CUSTOM,
      customMinutes: levelEditMinutes,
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
    _changed();
    return request;
  }

  Grant? applyUpstreamGrant(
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
    final grant = Grant(
      id: 'grant-${request.id}',
      scope: GrantScope(
        upstreamChange: UpstreamChangeGrant(upstreamId: upstreamId(request)),
      ),
      startsAtUnixMs: Int64(nowMs),
      endsAtUnixMs: Int64(nowMs + minutes * _minuteMs),
      passedPathIds: pathIds,
      reason: request.reason,
      requestId: request.id,
    );
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
    grants.add(grant);
    onGrant?.call(grant);
    return grant;
  }
}
