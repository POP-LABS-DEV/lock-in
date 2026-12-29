import 'package:flutter/services.dart';

import '../enforcer_api.g.dart';

/// Fail-closed [EnforcerApi] for hosts with no enforcer plugin.
///
/// Every call throws. Unknown hosts must not fall through to the Android
/// Pigeon channel.
class FailClosedEnforcerApi implements EnforcerApi {
  FailClosedEnforcerApi({required this.reason});

  final String reason;

  @override
  // ignore: non_constant_identifier_names
  BinaryMessenger? get pigeonVar_binaryMessenger => null;

  @override
  // ignore: non_constant_identifier_names
  String get pigeonVar_messageChannelSuffix => '';

  Future<T> _fail<T>() async {
    throw PlatformException(code: 'unimplemented', message: reason);
  }

  @override
  Future<String> coreVersion() => _fail();

  @override
  Future<Uint8List> evaluate(
    Uint8List bundle,
    Uint8List context,
    Uint8List event,
  ) => _fail();

  @override
  Future<Uint8List> applyFlow(Uint8List flow, bool remove) => _fail();

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) => _fail();

  @override
  Future<Uint8List> readBundle() => _fail();

  @override
  Future<Uint8List> readPendingEdits() => _fail();

  @override
  Future<void> writeBundle(Uint8List bundle) => _fail();

  @override
  Future<Uint8List> applyNight(Uint8List plan) => _fail();

  @override
  Future<Uint8List> applyAlarms(Uint8List plans) => _fail();

  @override
  Future<Uint8List> readAlarms() => _fail();

  @override
  Future<int> disableAlarm(String planId, AlarmUnlockProof proof) => _fail();

  @override
  Future<String> addAlarmSound(Uint8List bytes, String ext, String name) =>
      _fail();

  @override
  Future<void> removeAlarmSound(String uuid) => _fail();

  @override
  Future<List<AlarmSoundOption>> listAlarmSounds() => _fail();

  @override
  Future<void> previewAlarm(String soundId, int volumePercent) => _fail();

  @override
  Future<void> stopAlarmPreview() => _fail();

  @override
  Future<Uint8List> commitment() => _fail();

  @override
  Future<Uint8List> raiseCommitment(String toLevelId, int nowUnixMs) => _fail();

  @override
  Future<Uint8List> requestLower(String toLevelId, int nowUnixMs) => _fail();

  @override
  Future<Uint8List> completeLower(int nowUnixMs) => _fail();

  @override
  Future<Uint8List> turnOnProtection(
    String passphrase,
    String sentence,
    bool buddy,
    int delayMinutes,
    int nowUnixMs,
    String trustedSecret,
    int typedLength,
    int utcOffsetMinutes,
    int passphraseWindowStart,
    int passphraseWindowEnd,
    int passphraseWindowDays,
    int buddyWindowStart,
    int buddyWindowEnd,
    int buddyWindowDays,
  ) => _fail();

  @override
  Future<bool> checkPassphrase(
    String passphrase,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  ) => _fail();

  @override
  Future<bool> checkSentence(
    String sentence,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  ) => _fail();

  @override
  Future<bool> checkTrustedSecret(
    String secret,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  ) => _fail();

  @override
  Future<String> typedChallenge() => _fail();

  @override
  Future<String> decommissionTypedChallenge() => _fail();

  @override
  Future<bool> checkTyped(String typed, int nowUnixMs) => _fail();

  @override
  Future<bool> checkBuddy(
    Uint8List proof,
    int nowUnixMs,
    int utcOffsetMinutes,
  ) => _fail();

  @override
  Future<Uint8List> turnOnProtectionWays(Uint8List plan, int nowUnixMs) =>
      _fail();

  @override
  Future<Uint8List> scheduleProtection(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<Uint8List> rescheduleProtection(int activateAtUnixMs, int nowUnixMs) =>
      _fail();

  @override
  Future<Uint8List> cancelScheduledProtection(int nowUnixMs) => _fail();

  @override
  Future<Uint8List> turnOnProtectionRoute(
    String passphrase,
    String sentence,
    bool buddy,
    int waitMinutes,
    int nowUnixMs,
    String trustedSecret,
    bool alone,
    int typedLength,
  ) => _fail();

  @override
  Future<Uint8List> requestProtectionOff(
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs,
    String trustedSecret,
    String typed,
    int utcOffsetMinutes,
    String routeId,
  ) => _fail();

  @override
  Future<void> noteRelay(bool reachable, int nowUnixMs) => _fail();

  @override
  Future<int> relayLostAt() => _fail();

  @override
  Future<Uint8List> screenStatus() => _fail();

  @override
  Future<Uint8List> tampers(int sinceMs) => _fail();

  @override
  Future<Uint8List> applyProfile(Uint8List profile, bool remove) => _fail();

  @override
  Future<Uint8List> applySettings(Uint8List settings) => _fail();

  @override
  Future<Uint8List> applyHoldInstalls(
    bool hold,
    Uint8List grant,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<Uint8List> applyProtectAppOverwrite(bool protect, int nowUnixMs) =>
      _fail();

  @override
  Future<Uint8List> applyBlockBrowserVpnExtensions(bool block, int nowUnixMs) =>
      _fail();

  @override
  Future<Uint8List> applyAppClassification(
    String appId,
    List<String> categories,
    bool block,
    int nowUnixMs,
    List<String> serviceIds,
  ) => _fail();

  @override
  Future<List<String>> unclassifiedHolds() => _fail();

  @override
  Future<Uint8List> releaseHeldApp(
    String appId,
    String category,
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs,
    String trustedSecret,
    int utcOffsetMinutes,
    String routeId,
    String typed,
  ) => _fail();

  @override
  Future<Uint8List> releaseHeldNfc(
    String appId,
    String category,
    Uint8List payload,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<Uint8List> releaseHeldQr(
    String appId,
    String category,
    String payload,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<Uint8List> applyWebConfig(Uint8List config) => _fail();

  @override
  Future<Uint8List> readNightRuntime() => _fail();

  @override
  Future<Uint8List> nightStatus() => _fail();

  @override
  Future<int> disarmNight(AlarmUnlockProof proof) => _fail();

  @override
  Future<void> recordGrant(Uint8List grant) => _fail();

  @override
  Future<Uint8List> passCheckEligibility(String planId) => _fail();

  @override
  Future<Uint8List> passRequestLease(
    String planId,
    Uint8List buddyProof,
    String offlineTyped,
    int requestedMinutes,
    String reason,
  ) => _fail();

  @override
  Future<List<Uint8List>> passActiveLeases() => _fail();

  @override
  Future<void> storeShieldLease(Uint8List grant) => _fail();

  @override
  Future<void> noteBlockAnswer(String id, String why) => _fail();

  @override
  Future<Uint8List> readActivity() => _fail();

  @override
  Future<void> writeReflection(String text) => _fail();

  @override
  Future<Uint8List> installExtension(Uint8List manifest, Uint8List config) =>
      _fail();

  @override
  Future<void> requestHealthConnectAccess() => _fail();

  @override
  Future<Uint8List> downloadProtectionQueue() => _fail();

  @override
  Future<void> refreshDownloadProtection() => _fail();

  @override
  Future<void> requestDownloadProtectionAccess() => _fail();

  @override
  Future<void> clearDownloadProtectionItem(String id) => _fail();

  @override
  Future<void> quarantineDownloadProtectionItem(String id) => _fail();

  @override
  Future<List<CalendarRow>> listCalendars() => _fail();

  @override
  Future<CalendarDaySummary> calendarDaySummary(int nowUnixMs) => _fail();

  @override
  Future<void> writeCalendarEntry(
    int startMs,
    int endMs,
    String title,
    String note,
    String eventId,
  ) => _fail();

  @override
  Future<void> requestCalendarAccess() => _fail();

  @override
  Future<void> refreshCalendar() => _fail();

  @override
  Future<Uint8List> removeExtension(String extensionId) => _fail();

  @override
  Future<bool> hasBundledExtension() => _fail();

  @override
  Future<String> exportBundledExtension() => _fail();

  @override
  Future<bool> openBundledExtension(String appId) => _fail();

  @override
  Future<Uint8List> getBrowserRegistrations() => _fail();

  @override
  Future<Uint8List> getExtensionCapabilities(String appId) => _fail();

  @override
  Future<void> requestCapabilityReport(String appId) => _fail();

  @override
  Future<void> requestSiteListSync() => _fail();

  @override
  Future<Uint8List> freshNfcPayload() => _fail();

  @override
  Future<Uint8List> commitNfcKey(Uint8List payload, int nowUnixMs) => _fail();

  @override
  Future<Uint8List> presentNfcKey(Uint8List payload, int nowUnixMs) => _fail();

  @override
  Future<String> mintQrText() => _fail();

  @override
  Future<Uint8List> commitQrKey(String payload, int nowUnixMs) => _fail();

  @override
  Future<Uint8List> presentQrKey(String payload, int nowUnixMs) => _fail();

  @override
  Future<int> requestDecommission(AlarmUnlockProof proof) => _fail();

  @override
  Future<int> verifyStoredBarrier(AlarmUnlockProof proof) => _fail();

  @override
  Future<int> requestDecommissionLayered(
    AlarmUnlockProof proof,
    AlarmUnlockProof? extraProof,
  ) => _fail();

  @override
  Future<Uint8List> saveDecommissionProtectionPlan(
    Uint8List plan,
    bool clear,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<Uint8List> scheduleRearm(
    String entity,
    String entityId,
    String field,
    int rearmAtUnixMs,
    String label,
  ) => _fail();

  @override
  Future<Uint8List> cancelRearm(String id) => _fail();

  @override
  Future<Uint8List> applyDueRearms(int nowUnixMs) => _fail();

  @override
  Future<Uint8List> cancelDecommission() => _fail();

  @override
  Future<bool> applyEmergency(Uint8List signedReset) => _fail();

  @override
  Future<Uint8List> insertLevel(String id, String title, String summary) =>
      _fail();

  @override
  Future<Uint8List> renameLevel(String id, String title, String summary) =>
      _fail();

  @override
  Future<Uint8List> reorderLevels(List<String> levelIds) => _fail();

  @override
  Future<Uint8List> deleteLevel(String id) => _fail();

  @override
  Future<Uint8List> requestProtectionOffToward(
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs,
    String trustedSecret,
    String typed,
    int utcOffsetMinutes,
    String routeId,
    String targetLevelId,
  ) => _fail();

  @override
  Future<Uint8List> presentNfcKeyToward(
    Uint8List payload,
    int nowUnixMs,
    String targetLevelId,
  ) => _fail();

  @override
  Future<Uint8List> presentQrKeyToward(
    String payload,
    int nowUnixMs,
    String targetLevelId,
  ) => _fail();

  @override
  Future<String> completeEdit(
    String editId,
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs,
    String trustedSecret,
    String typed,
    int utcOffsetMinutes,
    String routeId,
  ) => _fail();

  @override
  Future<String> beginBuddyUnlink(int nowUnixMs) => _fail();

  @override
  Future<String> beginBuddyBrowsingOff(int nowUnixMs) => _fail();

  @override
  Future<Uint8List> readAppProfiles() => _fail();

  @override
  Future<Uint8List> saveAppList(Uint8List listBytes, int nowUnixMs) => _fail();

  @override
  Future<Uint8List> deleteAppList(String listId, int nowUnixMs) => _fail();

  @override
  Future<Uint8List> saveStrikePolicy(Uint8List policyBytes, int nowUnixMs) =>
      _fail();

  @override
  Future<String> commitOpenApp(
    String packageId,
    String label,
    bool include,
    bool defaultApp,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<String> commitAllowedHosts(
    Uint8List addHosts,
    Uint8List removeHosts,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<Uint8List> activeBlocks() => _fail();

  @override
  Future<String> commitBlockReleases(
    Uint8List batch,
    int nowUnixMs,
    int utcOffsetMinutes,
  ) => _fail();

  @override
  Future<List<Uint8List>> blockReleaseGrants(int nowUnixMs) => _fail();

  @override
  Future<void> adoptBlockReleases(Uint8List runtimeState, int nowUnixMs) =>
      _fail();

  @override
  Future<void> revokeBlockReleases(List<String> grantIds, int nowUnixMs) =>
      _fail();

  @override
  Future<List<String>> blockReleaseRevokedIds(int nowUnixMs) => _fail();

  @override
  Future<String> cancelEdit(String editId) => _fail();

  @override
  Future<String> completeEditNfc(
    String editId,
    Uint8List payload,
    int nowUnixMs,
  ) => _fail();

  @override
  Future<String> completeEditQr(String editId, String payload, int nowUnixMs) =>
      _fail();

  @override
  Future<List<Uint8List>> readOutbox(String sinceId, int limit) => _fail();

  @override
  Future<int> acknowledgeOutbox(List<String> eventIds) => _fail();

  @override
  Future<bool> markBuddyOutboxDispatched(String id, String partnershipId) =>
      _fail();

  @override
  Future<List<Uint8List>> readBuddyOutbox(String partnershipId, int limit) =>
      _fail();

  @override
  Future<Uint8List> readRuntime() => _fail();

  @override
  Future<String> enqueueBuddyBlock(Uint8List verdict, Uint8List block) =>
      _fail();

  @override
  Future<List<UnsupportedBrowserRow>> unsupportedBrowsers() => _fail();

  @override
  Future<void> forgetUnsupportedBrowser(String appId, int nowUnixMs) => _fail();

  @override
  Future<int> adultFlagDebugCount() => _fail();

  @override
  Future<void> clearAdultFlagDebug() => _fail();

  @override
  Future<void> rememberDrivingLiveLimit(
    double latitude,
    double longitude,
    int limitKmh,
  ) => _fail();

  @override
  Future<void> refreshDriving() => _fail();

  @override
  Future<Uint8List> powerSnapshot(int windowHours) => _fail();

  @override
  Future<Uint8List> applyLocalPowerPrefs(Uint8List prefs) => _fail();

  @override
  Future<void> resetPowerLedger() => _fail();

  @override
  Future<List<Uint8List>> currentSignals() => _fail();

  @override
  Future<List<Uint8List>> currentUsageCounters() => _fail();

  @override
  Future<String> deviceModelName() => _fail();

  @override
  Future<bool> isSuspectedNsfwHost(String host) => _fail();
}
