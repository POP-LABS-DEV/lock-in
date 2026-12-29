part of 'ledger.dart';

const installAskedMinutes = 15;

String installFlowId(String appId) => 'install:${appId.trim()}';

extension InstallBuddy on BuddyLedger {
  bool isInstallRequest(GrantRequest request) {
    return request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.flow &&
        request.scope.flow.flowId.startsWith('install:');
  }

  bool isFlowUnlock(GrantRequest request) {
    return request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.flow &&
        !request.scope.flow.flowId.startsWith('install:');
  }

  bool isProfileUnlock(GrantRequest request) {
    return request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.profile;
  }

  bool isGeneralPassRequest(GrantRequest request) {
    return request.hasScope() &&
        request.scope.whichKind() == GrantScope_Kind.generalPass;
  }

  String generalPassTargetOf(GrantRequest request) {
    if (!isGeneralPassRequest(request)) return '';
    final gp = request.scope.generalPass;
    if (gp.domain.isNotEmpty) return gp.domain;
    return gp.packageName;
  }

  String installAppOf(GrantRequest request) {
    final flowId = request.scope.flow.flowId;
    const prefix = 'install:';
    if (flowId.startsWith(prefix)) return flowId.substring(prefix.length);
    return flowId;
  }

  String pendingTitle(GrantRequest request) {
    if (isInstallRequest(request)) {
      return 'Install waiting: ${installAppOf(request)}';
    }
    if (isFlowUnlock(request)) {
      final label = scopeTitleForRequest(request.id);
      return 'Rule unlock: ${label.isNotEmpty ? label : request.scope.flow.flowId}';
    }
    if (isProfileUnlock(request)) {
      final label = scopeTitleForRequest(request.id);
      return 'Profile unlock: ${label.isNotEmpty ? label : request.scope.profile.profileId}';
    }
    if (isGeneralPassRequest(request)) {
      final target = generalPassTargetOf(request);
      return 'Unlock waiting: ${target.isNotEmpty ? target : 'App or website'}';
    }
    if (isLevelEdit(request)) {
      return 'Protection edit: ${editKind(request)}';
    }
    return request.reason.trim().isNotEmpty
        ? 'Night pass waiting: ${request.reason.trim()}'
        : 'Night pass waiting';
  }

  Grant? allowInstallAlone(String appId) {
    fault = appId.trim().isEmpty
        ? 'an install needs an app'
        : 'a buddy has to allow this install';
    _changed();
    return null;
  }

  GrantRequest? requestInstall({
    required String appId,
    required String reason,
    required int nowMs,
  }) {
    fault = null;
    final at = stampMs(nowMs);
    final id = appId.trim();
    if (id.isEmpty) {
      fault = 'an install needs an app';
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
    final trimmed = reason.trim();
    if (trimmed.isEmpty) {
      fault = 'a request needs a reason';
      _changed();
      return null;
    }
    final request = GrantRequest(
      id: _nextRequestId(at),
      scope: GrantScope(flow: FlowGrant(flowId: installFlowId(id))),
      reason: trimmed,
      length: GrantLength.GRANT_LENGTH_CUSTOM,
      customMinutes: installAskedMinutes,
      requestedAtUnixMs: Int64(at),
      status: GrantRequestStatus.GRANT_REQUEST_STATUS_PENDING,
    );
    requests.add(request);
    _send(
      AccountabilityPayload(
        atUnixMs: Int64(at),
        fromDeviceId: _deviceId,
        grantRequest: request.deepCopy(),
      ),
    );
    _changed();
    return request;
  }

  Grant? applyInstallGrant(
    GrantRequest request,
    GrantDecision decision,
    int nowMs,
  ) {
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
    final at = stampMs(nowMs);
    final grant = Grant(
      id: 'grant-${request.id}',
      scope: GrantScope(flow: FlowGrant(flowId: request.scope.flow.flowId)),
      startsAtUnixMs: Int64(at),
      endsAtUnixMs: Int64(at + minutes * _minuteMs),
      passedPathIds: const ['buddy'],
      reason: request.reason,
      requestId: request.id,
    );
    request.status = GrantRequestStatus.GRANT_REQUEST_STATUS_APPROVED;
    grants.add(grant);
    onGrant?.call(grant);
    return grant;
  }
}
