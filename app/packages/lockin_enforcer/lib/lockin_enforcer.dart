import 'dart:typed_data';

import 'package:lockin_proto/lockin_proto.dart';

import 'src/enforcer_api.g.dart';
import 'src/linux/linux_enforcer_api.dart';
import 'src/macos/macos_enforcer_api.dart';

export 'src/enforcer_api.g.dart'
    show
        AlarmSoundOption,
        AlarmUnlockProof,
        CalendarDaySummary,
        CalendarEntry,
        CalendarGapSpan,
        CalendarPlanSuggestion,
        CalendarRow,
        EnforcerApi,
        EnforcerEvents,
        UnsupportedBrowserRow;
export 'src/desktop_daemon_client.dart' show DesktopDaemonClient;
export 'src/linux/daemon_client.dart'
    show LinuxDaemonClient, LockinEnforcerLinux;
export 'src/darwin/fail_closed_enforcer_api.dart' show FailClosedEnforcerApi;
export 'src/host_platform.dart'
    show
        debugAndroidOverride,
        debugIOSOverride,
        debugLinuxDesktopOverride,
        debugMacDesktopOverride,
        debugMacOSOverride,
        isAndroidHost,
        isDesktopHost,
        isIOSHost,
        isLinuxDesktop,
        isMacDesktop,
        isMacOSHost;
export 'src/linux/linux_enforcer_api.dart'
    show LinuxEnforcerApi, defaultEnforcerApi;
export 'src/macos/macos_daemon_client.dart'
    show LockinEnforcerMacos, MacDaemonClient;
export 'src/macos/macos_enforcer_api.dart' show MacEnforcerApi;

class Enforcer {
  Enforcer({EnforcerApi? api}) : _api = api ?? defaultEnforcerApi();

  final EnforcerApi _api;

  Future<String> coreVersion() => _api.coreVersion();

  Future<Verdict> evaluate(
    PolicyBundle bundle,
    EvalContext context,
    Event event,
  ) async {
    final encoded = await _api.evaluate(
      bundle.writeToBuffer(),
      context.writeToBuffer(),
      event.writeToBuffer(),
    );
    return Verdict.fromBuffer(encoded);
  }

  /// Writes one flow into the policy bundle and returns the bundle evaluate reads next.
  Future<PolicyBundle> applyFlow(Flow flow, {bool remove = false}) async {
    final encoded = await _api.applyFlow(flow.writeToBuffer(), remove);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// SimulationResult bytes. Does not write the policy store.
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) {
    return _api.previewNow(bundle, request);
  }

  Future<PolicyBundle> readBundle() async {
    final encoded = await _api.readBundle();
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Encoded [PendingEdits]. Empty when nothing is queued.
  Future<Uint8List> readPendingEdits() => _api.readPendingEdits();

  Future<void> writeBundle(PolicyBundle bundle) async {
    await _api.writeBundle(bundle.writeToBuffer());
  }

  Future<PolicyBundle> applyProfile(
    Profile profile, {
    bool remove = false,
  }) async {
    final encoded = await _api.applyProfile(profile.writeToBuffer(), remove);
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<PolicyBundle> applySettings(LockinSettings settings) async {
    final encoded = await _api.applySettings(settings.writeToBuffer());
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Replaces lockin.builtin.web. One config carries interception, the browser, and web views.
  Future<PolicyBundle> applyWebConfig(WebConfig config) async {
    final encoded = await _api.applyWebConfig(config.writeToBuffer());
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Asks the phone to download subscribed lists and FMHY on its own thread.
  Future<void> requestSiteListSync() => _api.requestSiteListSync();

  /// Sets freeze_installs on the active level. Empty [grant] is no grant.
  Future<PolicyBundle> applyHoldInstalls(
    bool hold,
    Uint8List grant,
    int nowUnixMs,
  ) async {
    final encoded = await _api.applyHoldInstalls(hold, grant, nowUnixMs);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Sets protect_app_overwrite on the active level.
  Future<PolicyBundle> applyProtectAppOverwrite(
    bool protect,
    int nowUnixMs,
  ) async {
    final encoded = await _api.applyProtectAppOverwrite(protect, nowUnixMs);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Sets block_browser_vpn_extensions on the active level.
  Future<PolicyBundle> applyBlockBrowserVpnExtensions(
    bool block,
    int nowUnixMs,
  ) async {
    final encoded = await _api.applyBlockBrowserVpnExtensions(block, nowUnixMs);
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<PolicyBundle> applyAppClassification(
    String appId,
    List<String> categories,
    bool block,
    int nowUnixMs, [
    List<String> serviceIds = const [],
  ]) async {
    final encoded = await _api.applyAppClassification(
      appId,
      categories,
      block,
      nowUnixMs,
      serviceIds,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<List<String>> unclassifiedHolds() => _api.unclassifiedHolds();

  Future<PolicyBundle> releaseHeldApp({
    required String appId,
    required String category,
    required String passphrase,
    required String sentence,
    required Uint8List grant,
    required bool buddyLinked,
    required int nowUnixMs,
    String trustedSecret = '',
    int utcOffsetMinutes = 0,
    String routeId = '',
    String typed = '',
  }) async {
    final encoded = await _api.releaseHeldApp(
      appId,
      category,
      passphrase,
      sentence,
      grant,
      buddyLinked,
      nowUnixMs,
      trustedSecret,
      utcOffsetMinutes,
      routeId,
      typed,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<PolicyBundle> releaseHeldNfc({
    required String appId,
    required String category,
    required Uint8List payload,
    required int nowUnixMs,
  }) async {
    final encoded = await _api.releaseHeldNfc(
      appId,
      category,
      payload,
      nowUnixMs,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<PolicyBundle> releaseHeldQr({
    required String appId,
    required String category,
    required String payload,
    required int nowUnixMs,
  }) async {
    final encoded = await _api.releaseHeldQr(
      appId,
      category,
      payload,
      nowUnixMs,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<PolicyBundle> applyNight(NightPlan plan) async {
    final encoded = await _api.applyNight(plan.writeToBuffer());
    return PolicyBundle.fromBuffer(encoded);
  }

  Future<NightStatus> nightStatus() async =>
      NightStatus.fromBuffer(await _api.nightStatus());

  /// Ends tonight after [proof] passes Device Protection.
  ///
  /// Returns the minutes still to wait. 0 means tonight is ended. A refusal
  /// throws and leaves Night on.
  Future<int> disarmNight(AlarmUnlockProof proof) => _api.disarmNight(proof);

  /// Night pass grants beside the bundle. Empty bytes are no grants.
  Future<NightRuntime> readNightRuntime() async {
    final encoded = await _api.readNightRuntime();
    if (encoded.isEmpty) return NightRuntime();
    return NightRuntime.fromBuffer(encoded);
  }

  /// Night pass eligibility for [planId] at the trusted clock.
  Future<PassEligibility> passCheckEligibility(String planId) async {
    return PassEligibility.fromBuffer(await _api.passCheckEligibility(planId));
  }

  /// Mints a night pass lease. [buddyProof] is a signed proof. With no proof, the
  /// offline path needs [offlineTyped]. Throws a PlatformException when refused.
  Future<PassLease> passRequestLease({
    required String planId,
    required Uint8List buddyProof,
    required int requestedMinutes,
    required String reason,
    String offlineTyped = '',
  }) async {
    final encoded = await _api.passRequestLease(
      planId,
      buddyProof,
      offlineTyped,
      requestedMinutes,
      reason,
    );
    return PassLease.fromBuffer(encoded);
  }

  /// Every night pass active at the trusted clock.
  Future<List<PassLease>> passActiveLeases() async {
    final encoded = await _api.passActiveLeases();
    return [for (final bytes in encoded) PassLease.fromBuffer(bytes)];
  }

  Future<AlarmPlans> applyAlarms(AlarmPlans plans) async {
    final encoded = await _api.applyAlarms(plans.writeToBuffer());
    return AlarmPlans.fromBuffer(encoded);
  }

  /// Alarm plans saved beside the bundle. Empty bytes are an empty list.
  Future<AlarmPlans> readAlarms() async {
    final encoded = await _api.readAlarms();
    if (encoded.isEmpty) return AlarmPlans();
    return AlarmPlans.fromBuffer(encoded);
  }

  /// Marks one alarm disarmed after its unlock barrier passes and cancels its
  /// clock. Returns the minutes still to wait; 0 means it is disarmed.
  /// A refusal is a PlatformException and leaves the alarm ringing.
  Future<int> disableAlarm(String planId, AlarmUnlockProof proof) {
    return _api.disableAlarm(planId, proof);
  }

  /// The user's sounds, by uuid. The copy lives in the app's private store, so
  /// deleting the picked file cannot bypass the alarm.
  Future<List<AlarmSoundOption>> listAlarmSounds() => _api.listAlarmSounds();

  /// Plays [soundId] at [volumePercent] on the alarm stream. Empty [soundId] is
  /// the default tone. A second call replaces the preview. 0 is full volume.
  Future<void> previewAlarm(String soundId, int volumePercent) {
    return _api.previewAlarm(soundId, volumePercent);
  }

  /// Stops [previewAlarm]. A ringing alarm keeps going.
  Future<void> stopAlarmPreview() => _api.stopAlarmPreview();

  /// Copies [bytes] into the private store and returns its uuid. The file has to
  /// decode, so a broken pick is refused before it is kept.
  Future<String> addAlarmSound(
    Uint8List bytes, {
    required String ext,
    required String name,
  }) {
    return _api.addAlarmSound(bytes, ext, name);
  }

  /// Drops a stored copy. Alarms using it fall back to the default tone.
  Future<void> removeAlarmSound(String uuid) {
    return _api.removeAlarmSound(uuid);
  }

  Future<Commitment> commitment() async {
    final encoded = await _api.commitment();
    return Commitment.fromBuffer(encoded);
  }

  Future<Commitment> raiseCommitment(String toLevelId, int nowUnixMs) async {
    final encoded = await _api.raiseCommitment(toLevelId, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  Future<Commitment> requestLower(String toLevelId, int nowUnixMs) async {
    final encoded = await _api.requestLower(toLevelId, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  Future<Commitment> completeLower(int nowUnixMs) async {
    final encoded = await _api.completeLower(nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  /// Raises to the device lock with this unlock. An empty [passphrase] adds none.
  /// An empty [sentence] adds no phrase path. An empty [trustedSecret] adds none.
  /// [typedLength] 0 adds no random line.
  Future<Commitment> turnOnProtection({
    required String passphrase,
    required bool buddy,
    required int delayMinutes,
    required int nowUnixMs,
    String sentence = '',
    String trustedSecret = '',
    int typedLength = 0,
    int utcOffsetMinutes = 0,
    int passphraseWindowStart = -1,
    int passphraseWindowEnd = 0,
    int passphraseWindowDays = 0,
    int buddyWindowStart = -1,
    int buddyWindowEnd = 0,
    int buddyWindowDays = 0,
  }) async {
    final encoded = await _api.turnOnProtection(
      passphrase,
      sentence,
      buddy,
      delayMinutes,
      nowUnixMs,
      trustedSecret,
      typedLength,
      utcOffsetMinutes,
      passphraseWindowStart,
      passphraseWindowEnd,
      passphraseWindowDays,
      buddyWindowStart,
      buddyWindowEnd,
      buddyWindowDays,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// One route whose last step is a wait. [alone] stores only that wait.
  /// The level delay stays 0.
  Future<Commitment> turnOnProtectionRoute({
    required String passphrase,
    required bool buddy,
    required int waitMinutes,
    required int nowUnixMs,
    required bool alone,
    String sentence = '',
    String trustedSecret = '',
    int typedLength = 0,
  }) async {
    final encoded = await _api.turnOnProtectionRoute(
      passphrase,
      sentence,
      buddy,
      waitMinutes,
      nowUnixMs,
      trustedSecret,
      alone,
      typedLength,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// Several routes from a ProtectionUnlockPlan. The level delay waits after
  /// whichever route passes.
  Future<Commitment> turnOnProtectionWays(Uint8List plan, int nowUnixMs) async {
    final encoded = await _api.turnOnProtectionWays(plan, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  /// Stores a turn-on for [activateAtUnixMs] and leaves protection off.
  Future<Commitment> scheduleProtection({
    required Uint8List plan,
    required int activateAtUnixMs,
    required int nowUnixMs,
  }) async {
    final encoded = await _api.scheduleProtection(
      plan,
      activateAtUnixMs,
      nowUnixMs,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// Moves a waiting turn-on. The stored unlock stays.
  Future<Commitment> rescheduleProtection({
    required int activateAtUnixMs,
    required int nowUnixMs,
  }) async {
    final encoded = await _api.rescheduleProtection(
      activateAtUnixMs,
      nowUnixMs,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// Clears a waiting turn-on.
  Future<Commitment> cancelScheduledProtection(int nowUnixMs) async {
    final encoded = await _api.cancelScheduledProtection(nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  Future<bool> checkPassphrase(
    String passphrase,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) => _api.checkPassphrase(passphrase, nowUnixMs, utcOffsetMinutes, routeId);

  Future<bool> checkSentence(
    String sentence,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) => _api.checkSentence(sentence, nowUnixMs, utcOffsetMinutes, routeId);

  Future<bool> checkTrustedSecret(
    String secret,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) => _api.checkTrustedSecret(secret, nowUnixMs, utcOffsetMinutes, routeId);

  Future<String> typedChallenge() => _api.typedChallenge();

  /// The random line for the Device Owner extra layer's typed-text path.
  Future<String> decommissionTypedChallenge() =>
      _api.decommissionTypedChallenge();

  Future<bool> checkTyped(String typed, int nowUnixMs) =>
      _api.checkTyped(typed, nowUnixMs);

  /// True when [proof] is a signed buddy approval for turning protection off.
  Future<bool> checkBuddy(
    Uint8List proof,
    int nowUnixMs, {
    int utcOffsetMinutes = 0,
  }) => _api.checkBuddy(proof, nowUnixMs, utcOffsetMinutes);

  /// A matching [trustedSecret] is enough. An empty one checks [grant],
  /// [passphrase], [sentence], then [typed].
  Future<Commitment> requestProtectionOff(
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs, {
    String trustedSecret = '',
    String typed = '',
    int utcOffsetMinutes = 0,
    String routeId = '',
  }) async {
    final encoded = await _api.requestProtectionOff(
      passphrase,
      sentence,
      grant,
      buddyLinked,
      nowUnixMs,
      trustedSecret,
      typed,
      utcOffsetMinutes,
      routeId,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// A down note stores [nowUnixMs] only the first time. An up note clears it.
  Future<void> noteRelay(bool reachable, int nowUnixMs) =>
      _api.noteRelay(reachable, nowUnixMs);

  /// Unix ms when the relay was noted down. 0 when it is up.
  Future<int> relayLostAt() => _api.relayLostAt();

  Future<ScreenWatchStatus> screenStatus() async {
    final encoded = await _api.screenStatus();
    return ScreenWatchStatus.fromBuffer(encoded);
  }

  Future<TamperLog> tampers(int sinceMs) async {
    final encoded = await _api.tampers(sinceMs);
    return TamperLog.fromBuffer(encoded);
  }

  Future<void> recordGrant(Grant grant) {
    return _api.recordGrant(grant.writeToBuffer());
  }

  /// Writes a level-edit Grant beside the bundle when its kind is one shield flag.
  Future<void> storeShieldLease(Grant grant) {
    return _api.storeShieldLease(grant.writeToBuffer());
  }

  Future<void> noteBlockAnswer(String id, String why) {
    return _api.noteBlockAnswer(id, why);
  }

  Future<ActivityLog> readActivity() async {
    final encoded = await _api.readActivity();
    if (encoded.isEmpty) return ActivityLog();
    return ActivityLog.fromBuffer(encoded);
  }

  Future<void> writeReflection(String text) => _api.writeReflection(text);

  /// Opens the Health Connect permission screen.
  Future<void> requestHealthConnectAccess() =>
      _api.requestHealthConnectAccess();

  /// Encoded DownloadQueueSnapshot for the Download Protection review queue.
  Future<Uint8List> downloadProtectionQueue() => _api.downloadProtectionQueue();

  /// Re-scans downloads and republishes signals.
  Future<void> refreshDownloadProtection() => _api.refreshDownloadProtection();

  /// Opens the storage permission screen for Download Protection.
  Future<void> requestDownloadProtectionAccess() =>
      _api.requestDownloadProtectionAccess();

  /// Marks a queue item reviewed.
  Future<void> clearDownloadProtectionItem(String id) =>
      _api.clearDownloadProtectionItem(id);

  /// Moves a queue item into app-private quarantine.
  Future<void> quarantineDownloadProtectionItem(String id) =>
      _api.quarantineDownloadProtectionItem(id);

  /// Calendars on the phone. Empty when calendar permission is missing.
  Future<List<CalendarRow>> listCalendars() => _api.listCalendars();

  /// Actuals entries, unlogged gaps, and plan suggestions for the local day.
  Future<CalendarDaySummary> calendarDaySummary(int nowUnixMs) =>
      _api.calendarDaySummary(nowUnixMs);

  /// Writes one manual Actuals event. An empty [eventId] inserts.
  Future<void> writeCalendarEntry({
    required int startMs,
    required int endMs,
    required String title,
    required String note,
    required String eventId,
  }) => _api.writeCalendarEntry(startMs, endMs, title, note, eventId);

  /// Opens the calendar permission screen.
  Future<void> requestCalendarAccess() => _api.requestCalendarAccess();

  /// Reads usage and the Actuals calendar, then publishes gap facts.
  Future<void> refreshCalendar() => _api.refreshCalendar();

  /// Copies a catalog manifest into installed-extensions.pb.
  Future<PolicyBundle> installExtension(
    Uint8List manifest,
    Uint8List config,
  ) async {
    final encoded = await _api.installExtension(manifest, config);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Drops a user pack. Builtins are refused.
  Future<PolicyBundle> removeExtension(String extensionId) async {
    final encoded = await _api.removeExtension(extensionId);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Version 0x01 and 32 random bytes. Not stored.
  Future<Uint8List> freshNfcPayload() => _api.freshNfcPayload();

  /// Stores only the SHA-256 and turns protection on.
  Future<Commitment> commitNfcKey(Uint8List payload, int nowUnixMs) async {
    final encoded = await _api.commitNfcKey(payload, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  /// Turns protection off when [payload] matches the stored hash.
  Future<Commitment> presentNfcKey(Uint8List payload, int nowUnixMs) async {
    final encoded = await _api.presentNfcKey(payload, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  /// `lockin:qr:v1:` plus base64url of 32 random bytes. Not stored.
  Future<String> mintQrText() => _api.mintQrText();

  /// Stores SHA-256 of the key and turns protection on. The wait is 0.
  Future<Commitment> commitQrKey(String payload, int nowUnixMs) async {
    final encoded = await _api.commitQrKey(payload, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  /// Turns protection off when [payload] matches. A miss does not strike.
  Future<Commitment> presentQrKey(String payload, int nowUnixMs) async {
    final encoded = await _api.presentQrKey(payload, nowUnixMs);
    return Commitment.fromBuffer(encoded);
  }

  /// Records a pending device-owner removal after the unlock barrier passes.
  /// Returns minutes still to wait on a route step; 0 means the wait is recorded.
  /// Does not clear the owner. A refusal is a PlatformException.
  Future<int> requestDecommission(AlarmUnlockProof proof) {
    return _api.requestDecommission(proof);
  }

  /// Checks the active primary protection barrier without mutating state.
  Future<int> verifyStoredBarrier(AlarmUnlockProof proof) {
    return _api.verifyStoredBarrier(proof);
  }

  /// Records a pending device-owner removal after passing the primary barrier
  /// and any configured dedicated Device Owner protection layer.
  Future<int> requestDecommissionLayered(
    AlarmUnlockProof proof, {
    AlarmUnlockProof? extraProof,
  }) {
    return _api.requestDecommissionLayered(proof, extraProof);
  }

  /// Saves or clears the dedicated Device Owner protection layer from a
  /// ProtectionUnlockPlan. Editable only while general protection is off.
  Future<PolicyBundle> saveDecommissionProtectionPlan(
    Uint8List plan, {
    bool clear = false,
    required int nowUnixMs,
  }) async {
    final encoded = await _api.saveDecommissionProtectionPlan(
      plan,
      clear,
      nowUnixMs,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Schedules an auto-rearm timer for a toggled-off rule, profile, night plan, or shield.
  Future<PolicyBundle> scheduleRearm({
    required String entity,
    required String entityId,
    String field = '',
    required int rearmAtUnixMs,
    String label = '',
  }) async {
    final encoded = await _api.scheduleRearm(
      entity,
      entityId,
      field,
      rearmAtUnixMs,
      label,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Cancels a scheduled auto-rearm timer by id or entityId.
  Future<PolicyBundle> cancelRearm(String id) async {
    final encoded = await _api.cancelRearm(id);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Applies all due auto-rearm timers and returns the updated PolicyBundle.
  Future<PolicyBundle> applyDueRearms(int nowUnixMs) async {
    final encoded = await _api.applyDueRearms(nowUnixMs);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Deletes a pending device-owner removal. The owner stays.
  Future<Commitment> cancelDecommission() async {
    final encoded = await _api.cancelDecommission();
    return Commitment.fromBuffer(encoded);
  }

  /// Applies a verified admin emergency blob. False leaves the level alone.
  Future<bool> applyEmergency(Uint8List signedReset) =>
      _api.applyEmergency(signedReset);

  /// Inserts a custom level. The active level stays.
  Future<Commitment> insertLevel(
    String id,
    String title,
    String summary,
  ) async {
    final encoded = await _api.insertLevel(id, title, summary);
    return Commitment.fromBuffer(encoded);
  }

  /// Renames a level. Off is refused.
  Future<Commitment> renameLevel(
    String id,
    String title,
    String summary,
  ) async {
    final encoded = await _api.renameLevel(id, title, summary);
    return Commitment.fromBuffer(encoded);
  }

  /// Writes dense ranks. The first id is off.
  Future<Commitment> reorderLevels(List<String> levelIds) async {
    final encoded = await _api.reorderLevels(levelIds);
    return Commitment.fromBuffer(encoded);
  }

  /// Deletes a custom level that is not the one that is on.
  Future<Commitment> deleteLevel(String id) async {
    final encoded = await _api.deleteLevel(id);
    return Commitment.fromBuffer(encoded);
  }

  /// Same as [requestProtectionOff], toward [targetLevelId].
  Future<Commitment> requestProtectionOffToward(
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs, {
    String trustedSecret = '',
    String typed = '',
    int utcOffsetMinutes = 0,
    String routeId = '',
    required String targetLevelId,
  }) async {
    final encoded = await _api.requestProtectionOffToward(
      passphrase,
      sentence,
      grant,
      buddyLinked,
      nowUnixMs,
      trustedSecret,
      typed,
      utcOffsetMinutes,
      routeId,
      targetLevelId,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// Same as [presentNfcKey], toward [targetLevelId].
  Future<Commitment> presentNfcKeyToward(
    Uint8List payload,
    int nowUnixMs,
    String targetLevelId,
  ) async {
    final encoded = await _api.presentNfcKeyToward(
      payload,
      nowUnixMs,
      targetLevelId,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// Same as [presentQrKey], toward [targetLevelId].
  Future<Commitment> presentQrKeyToward(
    String payload,
    int nowUnixMs,
    String targetLevelId,
  ) async {
    final encoded = await _api.presentQrKeyToward(
      payload,
      nowUnixMs,
      targetLevelId,
    );
    return Commitment.fromBuffer(encoded);
  }

  /// Proves one queued edit. Empty means it applied. The level stays.
  Future<String> completeEdit({
    required String editId,
    required String passphrase,
    required String sentence,
    required Uint8List grant,
    required bool buddyLinked,
    required int nowUnixMs,
    required String trustedSecret,
    required String typed,
    required int utcOffsetMinutes,
    required String routeId,
  }) {
    return _api.completeEdit(
      editId,
      passphrase,
      sentence,
      grant,
      buddyLinked,
      nowUnixMs,
      trustedSecret,
      typed,
      utcOffsetMinutes,
      routeId,
    );
  }

  Future<String> cancelEdit(String editId) => _api.cancelEdit(editId);

  /// Empty when the lock is off. Otherwise the queued buddy unlink.
  Future<String> beginBuddyUnlink(int nowUnixMs) =>
      _api.beginBuddyUnlink(nowUnixMs);

  /// Empty when applied immediately. Otherwise the queued edit challenge.
  Future<String> beginBuddyBrowsingOff(int nowUnixMs) =>
      _api.beginBuddyBrowsingOff(nowUnixMs);

  /// Learned categories for installed apps. Empty when none are stored.
  Future<Uint8List> readAppProfiles() => _api.readAppProfiles();

  /// Saves or updates an [AppListDefinition] in `AppsConfig.app_lists`.
  Future<PolicyBundle> saveAppList(
    AppListDefinition list,
    int nowUnixMs,
  ) async {
    final encoded = await _api.saveAppList(list.writeToBuffer(), nowUnixMs);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Deletes a custom [AppListDefinition] by id from `AppsConfig.app_lists`.
  Future<PolicyBundle> deleteAppList(String listId, int nowUnixMs) async {
    final encoded = await _api.deleteAppList(listId, nowUnixMs);
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Saves the global [PackageStrikePolicy] in `AppsConfig.strike_policy`.
  Future<PolicyBundle> saveStrikePolicy(
    PackageStrikePolicy policy,
    int nowUnixMs,
  ) async {
    final encoded = await _api.saveStrikePolicy(
      policy.writeToBuffer(),
      nowUnixMs,
    );
    return PolicyBundle.fromBuffer(encoded);
  }

  /// Empty when the change wrote. Otherwise the queued loosen.
  Future<String> commitOpenApp({
    required String packageId,
    required String label,
    required bool include,
    required bool defaultApp,
    required int nowUnixMs,
  }) {
    return _api.commitOpenApp(packageId, label, include, defaultApp, nowUnixMs);
  }

  /// Adds and/or removes user-approved domain overrides on `NetworkPolicy.allowed_hosts`.
  /// Empty when the change wrote. Otherwise the queued loosen.
  Future<String> commitAllowedHosts({
    required Uint8List addHosts,
    required Uint8List removeHosts,
    required int nowUnixMs,
  }) {
    return _api.commitAllowedHosts(addHosts, removeHosts, nowUnixMs);
  }

  /// Encoded ActiveBlocks for what is blocked right now.
  Future<Uint8List> activeBlocks() => _api.activeBlocks();

  /// Writes the selected releases, or returns one protection challenge.
  Future<String> commitBlockReleases({
    required Uint8List batch,
    required int nowUnixMs,
    required int utcOffsetMinutes,
  }) {
    return _api.commitBlockReleases(batch, nowUnixMs, utcOffsetMinutes);
  }

  /// Encoded grants that still release a block.
  Future<List<Uint8List>> blockReleaseGrants(int nowUnixMs) {
    return _api.blockReleaseGrants(nowUnixMs);
  }

  /// Stores block-release grants from a synced runtime on this device.
  Future<void> adoptBlockReleases(Uint8List runtimeState, int nowUnixMs) {
    return _api.adoptBlockReleases(runtimeState, nowUnixMs);
  }

  /// Turns these releases off immediately. Does not check protection.
  Future<void> revokeBlockReleases(List<String> grantIds, int nowUnixMs) {
    return _api.revokeBlockReleases(grantIds, nowUnixMs);
  }

  /// Grant ids this device turned back on that are still inside their window.
  Future<List<String>> blockReleaseRevokedIds(int nowUnixMs) {
    return _api.blockReleaseRevokedIds(nowUnixMs);
  }

  Future<String> completeEditNfc(
    String editId,
    Uint8List payload,
    int nowUnixMs,
  ) {
    return _api.completeEditNfc(editId, payload, nowUnixMs);
  }

  Future<String> completeEditQr(String editId, String payload, int nowUnixMs) {
    return _api.completeEditQr(editId, payload, nowUnixMs);
  }

  /// Encoded OutboxRecord list from the durable runtime outbox.
  Future<List<OutboxRecord>> readOutbox({
    String sinceId = '',
    int limit = 100,
  }) async {
    final list = await _api.readOutbox(sinceId, limit);
    return list.map(OutboxRecord.fromBuffer).toList();
  }

  /// Removes acknowledged records contiguous from the start of the outbox.
  Future<int> acknowledgeOutbox(List<String> eventIds) =>
      _api.acknowledgeOutbox(eventIds);

  /// Marks relay acceptance for one outbox buddy block record and partnership.
  Future<bool> markBuddyOutboxDispatched(String id, String partnershipId) =>
      _api.markBuddyOutboxDispatched(id, partnershipId);

  /// Encoded OutboxRecord list of buddy blocks not yet dispatched to [partnershipId].
  Future<List<OutboxRecord>> readBuddyOutbox(
    String partnershipId, {
    int limit = 100,
  }) async {
    final list = await _api.readBuddyOutbox(partnershipId, limit);
    return list.map(OutboxRecord.fromBuffer).toList();
  }

  /// Encoded RuntimeState from policy_store.pb.
  Future<RuntimeState> readRuntime() async {
    final bytes = await _api.readRuntime();
    return RuntimeState.fromBuffer(bytes);
  }

  /// Enqueues a sanitized actual block only when its verdict opts in to buddy sharing.
  Future<String> enqueueBuddyBlock(Uint8List verdict, Uint8List block) =>
      _api.enqueueBuddyBlock(verdict, block);

  /// Browser registrations (heartbeat store).
  Future<BrowserRegistrations> getBrowserRegistrations() async {
    final bytes = await _api.getBrowserRegistrations();
    return BrowserRegistrations.fromBuffer(bytes);
  }

  /// Extension capability report for [appId].
  Future<CapabilityReport> getExtensionCapabilities(String appId) async {
    final bytes = await _api.getExtensionCapabilities(appId);
    return CapabilityReport.fromBuffer(bytes);
  }

  /// Requests the extension to re-report capabilities.
  Future<void> requestCapabilityReport(String appId) =>
      _api.requestCapabilityReport(appId);

  Future<void> rememberDrivingLiveLimit(
    double latitude,
    double longitude,
    int limitKmh,
  ) => _api.rememberDrivingLiveLimit(latitude, longitude, limitKmh);

  Future<void> refreshDriving() => _api.refreshDriving();

  /// Encoded PowerSnapshot covering the last [windowHours] (1, 24, or 168).
  Future<PowerSnapshot> powerSnapshot(int windowHours) async {
    final bytes = await _api.powerSnapshot(windowHours);
    if (bytes.isEmpty) return PowerSnapshot();
    return PowerSnapshot.fromBuffer(bytes);
  }

  /// Persists non-weakening LocalPowerPrefs and returns the updated snapshot.
  Future<PowerSnapshot> applyLocalPowerPrefs(LocalPowerPrefs prefs) async {
    final bytes = await _api.applyLocalPowerPrefs(prefs.writeToBuffer());
    if (bytes.isEmpty) return PowerSnapshot();
    return PowerSnapshot.fromBuffer(bytes);
  }

  /// Clears the on-device power telemetry ledger.
  Future<void> resetPowerLedger() => _api.resetPowerLedger();

  /// Current live on-device (or synced) extension signals (e.g. external companions,
  /// Calendar, Health Connect, Driving).
  Future<List<SignalValue>> currentSignals() async {
    final encoded = await _api.currentSignals();
    return [for (final bytes in encoded) SignalValue.fromBuffer(bytes)];
  }

  /// Current usage counters for the active usage day on this device.
  Future<List<UsageCounter>> currentUsageCounters() async {
    final encoded = await _api.currentUsageCounters();
    return [for (final bytes in encoded) UsageCounter.fromBuffer(bytes)];
  }

  /// Human-readable device display name (e.g. "Pixel 11 Pro" or hostname).
  Future<String> deviceModelName() => _api.deviceModelName();

  /// True when [host] matches the local adult blocklist index or explicit NSFW heuristics.
  Future<bool> isSuspectedNsfwHost(String host) =>
      _api.isSuspectedNsfwHost(host);

  /// Proxies a safe website favicon fetch via the Linux daemon's connected relay.
  /// Returns null on non-Linux platforms or when unpaired / relay unavailable.
  Future<Uint8List?> fetchRelaySiteFavicon(String host) async {
    final api = _api;
    if (api is LinuxEnforcerApi) {
      final bytes = await api.fetchRelaySiteFavicon(host);
      return bytes.isEmpty ? null : bytes;
    }
    if (api is MacEnforcerApi) {
      final bytes = await api.fetchRelaySiteFavicon(host);
      return bytes.isEmpty ? null : bytes;
    }
    return null;
  }
}
