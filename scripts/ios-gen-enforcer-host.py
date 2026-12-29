#!/usr/bin/env python3
"""Emit Swift EnforcerHost bodies from the generated Pigeon protocol.

Policy-store methods call UniFFI. Android-only methods throw unsupported.
"""

from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PROTO = ROOT / "app/packages/lockin_enforcer/ios/Classes/EnforcerApi.g.swift"
FFI = ROOT / "app/packages/lockin_enforcer/ios/Classes/lockin_ffi.swift"
OUT = ROOT / "app/packages/lockin_enforcer/ios/Classes/EnforcerHost.swift"

UNSUPPORTED = {
    "requestHealthConnectAccess",
    "downloadProtectionQueue",
    "refreshDownloadProtection",
    "requestDownloadProtectionAccess",
    "clearDownloadProtectionItem",
    "quarantineDownloadProtectionItem",
    "freshNfcPayload",
    "commitNfcKey",
    "presentNfcKey",
    "presentNfcKeyToward",
    "completeEditNfc",
    "releaseHeldNfc",
    "requestDecommission",
    "requestDecommissionLayered",
    "saveDecommissionProtectionPlan",
    "cancelDecommission",
    "decommissionTypedChallenge",
    "adultFlagDebugCount",
    "clearAdultFlagDebug",
}

# Hand bodies keyed by method name. `sig` is filled from the protocol line.
BODIES: dict[str, str] = {}


def proto_methods(text: str) -> list[tuple[str, str]]:
    start = text.index("protocol EnforcerApi {")
    end = text.index("\n}\n", start)
    block = text[start:end]
    methods: list[tuple[str, str]] = []
    for line in block.splitlines():
        m = re.match(r"  func (\w+)\(.*\) throws.*$", line)
        if m:
            methods.append((m.group(1), line.strip()))
    return methods


def ret_type(sig: str) -> str | None:
    if " throws -> " in sig:
        return sig.split(" throws -> ", 1)[1]
    return None


def unsupported_body(name: str, sig: str) -> str:
    ret = ret_type(sig)
    throw = f'throw unsupported("{name}")'
    if ret is None:
        return f"    {throw}"
    return f"    {throw}"


def uniffi_names() -> list[str]:
    if not FFI.exists():
        return []
    return re.findall(r"^public func (\w+)\(", FFI.read_text(), re.M)


def prefix_uniffi(body: str) -> str:
    names = sorted(uniffi_names(), key=len, reverse=True)
    for name in names:
        body = re.sub(rf"(?<![.\w]){name}\(", f"UniFfi.{name}(", body)
    return body


def emit_method(name: str, sig: str) -> str:
    impl = sig.replace("func ", "func ", 1)
    if name in BODIES:
        body = BODIES[name]
    elif name in UNSUPPORTED:
        body = unsupported_body(name, sig)
    else:
        body = unsupported_body(name, sig)
    return f"  {impl} {{\n{prefix_uniffi(body)}\n  }}\n"


def fill_bodies() -> None:
    d = "try dir()"
    data = "typed.data"
    BODIES.update(
        {
            "coreVersion": "    return coreVersion()",
            "evaluate": "    return try bytes(evaluate(bundle: bundle.data, context: context.data, event: event.data))",
            "applyFlow": f"""    let outcome = try commitFlowEdit(filesDir: {d}, flow: flow.data, remove: remove, nowUnixMs: nowMs())
    try finish(outcome)
    return typed(outcome.bundle)""",
            "previewNow": "    return try bytes(previewNow(bundle: bundle.data, request: request.data))",
            "readBundle": f"    return try bytes(readBundle(filesDir: {d}))",
            "readPendingEdits": f"""    let url = URL(fileURLWithPath: {d}).appendingPathComponent("pending_edits.pb")
    guard FileManager.default.fileExists(atPath: url.path) else {{ return typed(Data()) }}
    return typed(try Data(contentsOf: url))""",
            "writeBundle": f"""    let outcome = try commitRestoreBundle(filesDir: {d}, bundle: bundle.data, nowUnixMs: nowMs())
    try finish(outcome)""",
            "applyNight": f"""    let outcome = try commitNightPlan(filesDir: {d}, plan: plan.data, nowUnixMs: nowMs())
    try finish(outcome)
    return typed(outcome.bundle)""",
            "applyAlarms": f"""    let outcome = try commitAlarmPlans(filesDir: {d}, plans: plans.data, nowUnixMs: nowMs())
    try finish(outcome)
    AlarmSchedulerIos.sync(deferRing: false)
    return typed(outcome.bundle)""",
            "readAlarms": f"    return try bytes(readAlarmPlans(filesDir: {d}))",
            "disableAlarm": f"""    let wait = try disarmAlarm(filesDir: {d}, planId: planId.trimmingCharacters(in: .whitespaces), proof: proof.rust)
    AlarmSchedulerIos.cancel(planId: planId)
    AlarmSchedulerIos.sync(deferRing: true)
    return Int64(wait)""",
            "addAlarmSound": f"    return try addAlarmSound(filesDir: {d}, bytes: bytes.data, ext: ext, name: name)",
            "removeAlarmSound": f"    try removeAlarmSound(filesDir: {d}, uuid: uuid)",
            "listAlarmSounds": f"""    return try listAlarmSounds(filesDir: {d}).map {{
      AlarmSoundOption(uuid: $0.uuid, name: $0.name, ext: $0.ext)
    }}""",
            "previewAlarm": "    try AlarmPreview.play(soundId: soundId, volumePercent: volumePercent)",
            "stopAlarmPreview": "    AlarmPreview.stop()",
            "commitment": f"    return try bytes(readCommitment(filesDir: {d}))",
            "raiseCommitment": f"""    let next = try raiseStoredCommitment(filesDir: {d}, toLevelId: toLevelId, nowUnixMs: nowUnixMs)
    ScreenTimeEnforcer.shared.applyFromStore()
    return typed(next)""",
            "requestLower": f"    return try bytes(requestStoredLower(filesDir: {d}, toLevelId: toLevelId, nowUnixMs: nowUnixMs))",
            "completeLower": f"""    let next = try completeStoredLower(filesDir: {d}, nowUnixMs: nowUnixMs)
    ScreenTimeEnforcer.shared.applyFromStore()
    return typed(next)""",
            "turnOnProtection": f"""    return try bytes(turnOnProtection(
      filesDir: {d}, passphrase: passphrase, sentence: sentence, buddy: buddy,
      delayMinutes: Int32(delayMinutes), nowUnixMs: nowUnixMs, trustedSecret: trustedSecret,
      utcOffsetMinutes: Int32(utcOffsetMinutes), passphraseWindowStart: Int32(passphraseWindowStart),
      passphraseWindowEnd: Int32(passphraseWindowEnd), passphraseWindowDays: Int32(passphraseWindowDays),
      buddyWindowStart: Int32(buddyWindowStart), buddyWindowEnd: Int32(buddyWindowEnd),
      buddyWindowDays: Int32(buddyWindowDays), typedLength: Int32(typedLength)))""",
            "checkPassphrase": f"    return try checkProtectionPassphrase(filesDir: {d}, passphrase: passphrase, nowUnixMs: nowUnixMs, utcOffsetMinutes: Int32(utcOffsetMinutes), routeId: routeId)",
            "checkSentence": f"    return try checkProtectionPhrase(filesDir: {d}, sentence: sentence, nowUnixMs: nowUnixMs, utcOffsetMinutes: Int32(utcOffsetMinutes), routeId: routeId)",
            "checkTrustedSecret": f"    return try checkTrustedSecret(filesDir: {d}, secret: secret, nowUnixMs: nowUnixMs, utcOffsetMinutes: Int32(utcOffsetMinutes), routeId: routeId)",
            "typedChallenge": f"    return try typedChallenge(filesDir: {d})",
            "checkTyped": f"    return try checkTyped(filesDir: {d}, typed: typed, nowUnixMs: nowUnixMs)",
            "checkBuddy": f"    return checkBuddyProof(filesDir: {d}, proof: proof.data, nowUnixMs: nowUnixMs, utcOffsetMinutes: Int32(utcOffsetMinutes))",
            "turnOnProtectionWays": f"    return try bytes(turnOnProtectionWays(filesDir: {d}, plan: plan.data, nowUnixMs: nowUnixMs))",
            "scheduleProtection": f"    return try bytes(scheduleProtection(filesDir: {d}, plan: plan.data, activateAtUnixMs: activateAtUnixMs, nowUnixMs: nowUnixMs))",
            "rescheduleProtection": f"    return try bytes(rescheduleProtection(filesDir: {d}, activateAtUnixMs: activateAtUnixMs, nowUnixMs: nowUnixMs))",
            "cancelScheduledProtection": f"    return try bytes(cancelScheduledProtection(filesDir: {d}, nowUnixMs: nowUnixMs))",
            "turnOnProtectionRoute": f"""    return try bytes(turnOnProtectionRoute(
      filesDir: {d}, passphrase: passphrase, sentence: sentence, buddy: buddy,
      waitMinutes: Int32(waitMinutes), nowUnixMs: nowUnixMs, trustedSecret: trustedSecret,
      alone: alone, typedLength: Int32(typedLength)))""",
            "requestProtectionOff": f"""    return try bytes(requestProtectionOff(
      filesDir: {d}, passphrase: passphrase, sentence: sentence, grant: grant.data,
      buddyLinked: buddyLinked, nowUnixMs: nowUnixMs, trustedSecret: trustedSecret,
      utcOffsetMinutes: Int32(utcOffsetMinutes), routeId: routeId, typed: typed, targetLevelId: ""))""",
            "noteRelay": f"    try noteRelay(filesDir: {d}, reachable: reachable, nowUnixMs: nowUnixMs)",
            "relayLostAt": f"    return try relayLostAt(filesDir: {d})",
            "screenStatus": """    return typed(ProtoWire.screenWatchUnavailable())""",
            "tampers": f"    return try bytes(tamperLog(filesDir: {d}, sinceUnixMs: sinceMs))",
            "applyProfile": f"""    let merged = try applyProfile(filesDir: {d}, profile: profile.data, remove: remove)
    ScreenTimeEnforcer.shared.applyFromStore()
    SafariProjection.publishFromStore()
    return typed(merged)""",
            "applySettings": f"    return try bytes(applySettings(filesDir: {d}, settings: settings.data))",
            "applyHoldInstalls": f"    return try bytes(applyHoldInstalls(filesDir: {d}, hold: hold, grant: grant.data, nowUnixMs: nowUnixMs))",
            "applyProtectAppOverwrite": f"    return try bytes(applyProtectAppOverwrite(filesDir: {d}, protect: protect, nowUnixMs: nowUnixMs))",
            "applyBlockBrowserVpnExtensions": f"    return try bytes(applyBlockBrowserVpnExtensions(filesDir: {d}, block: block, nowUnixMs: nowUnixMs))",
            "applyAppClassification": f"    return try bytes(applyAppClassification(filesDir: {d}, appId: appId, categories: categories, block: block, nowUnixMs: nowUnixMs, serviceIds: serviceIds))",
            "unclassifiedHolds": f"    return try unclassifiedHolds(filesDir: {d})",
            "releaseHeldApp": f"""    return try bytes(releaseHeldApp(
      filesDir: {d}, appId: appId, category: category, passphrase: passphrase,
      sentence: sentence, grant: grant.data, buddyLinked: buddyLinked, nowUnixMs: nowUnixMs,
      trustedSecret: trustedSecret, utcOffsetMinutes: Int32(utcOffsetMinutes),
      routeId: routeId, typed: typed))""",
            "releaseHeldQr": f"""    return try bytes(releaseHeldQr(filesDir: {d}, appId: appId, category: category, payload: payload, nowUnixMs: nowUnixMs))""",
            "applyWebConfig": f"""    let merged = try applyWebConfig(filesDir: {d}, config: config.data, nowUnixMs: nowMs())
    SafariProjection.publishFromStore()
    return typed(merged)""",
            "readNightRuntime": f"    return try bytes(readNightRuntime(filesDir: {d}))",
            "nightStatus": f"""    let now = nowMs()
    let offset = Int32(TimeZone.current.secondsFromGMT(for: Date()) / 60)
    return try bytes(nightStatus(filesDir: {d}, nowUnixMs: now, utcOffsetMinutes: offset))""",
            "disarmNight": f"    return Int64(try disarmNight(filesDir: {d}, proof: proof.rust))",
            "recordGrant": "    ActivityStore.shared.recordGrant(grant.data)",
            "passCheckEligibility": f"    return try bytes(passCheckEligibility(filesDir: {d}, planId: planId))",
            "passRequestLease": f"    return try bytes(passRequestLease(filesDir: {d}, planId: planId, buddyProof: buddyProof.data, offlineTyped: offlineTyped, requestedMinutes: Int32(requestedMinutes), reason: reason))",
            "passActiveLeases": f"    return try passActiveLeases(filesDir: {d}).map(typed)",
            "storeShieldLease": "    ScreenTimeEnforcer.shared.applyFromStore()",
            "noteBlockAnswer": "    ActivityStore.shared.noteBlockAnswer(id: id, why: why)",
            "readActivity": "    return typed(ActivityStore.shared.read())",
            "writeReflection": "    ActivityStore.shared.writeReflection(text)",
            "installExtension": f"    return try bytes(installExtension(filesDir: {d}, manifest: manifest.data, config: config.data, nowUnixMs: nowMs()))",
            "removeExtension": f"    return try bytes(removeExtension(filesDir: {d}, extensionId: extensionId, nowUnixMs: nowMs()))",
            "getBrowserRegistrations": "    return typed(SafariProjection.registrations())",
            "getExtensionCapabilities": "    return typed(SafariProjection.capabilities(appId: appId))",
            "requestCapabilityReport": "    SafariProjection.publishFromStore()",
            "requestSiteListSync": "    SiteListSyncIos.sync()",
            "mintQrText": "    return mintQrText()",
            "commitQrKey": f"    return try bytes(commitQrKey(filesDir: {d}, payload: payload, nowUnixMs: nowUnixMs))",
            "presentQrKey": f"    return try bytes(presentQrKey(filesDir: {d}, payload: payload, nowUnixMs: nowUnixMs, targetLevelId: \"\"))",
            "verifyStoredBarrier": f"    return Int64(try verifyStoredBarrier(filesDir: {d}, proof: proof.rust))",
            "scheduleRearm": f"    return try bytes(scheduleRearm(filesDir: {d}, entity: entity, entityId: entityId, field: field, rearmAtUnixMs: rearmAtUnixMs, label: label))",
            "cancelRearm": f"    return try bytes(cancelRearm(filesDir: {d}, id: id))",
            "applyDueRearms": f"    return try bytes(applyDueRearms(filesDir: {d}, nowUnixMs: nowUnixMs).bundle)",
            "applyEmergency": f"    return try applyEmergency(filesDir: {d}, signedReset: signedReset.data)",
            "insertLevel": f"    return try bytes(insertStoredLevel(filesDir: {d}, id: id, title: title, summary: summary))",
            "renameLevel": f"    return try bytes(renameStoredLevel(filesDir: {d}, id: id, title: title, summary: summary))",
            "reorderLevels": f"    return try bytes(reorderStoredLevels(filesDir: {d}, order: levelIds))",
            "deleteLevel": f"    return try bytes(deleteStoredLevel(filesDir: {d}, id: id))",
            "requestProtectionOffToward": f"""    return try bytes(requestProtectionOff(
      filesDir: {d}, passphrase: passphrase, sentence: sentence, grant: grant.data,
      buddyLinked: buddyLinked, nowUnixMs: nowUnixMs, trustedSecret: trustedSecret,
      utcOffsetMinutes: Int32(utcOffsetMinutes), routeId: routeId, typed: typed,
      targetLevelId: targetLevelId))""",
            "presentQrKeyToward": f"    return try bytes(presentQrKey(filesDir: {d}, payload: payload, nowUnixMs: nowUnixMs, targetLevelId: targetLevelId))",
            "completeEdit": f"""    let outcome = try completeEdit(
      filesDir: {d}, editId: editId, passphrase: passphrase, sentence: sentence,
      grant: grant.data, buddyLinked: buddyLinked, nowUnixMs: nowUnixMs,
      trustedSecret: trustedSecret, utcOffsetMinutes: Int32(utcOffsetMinutes),
      routeId: routeId, typed: typed)
    try finish(outcome)
    return editText(outcome)""",
            "beginBuddyUnlink": f"""    let outcome = try beginBuddyUnlink(filesDir: {d}, nowUnixMs: nowUnixMs)
    try finish(outcome)
    return editText(outcome)""",
            "beginBuddyBrowsingOff": f"""    let outcome = try beginBuddyBrowsingOff(filesDir: {d}, nowUnixMs: nowUnixMs)
    try finish(outcome)
    return editText(outcome)""",
            "readAppProfiles": f"    return try bytes(readAppProfiles(filesDir: {d}))",
            "saveAppList": f"    return try bytes(saveAppList(filesDir: {d}, listBytes: listBytes.data, nowUnixMs: nowUnixMs))",
            "deleteAppList": f"    return try bytes(deleteAppList(filesDir: {d}, listId: listId, nowUnixMs: nowUnixMs))",
            "saveStrikePolicy": f"    return try bytes(saveStrikePolicy(filesDir: {d}, policyBytes: policyBytes.data, nowUnixMs: nowUnixMs))",
            "commitOpenApp": f"""    let outcome = try commitOpenApp(filesDir: {d}, packageId: packageId, label: label, include: include, defaultApp: defaultApp, nowUnixMs: nowUnixMs)
    try finish(outcome)
    return editText(outcome)""",
            "commitAllowedHosts": f"""    let outcome = try commitAllowedHosts(filesDir: {d}, addHosts: addHosts.data, removeHosts: removeHosts.data, nowUnixMs: nowUnixMs)
    try finish(outcome)
    return editText(outcome)""",
            "activeBlocks": f"""    let bundle = try readBundle(filesDir: {d})
    let context = UsageStoreIos.evalContextUsage()
    return try bytes(activeBlocks(bundle: bundle, context: context))""",
            "commitBlockReleases": f"""    let outcome = try commitBlockReleases(filesDir: {d}, batch: batch.data, nowUnixMs: nowUnixMs, utcOffsetMinutes: utcOffsetMinutes)
    try finish(outcome)
    ScreenTimeEnforcer.shared.applyFromStore()
    return editText(outcome)""",
            "blockReleaseGrants": f"    return try blockReleaseGrants(filesDir: {d}, nowUnixMs: nowUnixMs).map(typed)",
            "adoptBlockReleases": f"    try adoptBlockReleases(filesDir: {d}, runtimeState: runtimeState.data, nowUnixMs: nowUnixMs)",
            "revokeBlockReleases": f"    try revokeBlockReleases(filesDir: {d}, grantIds: grantIds, nowUnixMs: nowUnixMs)",
            "blockReleaseRevokedIds": f"    return try blockReleaseRevokedIds(filesDir: {d}, nowUnixMs: nowUnixMs)",
            "cancelEdit": f"""    let outcome = try cancelPendingEdit(filesDir: {d}, editId: editId)
    try finish(outcome)
    return editText(outcome)""",
            "completeEditQr": f"""    let outcome = try completeEditQr(filesDir: {d}, editId: editId, payload: payload, nowUnixMs: nowUnixMs)
    try finish(outcome)
    return editText(outcome)""",
            "readOutbox": f"    return try readOutbox(filesDir: {d}, sinceId: sinceId, limit: UInt32(limit)).map(typed)",
            "acknowledgeOutbox": f"    return Int64(try acknowledgeOutbox(filesDir: {d}, eventIds: eventIds))",
            "markBuddyOutboxDispatched": f"    return try markBuddyOutboxDispatched(filesDir: {d}, id: id, partnershipId: partnershipId)",
            "readBuddyOutbox": f"    return try readBuddyOutbox(filesDir: {d}, partnershipId: partnershipId, limit: UInt32(limit)).map(typed)",
            "readRuntime": f"    return try bytes(readRuntime(filesDir: {d}))",
            "enqueueBuddyBlock": f"    return try enqueueBuddyBlock(filesDir: {d}, verdict: verdict.data, block: block.data)",
            "unsupportedBrowsers": "    return UnsupportedBrowsersIos.rows()",
            "forgetUnsupportedBrowser": "    try UnsupportedBrowsersIos.forget(appId: appId, nowUnixMs: nowUnixMs)",
            "hasBundledExtension": "    return SafariProjection.hasBundledExtension()",
            "exportBundledExtension": "    return SafariProjection.exportBundledExtension()",
            "openBundledExtension": "    _ = appId\n    return SafariProjection.openBundledExtension()",
            "rememberDrivingLiveLimit": "    DrivingHostIos.shared.rememberLiveLimit(latitude: latitude, longitude: longitude, limitKmh: limitKmh)",
            "refreshDriving": "    DrivingHostIos.shared.refresh()",
            "powerSnapshot": "    return typed(PowerHostIos.snapshot(windowHours: windowHours))",
            "applyLocalPowerPrefs": "    return typed(PowerHostIos.applyPrefs(prefs.data))",
            "resetPowerLedger": "    PowerHostIos.reset()",
            "currentSignals": "    return SignalHostIos.current().map(typed)",
            "currentUsageCounters": "    return ScreenTimeEnforcer.shared.usageCounters()",
            "listCalendars": "    return CalendarHostIos.list()",
            "calendarDaySummary": "    return CalendarHostIos.daySummary(nowUnixMs: nowUnixMs)",
            "writeCalendarEntry": "    try CalendarHostIos.write(startMs: startMs, endMs: endMs, title: title, note: note, eventId: eventId)",
            "requestCalendarAccess": "    CalendarHostIos.requestAccess()",
            "refreshCalendar": "    SignalHostIos.refreshCalendar()",
            "deviceModelName": "    return UIDevice.current.model",
            "isSuspectedNsfwHost": f"    return isSuspectedNsfwHost(filesDir: {d}, host: host)",
        }
    )


def main() -> None:
    fill_bodies()
    methods = proto_methods(PROTO.read_text())
    missing = [name for name, _ in methods if name not in BODIES and name not in UNSUPPORTED]
    extra = [name for name in list(BODIES) + list(UNSUPPORTED) if name not in {n for n, _ in methods}]
    if missing:
        raise SystemExit(f"missing bodies: {missing}")
    if extra:
        raise SystemExit(f"unknown methods: {extra}")
    parts = [
        "// Generated by scripts/ios-gen-enforcer-host.py. Edit the generator, not this file.",
        "import FamilyControls",
        "import Flutter",
        "import Foundation",
        "import EventKit",
        "import UIKit",
        "",
        "final class EnforcerHost: EnforcerApi {",
        "  private func dir() throws -> String {",
        "    try PolicyFiles.directory()",
        "  }",
        "",
        "  private func nowMs() -> Int64 {",
        "    Int64(Date().timeIntervalSince1970 * 1000)",
        "  }",
        "",
        "  private func typed(_ data: Data) -> FlutterStandardTypedData {",
        "    FlutterStandardTypedData(bytes: data)",
        "  }",
        "",
        "  private func bytes(_ data: Data) throws -> FlutterStandardTypedData {",
        "    typed(data)",
        "  }",
        "",
        "  private func unsupported(_ method: String) -> PigeonError {",
        "    PigeonError(",
        '      code: "unsupported",',
        '      message: "\\(method) is not available on iOS.",',
        "      details: nil)",
        "  }",
        "",
        "  private func editText(_ outcome: EditOutcome) -> String {",
        "    if outcome.challengeId.isEmpty { return \"\" }",
        "    return outcome.sentence.isEmpty ? outcome.challengeId : outcome.sentence",
        "  }",
        "",
        "  private func finish(_ outcome: EditOutcome) throws {",
        "    ScreenTimeEnforcer.shared.applyFromStore()",
        "    SafariProjection.publishFromStore()",
        "    let text = editText(outcome)",
        "    if !text.isEmpty {",
        '      throw PigeonError(code: "EDIT_CHALLENGE", message: text, details: nil)',
        "    }",
        "  }",
        "",
    ]
    for name, sig in methods:
        parts.append(emit_method(name, sig))
    parts.append("}")
    parts.append("")
    parts.append("extension AlarmUnlockProof {")
    parts.append("  var rust: AlarmUnlock {")
    parts.append("    AlarmUnlock(")
    parts.append('      passphrase: passphrase ?? "",')
    parts.append('      sentence: sentence ?? "",')
    parts.append("      grant: grant?.data ?? Data(),")
    parts.append("      buddyLinked: buddyLinked ?? false,")
    parts.append("      nowUnixMs: nowUnixMs ?? 0,")
    parts.append('      trustedSecret: trustedSecret ?? "",')
    parts.append("      utcOffsetMinutes: Int32(utcOffsetMinutes ?? 0),")
    parts.append('      routeId: routeId ?? "",')
    parts.append('      typed: typed ?? "")')
    parts.append("  }")
    parts.append("}")
    parts.append("")
    OUT.write_text("\n".join(parts))
    print(f"wrote {OUT} ({len(methods)} methods)")


if __name__ == "__main__":
    main()
