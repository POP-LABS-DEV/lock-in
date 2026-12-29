import 'package:flutter/services.dart';
import 'package:lockin_proto/lockin_proto.dart';

import '../enforcer_api.g.dart';
import 'macos_daemon_client.dart';

export '../host_platform.dart' show debugMacDesktopOverride, isMacDesktop;

/// Compile-time verified implementation of every [EnforcerApi] method over Mac `lockind-macos` UDS gRPC.
///
/// Any Pigeon API change causes a Dart compile error here until Linux parity is updated.
class MacEnforcerApi implements EnforcerApi {
  MacEnforcerApi({MacDaemonClient? client})
    : _client = client ?? MacDaemonClient.instance;

  final MacDaemonClient _client;

  @override
  // ignore: non_constant_identifier_names
  BinaryMessenger? get pigeonVar_binaryMessenger => null;

  @override
  // ignore: non_constant_identifier_names
  String get pigeonVar_messageChannelSuffix => '';

  Future<RpcValue> _call(String method, [List<RpcValue> args = const []]) =>
      _client.invokeEnforcer(method, args);

  RpcValue _encodeProof(AlarmUnlockProof proof) => rpcMap({
    'passphrase': rpcString(proof.passphrase ?? ''),
    'sentence': rpcString(proof.sentence ?? ''),
    'grant': rpcBytes(proof.grant ?? Uint8List(0)),
    'buddyLinked': rpcBool(proof.buddyLinked ?? false),
    'nowUnixMs': rpcInt(proof.nowUnixMs ?? 0),
    'trustedSecret': rpcString(proof.trustedSecret ?? ''),
    'utcOffsetMinutes': rpcInt(proof.utcOffsetMinutes ?? 0),
    'routeId': rpcString(proof.routeId ?? ''),
    'typed': rpcString(proof.typed ?? ''),
  });

  @override
  Future<String> coreVersion() async =>
      decodeString(await _call('coreVersion'));

  @override
  Future<Uint8List> evaluate(
    Uint8List bundle,
    Uint8List context,
    Uint8List event,
  ) async => decodeBytes(
    await _call('evaluate', [
      rpcBytes(bundle),
      rpcBytes(context),
      rpcBytes(event),
    ]),
  );

  @override
  Future<Uint8List> applyFlow(Uint8List flow, bool remove) async =>
      decodeBytes(await _call('applyFlow', [rpcBytes(flow), rpcBool(remove)]));

  @override
  Future<Uint8List> previewNow(Uint8List bundle, Uint8List request) async =>
      decodeBytes(
        await _call('previewNow', [rpcBytes(bundle), rpcBytes(request)]),
      );

  @override
  Future<Uint8List> readBundle() async =>
      decodeBytes(await _call('readBundle'));

  @override
  Future<Uint8List> readPendingEdits() async =>
      decodeBytes(await _call('readPendingEdits'));

  @override
  Future<void> writeBundle(Uint8List bundle) async {
    await _call('writeBundle', [rpcBytes(bundle)]);
  }

  @override
  Future<Uint8List> applyNight(Uint8List plan) async =>
      decodeBytes(await _call('applyNight', [rpcBytes(plan)]));

  @override
  Future<Uint8List> applyAlarms(Uint8List plans) async =>
      decodeBytes(await _call('applyAlarms', [rpcBytes(plans)]));

  @override
  Future<Uint8List> readAlarms() async =>
      decodeBytes(await _call('readAlarms'));

  @override
  Future<int> disableAlarm(String planId, AlarmUnlockProof proof) async =>
      decodeInt(
        await _call('disableAlarm', [rpcString(planId), _encodeProof(proof)]),
      );

  @override
  Future<String> addAlarmSound(
    Uint8List bytes,
    String ext,
    String name,
  ) async => decodeString(
    await _call('addAlarmSound', [
      rpcBytes(bytes),
      rpcString(ext),
      rpcString(name),
    ]),
  );

  @override
  Future<void> removeAlarmSound(String uuid) async {
    await _call('removeAlarmSound', [rpcString(uuid)]);
  }

  @override
  Future<List<AlarmSoundOption>> listAlarmSounds() async {
    final raw = await _call('listAlarmSounds');
    if (!raw.hasListValue()) return const [];
    return [
      for (final item in raw.listValue.items)
        () {
          final m = decodeMap(item);
          return AlarmSoundOption(
            uuid: decodeString(m['uuid'] ?? RpcValue()),
            name: decodeString(m['name'] ?? RpcValue()),
            ext: decodeString(m['ext'] ?? RpcValue()),
          );
        }(),
    ];
  }

  @override
  Future<void> previewAlarm(String soundId, int volumePercent) async {
    await _call('previewAlarm', [rpcString(soundId), rpcInt(volumePercent)]);
  }

  @override
  Future<void> stopAlarmPreview() async {
    await _call('stopAlarmPreview');
  }

  @override
  Future<Uint8List> commitment() async =>
      decodeBytes(await _call('commitment'));

  @override
  Future<Uint8List> raiseCommitment(String toLevelId, int nowUnixMs) async =>
      decodeBytes(
        await _call('raiseCommitment', [
          rpcString(toLevelId),
          rpcInt(nowUnixMs),
        ]),
      );

  @override
  Future<Uint8List> requestLower(String toLevelId, int nowUnixMs) async =>
      decodeBytes(
        await _call('requestLower', [rpcString(toLevelId), rpcInt(nowUnixMs)]),
      );

  @override
  Future<Uint8List> completeLower(int nowUnixMs) async =>
      decodeBytes(await _call('completeLower', [rpcInt(nowUnixMs)]));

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
  ) async => decodeBytes(
    await _call('turnOnProtection', [
      rpcString(passphrase),
      rpcString(sentence),
      rpcBool(buddy),
      rpcInt(delayMinutes),
      rpcInt(nowUnixMs),
      rpcString(trustedSecret),
      rpcInt(typedLength),
      rpcInt(utcOffsetMinutes),
      rpcInt(passphraseWindowStart),
      rpcInt(passphraseWindowEnd),
      rpcInt(passphraseWindowDays),
      rpcInt(buddyWindowStart),
      rpcInt(buddyWindowEnd),
      rpcInt(buddyWindowDays),
    ]),
  );

  @override
  Future<bool> checkPassphrase(
    String passphrase,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  ) async => decodeBool(
    await _call('checkPassphrase', [
      rpcString(passphrase),
      rpcInt(nowUnixMs),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
    ]),
  );

  @override
  Future<bool> checkSentence(
    String sentence,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  ) async => decodeBool(
    await _call('checkSentence', [
      rpcString(sentence),
      rpcInt(nowUnixMs),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
    ]),
  );

  @override
  Future<bool> checkTrustedSecret(
    String secret,
    int nowUnixMs,
    int utcOffsetMinutes,
    String routeId,
  ) async => decodeBool(
    await _call('checkTrustedSecret', [
      rpcString(secret),
      rpcInt(nowUnixMs),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
    ]),
  );

  @override
  Future<String> typedChallenge() async =>
      decodeString(await _call('typedChallenge'));

  @override
  Future<String> decommissionTypedChallenge() async =>
      decodeString(await _call('decommissionTypedChallenge'));

  @override
  Future<bool> checkTyped(String typed, int nowUnixMs) async => decodeBool(
    await _call('checkTyped', [rpcString(typed), rpcInt(nowUnixMs)]),
  );

  @override
  Future<bool> checkBuddy(
    Uint8List proof,
    int nowUnixMs,
    int utcOffsetMinutes,
  ) async => decodeBool(
    await _call('checkBuddy', [
      rpcBytes(proof),
      rpcInt(nowUnixMs),
      rpcInt(utcOffsetMinutes),
    ]),
  );

  @override
  Future<Uint8List> turnOnProtectionWays(Uint8List plan, int nowUnixMs) async =>
      decodeBytes(
        await _call('turnOnProtectionWays', [
          rpcBytes(plan),
          rpcInt(nowUnixMs),
        ]),
      );

  @override
  Future<Uint8List> scheduleProtection(
    Uint8List plan,
    int activateAtUnixMs,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('scheduleProtection', [
      rpcBytes(plan),
      rpcInt(activateAtUnixMs),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> rescheduleProtection(
    int activateAtUnixMs,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('rescheduleProtection', [
      rpcInt(activateAtUnixMs),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> cancelScheduledProtection(int nowUnixMs) async =>
      decodeBytes(
        await _call('cancelScheduledProtection', [rpcInt(nowUnixMs)]),
      );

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
  ) async => decodeBytes(
    await _call('turnOnProtectionRoute', [
      rpcString(passphrase),
      rpcString(sentence),
      rpcBool(buddy),
      rpcInt(waitMinutes),
      rpcInt(nowUnixMs),
      rpcString(trustedSecret),
      rpcBool(alone),
      rpcInt(typedLength),
    ]),
  );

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
  ) async => decodeBytes(
    await _call('requestProtectionOff', [
      rpcString(passphrase),
      rpcString(sentence),
      rpcBytes(grant),
      rpcBool(buddyLinked),
      rpcInt(nowUnixMs),
      rpcString(trustedSecret),
      rpcString(typed),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
    ]),
  );

  @override
  Future<void> noteRelay(bool reachable, int nowUnixMs) async {
    await _call('noteRelay', [rpcBool(reachable), rpcInt(nowUnixMs)]);
  }

  @override
  Future<int> relayLostAt() async => decodeInt(await _call('relayLostAt'));

  @override
  Future<Uint8List> screenStatus() async =>
      decodeBytes(await _call('screenStatus'));

  @override
  Future<Uint8List> tampers(int sinceMs) async =>
      decodeBytes(await _call('tampers', [rpcInt(sinceMs)]));

  @override
  Future<Uint8List> applyProfile(Uint8List profile, bool remove) async =>
      decodeBytes(
        await _call('applyProfile', [rpcBytes(profile), rpcBool(remove)]),
      );

  @override
  Future<Uint8List> applySettings(Uint8List settings) async =>
      decodeBytes(await _call('applySettings', [rpcBytes(settings)]));

  @override
  Future<Uint8List> applyHoldInstalls(
    bool hold,
    Uint8List grant,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('applyHoldInstalls', [
      rpcBool(hold),
      rpcBytes(grant),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> applyProtectAppOverwrite(
    bool protect,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('applyProtectAppOverwrite', [
      rpcBool(protect),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> applyBlockBrowserVpnExtensions(
    bool block,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('applyBlockBrowserVpnExtensions', [
      rpcBool(block),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> applyAppClassification(
    String appId,
    List<String> categories,
    bool block,
    int nowUnixMs,
    List<String> serviceIds,
  ) async => decodeBytes(
    await _call('applyAppClassification', [
      rpcString(appId),
      rpcStringList(categories),
      rpcBool(block),
      rpcInt(nowUnixMs),
      rpcStringList(serviceIds),
    ]),
  );

  @override
  Future<List<String>> unclassifiedHolds() async =>
      decodeStringList(await _call('unclassifiedHolds'));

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
  ) async => decodeBytes(
    await _call('releaseHeldApp', [
      rpcString(appId),
      rpcString(category),
      rpcString(passphrase),
      rpcString(sentence),
      rpcBytes(grant),
      rpcBool(buddyLinked),
      rpcInt(nowUnixMs),
      rpcString(trustedSecret),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
      rpcString(typed),
    ]),
  );

  @override
  Future<Uint8List> releaseHeldNfc(
    String appId,
    String category,
    Uint8List payload,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('releaseHeldNfc', [
      rpcString(appId),
      rpcString(category),
      rpcBytes(payload),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> releaseHeldQr(
    String appId,
    String category,
    String payload,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('releaseHeldQr', [
      rpcString(appId),
      rpcString(category),
      rpcString(payload),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> applyWebConfig(Uint8List config) async =>
      decodeBytes(await _call('applyWebConfig', [rpcBytes(config)]));

  @override
  Future<Uint8List> readNightRuntime() async =>
      decodeBytes(await _call('readNightRuntime'));

  @override
  Future<Uint8List> nightStatus() async =>
      decodeBytes(await _call('nightStatus'));

  @override
  Future<int> disarmNight(AlarmUnlockProof proof) async =>
      decodeInt(await _call('disarmNight', [_encodeProof(proof)]));

  @override
  Future<void> recordGrant(Uint8List grant) async {
    await _call('recordGrant', [rpcBytes(grant)]);
  }

  @override
  Future<Uint8List> passCheckEligibility(String planId) async =>
      decodeBytes(await _call('passCheckEligibility', [rpcString(planId)]));

  @override
  Future<Uint8List> passRequestLease(
    String planId,
    Uint8List buddyProof,
    String offlineTyped,
    int requestedMinutes,
    String reason,
  ) async => decodeBytes(
    await _call('passRequestLease', [
      rpcString(planId),
      rpcBytes(buddyProof),
      rpcString(offlineTyped),
      rpcInt(requestedMinutes),
      rpcString(reason),
    ]),
  );

  @override
  Future<List<Uint8List>> passActiveLeases() async =>
      decodeBytesList(await _call('passActiveLeases'));

  @override
  Future<void> storeShieldLease(Uint8List grant) async {
    await _call('storeShieldLease', [rpcBytes(grant)]);
  }

  @override
  Future<void> noteBlockAnswer(String id, String why) async {
    await _call('noteBlockAnswer', [rpcString(id), rpcString(why)]);
  }

  @override
  Future<Uint8List> readActivity() async =>
      decodeBytes(await _call('readActivity'));

  @override
  Future<void> writeReflection(String text) async {
    await _call('writeReflection', [rpcString(text)]);
  }

  @override
  Future<Uint8List> installExtension(
    Uint8List manifest,
    Uint8List config,
  ) async => decodeBytes(
    await _call('installExtension', [rpcBytes(manifest), rpcBytes(config)]),
  );

  @override
  Future<void> requestHealthConnectAccess() async {
    await _call('requestHealthConnectAccess');
  }

  @override
  Future<Uint8List> downloadProtectionQueue() async =>
      decodeBytes(await _call('downloadProtectionQueue'));

  @override
  Future<void> refreshDownloadProtection() async {
    await _call('refreshDownloadProtection');
  }

  @override
  Future<void> requestDownloadProtectionAccess() async {
    await _call('requestDownloadProtectionAccess');
  }

  @override
  Future<void> clearDownloadProtectionItem(String id) async {
    await _call('clearDownloadProtectionItem', [rpcString(id)]);
  }

  @override
  Future<void> quarantineDownloadProtectionItem(String id) async {
    await _call('quarantineDownloadProtectionItem', [rpcString(id)]);
  }

  @override
  Future<List<CalendarRow>> listCalendars() async {
    final raw = await _call('listCalendars');
    if (!raw.hasListValue()) return const [];
    return [
      for (final item in raw.listValue.items)
        () {
          final m = decodeMap(item);
          return CalendarRow(
            id: decodeString(m['id'] ?? RpcValue()),
            name: decodeString(m['name'] ?? RpcValue()),
            writable: decodeBool(m['writable'] ?? RpcValue()),
          );
        }(),
    ];
  }

  @override
  Future<CalendarDaySummary> calendarDaySummary(int nowUnixMs) async {
    final m = decodeMap(await _call('calendarDaySummary', [rpcInt(nowUnixMs)]));
    final rawEntries = m['entries'];
    final entries = <CalendarEntry>[
      if (rawEntries != null && rawEntries.hasListValue())
        for (final item in rawEntries.listValue.items)
          () {
            final em = decodeMap(item);
            return CalendarEntry(
              eventId: decodeString(em['eventId'] ?? RpcValue()),
              title: decodeString(em['title'] ?? RpcValue()),
              note: decodeString(em['note'] ?? RpcValue()),
              startMs: decodeInt(em['startMs'] ?? RpcValue()),
              endMs: decodeInt(em['endMs'] ?? RpcValue()),
              autoLogged: decodeBool(em['autoLogged'] ?? RpcValue()),
            );
          }(),
    ];
    final rawGaps = m['gaps'];
    final gaps = <CalendarGapSpan>[
      if (rawGaps != null && rawGaps.hasListValue())
        for (final item in rawGaps.listValue.items)
          () {
            final gm = decodeMap(item);
            return CalendarGapSpan(
              startMs: decodeInt(gm['startMs'] ?? RpcValue()),
              endMs: decodeInt(gm['endMs'] ?? RpcValue()),
            );
          }(),
    ];
    final rawSuggestions = m['suggestions'];
    final suggestions = <CalendarPlanSuggestion>[
      if (rawSuggestions != null && rawSuggestions.hasListValue())
        for (final item in rawSuggestions.listValue.items)
          () {
            final sm = decodeMap(item);
            return CalendarPlanSuggestion(
              title: decodeString(sm['title'] ?? RpcValue()),
              startMs: decodeInt(sm['startMs'] ?? RpcValue()),
              endMs: decodeInt(sm['endMs'] ?? RpcValue()),
            );
          }(),
    ];
    return CalendarDaySummary(
      entries: entries,
      gaps: gaps,
      suggestions: suggestions,
    );
  }

  @override
  Future<void> writeCalendarEntry(
    int startMs,
    int endMs,
    String title,
    String note,
    String eventId,
  ) async {
    await _call('writeCalendarEntry', [
      rpcInt(startMs),
      rpcInt(endMs),
      rpcString(title),
      rpcString(note),
      rpcString(eventId),
    ]);
  }

  @override
  Future<void> requestCalendarAccess() async {
    await _call('requestCalendarAccess');
  }

  @override
  Future<void> refreshCalendar() async {
    await _call('refreshCalendar');
  }

  @override
  Future<Uint8List> removeExtension(String extensionId) async =>
      decodeBytes(await _call('removeExtension', [rpcString(extensionId)]));

  @override
  Future<bool> hasBundledExtension() async =>
      decodeBool(await _call('hasBundledExtension'));

  @override
  Future<String> exportBundledExtension() async =>
      decodeString(await _call('exportBundledExtension'));

  @override
  Future<bool> openBundledExtension(String appId) async =>
      decodeBool(await _call('openBundledExtension', [rpcString(appId)]));

  @override
  Future<Uint8List> getBrowserRegistrations() async =>
      decodeBytes(await _call('getBrowserRegistrations'));

  @override
  Future<Uint8List> getExtensionCapabilities(String appId) async =>
      decodeBytes(await _call('getExtensionCapabilities', [rpcString(appId)]));

  @override
  Future<void> requestCapabilityReport(String appId) async {
    await _call('requestCapabilityReport', [rpcString(appId)]);
  }

  @override
  Future<void> requestSiteListSync() async {
    await _call('requestSiteListSync');
  }

  @override
  Future<Uint8List> freshNfcPayload() async =>
      decodeBytes(await _call('freshNfcPayload'));

  @override
  Future<Uint8List> commitNfcKey(Uint8List payload, int nowUnixMs) async =>
      decodeBytes(
        await _call('commitNfcKey', [rpcBytes(payload), rpcInt(nowUnixMs)]),
      );

  @override
  Future<Uint8List> presentNfcKey(Uint8List payload, int nowUnixMs) async =>
      decodeBytes(
        await _call('presentNfcKey', [rpcBytes(payload), rpcInt(nowUnixMs)]),
      );

  @override
  Future<String> mintQrText() async => decodeString(await _call('mintQrText'));

  @override
  Future<Uint8List> commitQrKey(String payload, int nowUnixMs) async =>
      decodeBytes(
        await _call('commitQrKey', [rpcString(payload), rpcInt(nowUnixMs)]),
      );

  @override
  Future<Uint8List> presentQrKey(String payload, int nowUnixMs) async =>
      decodeBytes(
        await _call('presentQrKey', [rpcString(payload), rpcInt(nowUnixMs)]),
      );

  @override
  Future<int> requestDecommission(AlarmUnlockProof proof) async =>
      decodeInt(await _call('requestDecommission', [_encodeProof(proof)]));

  @override
  Future<int> verifyStoredBarrier(AlarmUnlockProof proof) async =>
      decodeInt(await _call('verifyStoredBarrier', [_encodeProof(proof)]));

  @override
  Future<int> requestDecommissionLayered(
    AlarmUnlockProof proof,
    AlarmUnlockProof? extraProof,
  ) async => decodeInt(
    await _call('requestDecommissionLayered', [
      _encodeProof(proof),
      _encodeProof(extraProof ?? AlarmUnlockProof()),
    ]),
  );

  @override
  Future<Uint8List> saveDecommissionProtectionPlan(
    Uint8List plan,
    bool clear,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('saveDecommissionProtectionPlan', [
      rpcBytes(plan),
      rpcBool(clear),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> scheduleRearm(
    String entity,
    String entityId,
    String field,
    int rearmAtUnixMs,
    String label,
  ) async => decodeBytes(
    await _call('scheduleRearm', [
      rpcString(entity),
      rpcString(entityId),
      rpcString(field),
      rpcInt(rearmAtUnixMs),
      rpcString(label),
    ]),
  );

  @override
  Future<Uint8List> cancelRearm(String id) async =>
      decodeBytes(await _call('cancelRearm', [rpcString(id)]));

  @override
  Future<Uint8List> applyDueRearms(int nowUnixMs) async =>
      decodeBytes(await _call('applyDueRearms', [rpcInt(nowUnixMs)]));

  @override
  Future<Uint8List> cancelDecommission() async =>
      decodeBytes(await _call('cancelDecommission'));

  @override
  Future<bool> applyEmergency(Uint8List signedReset) async =>
      decodeBool(await _call('applyEmergency', [rpcBytes(signedReset)]));

  @override
  Future<Uint8List> insertLevel(
    String id,
    String title,
    String summary,
  ) async => decodeBytes(
    await _call('insertLevel', [
      rpcString(id),
      rpcString(title),
      rpcString(summary),
    ]),
  );

  @override
  Future<Uint8List> renameLevel(
    String id,
    String title,
    String summary,
  ) async => decodeBytes(
    await _call('renameLevel', [
      rpcString(id),
      rpcString(title),
      rpcString(summary),
    ]),
  );

  @override
  Future<Uint8List> reorderLevels(List<String> levelIds) async =>
      decodeBytes(await _call('reorderLevels', [rpcStringList(levelIds)]));

  @override
  Future<Uint8List> deleteLevel(String id) async =>
      decodeBytes(await _call('deleteLevel', [rpcString(id)]));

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
  ) async => decodeBytes(
    await _call('requestProtectionOffToward', [
      rpcString(passphrase),
      rpcString(sentence),
      rpcBytes(grant),
      rpcBool(buddyLinked),
      rpcInt(nowUnixMs),
      rpcString(trustedSecret),
      rpcString(typed),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
      rpcString(targetLevelId),
    ]),
  );

  @override
  Future<Uint8List> presentNfcKeyToward(
    Uint8List payload,
    int nowUnixMs,
    String targetLevelId,
  ) async => decodeBytes(
    await _call('presentNfcKeyToward', [
      rpcBytes(payload),
      rpcInt(nowUnixMs),
      rpcString(targetLevelId),
    ]),
  );

  @override
  Future<Uint8List> presentQrKeyToward(
    String payload,
    int nowUnixMs,
    String targetLevelId,
  ) async => decodeBytes(
    await _call('presentQrKeyToward', [
      rpcString(payload),
      rpcInt(nowUnixMs),
      rpcString(targetLevelId),
    ]),
  );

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
  ) async => decodeString(
    await _call('completeEdit', [
      rpcString(editId),
      rpcString(passphrase),
      rpcString(sentence),
      rpcBytes(grant),
      rpcBool(buddyLinked),
      rpcInt(nowUnixMs),
      rpcString(trustedSecret),
      rpcString(typed),
      rpcInt(utcOffsetMinutes),
      rpcString(routeId),
    ]),
  );

  @override
  Future<String> beginBuddyUnlink(int nowUnixMs) async =>
      decodeString(await _call('beginBuddyUnlink', [rpcInt(nowUnixMs)]));

  @override
  Future<String> beginBuddyBrowsingOff(int nowUnixMs) async =>
      decodeString(await _call('beginBuddyBrowsingOff', [rpcInt(nowUnixMs)]));

  @override
  Future<Uint8List> readAppProfiles() async =>
      decodeBytes(await _call('readAppProfiles'));

  @override
  Future<Uint8List> saveAppList(Uint8List listBytes, int nowUnixMs) async =>
      decodeBytes(
        await _call('saveAppList', [rpcBytes(listBytes), rpcInt(nowUnixMs)]),
      );

  @override
  Future<Uint8List> deleteAppList(String listId, int nowUnixMs) async =>
      decodeBytes(
        await _call('deleteAppList', [rpcString(listId), rpcInt(nowUnixMs)]),
      );

  @override
  Future<Uint8List> saveStrikePolicy(
    Uint8List policyBytes,
    int nowUnixMs,
  ) async => decodeBytes(
    await _call('saveStrikePolicy', [rpcBytes(policyBytes), rpcInt(nowUnixMs)]),
  );

  @override
  Future<String> commitOpenApp(
    String packageId,
    String label,
    bool include,
    bool defaultApp,
    int nowUnixMs,
  ) async => decodeString(
    await _call('commitOpenApp', [
      rpcString(packageId),
      rpcString(label),
      rpcBool(include),
      rpcBool(defaultApp),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<String> commitAllowedHosts(
    Uint8List addHosts,
    Uint8List removeHosts,
    int nowUnixMs,
  ) async => decodeString(
    await _call('commitAllowedHosts', [
      rpcBytes(addHosts),
      rpcBytes(removeHosts),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<Uint8List> activeBlocks() async =>
      decodeBytes(await _call('activeBlocks', const []));

  @override
  Future<String> commitBlockReleases(
    Uint8List batch,
    int nowUnixMs,
    int utcOffsetMinutes,
  ) async => decodeString(
    await _call('commitBlockReleases', [
      rpcBytes(batch),
      rpcInt(nowUnixMs),
      rpcInt(utcOffsetMinutes),
    ]),
  );

  @override
  Future<List<Uint8List>> blockReleaseGrants(int nowUnixMs) async =>
      decodeBytesList(await _call('blockReleaseGrants', [rpcInt(nowUnixMs)]));

  @override
  Future<void> adoptBlockReleases(Uint8List runtimeState, int nowUnixMs) async {
    await _call('adoptBlockReleases', [
      rpcBytes(runtimeState),
      rpcInt(nowUnixMs),
    ]);
  }

  @override
  Future<void> revokeBlockReleases(List<String> grantIds, int nowUnixMs) async {
    await _call('revokeBlockReleases', [
      rpcStringList(grantIds),
      rpcInt(nowUnixMs),
    ]);
  }

  @override
  Future<List<String>> blockReleaseRevokedIds(int nowUnixMs) async =>
      decodeStringList(
        await _call('blockReleaseRevokedIds', [rpcInt(nowUnixMs)]),
      );

  @override
  Future<String> cancelEdit(String editId) async =>
      decodeString(await _call('cancelEdit', [rpcString(editId)]));

  @override
  Future<String> completeEditNfc(
    String editId,
    Uint8List payload,
    int nowUnixMs,
  ) async => decodeString(
    await _call('completeEditNfc', [
      rpcString(editId),
      rpcBytes(payload),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<String> completeEditQr(
    String editId,
    String payload,
    int nowUnixMs,
  ) async => decodeString(
    await _call('completeEditQr', [
      rpcString(editId),
      rpcString(payload),
      rpcInt(nowUnixMs),
    ]),
  );

  @override
  Future<List<Uint8List>> readOutbox(String sinceId, int limit) async =>
      decodeBytesList(
        await _call('readOutbox', [rpcString(sinceId), rpcInt(limit)]),
      );

  @override
  Future<int> acknowledgeOutbox(List<String> eventIds) async =>
      decodeInt(await _call('acknowledgeOutbox', [rpcStringList(eventIds)]));

  @override
  Future<bool> markBuddyOutboxDispatched(
    String id,
    String partnershipId,
  ) async => decodeBool(
    await _call('markBuddyOutboxDispatched', [
      rpcString(id),
      rpcString(partnershipId),
    ]),
  );

  @override
  Future<List<Uint8List>> readBuddyOutbox(
    String partnershipId,
    int limit,
  ) async => decodeBytesList(
    await _call('readBuddyOutbox', [rpcString(partnershipId), rpcInt(limit)]),
  );

  @override
  Future<Uint8List> readRuntime() async =>
      decodeBytes(await _call('readRuntime'));

  @override
  Future<String> enqueueBuddyBlock(Uint8List verdict, Uint8List block) async =>
      decodeString(
        await _call('enqueueBuddyBlock', [rpcBytes(verdict), rpcBytes(block)]),
      );

  @override
  Future<List<UnsupportedBrowserRow>> unsupportedBrowsers() async {
    final raw = await _call('unsupportedBrowsers');
    if (!raw.hasListValue()) return const [];
    return [
      for (final item in raw.listValue.items)
        () {
          final m = decodeMap(item);
          return UnsupportedBrowserRow(
            appId: decodeString(m['appId'] ?? RpcValue()),
            reason: decodeString(m['reason'] ?? RpcValue()),
          );
        }(),
    ];
  }

  @override
  Future<void> forgetUnsupportedBrowser(String appId, int nowUnixMs) async {
    await _call('forgetUnsupportedBrowser', [
      rpcString(appId),
      rpcInt(nowUnixMs),
    ]);
  }

  @override
  Future<int> adultFlagDebugCount() async =>
      decodeInt(await _call('adultFlagDebugCount'));

  @override
  Future<void> clearAdultFlagDebug() async {
    await _call('clearAdultFlagDebug');
  }

  @override
  Future<void> rememberDrivingLiveLimit(
    double latitude,
    double longitude,
    int limitKmh,
  ) async {
    await _call('rememberDrivingLiveLimit', [
      rpcDouble(latitude),
      rpcDouble(longitude),
      rpcInt(limitKmh),
    ]);
  }

  @override
  Future<void> refreshDriving() async {
    await _call('refreshDriving');
  }

  @override
  Future<Uint8List> powerSnapshot(int windowHours) async =>
      decodeBytes(await _call('powerSnapshot', [rpcInt(windowHours)]));

  @override
  Future<Uint8List> applyLocalPowerPrefs(Uint8List prefs) async =>
      decodeBytes(await _call('applyLocalPowerPrefs', [rpcBytes(prefs)]));

  @override
  Future<void> resetPowerLedger() async {
    await _call('resetPowerLedger');
  }

  @override
  Future<List<Uint8List>> currentSignals() async =>
      decodeBytesList(await _call('currentSignals'));

  @override
  Future<List<Uint8List>> currentUsageCounters() async =>
      decodeBytesList(await _call('currentUsageCounters'));

  @override
  Future<String> deviceModelName() async =>
      decodeString(await _call('deviceModelName'));

  @override
  Future<bool> isSuspectedNsfwHost(String host) async =>
      decodeBool(await _call('isSuspectedNsfwHost', [rpcString(host)]));

  /// Proxies a safe website favicon lookup through the connected Lock-In relay
  /// via `lockind`. Returns empty bytes when unpaired or relay is unavailable.
  Future<Uint8List> fetchRelaySiteFavicon(String host) async =>
      decodeBytes(await _call('fetchRelaySiteFavicon', [rpcString(host)]));

  /// Mac protection flag updates (classified through `lockin_policy::classify_macos`).
  Future<Uint8List> commitMacProtections(
    String levelId,
    Uint8List protections,
  ) async => decodeBytes(
    await _call('commitMacProtections', [
      rpcString(levelId),
      rpcBytes(protections),
    ]),
  );

  /// Kept so a shared caller can still name the Linux method. Mac classifies
  /// the payload as `MacProtections`.
  Future<Uint8List> commitLinuxProtections(
    String levelId,
    Uint8List protections,
  ) async => commitMacProtections(levelId, protections);
}
