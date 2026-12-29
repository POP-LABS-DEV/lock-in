package dev.lockin.enforcer.power

import dev.lockin.proto.activity.v1.ResourceScopeKind
import kotlin.math.roundToInt

/**
 * Turns a measured UID power-profile total into per-row milliamp-hours.
 * Fixed rates are used only when the phone leaves the power counters empty.
 * Rows in one scope are shares of that total, so they cannot sum past it.
 */
internal object PowerEnergy {
    const val MAMS_PER_MAH = 3_600_000.0
    // Calibrated against Pixel Tensor batterystats (~97 mA avg CPU, ~220 mA big-core vision,
    // ~18 mA active GPS, ~6 mA partial wakelock, ~10 mAh/GB marginal radio overhead).
    private const val CPU_MAH_PER_MS = 100.0 / MAMS_PER_MAH
    private const val VISION_MAH_PER_MS = 220.0 / MAMS_PER_MAH
    private const val GPS_MAH_PER_MS = 18.0 / MAMS_PER_MAH
    private const val WAKELOCK_MAH_PER_MS = 6.0 / MAMS_PER_MAH
    private const val NETWORK_MAH_PER_BYTE = 0.00000001
    private const val NOMINAL_BATTERY_MAH = 4500.0

    const val MIN_REGIME_MS = 20L * 60L * 1000L
    const val MIN_BEFORE_CPU_MS = 1_000L

    data class Work(
        val scope: ResourceScopeKind,
        val id: String,
        val cpuMs: Long,
        val activeMs: Long,
    )

    data class Resolved(
        val mah: Double,
        val measuredMah: Double,
        val entryMah: Map<Pair<ResourceScopeKind, String>, Double>,
    )

    fun resolveBucket(
        uidCpuMs: Long,
        wakelockMs: Long,
        gpsMs: Long,
        networkBytes: Long,
        cpuPowerMams: Long,
        radioPowerMams: Long,
        entries: List<Work>,
    ): Resolved {
        val model = fallbackMah(uidCpuMs, wakelockMs, gpsMs, networkBytes, entries)
        val netModel = networkBytes.coerceAtMost(2_000_000_000L) * NETWORK_MAH_PER_BYTE
        val withoutRadio = (model - netModel).coerceAtLeast(0.0)
        val cpuMeasured = cpuPowerMams > 0L
        val radioMeasured = radioPowerMams > 0L
        val cpuMah = if (cpuMeasured) cpuPowerMams / MAMS_PER_MAH else withoutRadio
        val radioMah = when {
            radioMeasured -> radioPowerMams / MAMS_PER_MAH
            cpuMeasured -> netModel
            else -> 0.0
        }
        val mah = when {
            cpuMeasured -> cpuMah + radioMah
            radioMeasured -> withoutRadio + radioMah
            else -> model
        }
        val measuredMah = (if (cpuMeasured) cpuMah else 0.0) + (if (radioMeasured) radioMah else 0.0)
        return Resolved(
            mah = mah,
            measuredMah = measuredMah,
            entryMah = allocate(
                totalMah = mah,
                uidCpuMs = uidCpuMs,
                wakelockMs = wakelockMs,
                gpsMs = gpsMs,
                networkBytes = networkBytes,
                cpuPowerMams = cpuPowerMams,
                radioPowerMams = radioPowerMams,
                measured = cpuMeasured,
                entries = entries,
            ),
        )
    }

    fun batterySharePct(
        lockinMah: Double,
        windowDischargeUah: Long,
        hours: Int,
    ): Double {
        val dischargeMah = windowDischargeUah.coerceAtLeast(0L) / 1000.0
        val nominal = NOMINAL_BATTERY_MAH * (hours.toDouble() / 24.0).coerceAtLeast(0.15)
        val denom = if (dischargeMah >= 5.0) dischargeMah else nominal
        if (denom <= 0.0) return 0.0
        return ((lockinMah / denom) * 100.0).coerceIn(0.0, 100.0)
    }

    /** Screen-off is the regime that Tor dormancy and HUD coalescing actually change. */
    fun screenOffRegime(prefKey: String): Boolean = when (prefKey) {
        OptimizationAnalyzer.PREF_COALESCE_HUD_UPDATES,
        OptimizationAnalyzer.PREF_FASTER_TOR_DORMANCY,
        -> true
        else -> false
    }

    /**
     * Percent CPU-rate drop in the relevant screen regime. Null until both
     * sides have 20 minutes. Negative means the toggle increased CPU.
     */
    fun savingsPct(
        beforeCpuMs: Long,
        beforeRegimeMs: Long,
        afterCpuMs: Long,
        afterRegimeMs: Long,
    ): Int? {
        if (beforeRegimeMs < MIN_REGIME_MS || afterRegimeMs < MIN_REGIME_MS) return null
        if (beforeCpuMs < MIN_BEFORE_CPU_MS) return null
        val before = beforeCpuMs.toDouble() / beforeRegimeMs.toDouble()
        val after = afterCpuMs.toDouble() / afterRegimeMs.toDouble()
        if (before <= 0.0) return null
        return (((before - after) / before) * 100.0).roundToInt().coerceIn(-80, 80)
    }

    fun savingsLabel(pct: Int): String = when {
        pct >= 1 -> "Measured −$pct% CPU"
        pct <= -1 -> "Measured +${-pct}% CPU"
        else -> "Measured ~same CPU"
    }

    private fun fallbackMah(
        uidCpuMs: Long,
        wakelockMs: Long,
        gpsMs: Long,
        networkBytes: Long,
        entries: List<Work>,
    ): Double {
        val featureCpu = entries
            .filter { it.scope == ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE }
            .sumOf { it.cpuMs }
        val extCpu = entries
            .filter { it.scope == ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION }
            .sumOf { it.cpuMs }
        val visionCpu = entries
            .filter {
                it.scope == ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE &&
                    it.id == PowerIds.FEATURE_SCREEN_WATCH
            }
            .sumOf { it.cpuMs }
        val cpu = maxOf(uidCpuMs, featureCpu, extCpu)
        val nonVision = (cpu - visionCpu).coerceAtLeast(0L)
        return nonVision * CPU_MAH_PER_MS +
            visionCpu * VISION_MAH_PER_MS +
            wakelockMs * WAKELOCK_MAH_PER_MS +
            gpsMs * GPS_MAH_PER_MS +
            networkBytes.coerceAtMost(2_000_000_000L) * NETWORK_MAH_PER_BYTE
    }

    private fun allocate(
        totalMah: Double,
        uidCpuMs: Long,
        wakelockMs: Long,
        gpsMs: Long,
        networkBytes: Long,
        cpuPowerMams: Long,
        radioPowerMams: Long,
        measured: Boolean,
        entries: List<Work>,
    ): Map<Pair<ResourceScopeKind, String>, Double> {
        if (totalMah <= 0.0 || entries.isEmpty()) return emptyMap()
        val out = LinkedHashMap<Pair<ResourceScopeKind, String>, Double>(entries.size)
        val byScope = entries.groupBy { it.scope }
        for ((scope, scopeEntries) in byScope) {
            val scopeCpu = scopeEntries.sumOf { it.cpuMs }
            val cpuBasis = maxOf(uidCpuMs, scopeCpu).toDouble()
            val radioAsCpu = if (measured && cpuPowerMams > 0L && radioPowerMams > 0L) {
                cpuBasis * (radioPowerMams.toDouble() / cpuPowerMams.toDouble())
            } else {
                0.0
            }
            val gpsWeightTotal = gpsMs * (GPS_MAH_PER_MS / CPU_MAH_PER_MS)
            val wakeWeightTotal = wakelockMs * (WAKELOCK_MAH_PER_MS / CPU_MAH_PER_MS)
            val netWeightTotal = networkBytes.coerceAtMost(2_000_000_000L) *
                NETWORK_MAH_PER_BYTE / CPU_MAH_PER_MS
            val weights = scopeEntries.associate { entry ->
                (entry.scope to entry.id) to weight(
                    entry = entry,
                    gpsMs = gpsMs,
                    netWeightTotal = netWeightTotal,
                    measured = measured,
                    radioAsCpu = radioAsCpu,
                )
            }
            val weightSum = weights.values.sum()
            val baseRef = if (measured) {
                cpuBasis + radioAsCpu
            } else {
                when (scope) {
                    ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE ->
                        cpuBasis + gpsWeightTotal + wakeWeightTotal + netWeightTotal
                    ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION ->
                        cpuBasis + gpsWeightTotal + wakeWeightTotal + netWeightTotal
                    else -> cpuBasis
                }
            }
            val reference = maxOf(baseRef, weightSum).coerceAtLeast(1.0)
            for ((key, w) in weights) {
                out[key] = totalMah * (w / reference).coerceIn(0.0, 1.0)
            }
        }
        return out
    }

    private fun weight(
        entry: Work,
        gpsMs: Long,
        netWeightTotal: Double,
        measured: Boolean,
        radioAsCpu: Double,
    ): Double {
        val visionScale = if (!measured &&
            (entry.id == PowerIds.FEATURE_SCREEN_WATCH || entry.id == PowerIds.EXT_VISION_ADULT)
        ) {
            VISION_MAH_PER_MS / CPU_MAH_PER_MS
        } else {
            1.0
        }
        var w = entry.cpuMs.toDouble() * visionScale
        if (!measured && (entry.id == PowerIds.EXT_DRIVING || entry.id == PowerIds.EXT_CONTEXT)) {
            val effectiveGpsMs = if (gpsMs > 0L) minOf(entry.activeMs, gpsMs) else entry.activeMs
            w += effectiveGpsMs * (GPS_MAH_PER_MS / CPU_MAH_PER_MS)
        }
        if (!measured && entry.id == PowerIds.FEATURE_VPN && netWeightTotal > 0.0) {
            w += netWeightTotal
        }
        if (measured && entry.id == PowerIds.FEATURE_VPN) {
            w += radioAsCpu
        }
        return w
    }
}
