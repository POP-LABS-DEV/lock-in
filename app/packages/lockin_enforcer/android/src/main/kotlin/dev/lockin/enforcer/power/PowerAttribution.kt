package dev.lockin.enforcer.power

import dev.lockin.proto.activity.v1.LocalPowerPrefs
import dev.lockin.proto.activity.v1.PowerImpactLevel
import dev.lockin.proto.activity.v1.PowerLedgerFile
import dev.lockin.proto.activity.v1.PowerOverall
import dev.lockin.proto.activity.v1.PowerSnapshot
import dev.lockin.proto.activity.v1.PowerWindow
import dev.lockin.proto.activity.v1.ResourceAttribution
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.sync.v1.PolicyBundle
import java.util.Locale

/**
 * Pure aggregation & attribution engine turning raw [PowerLedgerFile] buckets,
 * [SystemPowerSample], and [PolicyBundle] into a [PowerSnapshot].
 */
internal object PowerAttribution {
    private data class Agg(
        var cpuMs: Long = 0L,
        var mah: Double = 0.0,
        var invocations: Long = 0L,
        var activeMs: Long = 0L,
    )

    private data class Descriptor(
        val label: String,
        val route: String,
        val arg: String = "",
    )

    fun buildSnapshot(
        ledger: PowerLedgerFile,
        sample: SystemPowerSample,
        bundle: PolicyBundle,
        prefs: LocalPowerPrefs,
        windowHours: Int,
        nowUnixMs: Long,
    ): PowerSnapshot {
        val hours = when {
            windowHours <= 1 -> 1
            windowHours <= 24 -> 24
            else -> 168
        }
        val windowEnum = when (hours) {
            1 -> PowerWindow.POWER_WINDOW_HOUR_1
            24 -> PowerWindow.POWER_WINDOW_HOURS_24
            else -> PowerWindow.POWER_WINDOW_DAYS_7
        }
        val currentBucketStart = (nowUnixMs / PowerLedger.HOUR_MS) * PowerLedger.HOUR_MS
        val startBucket = currentBucketStart - (hours - 1L).coerceAtLeast(0L) * PowerLedger.HOUR_MS
        val filtered = ledger.bucketsList
            .filter { it.bucketStartUnixMs >= startBucket && it.bucketStartUnixMs <= currentBucketStart }
            .sortedBy { it.bucketStartUnixMs }

        var totalCpuMs = 0L
        var totalMah = 0.0
        var totalWakelockMs = 0L
        var totalGpsMs = 0L
        var totalNetBytes = 0L

        val featureAgg = LinkedHashMap<String, Agg>()
        val extAgg = LinkedHashMap<String, Agg>()
        val directRuleAgg = LinkedHashMap<String, Agg>()

        for (bucket in filtered) {
            totalCpuMs += bucket.cpuMs
            totalMah += bucket.estimatedMah
            totalWakelockMs += bucket.wakelockMs
            totalGpsMs += bucket.gpsMs
            totalNetBytes += bucket.networkBytes

            for (entry in bucket.entriesList) {
                val target = when (entry.scope) {
                    ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE -> featureAgg
                    ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION -> extAgg
                    ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE -> directRuleAgg
                    else -> continue
                }
                val agg = target.getOrPut(entry.id) { Agg() }
                agg.cpuMs += entry.cpuMs
                agg.mah += entry.estimatedMah
                agg.invocations += entry.invocations
                agg.activeMs += entry.activeMs
            }
        }

        // Map rules <-> extensions/features via PolicyBundle gates and screen_watch.
        val flowById = bundle.flowsList.associateBy { it.id }
        val extToRules = LinkedHashMap<String, MutableList<Flow>>()
        val ruleToDeps = LinkedHashMap<String, MutableList<String>>()
        val screenFlows = mutableListOf<Flow>()

        for (flow in bundle.flowsList) {
            if (!flow.enabled) continue
            val deps = LinkedHashSet<String>()
            if (flow.screenWatch) {
                screenFlows.add(flow)
                deps.add(PowerIds.FEATURE_SCREEN_WATCH)
                if (hasAdultExtension(bundle)) deps.add(PowerIds.EXT_VISION_ADULT)
            }
            for (extId in referencedExtensions(flow)) {
                deps.add(extId)
                extToRules.getOrPut(extId) { mutableListOf() }.add(flow)
            }
            if (deps.isNotEmpty()) {
                ruleToDeps[flow.id] = deps.toMutableList()
            }
        }

        // Combine direct rule measurements with proportional share of extensions & screen watch.
        val combinedRuleAgg = LinkedHashMap<String, Agg>()
        for ((ruleId, direct) in directRuleAgg) {
            combinedRuleAgg[ruleId] = direct.copy()
        }

        for ((extId, rules) in extToRules) {
            val source = extAgg[extId] ?: continue
            if (rules.isEmpty()) continue
            val share = 1.0 / rules.size.toDouble()
            for (flow in rules) {
                val dest = combinedRuleAgg.getOrPut(flow.id) { Agg() }
                dest.cpuMs += (source.cpuMs * share).toLong()
                dest.mah += source.mah * share
                dest.activeMs += (source.activeMs * share).toLong()
                dest.invocations += (source.invocations * share).toLong()
            }
        }

        val screenAgg = featureAgg[PowerIds.FEATURE_SCREEN_WATCH]
        if (screenAgg != null && screenFlows.isNotEmpty()) {
            // Weight Screen Watch share inversely by each rule's sample interval (faster = heavier).
            val weights = screenFlows.map { flow ->
                val interval = flow.sampleIntervalMs.takeIf { it > 0 } ?: 5_000
                10_000.0 / interval.toDouble().coerceAtLeast(1_000.0)
            }
            val weightSum = weights.sum().coerceAtLeast(1.0)
            for (i in screenFlows.indices) {
                val flow = screenFlows[i]
                val direct = directRuleAgg[flow.id]
                // Only add unattributed Screen Watch cost so we never double-count direct frames.
                val extraShare = (weights[i] / weightSum)
                val dest = combinedRuleAgg.getOrPut(flow.id) { Agg() }
                val expectedCpu = (screenAgg.cpuMs * extraShare).toLong()
                val expectedMah = screenAgg.mah * extraShare
                if ((direct?.cpuMs ?: 0L) < expectedCpu) {
                    dest.cpuMs += (expectedCpu - (direct?.cpuMs ?: 0L))
                }
                if ((direct?.mah ?: 0.0) < expectedMah) {
                    dest.mah += (expectedMah - (direct?.mah ?: 0.0))
                }
            }
        }

        capMah(featureAgg, totalMah)
        capMah(extAgg, totalMah)
        capMah(combinedRuleAgg, totalMah)

        // Surface uninstrumented runtime/UI/GC/binder CPU honestly as "Core App & UI"
        // when OS UID CPU materially exceeds instrumented feature timers.
        val attributedFeatureCpu = featureAgg.values.sumOf { it.cpuMs }
        val attributedFeatureMah = featureAgg.values.sumOf { it.mah }
        val unattributedCpu = (totalCpuMs - attributedFeatureCpu).coerceAtLeast(0L)
        val unattributedMah = (totalMah - attributedFeatureMah).coerceAtLeast(0.0)
        if (totalCpuMs > 0L &&
            unattributedCpu >= 500L &&
            unattributedCpu * 20L >= totalCpuMs
        ) {
            featureAgg[PowerIds.FEATURE_CORE_RUNTIME] = Agg(
                cpuMs = unattributedCpu,
                mah = unattributedMah,
                invocations = 0L,
                activeMs = 0L,
            )
        }

        val features = finalizeList(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            aggs = featureAgg,
            descriptorOf = ::featureDescriptor,
            linkedOf = { id ->
                if (id == PowerIds.FEATURE_SCREEN_WATCH) {
                    screenFlows.map { it.id to flowTitle(it) }
                } else {
                    emptyList()
                }
            },
            hours = hours,
        )

        val extensions = finalizeList(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            aggs = extAgg,
            descriptorOf = ::extensionDescriptor,
            linkedOf = { id -> extToRules[id].orEmpty().map { it.id to flowTitle(it) } },
            hours = hours,
        )

        val rules = finalizeList(
            scope = ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE,
            aggs = combinedRuleAgg,
            descriptorOf = { id ->
                val flow = flowById[id]
                Descriptor(
                    label = if (flow != null) flowTitle(flow) else id,
                    route = "/edit",
                    arg = id,
                )
            },
            linkedOf = { id ->
                ruleToDeps[id].orEmpty().map { depId ->
                    val desc = if (depId.startsWith("feature.")) {
                        featureDescriptor(depId)
                    } else {
                        extensionDescriptor(depId)
                    }
                    depId to desc.label
                }
            },
            hours = hours,
        )

        val spanMs = if (filtered.isEmpty()) {
            0L
        } else {
            (nowUnixMs - filtered.first().bucketStartUnixMs)
                .coerceIn(PowerLedger.HOUR_MS, hours * PowerLedger.HOUR_MS)
        }
        val windowDischargeUah = filtered.sumOf { it.dischargeUah } +
            if (filtered.isNotEmpty()) ledger.currentGapUah else 0L
        val sharePct = PowerEnergy.batterySharePct(totalMah, windowDischargeUah, hours)
        val measuredMah = filtered.sumOf { it.measuredMah }
        val fromProfile = totalMah > 0.0 && measuredMah >= totalMah * 0.5
        val normalized24hMah = if (hours > 0) totalMah * (24.0 / hours.toDouble()) else totalMah
        val impact = impactFor24h(normalized24hMah, sharePct)

        val overall = PowerOverall.newBuilder()
            .setCpuMs(totalCpuMs)
            .setEstimatedMah(totalMah)
            .setBatterySharePct(sharePct)
            .setWakelockMs(totalWakelockMs)
            .setGpsMs(totalGpsMs)
            .setNetworkBytes(totalNetBytes)
            .setDeviceBatteryPct(sample.deviceBatteryPct)
            .setCharging(sample.charging)
            .setBatteryUnrestricted(sample.batteryUnrestricted)
            .setSampleSpanMs(spanMs)
            .setImpactLevel(impact)
            .setEnergyFromUidProfile(fromProfile)
            .build()

        val snapshotWithoutOpts = PowerSnapshot.newBuilder()
            .setWindow(windowEnum)
            .setCapturedAtUnixMs(nowUnixMs)
            .setOverall(overall)
            .addAllBuckets(filtered)
            .addAllExtensions(extensions)
            .addAllFeatures(features)
            .addAllRules(rules)
            .setPrefs(prefs)
            .build()

        val optimizations = OptimizationAnalyzer.analyze(
            snapshot = snapshotWithoutOpts,
            bundle = bundle,
            prefs = prefs,
            measured = OptimizationAnalyzer.measuredSavings(
                baselines = ledger.baselinesList,
                buckets = ledger.bucketsList,
                nowUnixMs = nowUnixMs,
            ),
        )

        return snapshotWithoutOpts.toBuilder()
            .addAllOptimizations(optimizations)
            .build()
    }

    private fun capMah(aggs: Map<String, Agg>, cap: Double) {
        val sum = aggs.values.sumOf { it.mah }
        if (cap <= 0.0 || sum <= cap) return
        val scale = cap / sum
        for (agg in aggs.values) agg.mah *= scale
    }

    private fun finalizeList(
        scope: ResourceScopeKind,
        aggs: Map<String, Agg>,
        descriptorOf: (String) -> Descriptor,
        linkedOf: (String) -> List<Pair<String, String>>,
        hours: Int,
    ): List<ResourceAttribution> {
        val totalMah = aggs.values.sumOf { it.mah }.coerceAtLeast(0.0)
        val totalCpu = aggs.values.sumOf { it.cpuMs }.coerceAtLeast(0L)
        return aggs.entries
            .map { (id, agg) ->
                val desc = descriptorOf(id)
                val share = when {
                    totalMah > 0.0001 -> (agg.mah / totalMah) * 100.0
                    totalCpu > 0L -> (agg.cpuMs.toDouble() / totalCpu.toDouble()) * 100.0
                    else -> 0.0
                }.coerceIn(0.0, 100.0)
                val linked = linkedOf(id)
                val norm24h = if (hours > 0) agg.mah * (24.0 / hours.toDouble()) else agg.mah
                ResourceAttribution.newBuilder()
                    .setScope(scope)
                    .setId(id)
                    .setLabel(desc.label)
                    .setSubtitle(buildSubtitle(agg.cpuMs, agg.mah, agg.invocations))
                    .setCpuMs(agg.cpuMs)
                    .setEstimatedMah(agg.mah)
                    .setSharePct(share)
                    .setInvocations(agg.invocations)
                    .setActiveMs(agg.activeMs)
                    .addAllLinkedIds(linked.map { it.first })
                    .addAllLinkedLabels(linked.map { it.second })
                    .setDeepLinkRoute(desc.route)
                    .setDeepLinkArg(desc.arg)
                    .setImpactLevel(impactFor24h(norm24h, share / 4.0))
                    .build()
            }
            .sortedWith(
                compareByDescending<ResourceAttribution> { it.estimatedMah }
                    .thenByDescending { it.cpuMs }
                    .thenBy { it.label },
            )
    }

    internal fun referencedExtensions(flow: Flow): Set<String> {
        val out = LinkedHashSet<String>()
        fun walk(gate: Gate?) {
            if (gate == null) return
            when (gate.kindCase) {
                Gate.KindCase.ALL -> gate.all.gatesList.forEach(::walk)
                Gate.KindCase.ANY -> gate.any.gatesList.forEach(::walk)
                Gate.KindCase.NEGATE -> walk(gate.negate)
                Gate.KindCase.SIGNAL -> if (gate.signal.extensionId.isNotBlank()) {
                    out.add(gate.signal.extensionId)
                }
                else -> {}
            }
        }
        if (flow.hasGate()) walk(flow.gate)
        if (flow.hasRespond()) {
            for (step in flow.respond.stepsList) {
                if (step.hasGate()) walk(step.gate)
            }
        }
        return out
    }

    private fun hasAdultExtension(bundle: PolicyBundle): Boolean =
        bundle.extensionsList.any { it.manifest.id == PowerIds.EXT_VISION_ADULT }

    private fun flowTitle(flow: Flow): String =
        flow.title.trim().ifEmpty { flow.id.ifBlank { "Untitled Rule" } }

    private fun buildSubtitle(cpuMs: Long, mah: Double, invocations: Long): String {
        val cpu = formatCpu(cpuMs)
        val battery = String.format(Locale.US, "%.1f mAh", mah)
        return if (invocations > 0L) {
            "$cpu CPU · $battery · $invocations runs"
        } else {
            "$cpu CPU · $battery"
        }
    }

    private fun formatCpu(ms: Long): String = when {
        ms < 1_000L -> "${ms}ms"
        ms < 60_000L -> String.format(Locale.US, "%.1fs", ms / 1000.0)
        ms < 3_600_000L -> "${ms / 60_000L}m ${(ms % 60_000L) / 1000L}s"
        else -> "${ms / 3_600_000L}h ${(ms % 3_600_000L) / 60_000L}m"
    }

    private fun impactFor24h(mah24h: Double, sharePct: Double): PowerImpactLevel = when {
        mah24h >= 300.0 || sharePct >= 8.0 -> PowerImpactLevel.POWER_IMPACT_LEVEL_HIGH
        mah24h >= 100.0 || sharePct >= 3.0 -> PowerImpactLevel.POWER_IMPACT_LEVEL_MODERATE
        else -> PowerImpactLevel.POWER_IMPACT_LEVEL_LOW
    }

    private fun featureDescriptor(id: String): Descriptor = when (id) {
        PowerIds.FEATURE_SCREEN_WATCH -> Descriptor("Screen Watch", "/settings/extensions")
        PowerIds.FEATURE_VPN -> Descriptor("VPN & DNS Tunnel", "/network")
        PowerIds.FEATURE_ENFORCER -> Descriptor("App & Window Enforcer", "/health")
        PowerIds.FEATURE_BROWSER_HOST -> Descriptor("Browser Extension Host", "/settings/browsers")
        PowerIds.FEATURE_NOTIFICATIONS -> Descriptor("Notifications & Alarms", "/rules/alarms")
        PowerIds.FEATURE_USAGE -> Descriptor("Usage & Activity Tracking", "/rules/review")
        PowerIds.FEATURE_SENSOR_TAMPER -> Descriptor("Tamper & Sensor Guard", "/health")
        PowerIds.FEATURE_CORE_RUNTIME -> Descriptor("Core App & UI", "/health")
        else -> Descriptor(id, "/health")
    }

    private fun extensionDescriptor(id: String): Descriptor = when (id) {
        PowerIds.EXT_VISION_ADULT -> Descriptor("Adult Vision Model", "/settings/extensions")
        PowerIds.EXT_DRIVING -> Descriptor("Driving", "/settings/driving")
        PowerIds.EXT_DOWNLOAD_PROTECTION -> Descriptor("Download Protection", "/settings/download-protection")
        PowerIds.EXT_NAMIDA -> Descriptor("Namida Guard", "/settings/extensions")
        PowerIds.EXT_CALENDAR -> Descriptor("Calendar", "/settings/calendar")
        PowerIds.EXT_HEALTH_CONNECT -> Descriptor("Health Connect", "/settings/extensions")
        PowerIds.EXT_LYCHNIKON -> Descriptor("Lychnikon", "/settings/extensions")
        PowerIds.EXT_CONTEXT -> Descriptor("Places & Context", "/rules/places")
        PowerIds.EXT_BROWSER_FIREFOX -> Descriptor("Firefox Extension", "/settings/browsers")
        else -> Descriptor(
            id.substringAfterLast('.').replace('-', ' ').replace('_', ' ')
                .replaceFirstChar { it.uppercaseChar() },
            "/settings/extensions",
        )
    }
}
