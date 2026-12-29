package dev.lockin.enforcer.power

import android.content.Context
import android.os.Debug
import dev.lockin.proto.activity.v1.PowerBucket
import dev.lockin.proto.activity.v1.PowerLedgerFile
import dev.lockin.proto.activity.v1.PowerRateBaseline
import dev.lockin.proto.activity.v1.ResourceAttribution
import dev.lockin.proto.activity.v1.ResourceScopeKind
import java.io.File
import java.io.FileOutputStream
import java.util.TreeMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Thread-safe, low-overhead telemetry ledger recording per-feature, per-extension,
 * and per-rule CPU time, active duration, and invocations into a 168-hour ring buffer.
 */
object PowerLedger {
    private const val FILE_NAME = "power-ledger.pb"
    internal const val HOUR_MS = 3_600_000L
    internal const val MAX_HOURS = 168
    private const val FLUSH_INTERVAL_MS = 60_000L
    private const val SYSTEM_SAMPLE_INTERVAL_MS = 5L * 60_000L
    private const val MAX_SAMPLE_GAP_MS = 15L * 60L * 1000L
    private const val BASELINE_LOOKBACK_MS = 6L * HOUR_MS

    private data class EntryKey(val scope: ResourceScopeKind, val id: String)

    private class MutableEntry(
        val scope: ResourceScopeKind,
        val id: String,
        var cpuNanos: Long = 0L,
        var activeMs: Long = 0L,
        var invocations: Long = 0L,
    )

    private class MutableBucket(
        val startMs: Long,
        var uidCpuMs: Long = 0L,
        var uidWakelockMs: Long = 0L,
        var uidGpsMs: Long = 0L,
        var uidNetworkBytes: Long = 0L,
        var cpuPowerMams: Long = 0L,
        var radioPowerMams: Long = 0L,
        var screenOnMs: Long = 0L,
        var screenOffMs: Long = 0L,
        var cpuMsScreenOn: Long = 0L,
        var cpuMsScreenOff: Long = 0L,
        var dischargeUah: Long = 0L,
        val entries: LinkedHashMap<EntryKey, MutableEntry> = LinkedHashMap(),
    )

    private class Baseline(
        val prefKey: String,
        val toggledUnixMs: Long,
        val enabled: Boolean,
        val beforeCpuMs: Long,
        val beforeRegimeMs: Long,
    )

    private val lock = Any()
    private val buckets = TreeMap<Long, MutableBucket>()
    private var lastUidCpuMs = 0L
    private var lastUidWakelockMs = 0L
    private var lastUidGpsMs = 0L
    private var lastUidNetworkBytes = 0L
    private var lastChargeCounterUah = 0L
    private var lastSampleUnixMs = 0L
    private var totalDischargeUah = 0L
    private var lastCpuPowerMams = 0L
    private var lastWifiPowerMams = 0L
    private var lastMobilePowerMams = 0L
    private var lastBtPowerMams = 0L
    private var currentGapUah = 0L
    private val baselines = LinkedHashMap<String, Baseline>()
    private var lastFlushMs = 0L
    private var loaded = false
    private val lastAutoSampleMs = AtomicLong(0L)
    private val autoSampling = AtomicBoolean(false)

    @Volatile
    private var appContext: Context? = null

    fun init(context: Context) {
        val app = context.applicationContext
        appContext = app
        synchronized(lock) {
            if (!loaded) {
                loadLocked(app)
                loaded = true
            }
        }
    }

    /** Measures [block] thread CPU time and wall duration, recording into [scope]/[id]. */
    inline fun <T> measure(
        scope: ResourceScopeKind,
        id: String,
        invocations: Long = 1L,
        block: () -> T,
    ): T {
        val cpuStart = safeThreadCpuNanos()
        val wallStart = System.nanoTime()
        try {
            return block()
        } finally {
            val cpuDelta = (safeThreadCpuNanos() - cpuStart).coerceAtLeast(0L)
            val wallMs = ((System.nanoTime() - wallStart) / 1_000_000L).coerceAtLeast(0L)
            record(scope, id, cpuDelta, wallMs, invocations)
        }
    }

    fun record(
        scope: ResourceScopeKind,
        id: String,
        cpuNanos: Long,
        activeMs: Long = 0L,
        invocations: Long = 1L,
        nowUnixMs: Long = System.currentTimeMillis(),
    ) {
        if (id.isBlank()) return
        val safeCpu = cpuNanos.coerceAtLeast(0L)
        val safeActive = activeMs.coerceAtLeast(0L)
        val safeInv = invocations.coerceAtLeast(0L)
        var shouldFlush = false
        synchronized(lock) {
            val bucket = bucketForLocked(nowUnixMs)
            val key = EntryKey(scope, id)
            val entry = bucket.entries.getOrPut(key) { MutableEntry(scope, id) }
            entry.cpuNanos += safeCpu
            entry.activeMs += safeActive
            entry.invocations += safeInv
            if (appContext != null && nowUnixMs - lastFlushMs >= FLUSH_INTERVAL_MS) {
                lastFlushMs = nowUnixMs
                shouldFlush = true
            }
        }
        if (shouldFlush) {
            appContext?.let { ctx ->
                maybeAutoSample(ctx, nowUnixMs)
                flush(ctx)
            }
        }
    }

    private fun maybeAutoSample(context: Context, nowUnixMs: Long) {
        val prev = lastAutoSampleMs.get()
        if (nowUnixMs - prev < SYSTEM_SAMPLE_INTERVAL_MS) return
        if (!autoSampling.compareAndSet(false, true)) return
        try {
            if (nowUnixMs - lastAutoSampleMs.get() >= SYSTEM_SAMPLE_INTERVAL_MS) {
                lastAutoSampleMs.set(nowUnixMs)
                runCatching { ingestSystemSample(SystemPowerSampler.sample(context, nowUnixMs)) }
            }
        } finally {
            autoSampling.set(false)
        }
    }

    /** Public bridge for `:app` VPN service to attribute TUN/packet loop work. */
    fun recordVpnBatch(
        cpuNanos: Long,
        activeMs: Long,
        packets: Long,
        bytes: Long,
        nowUnixMs: Long = System.currentTimeMillis(),
    ) {
        record(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            id = PowerIds.FEATURE_VPN,
            cpuNanos = cpuNanos,
            activeMs = activeMs,
            invocations = packets.coerceAtLeast(1L),
            nowUnixMs = nowUnixMs,
        )
        // Avoid double-counting bytes when OS UID network stats are already being sampled.
        if (bytes > 0L) {
            synchronized(lock) {
                if (lastUidNetworkBytes == 0L) {
                    bucketForLocked(nowUnixMs).uidNetworkBytes += bytes
                }
            }
        }
    }

    /** Records an Android system UID/battery sample delta into the current hour bucket. */
    internal fun ingestSystemSample(sample: SystemPowerSample) {
        synchronized(lock) {
            val bucket = bucketForLocked(sample.sampledAtUnixMs)
            val dt = sample.sampledAtUnixMs - lastSampleUnixMs
            if (lastSampleUnixMs > 0L && dt >= 0L) {
                val cpuDelta = risingDelta(sample.uidCpuMs, lastUidCpuMs)
                bucket.uidCpuMs += cpuDelta
                bucket.uidWakelockMs += risingDelta(sample.uidWakelockMs, lastUidWakelockMs)
                bucket.uidGpsMs += risingDelta(sample.uidGpsMs, lastUidGpsMs)
                bucket.uidNetworkBytes += risingDelta(sample.uidNetworkBytes, lastUidNetworkBytes)
                bucket.cpuPowerMams += risingDelta(sample.uidCpuPowerMams, lastCpuPowerMams)
                bucket.radioPowerMams += risingDelta(sample.uidWifiPowerMams, lastWifiPowerMams) +
                    risingDelta(sample.uidMobilePowerMams, lastMobilePowerMams) +
                    risingDelta(sample.uidBluetoothPowerMams, lastBtPowerMams)
                if (dt in 1..MAX_SAMPLE_GAP_MS) {
                    if (sample.screenInteractive) {
                        bucket.screenOnMs += dt
                        bucket.cpuMsScreenOn += cpuDelta
                    } else {
                        bucket.screenOffMs += dt
                        bucket.cpuMsScreenOff += cpuDelta
                    }
                }
                val counterDropped = !sample.charging &&
                    lastChargeCounterUah > 0L &&
                    sample.chargeCounterUah in 1L until lastChargeCounterUah
                if (counterDropped) {
                    val drop = lastChargeCounterUah - sample.chargeCounterUah
                    bucket.dischargeUah += drop
                    totalDischargeUah += drop
                    currentGapUah = 0L
                } else if (!sample.charging && dt in 1..MAX_SAMPLE_GAP_MS && sample.currentNowUa < 0L) {
                    val uah = ((-sample.currentNowUa).toDouble() * dt / HOUR_MS.toDouble()).toLong()
                    if (uah > 0L) currentGapUah += uah
                }
            }
            lastUidCpuMs = sample.uidCpuMs
            lastUidWakelockMs = sample.uidWakelockMs
            lastUidGpsMs = sample.uidGpsMs
            lastUidNetworkBytes = sample.uidNetworkBytes
            lastCpuPowerMams = sample.uidCpuPowerMams
            lastWifiPowerMams = sample.uidWifiPowerMams
            lastMobilePowerMams = sample.uidMobilePowerMams
            lastBtPowerMams = sample.uidBluetoothPowerMams
            if (sample.chargeCounterUah > 0L) lastChargeCounterUah = sample.chargeCounterUah
            lastSampleUnixMs = sample.sampledAtUnixMs
        }
    }

    /**
     * Remembers the CPU rate in the relevant screen regime for the 6 hours
     * before [prefKey] flipped, so a later snapshot can replace the heuristic pill.
     */
    fun notePrefToggle(prefKey: String, enabled: Boolean, nowUnixMs: Long = System.currentTimeMillis()) {
        if (prefKey.isBlank()) return
        synchronized(lock) {
            val screenOff = PowerEnergy.screenOffRegime(prefKey)
            val (cpu, regime) = regimeTotalsLocked(
                fromMs = nowUnixMs - BASELINE_LOOKBACK_MS,
                toMs = nowUnixMs,
                screenOff = screenOff,
            )
            baselines[prefKey] = Baseline(prefKey, nowUnixMs, enabled, cpu, regime)
        }
    }

    internal fun exportLedgerFile(): PowerLedgerFile = synchronized(lock) {
        toProtoLocked()
    }

    fun flush(context: Context) {
        val proto = synchronized(lock) {
            lastFlushMs = System.currentTimeMillis()
            toProtoLocked()
        }
        runCatching {
            val file = ledgerFile(context)
            file.parentFile?.mkdirs()
            val tmp = File(file.parentFile, "$FILE_NAME.tmp")
            val bytes = proto.toByteArray()
            FileOutputStream(tmp).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            if (!tmp.renameTo(file)) {
                file.writeBytes(bytes)
                tmp.delete()
            }
        }
    }

    fun reset(context: Context? = appContext) {
        synchronized(lock) {
            buckets.clear()
            totalDischargeUah = 0L
            lastSampleUnixMs = 0L
            lastUidCpuMs = 0L
            lastUidWakelockMs = 0L
            lastUidGpsMs = 0L
            lastUidNetworkBytes = 0L
            lastChargeCounterUah = 0L
            lastCpuPowerMams = 0L
            lastWifiPowerMams = 0L
            lastMobilePowerMams = 0L
            lastBtPowerMams = 0L
            currentGapUah = 0L
            baselines.clear()
            lastFlushMs = System.currentTimeMillis()
        }
        context?.let {
            runCatching { ledgerFile(it).delete() }
        }
    }

    fun safeThreadCpuNanos(): Long = try {
        Debug.threadCpuTimeNanos().coerceAtLeast(0L)
    } catch (_: Throwable) {
        0L
    }

    private fun bucketForLocked(nowUnixMs: Long): MutableBucket {
        val hourStart = (nowUnixMs / HOUR_MS) * HOUR_MS
        val existing = buckets[hourStart]
        if (existing != null) return existing
        val created = MutableBucket(hourStart)
        buckets[hourStart] = created
        val minKeep = hourStart - (MAX_HOURS - 1L) * HOUR_MS
        val it = buckets.keys.iterator()
        while (it.hasNext()) {
            if (it.next() < minKeep) it.remove() else break
        }
        return created
    }

    private fun loadLocked(context: Context) {
        val file = ledgerFile(context)
        if (!file.isFile) return
        val proto = runCatching { PowerLedgerFile.parseFrom(file.readBytes()) }.getOrNull() ?: return
        lastUidCpuMs = proto.lastUidCpuMs
        lastUidWakelockMs = proto.lastUidWakelockMs
        lastUidGpsMs = proto.lastUidGpsMs
        lastUidNetworkBytes = proto.lastUidNetworkBytes
        lastChargeCounterUah = proto.lastChargeCounterUah
        lastSampleUnixMs = proto.lastSampleUnixMs
        totalDischargeUah = proto.totalDischargeUah
        lastCpuPowerMams = proto.lastUidCpuPowerMams
        lastWifiPowerMams = proto.lastUidWifiPowerMams
        lastMobilePowerMams = proto.lastUidMobilePowerMams
        lastBtPowerMams = proto.lastUidBtPowerMams
        currentGapUah = proto.currentGapUah
        baselines.clear()
        for (base in proto.baselinesList) {
            if (base.prefKey.isBlank()) continue
            baselines[base.prefKey] = Baseline(
                prefKey = base.prefKey,
                toggledUnixMs = base.toggledUnixMs,
                enabled = base.enabled,
                beforeCpuMs = base.beforeCpuMs,
                beforeRegimeMs = base.beforeRegimeMs,
            )
        }
        buckets.clear()
        for (b in proto.bucketsList) {
            val mb = MutableBucket(
                startMs = b.bucketStartUnixMs,
                uidCpuMs = b.cpuMs,
                uidWakelockMs = b.wakelockMs,
                uidGpsMs = b.gpsMs,
                uidNetworkBytes = b.networkBytes,
                cpuPowerMams = b.cpuPowerMams,
                radioPowerMams = b.radioPowerMams,
                screenOnMs = b.screenOnMs,
                screenOffMs = b.screenOffMs,
                cpuMsScreenOn = b.cpuMsScreenOn,
                cpuMsScreenOff = b.cpuMsScreenOff,
                dischargeUah = b.dischargeUah,
            )
            for (e in b.entriesList) {
                val key = EntryKey(e.scope, e.id)
                mb.entries[key] = MutableEntry(
                    scope = e.scope,
                    id = e.id,
                    cpuNanos = e.cpuMs * 1_000_000L,
                    activeMs = e.activeMs,
                    invocations = e.invocations,
                )
            }
            buckets[b.bucketStartUnixMs] = mb
        }
    }

    private fun toProtoLocked(): PowerLedgerFile {
        val builder = PowerLedgerFile.newBuilder()
            .setLastUidCpuMs(lastUidCpuMs)
            .setLastUidWakelockMs(lastUidWakelockMs)
            .setLastUidGpsMs(lastUidGpsMs)
            .setLastUidNetworkBytes(lastUidNetworkBytes)
            .setLastChargeCounterUah(lastChargeCounterUah)
            .setLastSampleUnixMs(lastSampleUnixMs)
            .setTotalDischargeUah(totalDischargeUah)
            .setLastUidCpuPowerMams(lastCpuPowerMams)
            .setLastUidWifiPowerMams(lastWifiPowerMams)
            .setLastUidMobilePowerMams(lastMobilePowerMams)
            .setLastUidBtPowerMams(lastBtPowerMams)
            .setCurrentGapUah(currentGapUah)
        for (base in baselines.values) {
            builder.addBaselines(
                PowerRateBaseline.newBuilder()
                    .setPrefKey(base.prefKey)
                    .setToggledUnixMs(base.toggledUnixMs)
                    .setEnabled(base.enabled)
                    .setBeforeCpuMs(base.beforeCpuMs)
                    .setBeforeRegimeMs(base.beforeRegimeMs)
                    .build(),
            )
        }

        for (bucket in buckets.values) {
            val works = bucket.entries.values.map { entry ->
                PowerEnergy.Work(
                    scope = entry.scope,
                    id = entry.id,
                    cpuMs = entry.cpuNanos / 1_000_000L,
                    activeMs = entry.activeMs,
                )
            }
            val featureCpuMs = works
                .filter { it.scope == ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE }
                .sumOf { it.cpuMs }
            val extCpuMs = works
                .filter { it.scope == ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION }
                .sumOf { it.cpuMs }
            val totalCpuMs = maxOf(bucket.uidCpuMs, featureCpuMs, extCpuMs)
            val resolved = PowerEnergy.resolveBucket(
                uidCpuMs = totalCpuMs,
                wakelockMs = bucket.uidWakelockMs,
                gpsMs = bucket.uidGpsMs,
                networkBytes = bucket.uidNetworkBytes,
                cpuPowerMams = bucket.cpuPowerMams,
                radioPowerMams = bucket.radioPowerMams,
                entries = works,
            )
            val bBuilder = PowerBucket.newBuilder()
                .setBucketStartUnixMs(bucket.startMs)
                .setWakelockMs(bucket.uidWakelockMs)
                .setGpsMs(bucket.uidGpsMs)
                .setNetworkBytes(bucket.uidNetworkBytes)
                .setCpuMs(totalCpuMs)
                .setEstimatedMah(resolved.mah)
                .setMeasuredMah(resolved.measuredMah)
                .setScreenOnMs(bucket.screenOnMs)
                .setScreenOffMs(bucket.screenOffMs)
                .setDischargeUah(bucket.dischargeUah)
                .setCpuMsScreenOn(bucket.cpuMsScreenOn)
                .setCpuMsScreenOff(bucket.cpuMsScreenOff)
                .setCpuPowerMams(bucket.cpuPowerMams)
                .setRadioPowerMams(bucket.radioPowerMams)
            for (entry in bucket.entries.values) {
                val cpuMs = entry.cpuNanos / 1_000_000L
                bBuilder.addEntries(
                    ResourceAttribution.newBuilder()
                        .setScope(entry.scope)
                        .setId(entry.id)
                        .setCpuMs(cpuMs)
                        .setActiveMs(entry.activeMs)
                        .setInvocations(entry.invocations)
                        .setEstimatedMah(resolved.entryMah[entry.scope to entry.id] ?: 0.0)
                        .build(),
                )
            }
            builder.addBuckets(bBuilder.build())
        }
        return builder.build()
    }

    private fun risingDelta(current: Long, previous: Long): Long =
        if (previous > 0L && current >= previous) current - previous else 0L

    private fun regimeTotalsLocked(fromMs: Long, toMs: Long, screenOff: Boolean): Pair<Long, Long> {
        if (toMs <= fromMs) return 0L to 0L
        var cpu = 0L
        var regime = 0L
        for (bucket in buckets.values) {
            val end = bucket.startMs + HOUR_MS
            if (end <= fromMs || bucket.startMs >= toMs) continue
            if (screenOff) {
                cpu += bucket.cpuMsScreenOff
                regime += bucket.screenOffMs
            } else {
                cpu += bucket.cpuMsScreenOn
                regime += bucket.screenOnMs
            }
        }
        return cpu to regime
    }

    private fun ledgerFile(context: Context): File {
        val base = context.createDeviceProtectedStorageContext().filesDir
        return File(base, FILE_NAME)
    }
}

/** Stable identifiers for instrumented Lock-In features and extensions. */
internal object PowerIds {
    const val FEATURE_SCREEN_WATCH = "feature.screen_watch"
    const val FEATURE_VPN = "feature.vpn_tunnel"
    const val FEATURE_ENFORCER = "feature.accessibility_enforcer"
    const val FEATURE_BROWSER_HOST = "feature.browser_host"
    const val FEATURE_NOTIFICATIONS = "feature.notifications_alarms"
    const val FEATURE_USAGE = "feature.usage_activity"
    const val FEATURE_SENSOR_TAMPER = "feature.sensor_tamper"
    const val FEATURE_CORE_RUNTIME = "feature.core_runtime"

    const val EXT_VISION_ADULT = "lock-in.extension.vision.adult"
    const val EXT_DRIVING = "lock-in.extension.driving"
    const val EXT_DOWNLOAD_PROTECTION = "lock-in.extension.download_protection"
    const val EXT_NAMIDA = "lock-in.extension.com.msob7y.namida"
    const val EXT_CALENDAR = "lock-in.extension.calendar"
    const val EXT_HEALTH_CONNECT = "lock-in.extension.health_connect"
    const val EXT_WEARABLE = "lock-in.extension.wearable"
    const val EXT_LYCHNIKON = "lock-in.extension.chrisalexanderpop.lychnikon"
    const val EXT_CONTEXT = "lockin.builtin.context"
    const val EXT_BROWSER_FIREFOX = "lockin.user.browser.firefox"
}
