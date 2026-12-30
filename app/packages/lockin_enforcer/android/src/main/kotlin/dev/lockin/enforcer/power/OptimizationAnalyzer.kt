package dev.lockin.enforcer.power

import dev.lockin.proto.activity.v1.LocalPowerPrefs
import dev.lockin.proto.activity.v1.OptimizationItem
import dev.lockin.proto.activity.v1.OptimizationTier
import dev.lockin.proto.activity.v1.PowerBucket
import dev.lockin.proto.activity.v1.PowerRateBaseline
import dev.lockin.proto.activity.v1.PowerSnapshot
import dev.lockin.proto.sync.v1.PolicyBundle

/**
 * Produces ranked, actionable [OptimizationItem] recommendations split into:
 * - SAFE_LOCAL: non-weakening local power prefs toggleable immediately while locked.
 * - SYSTEM_SETTING: OS battery exemption check to avoid Doze kill/restart thrashing.
 * - POLICY_LINK: deep links to rule/extension/network editors so unlock challenges apply.
 */
internal object OptimizationAnalyzer {
    const val PREF_PAUSE_IDLE_WATCHERS = "pause_idle_watchers"
    const val PREF_COALESCE_HUD_UPDATES = "coalesce_hud_updates"
    const val PREF_FASTER_TOR_DORMANCY = "faster_tor_dormancy"
    const val PREF_SKIP_UNCHANGED_FRAMES = "skip_unchanged_frames"

    data class MeasuredSaving(val pct: Int, val enabled: Boolean)

    fun measuredSavings(
        baselines: List<PowerRateBaseline>,
        buckets: List<PowerBucket>,
        nowUnixMs: Long,
    ): Map<String, MeasuredSaving> {
        val out = LinkedHashMap<String, MeasuredSaving>()
        for (base in baselines) {
            if (base.prefKey.isBlank() || base.toggledUnixMs <= 0L) continue
            val screenOff = PowerEnergy.screenOffRegime(base.prefKey)
            var cpu = 0L
            var regime = 0L
            for (bucket in buckets) {
                val end = bucket.bucketStartUnixMs + PowerLedger.HOUR_MS
                if (end <= base.toggledUnixMs || bucket.bucketStartUnixMs >= nowUnixMs) continue
                if (screenOff) {
                    cpu += bucket.cpuMsScreenOff
                    regime += bucket.screenOffMs
                } else {
                    cpu += bucket.cpuMsScreenOn
                    regime += bucket.screenOnMs
                }
            }
            val pct = PowerEnergy.savingsPct(base.beforeCpuMs, base.beforeRegimeMs, cpu, regime)
                ?: continue
            out[base.prefKey] = MeasuredSaving(pct, base.enabled)
        }
        return out
    }

    fun analyze(
        snapshot: PowerSnapshot,
        bundle: PolicyBundle,
        prefs: LocalPowerPrefs,
        measured: Map<String, MeasuredSaving> = emptyMap(),
    ): List<OptimizationItem> {
        val items = mutableListOf<OptimizationItem>()

        fun safe(
            id: String,
            title: String,
            summary: String,
            heuristicLabel: String,
            heuristicPct: Int,
            prefKey: String,
            applied: Boolean,
        ): OptimizationItem {
            val reading = measured[prefKey]?.takeIf { it.enabled == applied }
            return OptimizationItem.newBuilder()
                .setId(id)
                .setTitle(title)
                .setSummary(summary)
                .setImpactLabel(
                    if (reading != null) PowerEnergy.savingsLabel(reading.pct) else heuristicLabel,
                )
                .setEstimatedSavingsPct(if (reading != null) reading.pct.coerceAtLeast(0) else heuristicPct)
                .setSavingsMeasured(reading != null)
                .setTier(OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL)
                .setPrefKey(prefKey)
                .setApplied(applied)
                .build()
        }

        // 1. Safe local tweaks (always toggleable while protection is active).
        items.add(
            safe(
                id = "safe_pause_idle_watchers",
                title = "Pause Idle Watchers",
                summary = "Suspends extension refresh timers when no enabled rule uses their signals.",
                heuristicLabel = "Save ~10% background CPU",
                heuristicPct = 10,
                prefKey = PREF_PAUSE_IDLE_WATCHERS,
                applied = prefs.pauseIdleWatchers,
            ),
        )

        items.add(
            safe(
                id = "safe_coalesce_hud",
                title = "Coalesce Notification HUD",
                summary = "Batches persistent notification redraws to every 3s instead of 0.75s.",
                heuristicLabel = "Save ~5% wakeups",
                heuristicPct = 5,
                prefKey = PREF_COALESCE_HUD_UPDATES,
                applied = prefs.coalesceHudUpdates,
            ),
        )

        val hasScreenWatch = bundle.flowsList.any { it.enabled && it.screenWatch }
        if (hasScreenWatch || snapshot.featuresList.any { it.id == PowerIds.FEATURE_SCREEN_WATCH }) {
            items.add(
                safe(
                    id = "safe_skip_unchanged_frames",
                    title = "Skip Unchanged Screen Frames",
                    summary = "Avoids re-running vision models when consecutive screenshots match.",
                    heuristicLabel = "Save ~25% vision CPU",
                    heuristicPct = 25,
                    prefKey = PREF_SKIP_UNCHANGED_FRAMES,
                    applied = prefs.skipUnchangedFrames,
                ),
            )
        }

        val hasTorOrVpn = bundle.upstreamsList.any { it.hasTor() } ||
            snapshot.featuresList.any { it.id == PowerIds.FEATURE_VPN }
        if (hasTorOrVpn) {
            items.add(
                safe(
                    id = "safe_faster_tor_dormancy",
                    title = "Faster Tor Screen-Off Sleep",
                    summary = "Enters Tor dormancy 20s after screen-off instead of 60s.",
                    heuristicLabel = "Save ~12% idle radio",
                    heuristicPct = 12,
                    prefKey = PREF_FASTER_TOR_DORMANCY,
                    applied = prefs.fasterTorDormancy,
                ),
            )
        }

        // 2. Android system battery optimization health check.
        if (snapshot.hasOverall() && !snapshot.overall.batteryUnrestricted) {
            items.add(
                OptimizationItem.newBuilder()
                    .setId("sys_battery_unrestricted")
                    .setTitle("Set Battery To Unrestricted")
                    .setSummary("Android is optimizing Lock-In in the background instead of Unrestricted. Allowing unrestricted background prevents Doze stalls and restart drain.")
                    .setImpactLabel("Prevents restart drain")
                    .setEstimatedSavingsPct(8)
                    .setTier(OptimizationTier.OPTIMIZATION_TIER_SYSTEM_SETTING)
                    .setApplied(false)
                    .setDeepLinkRoute("permission:battery_optimization")
                    .build(),
            )
        }

        // 3. Policy-affecting recommendations (deep-links into owning editors).
        for (flow in bundle.flowsList) {
            if (!flow.enabled || !flow.screenWatch) continue
            val interval = flow.sampleIntervalMs.takeIf { it > 0 } ?: 5_000
            if (interval <= 5_000) {
                val title = flow.title.trim().ifEmpty { "Screen Watch Rule" }
                items.add(
                    OptimizationItem.newBuilder()
                        .setId("policy_screen_interval_${flow.id}")
                        .setTitle("Slow Down $title Checks")
                        .setSummary("Samples every ${interval / 1000}s. Increasing to 10-15s cuts vision CPU substantially.")
                        .setImpactLabel("Save ~35% vision CPU")
                        .setEstimatedSavingsPct(35)
                        .setTier(OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK)
                        .setDeepLinkRoute("/edit")
                        .setDeepLinkArg(flow.id)
                        .build(),
                )
            }
        }

        if (bundle.extensionsList.any { it.manifest.id == PowerIds.EXT_DRIVING }) {
            items.add(
                OptimizationItem.newBuilder()
                    .setId("policy_driving_gps")
                    .setTitle("Review Driving GPS Guard")
                    .setSummary("Driving checks GPS every 1-15s while active. Turn off when not needed.")
                    .setImpactLabel("Save ~20% GPS battery")
                    .setEstimatedSavingsPct(20)
                    .setTier(OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK)
                    .setDeepLinkRoute("/settings/driving")
                    .build(),
            )
        }

        if (bundle.extensionsList.any { it.manifest.id == PowerIds.EXT_NAMIDA }) {
            items.add(
                OptimizationItem.newBuilder()
                    .setId("policy_namida_loop")
                    .setTitle("Review Namida 5s Guard")
                    .setSummary("Namida runs a Shizuku check every 5s. Remove if you no longer use Namida.")
                    .setImpactLabel("Save ~10% wakeups")
                    .setEstimatedSavingsPct(10)
                    .setTier(OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK)
                    .setDeepLinkRoute("/settings/extensions")
                    .build(),
            )
        }

        if (bundle.extensionsList.any { it.manifest.id == PowerIds.EXT_DOWNLOAD_PROTECTION }) {
            items.add(
                OptimizationItem.newBuilder()
                    .setId("policy_download_scan")
                    .setTitle("Tune Download Protection Scans")
                    .setSummary("Scans storage every 60s. Lowering max scan files reduces background I/O.")
                    .setImpactLabel("Save ~8% background I/O")
                    .setEstimatedSavingsPct(8)
                    .setTier(OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK)
                    .setDeepLinkRoute("/settings/download-protection")
                    .build(),
            )
        }

        if (bundle.hasContext() && bundle.context.placesList.isNotEmpty() &&
            extensionReferencedByEnabledRule(bundle, PowerIds.EXT_CONTEXT)
        ) {
            items.add(
                OptimizationItem.newBuilder()
                    .setId("policy_places_gps")
                    .setTitle("Review Saved Places Tracking")
                    .setSummary("Location rules poll GPS every 30s. Prefer Wi-Fi network gates when possible.")
                    .setImpactLabel("Save ~15% GPS battery")
                    .setEstimatedSavingsPct(15)
                    .setTier(OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK)
                    .setDeepLinkRoute("/rules/places")
                    .build(),
            )
        }

        // Unused installed companion extensions with 0 referencing rules.
        val signalCompanions = setOf(
            PowerIds.EXT_HEALTH_CONNECT,
            PowerIds.EXT_CALENDAR,
        )
        for (ext in bundle.extensionsList) {
            val id = ext.manifest.id
            val isExternal = ext.manifest.configType == dev.lockin.enforcer.EXTERNAL_COMPANION_CONFIG_TYPE
            if ((id in signalCompanions || isExternal) && !extensionReferencedByEnabledRule(bundle, id)) {
                val label = ext.manifest.displayName.ifBlank { id.substringAfterLast('.') }
                items.add(
                    OptimizationItem.newBuilder()
                        .setId("policy_unused_ext_$id")
                        .setTitle("Unused $label Extension")
                        .setSummary("Installed with no enabled rules referencing it. Remove or pause idle watchers.")
                        .setImpactLabel("Save ~5% background CPU")
                        .setEstimatedSavingsPct(5)
                        .setTier(OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK)
                        .setDeepLinkRoute("/settings/extensions")
                        .build(),
                )
            }
        }

        return items.sortedWith(
            compareBy<OptimizationItem> { tierOrder(it.tier) }
                .thenBy { it.applied }
                .thenByDescending { it.estimatedSavingsPct },
        )
    }

    private fun tierOrder(tier: OptimizationTier): Int = when (tier) {
        OptimizationTier.OPTIMIZATION_TIER_SAFE_LOCAL -> 0
        OptimizationTier.OPTIMIZATION_TIER_SYSTEM_SETTING -> 1
        OptimizationTier.OPTIMIZATION_TIER_POLICY_LINK -> 2
        else -> 3
    }
}
