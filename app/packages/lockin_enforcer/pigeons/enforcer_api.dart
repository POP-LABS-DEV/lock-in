import 'package:pigeon/pigeon.dart';

// Payloads are protobuf bytes from lockin_proto so Pigeon never duplicates the schema.
@ConfigurePigeon(
  PigeonOptions(
    dartOut: 'lib/src/enforcer_api.g.dart',
    kotlinOut: 'android/src/main/kotlin/dev/lockin/enforcer/EnforcerApi.g.kt',
    kotlinOptions: KotlinOptions(package: 'dev.lockin.enforcer'),
    swiftOut: 'ios/Classes/EnforcerApi.g.swift',
  ),
)
/// One sound in the user's library. [uuid] is what the alarm stores.
class AlarmSoundOption {
  String? uuid;
  String? name;
  String? ext;
}

/// A package the device classified as a browser that is not in the catalog.
/// [reason] is `engine`, `links`, `screen`, or `traffic`.
class UnsupportedBrowserRow {
  String? appId;
  String? reason;
}

/// One calendar account on the phone. [id] is the CalendarContract id.
class CalendarRow {
  String? id;
  String? name;
  bool? writable;
}

/// One Actuals event. [autoLogged] is true when the description still has the auto marker.
class CalendarEntry {
  String? eventId;
  String? title;
  String? note;
  int? startMs;
  int? endMs;
  bool? autoLogged;
}

/// A blank stretch in the Actuals calendar.
class CalendarGapSpan {
  int? startMs;
  int? endMs;
}

/// A plan-calendar event that overlaps an unlogged gap.
class CalendarPlanSuggestion {
  String? title;
  int? startMs;
  int? endMs;
}

/// Today's Actuals entries, unlogged gaps, and plan suggestions.
class CalendarDaySummary {
  List<CalendarEntry?>? entries;
  List<CalendarGapSpan?>? gaps;
  List<CalendarPlanSuggestion?>? suggestions;
}

/// The unlock an alarm disarm checks. The same arguments the barrier takes,
/// because the active commitment level decides, not the alarm.
class AlarmUnlockProof {
  String? passphrase;
  String? sentence;
  Uint8List? grant;
  bool? buddyLinked;
  int? nowUnixMs;
  String? trustedSecret;
  int? utcOffsetMinutes;
  String? routeId;
  String? typed;
}

@HostApi()
abstract class EnforcerApi {
  String coreVersion();

  Uint8List evaluate(Uint8List bundle, Uint8List context, Uint8List event);

  /// Merges [flow] into the on-disk policy bundle.
  /// When [remove] is true, drops the flow with that id.
  /// Returns the bundle the next evaluate reads.
  Uint8List applyFlow(Uint8List flow, bool remove);

  /// Runs simulate on caller bytes. Does not write the policy store.
  /// [bundle] is a PolicyBundle. [request] is a SimulationRequest.
  /// Returns a SimulationResult.
  Uint8List previewNow(Uint8List bundle, Uint8List request);

  /// The on-disk policy bundle. Empty bytes are an empty bundle.
  Uint8List readBundle();

  /// Encoded `PendingEdits`. Empty when nothing is queued.
  Uint8List readPendingEdits();

  /// Replaces the on-disk policy bundle and notifies listeners.
  void writeBundle(Uint8List bundle);

  /// Merges one NightPlan into the bundle. Returns the bundle.
  Uint8List applyNight(Uint8List plan);

  /// Replaces the stored AlarmPlans. Returns those bytes.
  Uint8List applyAlarms(Uint8List plans);

  /// Alarm plans in `policy_alarms.pb`. A missing file is an empty list.
  Uint8List readAlarms();

  /// Marks one alarm disarmed after its unlock barrier passes and cancels its
  /// clock. The alarm still rings again the next time it is saved.
  /// Returns the minutes still to wait, so a route whose last step is a wait
  /// holds the disarm. 0 means the alarm is disarmed.
  /// A refusal is a FlutterError and leaves the alarm ringing.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int disableAlarm(String planId, AlarmUnlockProof proof);

  /// Copies [bytes] into the private sound store and returns its uuid. The
  /// alarm stores the uuid, never a path, so deleting the picked file cannot
  /// bypass the alarm. Decoding is checked with MediaPlayer.prepare before the
  /// copy is kept. A refusal is a FlutterError.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String addAlarmSound(Uint8List bytes, String ext, String name);

  /// Drops the stored copy of [uuid]. Alarms using it fall back to the default
  /// tone, so deleting a sound never silences an alarm.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void removeAlarmSound(String uuid);

  /// Every sound in the store, ordered by uuid. Empty when none was added.
  List<AlarmSoundOption> listAlarmSounds();

  /// Plays [soundId] at [volumePercent] on the alarm stream and holds that
  /// stream at full, so the volume keys cannot quiet it. Empty [soundId] is
  /// the default tone. A second call replaces the preview. 0 is full volume.
  void previewAlarm(String soundId, int volumePercent);

  /// Stops the preview from [previewAlarm]. A ringing alarm keeps going.
  void stopAlarmPreview();

  /// Commitment stored on the bundle.
  Uint8List commitment();

  /// Raises the stored commitment. Returns the new commitment.
  Uint8List raiseCommitment(String toLevelId, int nowUnixMs);

  /// Records a pending lowering. Returns the commitment.
  Uint8List requestLower(String toLevelId, int nowUnixMs);

  /// Applies a pending lowering once [nowUnixMs] is eligible.
  Uint8List completeLower(int nowUnixMs);

  /// Raises to the device lock. An empty [passphrase] adds no passphrase path.
  /// An empty [sentence] adds no phrase path. An empty [trustedSecret] adds no
  /// trusted-person path. [typedLength] 0 adds no random line. Any other length
  /// has to be 64 to 3072. The core hashes a passphrase or trusted secret with
  /// Argon2id and stores [sentence] as the phrase itself. Returns the commitment.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List turnOnProtection(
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
  );

  /// True when [passphrase] passes the passphrase path on the active level.
  /// An empty [routeId] checks the level paths, or the only route.
  /// Several routes and an empty id is false and does not strike.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool checkPassphrase(
    String passphrase,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  );

  /// True when [sentence] matches the phrase path, or there is none.
  /// A miss does not count toward the passphrase lockout.
  /// [routeId] is the same scope as [checkPassphrase].
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool checkSentence(
    String sentence,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  );

  /// True when [secret] matches the trusted-person path, or there is none.
  /// A miss does not count toward the passphrase lockout.
  /// [routeId] is the same scope as [checkPassphrase].
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool checkTrustedSecret(
    String secret,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  );

  /// The random line for the active typed-text path. Empty when there is none.
  /// The enforcer draws it. A later call returns the same line until it is cleared.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String typedChallenge();

  /// The random line for the Device Owner extra layer's typed-text path.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String decommissionTypedChallenge();

  /// True when [typed] is that line. A miss does not start the lowering wait.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool checkTyped(String typed, int nowUnixMs);

  /// True when [proof] is a signed buddy approval for turning protection off.
  /// A grant from the phone ledger is false. A night-pass approval is false.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool checkBuddy(Uint8List proof, int nowUnixMs, int utcOffsetMinutes);

  /// Several routes. Any one route unlocks, and every step in it has to pass.
  /// [plan] is a ProtectionUnlockPlan. The level delay is the wait after the
  /// route that passed. Passphrase and trusted text are hashed and dropped.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List turnOnProtectionWays(Uint8List plan, int nowUnixMs);

  /// Stores a turn-on for [activateAtUnixMs] and leaves protection off.
  /// [plan] is a ProtectionUnlockPlan. A time that is not after [nowUnixMs]
  /// is `not_future`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List scheduleProtection(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  );

  /// Moves a waiting turn-on. The stored unlock stays.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List rescheduleProtection(int activateAtUnixMs, int nowUnixMs);

  /// Clears a waiting turn-on. A later sync of this write beats an older schedule.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List cancelScheduledProtection(int nowUnixMs);

  /// One route whose last step is a wait. [alone] stores only that wait.
  /// The level delay stays 0, so the route wait is not added on top of it.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List turnOnProtectionRoute(
    String passphrase,
    String sentence,
    bool buddy,
    int waitMinutes,
    int nowUnixMs,
    String trustedSecret,
    bool alone,
    int typedLength,
  );

  /// A matching [trustedSecret] is enough on its own. An empty one checks [grant],
  /// then [passphrase], then [sentence], then [typed], and starts the wait down
  /// to the off level. A wrong [typed] does not start that wait.
  /// [grant] is a signed buddy proof. A grant encoded by the phone ledger does not pass.
  /// Empty means there is no approval.
  /// [buddyLinked] is false when no buddy is paired, and a required buddy path is then skipped.
  /// An empty [routeId] uses the level delay. A route id stamps that route's wait
  /// after its earlier steps pass, and does not add the level delay.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List requestProtectionOff(
    String passphrase,
    String sentence,
    Uint8List grant,
    bool buddyLinked,
    int nowUnixMs,
    String trustedSecret,
    String typed,
    int utcOffsetMinutes,
    String routeId,
  );

  /// A down note stores [nowUnixMs] only the first time. An up note clears it.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void noteRelay(bool reachable, int nowUnixMs);

  /// Unix ms when the relay was noted down. 0 when it is up.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int relayLostAt();

  /// Encoded ScreenWatchStatus.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List screenStatus();

  /// Encoded TamperLog of records at or after [sinceMs].
  Uint8List tampers(int sinceMs);

  // Profiles and settings (rules screens).

  /// Merges one Profile into the bundle. [remove] drops that id. Returns the bundle.
  Uint8List applyProfile(Uint8List profile, bool remove);

  /// Replaces the bundle LockinSettings. Returns the bundle.
  Uint8List applySettings(Uint8List settings);

  // End profiles and settings.

  // Hold new installs.

  /// Sets freeze_installs on the active level. [grant] is an encoded Grant.
  /// Empty is no grant. Turning the hold off needs a live level-edit grant.
  /// Returns the bundle.
  Uint8List applyHoldInstalls(bool hold, Uint8List grant, int nowUnixMs);

  /// Sets protect_app_overwrite on the active level. Turning it off while
  /// Device Protection is on queues an edit challenge on the active barrier.
  /// Returns the bundle.
  Uint8List applyProtectAppOverwrite(bool protect, int nowUnixMs);

  /// Sets block_browser_vpn_extensions on the active level. Turning it off
  /// while Device Protection is on queues an edit challenge.
  /// Returns the bundle.
  Uint8List applyBlockBrowserVpnExtensions(bool block, int nowUnixMs);

  /// Stores categories for one package. [block] is ignored. A category does not lock it.
  /// Returns the bundle.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List applyAppClassification(
    String appId,
    List<String> categories,
    bool block,
    int nowUnixMs,
    List<String> serviceIds,
  );

  /// Hold-flow packages that do not yet have a stored profile.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<String> unclassifiedHolds();

  /// Passes the active barrier for one package and does not lower the level.
  /// [category] is the label this pass stores.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List releaseHeldApp(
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
  );

  /// Same release, when the level's only path is the NFC tag.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List releaseHeldNfc(
    String appId,
    String category,
    Uint8List payload,
    int nowUnixMs,
  );

  /// Same release, when the level's only path is the QR code.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List releaseHeldQr(
    String appId,
    String category,
    String payload,
    int nowUnixMs,
  );

  // End hold new installs.

  /// Replaces lockin.builtin.web. Returns the bundle.
  Uint8List applyWebConfig(Uint8List config);

  // Night pass grants. Not a policy bundle field.

  /// NightRuntime beside the bundle, read only. A missing file is empty.
  /// Flutter never writes it. Leases are minted by [passRequestLease].
  Uint8List readNightRuntime();

  /// Encoded NightStatus, resolved for this device.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List nightStatus();

  /// Ends tonight after the protection barrier passes.
  ///
  /// Returns the minutes still to wait. 0 means tonight is ended. A refusal
  /// throws and leaves Night on. The same proof an alarm disarm checks.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int disarmNight(AlarmUnlockProof proof);

  /// Stores one Grant on the on-device activity log. Same id is kept once.
  void recordGrant(Uint8List grant);

  /// Night pass eligibility for [planId] at the trusted clock. Encoded PassEligibility.
  Uint8List passCheckEligibility(String planId);

  /// Mints one lease. [buddyProof] is a signed LBP1 proof. Empty means the offline
  /// path, and [offlineTyped] must be the typed line. The native side reads the plan,
  /// budget, and clock. Encoded PassLease. A refusal is a CoreException.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List passRequestLease(
    String planId,
    Uint8List buddyProof,
    String offlineTyped,
    int requestedMinutes,
    String reason,
  );

  /// Encoded PassLease for every pass active now.
  List<Uint8List> passActiveLeases();

  /// Writes a level-edit Grant beside the bundle when its kind is one shield flag.
  /// Other grants are ignored. The bytes are the Grant itself.
  void storeShieldLease(Uint8List grant);

  /// Fills BlockRecord.why for a later review. The block screen is not here.
  void noteBlockAnswer(String id, String why);

  /// Encoded ActivityLog. Empty bytes are an empty log.
  Uint8List readActivity();

  /// Writes Review.reflection and keeps it across the next rollup.
  void writeReflection(String text);

  /// Copies a catalog manifest into installed-extensions.pb. Returns the bundle.
  Uint8List installExtension(Uint8List manifest, Uint8List config);

  /// Opens the Health Connect permission screen.
  void requestHealthConnectAccess();

  /// Encoded DownloadQueueSnapshot for the Download Protection review queue.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List downloadProtectionQueue();

  /// Re-scans downloads and republishes signals.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void refreshDownloadProtection();

  /// Opens the storage permission screen for Download Protection.
  void requestDownloadProtectionAccess();

  /// Marks a queue item reviewed (no file move).
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void clearDownloadProtectionItem(String id);

  /// Moves a queue item into app-private quarantine and clears it.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void quarantineDownloadProtectionItem(String id);

  /// Calendars the phone can show. Empty when calendar permission is missing.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<CalendarRow> listCalendars();

  /// Actuals entries, unlogged gaps, and plan suggestions for the local day.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  CalendarDaySummary calendarDaySummary(int nowUnixMs);

  /// Writes one manual Actuals event. Empty [eventId] inserts.
  /// The note is stored without the auto marker.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void writeCalendarEntry(
    int startMs,
    int endMs,
    String title,
    String note,
    String eventId,
  );

  /// Opens the calendar permission screen.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void requestCalendarAccess();

  /// Reads usage and the Actuals calendar, then publishes gap facts.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void refreshCalendar();

  /// Drops a user pack. Builtins are refused. Returns the bundle.
  Uint8List removeExtension(String extensionId);

  /// True when a signed unlisted .xpi ships in the APK assets. Without one the
  /// guided install card shows only the steps and a note, never the export.
  bool hasBundledExtension();

  /// Copies the bundled .xpi into the public Downloads directory so the user can
  /// pick it in Firefox's "Install extension from file" dialog. Returns the toast
  /// message. A missing asset or a failed write is a FlutterError.
  String exportBundledExtension();

  /// Tries to open the bundled .xpi in the target browser.
  /// Returns true on success, false if browser couldn't handle it (fallback to export).
  bool openBundledExtension(String appId);

  /// Browser registrations (heartbeat store). Encoded BrowserRegistrations.
  Uint8List getBrowserRegistrations();

  /// Extension capability report for [appId]. Encoded CapabilityReport.
  Uint8List getExtensionCapabilities(String appId);

  /// Requests the extension to re-report capabilities.
  void requestCapabilityReport(String appId);

  /// Downloads subscribed site lists and FMHY on one background thread.
  void requestSiteListSync();

  /// Version 0x01 and 32 random bytes. The phone writes this. It is not stored.
  Uint8List freshNfcPayload();

  /// Stores only the SHA-256 of [payload] on path id nfc and turns protection on.
  /// already_on and other_unlock leave the stored commitment unchanged.
  Uint8List commitNfcKey(Uint8List payload, int nowUnixMs);

  /// Turns protection off when [payload] matches the stored hash.
  /// A miss is rejected and does not count a passphrase strike.
  Uint8List presentNfcKey(Uint8List payload, int nowUnixMs);

  /// `lockin:qr:v1:` plus base64url of 32 random bytes. Not stored.
  String mintQrText();

  /// Stores SHA-256 of that key on path id qr and turns protection on.
  /// The wait is 0. already_on and other_unlock leave the commitment unchanged.
  Uint8List commitQrKey(String payload, int nowUnixMs);

  /// Turns protection off when [payload] matches. A miss does not strike.
  /// A QR-only route may sit beside other routes. A mixed route is mixed_qr.
  Uint8List presentQrKey(String payload, int nowUnixMs);

  /// Records a pending device-owner removal after the active unlock barrier
  /// passes. Returns minutes still to wait on a route step; 0 means recorded.
  /// Does not clear the owner. A phone that is not the owner returns 0 and
  /// leaves the commitment unchanged.
  int requestDecommission(AlarmUnlockProof proof);

  /// Checks the primary active unlock barrier without mutating commitment state.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int verifyStoredBarrier(AlarmUnlockProof proof);

  /// Records a pending device-owner removal after both the active barrier and any
  /// configured dedicated Device Owner layer pass.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int requestDecommissionLayered(
    AlarmUnlockProof proof,
    AlarmUnlockProof? extraProof,
  );

  /// Saves or clears the dedicated Device Owner protection layer from a
  /// ProtectionUnlockPlan. Only editable while general protection is off.
  /// Returns encoded PolicyBundle bytes.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List saveDecommissionProtectionPlan(
    Uint8List plan,
    bool clear,
    int nowUnixMs,
  );

  /// Schedules or updates an auto-rearm timer (`rearmAtUnixMs <= 0` cancels).
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List scheduleRearm(
    String entity,
    String entityId,
    String field,
    int rearmAtUnixMs,
    String label,
  );

  /// Cancels a scheduled auto-rearm timer by id or entityId.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List cancelRearm(String id);

  /// Applies all due auto-rearm timers and returns the updated encoded PolicyBundle.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List applyDueRearms(int nowUnixMs);

  /// Deletes a pending device-owner removal. The owner stays.
  Uint8List cancelDecommission();

  /// Applies a verified admin emergency blob. False leaves the level alone.
  bool applyEmergency(Uint8List signedReset);

  /// Inserts a custom level. The active level stays.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List insertLevel(String id, String title, String summary);

  /// Renames a level. Off is refused.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List renameLevel(String id, String title, String summary);

  /// Writes dense ranks. The first id is off.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List reorderLevels(List<String> levelIds);

  /// Deletes a custom level that is not the one that is on.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List deleteLevel(String id);

  /// Same as [requestProtectionOff], toward [targetLevelId].
  /// An empty target is the lowest rank.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List requestProtectionOffToward(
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
  );

  /// Same as [presentNfcKey], toward [targetLevelId].
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List presentNfcKeyToward(
    Uint8List payload,
    int nowUnixMs,
    String targetLevelId,
  );

  /// Same as [presentQrKey], toward [targetLevelId].
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List presentQrKeyToward(
    String payload,
    int nowUnixMs,
    String targetLevelId,
  );

  /// Proves the active barrier for one queued edit. Empty means that edit applied.
  /// Otherwise `id\nkind\nwaitMinutes\nentity\nsentence`. The active level stays.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String completeEdit(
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
  );

  /// Queues unlinking the buddy while the lock is on. Empty when the lock is off.
  /// Otherwise `id\nkind\nwaitMinutes\nentity\nsentence`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String beginBuddyUnlink(int nowUnixMs);

  /// Queues disabling buddy browsing sharing while the lock is on. Empty when applied.
  /// Otherwise `v1\nid\nkind\nwaitMinutes\nentity\nsentence`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String beginBuddyBrowsingOff(int nowUnixMs);

  /// Encoded `AppProfileFile`. Empty when nothing has been classified.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List readAppProfiles();

  /// Saves or updates an [AppListDefinition] in `AppsConfig.app_lists`.
  /// Returns the updated encoded `PolicyBundle`, or throws `EDIT_CHALLENGE`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List saveAppList(Uint8List listBytes, int nowUnixMs);

  /// Deletes a custom [AppListDefinition] by id from `AppsConfig.app_lists`.
  /// Returns the updated encoded `PolicyBundle`, or throws `EDIT_CHALLENGE`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List deleteAppList(String listId, int nowUnixMs);

  /// Saves the global [PackageStrikePolicy] in `AppsConfig.strike_policy`.
  /// Returns the updated encoded `PolicyBundle`, or throws `EDIT_CHALLENGE`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List saveStrikePolicy(Uint8List policyBytes, int nowUnixMs);

  /// Leaves [packageId] open, or takes it off that list.
  /// [defaultApp] is a curated default. Empty when the change wrote.
  /// Otherwise `id\nkind\nwaitMinutes\nentity\nsentence`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String commitOpenApp(
    String packageId,
    String label,
    bool include,
    bool defaultApp,
    int nowUnixMs,
  );

  /// Adds and/or removes user-approved domain overrides on `NetworkPolicy.allowed_hosts`.
  /// Both payloads are encoded `NetworkPolicy` bytes. Empty when the change wrote.
  /// Otherwise `id\nkind\nwaitMinutes\nentity\nsentence`.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String commitAllowedHosts(
    Uint8List addHosts,
    Uint8List removeHosts,
    int nowUnixMs,
  );

  /// Encoded ActiveBlocks for the live bundle and eval context.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List activeBlocks();

  /// Writes block-release grants, or returns one protection challenge.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String commitBlockReleases(
    Uint8List batch,
    int nowUnixMs,
    int utcOffsetMinutes,
  );

  /// Encoded Grant messages that are still open.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<Uint8List> blockReleaseGrants(int nowUnixMs);

  /// Copies block-release grants out of a synced runtime into the local file.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void adoptBlockReleases(Uint8List runtimeState, int nowUnixMs);

  /// Deletes these block-release grants. Does not check protection.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void revokeBlockReleases(List<String> grantIds, int nowUnixMs);

  /// Grant ids turned back on that are still inside their old window.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<String> blockReleaseRevokedIds(int nowUnixMs);

  /// Drops one queued edit. The level stays.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String cancelEdit(String editId);

  /// Proves an NFC tag for one queued edit. Does not lower the level.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String completeEditNfc(String editId, Uint8List payload, int nowUnixMs);

  /// Proves a QR code for one queued edit. Does not lower the level.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String completeEditQr(String editId, String payload, int nowUnixMs);

  /// Encoded OutboxRecord list from the durable runtime outbox.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<Uint8List> readOutbox(String sinceId, int limit);

  /// Removes acknowledged records contiguous from the start of the outbox.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int acknowledgeOutbox(List<String> eventIds);

  /// Marks relay acceptance for one outbox buddy block record and partnership.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool markBuddyOutboxDispatched(String id, String partnershipId);

  /// Encoded OutboxRecord list of buddy blocks not yet dispatched to [partnershipId].
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<Uint8List> readBuddyOutbox(String partnershipId, int limit);

  /// Encoded RuntimeState from policy_store.pb.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List readRuntime();

  /// Enqueues a sanitized actual block only when its verdict opts in to buddy sharing.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  String enqueueBuddyBlock(Uint8List verdict, Uint8List block);

  /// Packages remembered as unsupported browsers.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<UnsupportedBrowserRow> unsupportedBrowsers();

  /// Drops one remembered package. Throws `EDIT_CHALLENGE` while protection is on.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void forgetUnsupportedBrowser(String appId, int nowUnixMs);

  /// Count of JPEG frames saved by an adult-flag DEBUG build (`adult-flags/`).
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  int adultFlagDebugCount();

  /// Deletes every file under `adult-flags/` (JPEGs and `flags.jsonl`).
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void clearAdultFlagDebug();

  /// Caches a relay-resolved posted limit for driving (fail open when unknown).
  void rememberDrivingLiveLimit(
    double latitude,
    double longitude,
    int limitKmh,
  );

  /// Re-reads DrivingConfig and arms or stops the GPS watch.
  void refreshDriving();

  /// Encoded PowerSnapshot covering the last [windowHours] (1, 24, or 168).
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List powerSnapshot(int windowHours);

  /// Persists non-weakening LocalPowerPrefs and returns the refreshed 24h PowerSnapshot.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  Uint8List applyLocalPowerPrefs(Uint8List prefs);

  /// Clears on-device power telemetry buckets.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  void resetPowerLedger();

  /// Encoded `SignalValue` list representing live on-device (or synced) extension facts
  /// such as Lychnikon prayers/readings, Calendar, Health Connect, and Driving.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<Uint8List> currentSignals();

  /// Encoded `UsageCounter` list for the current usage day on this device.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  List<Uint8List> currentUsageCounters();

  /// Human-readable device display name (e.g. Android `Build.MODEL` or Linux hostname).
  String deviceModelName();

  /// True when [host] matches the local adult blocklist index or explicit NSFW heuristics.
  /// Used as a local-only gate before any website favicon lookup.
  @TaskQueue(type: TaskQueueType.serialBackgroundThread)
  bool isSuspectedNsfwHost(String host);
}

@FlutterApi()
abstract class EnforcerEvents {
  void onBundle(Uint8List bundle);

  void onTamper(Uint8List tamper);

  void onSensor(Uint8List sensor);

  void onHeldInstall(String appId, String label);

  /// Ask Flutter to resolve a posted limit via the relay author proxy.
  void onDrivingLimitNeeded(
    double latitude,
    double longitude,
    double bearingDeg,
  );

  /// Lychnikon done-flags changed. Post the shared prayer facts now.
  void onPrayerFactsChanged();
}
