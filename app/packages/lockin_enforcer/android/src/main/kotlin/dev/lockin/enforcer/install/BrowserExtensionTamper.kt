package dev.lockin.enforcer.install

import dev.lockin.proto.activity.v1.LogEntry
import dev.lockin.proto.activity.v1.TamperKind
import dev.lockin.proto.activity.v1.TamperRecord

internal fun browserExtensionTamper(appId: String, atUnixMs: Long): TamperRecord =
    TamperRecord.newBuilder()
        .setId("browser-extension-missing:$appId:$atUnixMs")
        .setAtUnixMs(atUnixMs)
        .setKind(TamperKind.TAMPER_KIND_BROWSER_EXTENSION_MISSING)
        .setAppId(appId)
        .setDetail("$appId has no connected extension")
        .build()

/** Slots the record into the existing log entry. The writer fills the hash and signature. */
internal fun tamperEntry(record: TamperRecord, seq: Long): LogEntry =
    LogEntry.newBuilder()
        .setSeq(seq)
        .setAtUnixMs(record.atUnixMs)
        .setTamper(record)
        .build()
