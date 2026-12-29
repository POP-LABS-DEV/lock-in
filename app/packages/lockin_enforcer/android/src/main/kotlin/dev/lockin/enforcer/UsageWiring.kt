package dev.lockin.enforcer

import android.content.Context
import android.content.pm.PackageManager
import dev.lockin.proto.activity.v1.ActivityLog
import dev.lockin.proto.common.v1.Platform
import dev.lockin.proto.policy.v1.EvalContext
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicReference

internal object UsageRuntime {
    private val installed = AtomicReference<UsageHost?>(null)

    fun host(context: Context): UsageHost {
        installed.get()?.let { return it }
        val created = UsageWiring.open(context.applicationContext)
        return if (installed.compareAndSet(null, created)) created else installed.get() ?: created
    }
}

internal object UsageWiring {
    fun open(context: Context): UsageHost {
        val files = deviceFiles(context)
        return UsageHost(
            filesDir = files,
            selfPackage = context.packageName,
            source = UsageStatsSource(context),
            nowUnixMs = {
                val trusted = SensorWatch.trustedUnixMs()
                if (SensorWatch.dateTimeLocked() && trusted != 0L) trusted else System.currentTimeMillis()
            },
            offsetAt = { at ->
                if (SensorWatch.dateTimeLocked()) {
                    SensorWatch.offsetMinutes()
                } else {
                    TimeZone.getDefault().getOffset(at) / 60_000
                }
            },
            offsetResolver = {
                if (SensorWatch.dateTimeLocked()) {
                    val fixed = SensorWatch.offsetMinutes()
                    val resolver: (Long) -> Int = { fixed }
                    resolver
                } else {
                    val tz = TimeZone.getDefault()
                    val resolver: (Long) -> Int = { at -> tz.getOffset(at) / 60_000 }
                    resolver
                }
            },
            fold = UsageFold { samples, offsets, dayStarts, now, offset ->
                val encoded = ActivityLog.newBuilder().addAllSamples(samples).build().toByteArray()
                val contextBytes = uniffi.lockin_ffi.foldUsage(encoded, offsets, dayStarts, now, offset)
                MediaUsageMeter.mergeInto(
                    EvalContext.parseFrom(contextBytes).usageList,
                    now,
                    offset,
                    dayStarts,
                )
            },
            warn = UsageWarn { bundle, usage, foreground, thresholds, now, offset, dayStarts ->
                val builder = EvalContext.newBuilder()
                    .setNowUnixMs(now)
                    .setUtcOffsetMinutes(offset)
                    .setDayStartsMinute(dayStarts)
                    .setPlatform(Platform.PLATFORM_ANDROID)
                    .addAllUsage(usage)
                if (WindowHit.localDeviceId.isNotEmpty()) {
                    builder.setDeviceId(WindowHit.localDeviceId)
                }
                val contextBytes = builder.build().toByteArray()
                uniffi.lockin_ffi.usageWarnings(bundle, contextBytes, foreground, thresholds).map { warning ->
                    UsageWarningKey(warning.flowId, warning.thresholdMinutes, warning.windowStartUnixMs)
                }
            },
            derive = UsageDerive { log, bundle, tampers, sampleOffsets, blockOffsets, grantOffsets, tamperOffsets, labels, now, offset ->
                val encoded = uniffi.lockin_ffi.deriveActivity(
                    log.toByteArray(),
                    bundle,
                    tampers,
                    sampleOffsets,
                    blockOffsets,
                    grantOffsets,
                    tamperOffsets,
                    labels,
                    now,
                    offset,
                )
                ActivityLog.parseFrom(encoded)
            },
            notes = LimitNotes(context),
            labelsFor = { packages -> labels(context, packages) },
            tampers = {
                try {
                    uniffi.lockin_ffi.tamperLog(files.absolutePath, 0)
                } catch (_: Exception) {
                    ByteArray(0)
                }
            },
            onQuotaUsage = { AlarmRegistrar.sync(context) },
            extraHiddenPackages = { UsageStatsSource.homeLauncherPackages(context) },
            isScreenInteractive = { UsageStatsSource.isScreenInteractive(context) },
        )
    }

    private fun labels(context: Context, packages: Set<String>): Map<String, String> {
        val manager = context.packageManager
        return packages.associateWith { packageName ->
            try {
                val info = manager.getApplicationInfo(packageName, PackageManager.ApplicationInfoFlags.of(0))
                manager.getApplicationLabel(info).toString()
            } catch (_: Exception) {
                packageName
            }
        }
    }
}
