package dev.lockin.enforcer

import android.content.Context
import java.io.File
import java.util.TimeZone
import uniffi.lockin_ffi.activeBlocks

/** Encoded active blocks for the saved bundle and the live eval context. */
internal fun activeBlockBytes(context: Context): ByteArray {
    val bundle = PolicyBundleFile.read(context)
    val now = System.currentTimeMillis()
    val offset = TimeZone.getDefault().getOffset(now) / 60_000
    val trusted = runCatching { SensorWatch.trustedUnixMs() }.getOrDefault(0L)
    val locked = runCatching { SensorWatch.dateTimeLocked() }.getOrDefault(false)
    val effectiveAt = if (locked && trusted != 0L) trusted else now
    val fill = runCatching {
        UsageRuntime.host(context).snapshot(bundle, now, offset)
    }.getOrDefault(UsageFill(0, emptyList()))
    val lockouts = runCatching {
        val file = File(
            context.createDeviceProtectedStorageContext().filesDir,
            "foreground_lockouts.pb",
        )
        ForegroundLockoutStore(file).active(now)
    }.getOrDefault(emptyList())
    val strikes = runCatching { StrikeRuntimeBridge.readStrikes(now) }.getOrDefault(emptyList())
    val contextBytes = WindowHit.context(
        nowUnixMs = now,
        utcOffsetMinutes = offset,
        outages = runCatching { SensorWatch.outages(emptyList()) }.getOrDefault(emptyList()),
        grants = evalGrants(context, effectiveAt),
        signals = runCatching { SignalHub.current() }.getOrDefault(emptyList()),
        trustedUnixMs = trusted,
        dayStartsMinute = fill.dayStartsMinute,
        usage = fill.usage,
        lockouts = lockouts,
    ).toBuilder().addAllStrikes(strikes).build().toByteArray()
    return activeBlocks(bundle, contextBytes)
}
