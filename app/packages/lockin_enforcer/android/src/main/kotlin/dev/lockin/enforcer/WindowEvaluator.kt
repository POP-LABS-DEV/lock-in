package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.BlockRecord
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.commitment.v1.SensorOutage
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.EvalContext
import dev.lockin.proto.policy.v1.FlowAttempts
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.NavStep
import dev.lockin.proto.policy.v1.PackageStrike
import dev.lockin.proto.policy.v1.ScreenNode
import dev.lockin.proto.policy.v1.SurfaceActionPlan
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.policy.v1.WindowSnapshot
import dev.lockin.proto.sync.v1.PolicyBundle
import dev.lockin.proto.sync.v1.RuntimeState
import java.util.TimeZone
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import uniffi.lockin_ffi.activePackageSuspensions as rustActivePackageSuspensions
import uniffi.lockin_ffi.enqueueBuddyBrowsing as rustEnqueueBuddyBrowsing
import uniffi.lockin_ffi.recordPackageStrike as rustRecordPackageStrike

/**
 * Tracks cache and reconciliation dirtiness for [StrikeRuntimeBridge].
 *
 * A bare condition-scoped suspend (`osSuspend = true`, `suspendedUntilUnixMs = 0L`)
 * may be applied directly via `AppSuspender.suspendPackage` without changing the last
 * reconciled set from `emptySet()`. Marking reconciliation dirty guarantees the next
 * `readStrikes` still calls `AppSuspender.reconcileSuspensions` once the condition ends.
 */
internal class StrikeReconcileState {
    @Volatile
    var lastReconciled: Set<String>? = null
        private set

    @Volatile
    var cachedStrikesAtMs: Long = 0L
        private set

    @Volatile
    var cachedStrikes: List<PackageStrike> = emptyList()
        private set

    fun cachedIfFresh(nowUnixMs: Long, ttlMs: Long, force: Boolean): List<PackageStrike>? {
        val at = cachedStrikesAtMs
        if (!force && at != 0L && nowUnixMs - at in 0L until ttlMs) {
            return cachedStrikes
        }
        return null
    }

    fun recordFetch(strikes: List<PackageStrike>, nowUnixMs: Long) {
        cachedStrikes = strikes
        cachedStrikesAtMs = nowUnixMs
    }

    fun shouldReconcile(force: Boolean, activeSuspended: Set<String>): Boolean =
        force || lastReconciled != activeSuspended

    fun markReconciled(activeSuspended: Set<String>) {
        lastReconciled = activeSuspended
    }

    fun onStrikeRecorded(strike: PackageStrike, nowUnixMs: Long): Boolean {
        cachedStrikesAtMs = 0L
        if (strike.osSuspend) {
            lastReconciled = null
        }
        return strike.osSuspend && strike.suspendedUntilUnixMs > nowUnixMs
    }

    fun onPackageSuspended() {
        lastReconciled = null
        cachedStrikesAtMs = 0L
    }

    fun invalidateCache() {
        cachedStrikesAtMs = 0L
    }
}

/** Runtime bridge for strike persistence, OS suspension reconciliation, and browsing capture. */
internal object StrikeRuntimeBridge {
    @Volatile
    private var appContext: Context? = null

    private val reconcileState = StrikeReconcileState()

    private val recentBrowsing = ConcurrentHashMap<String, Long>()
    private val worker = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "lockin-strike-browsing").apply { isDaemon = true }
    }

    private const val STRIKE_CACHE_TTL_MS = 2_000L
    private const val BROWSING_DEBOUNCE_MS = 5_000L
    private const val BROWSING_TTL_MS = 30_000L
    private const val BROWSING_ENTRY_KIND_PAGE_VISIT = 1

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    fun readStrikes(nowUnixMs: Long): List<PackageStrike> = readStrikes(nowUnixMs, force = false)

    private fun readStrikes(nowUnixMs: Long, force: Boolean): List<PackageStrike> {
        val ctx = appContext ?: return emptyList()
        // The native query also retires saved strikes. Don't run it with locked-user facts.
        if (!CredentialUnlock.strikesReady(ctx)) return reconcileState.cachedStrikes
        reconcileState.cachedIfFresh(nowUnixMs, STRIKE_CACHE_TTL_MS, force)?.let { return it }
        val strikes = runCatching {
            rustActivePackageSuspensions(
                deviceFiles(ctx).absolutePath,
                nowUnixMs,
                suspensionContext(nowUnixMs),
            ).map { PackageStrike.parseFrom(it) }
        }.getOrNull() ?: return reconcileState.cachedStrikes
        reconcileState.recordFetch(strikes, nowUnixMs)
        // Rust also returns expired timers when their rule still requires
        // suspension. Do not second-guess it or reconcile a partial decode.
        val activeSuspended = strikes
            .filter { it.osSuspend && it.appId.isNotBlank() }
            .map { it.appId }
            .toSet()
        if (reconcileState.shouldReconcile(force, activeSuspended)) {
            AppSuspender.reconcileSuspensions(ctx, activeSuspended)
            reconcileState.markReconciled(activeSuspended)
        }
        return strikes
    }

    private fun suspensionContext(nowUnixMs: Long): ByteArray {
        val offsetMinutes = TimeZone.getDefault().getOffset(nowUnixMs) / 60_000
        return EvalContext.newBuilder()
            .setNowUnixMs(nowUnixMs)
            .setTrustedUnixMs(SensorWatch.trustedUnixMs())
            .setUtcOffsetMinutes(offsetMinutes)
            .addAllSignals(SignalHub.current())
            .build()
            .toByteArray()
    }

    fun recordStrike(
        appId: String,
        flowId: String,
        sourceKind: String,
        nowUnixMs: Long,
        offsetMinutes: Int,
    ): PackageStrike? {
        val ctx = appContext ?: return null
        reconcileState.invalidateCache()
        val bytes = runCatching {
            rustRecordPackageStrike(
                deviceFiles(ctx).absolutePath,
                appId,
                flowId,
                sourceKind,
                nowUnixMs,
                offsetMinutes,
            )
        }.getOrNull() ?: return null
        if (bytes.isEmpty()) return null
        val strike = runCatching { PackageStrike.parseFrom(bytes) }.getOrNull() ?: return null
        if (reconcileState.onStrikeRecorded(strike, nowUnixMs)) {
            readStrikes(nowUnixMs)
        }
        return strike
    }

    fun suspendPackage(appId: String, untilUnixMs: Long = 0L) {
        val ctx = appContext ?: return
        if (AppSuspender.isDeviceOwner(ctx) && AppSuspender.suspendPackage(ctx, appId, untilUnixMs)) {
            reconcileState.onPackageSuspended()
        }
    }

    fun observeBrowsing(appId: String, urlOrHost: String, nowUnixMs: Long) {
        val ctx = appContext ?: return
        if (appId.isBlank() || urlOrHost.isBlank()) return
        val key = "$appId|$urlOrHost"
        val prev = recentBrowsing[key]
        if (prev != null && nowUnixMs - prev < BROWSING_DEBOUNCE_MS) return
        recentBrowsing[key] = nowUnixMs
        val cutoff = nowUnixMs - BROWSING_TTL_MS
        recentBrowsing.entries.removeIf { it.value < cutoff }
        val filesPath = deviceFiles(ctx).absolutePath
        worker.execute {
            runCatching {
                rustEnqueueBuddyBrowsing(
                    filesPath,
                    appId,
                    urlOrHost,
                    BROWSING_ENTRY_KIND_PAGE_VISIT,
                    nowUnixMs,
                )
            }
        }
    }

    fun reconcileNowAsync(nowUnixMs: Long = System.currentTimeMillis()) {
        if (appContext == null) return
        worker.execute { reconcileNow(nowUnixMs) }
    }

    fun reconcileNow(nowUnixMs: Long) {
        readStrikes(nowUnixMs, force = true)
    }
}

/** One foreground window, evaluated off the accessibility callback. */
internal class WindowEvaluator(
    private val selfPackage: String,
    private val loadBundle: () -> ByteArray,
    private val windowEvent: (bundle: ByteArray, snapshot: ByteArray, atUnixMs: Long) -> ByteArray,
    private val evaluate: (bundle: ByteArray, context: ByteArray, event: ByteArray) -> ByteArray,
    private val nowUnixMs: () -> Long,
    private val utcOffsetMinutes: () -> Int,
    private val sensorOutages: () -> List<SensorOutage> = { emptyList() },
    private val nightGrants: (Long) -> List<Grant> = { emptyList() },
    private val blockMoment: (
        bundle: ByteArray,
        verdict: ByteArray,
        nowUnixMs: Long,
        appId: String,
    ) -> ByteArray = { _, _, _, _ -> ByteArray(0) },
    private val trustedUnixMs: () -> Long = { 0 },
    private val usage: UsageWindow = NoUsage,
    private val packageHold: (String) -> ShotHold? = { null },
    private val enqueueBuddyBlock: (verdict: ByteArray, block: ByteArray) -> String = { _, _ -> "" },
    private val readStrikes: () -> List<PackageStrike> = {
        StrikeRuntimeBridge.readStrikes(nowUnixMs())
    },
    private val recordStrike: (
        appId: String,
        flowId: String,
        sourceKind: String,
        nowUnixMs: Long,
        offsetMinutes: Int,
    ) -> PackageStrike? = { appId, flowId, sourceKind, now, offset ->
        StrikeRuntimeBridge.recordStrike(appId, flowId, sourceKind, now, offset)
    },
    private val onSuspendPackage: (appId: String, untilUnixMs: Long) -> Unit = { appId, untilUnixMs ->
        StrikeRuntimeBridge.suspendPackage(appId, untilUnixMs)
    },
    private val onBrowsingObserved: (appId: String, urlOrHost: String, nowUnixMs: Long) -> Unit =
        { appId, urlOrHost, now ->
            StrikeRuntimeBridge.observeBrowsing(appId, urlOrHost, now)
        },
    private val surfaceAction: (
        bundle: ByteArray,
        snapshot: ByteArray,
        verdict: ByteArray,
    ) -> ByteArray = { _, _, _ -> ByteArray(0) },
    private val persistedLockouts: (nowUnixMs: Long) -> List<Lockout> = { emptyList() },
    private val sessionMinutes: (packageName: String, nowUnixMs: Long, hasLockout: Boolean) -> Int = { _, _, _ -> 0 },
    private val flowAttempts: () -> List<FlowAttempts> = { emptyList() },
    private val onVerdictRecorded: (packageName: String, verdict: Verdict, nowUnixMs: Long) -> Unit = { _, _, _ -> },
    private val onRingAlarm: (flowId: String, title: String, body: String, soundId: String, volumePercent: Int) -> Unit = { _, _, _, _, _ -> },
    private val evaluateSignalLockouts: (bundle: ByteArray, context: ByteArray) -> ByteArray = { _, _ -> ByteArray(0) },
    private val onSignalLockoutsRecorded: (lockouts: List<Lockout>, nowUnixMs: Long) -> Unit = { _, _ -> },
) {
    sealed interface Outcome {
        /** Our own window, including the overlay. Leave whatever is on screen. */
        data object Ignore : Outcome

        data object Allow : Outcome

        data class Warn(val copy: BlockCopy) : Outcome

        data class Block(val copy: BlockCopy) : Outcome

        data class HideSurface(
            val rects: List<PaneRect>,
            val copy: BlockCopy,
            val nudgeScroll: Boolean = false,
            val nudgeScrollContainer: PaneRect? = null,
        ) : Outcome

        data class Redirect(
            val targetPackage: String,
            val copy: BlockCopy,
            val inAppViewIds: List<String> = emptyList(),
            val redirectBack: Boolean = false,
            val navSteps: List<NavStep> = emptyList(),
            val activeSurfaceKey: String = "",
        ) : Outcome

        data class DisplayFilter(val grayscale: Boolean, val dimPercent: Int, val copy: BlockCopy) : Outcome
    }

    fun onWindow(packageName: String, activityClass: String?, nodes: List<CapturedNode>): Outcome {
        if (packageName == selfPackage) {
            usage.saw(packageName)
            return Outcome.Ignore
        }
        return try {
            decide(packageName, activityClass, nodes)
        } catch (error: Exception) {
            // UniFFI / JNI fault: cover instead of leaving the foreground open.
            runCatching { Log.e(TAG, "evaluate failed", error) }
            Outcome.Block(failClosedCopy(packageName))
        }
    }

    private fun decide(packageName: String, activityClass: String?, nodes: List<CapturedNode>): Outcome {
        val decideCpuStart = PowerLedger.safeThreadCpuNanos()
        val decideWallStart = System.nanoTime()
        val now = nowUnixMs()
        val offset = utcOffsetMinutes()
        val bundle = loadBundle()
        if (bundle.isNotEmpty()) {
            runCatching {
                CallSignalWatch.syncFromBundle(bundle)
                val rev = PolicyBundle.parseFrom(bundle).revision
                val hints = uniffi.lockin_ffi.packViewIdHints(bundle)
                WindowNodes.updatePackHints(rev, hints)
            }
        }
        if (nodes.isNotEmpty()) {
            runCatching { CallSignalWatch.observeForeground(packageName, nodes, now) }
        }
        val fill = PowerLedger.measure(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            PowerIds.FEATURE_USAGE,
        ) {
            try {
                usage.fill(bundle, now, offset, packageName)
            } catch (_: Exception) {
                UsageFill(0, emptyList())
            }
        }
        val hold = packageHold(packageName)
        val strikes = try {
            readStrikes()
        } catch (_: Exception) {
            emptyList()
        }
        try {
            observedWebHost(nodes)?.let { observedUrl ->
                onBrowsingObserved(packageName, observedUrl, now)
            }
        } catch (_: Exception) {
        }
        MediaUsageMeter.noteForeground(packageName)
        val mergedLockouts = ArrayList<Lockout>().apply {
            addAll(persistedLockouts(now))
            hold?.lockout()?.let { add(it) }
        }
        val activeLockout = mergedLockouts.any { it.untilUnixMs > now }
        val signals = SignalHub.current()
        val baseContext = WindowHit.context(
            now,
            offset,
            sensorOutages(),
            nightGrants(now),
            signals,
            trustedUnixMs(),
            fill.dayStartsMinute,
            fill.usage,
            mergedLockouts,
            listOfNotNull(hold?.pause(packageName)),
            sessionMinutes = sessionMinutes(packageName, now, activeLockout),
            attempts = flowAttempts(),
        ).toBuilder()
            .addAllStrikes(strikes)
            .build()
        val evalContext = if (bundle.isNotEmpty()) {
            val triggeredBytes = runCatching {
                evaluateSignalLockouts(bundle, baseContext.toByteArray())
            }.getOrDefault(ByteArray(0))
            val triggered = if (triggeredBytes.isNotEmpty()) {
                runCatching { RuntimeState.parseFrom(triggeredBytes).lockoutsList }
                    .getOrDefault(emptyList())
            } else {
                emptyList()
            }
            if (triggered.isNotEmpty()) {
                runCatching { onSignalLockoutsRecorded(triggered, now) }
                baseContext.toBuilder().addAllLockouts(triggered).build()
            } else {
                baseContext
            }
        } else {
            baseContext
        }
        val snapBytes = snapshot(packageName, activityClass, nodes)
        val verdict = evaluate(
            bundle,
            evalContext.toByteArray(),
            windowEvent(bundle, snapBytes, now),
        )
        val parsedVerdict = runCatching { Verdict.parseFrom(verdict) }.getOrNull()
        if (parsedVerdict != null) {
            runCatching { onVerdictRecorded(packageName, parsedVerdict, now) }
        }
        val decideCpuDelta = (PowerLedger.safeThreadCpuNanos() - decideCpuStart).coerceAtLeast(0L)
        val decideWallMs = ((System.nanoTime() - decideWallStart) / 1_000_000L).coerceAtLeast(0L)
        PowerLedger.record(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            PowerIds.FEATURE_ENFORCER,
            decideCpuDelta,
            decideWallMs,
            1L,
        )
        val matchedFlowId = runCatching { Verdict.parseFrom(verdict).flowId }.getOrDefault("")
        if (matchedFlowId.isNotBlank()) {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE,
                matchedFlowId,
                decideCpuDelta,
                decideWallMs,
                1L,
            )
        }
        try {
            usage.noteVerdict(bundle, packageName, verdict, now, offset)
        } catch (_: Exception) {
            // A bad verdict must not stop the overlay decision.
        }
        val copy = BlockCopy.fromVerdict(verdict) ?: return Outcome.Allow
        val moment = try {
            blockMoment(bundle, verdict, now, packageName)
        } catch (_: Exception) {
            ByteArray(0)
        }
        val fullCopy = BlockCopy.withMoment(copy, moment).copy(
            origin = "Foreground",
            appId = packageName,
        )
        if (fullCopy.isAlarm) {
            runCatching {
                onRingAlarm(
                    fullCopy.flowId,
                    fullCopy.alarmTitle,
                    fullCopy.alarmBody,
                    fullCopy.alarmSoundId,
                    fullCopy.alarmVolumePercent,
                )
            }
        }
        if (fullCopy.isHideSurface) {
            val plan = parseSurfacePlan(bundle, snapBytes, verdict)
            val rects = plan?.hideRectsList?.map { rect ->
                PaneRect(rect.left, rect.top, rect.right, rect.bottom)
            }.orEmpty()
            val container = plan?.takeIf { it.hasNudgeScrollContainer() }?.nudgeScrollContainer?.let { r ->
                if (r.right > r.left && r.bottom > r.top) PaneRect(r.left, r.top, r.right, r.bottom) else null
            }
            return Outcome.HideSurface(
                rects = rects,
                copy = fullCopy,
                nudgeScroll = plan?.nudgeScroll == true,
                nudgeScrollContainer = container,
            )
        }
        if (fullCopy.isRedirect) {
            try {
                val parsed = Verdict.parseFrom(verdict)
                if (parsed.decision == Decision.DECISION_BLOCK && parsed.notifyBuddy) {
                    val record = BlockRecord.newBuilder()
                        .setId("block-$now-$packageName")
                        .setAtUnixMs(now)
                        .setFlowId(parsed.flowId)
                        .setDecision(parsed.decision)
                        .setAppId(packageName)
                        .setSource(HitSource.HIT_SOURCE_FOREGROUND)
                        .build()
                    enqueueBuddyBlock(verdict, record.toByteArray())
                }
            } catch (_: Exception) {
            }
            val plan = parseSurfacePlan(bundle, snapBytes, verdict)
            return Outcome.Redirect(
                targetPackage = fullCopy.launchPackage,
                copy = fullCopy,
                inAppViewIds = plan?.redirectViewIdsList.orEmpty(),
                redirectBack = plan?.redirectBack == true,
                navSteps = plan?.navStepsList.orEmpty(),
                activeSurfaceKey = plan?.activeSurfaceKey.orEmpty(),
            )
        }
        if (fullCopy.isDisplayFilter) {
            return Outcome.DisplayFilter(fullCopy.grayscale, fullCopy.dimPercent, fullCopy)
        }
        if (!fullCopy.isWarn) {
            var recordedStrike: PackageStrike? = null
            try {
                val parsed = Verdict.parseFrom(verdict)
                if (parsed.decision == Decision.DECISION_BLOCK && parsed.notifyBuddy) {
                    val record = BlockRecord.newBuilder()
                        .setId("block-$now-$packageName")
                        .setAtUnixMs(now)
                        .setFlowId(parsed.flowId)
                        .setDecision(parsed.decision)
                        .setAppId(packageName)
                        .setSource(HitSource.HIT_SOURCE_FOREGROUND)
                        .build()
                    enqueueBuddyBlock(verdict, record.toByteArray())
                }
                if (parsed.decision == Decision.DECISION_BLOCK) {
                    val sourceKind = resolveStrikeSourceKind(bundle, parsed.flowId)
                    recordedStrike = recordStrike(packageName, parsed.flowId, sourceKind, now, offset)
                }
            } catch (_: Exception) {
            }
            val strikeUntil = recordedStrike
                ?.takeIf { it.osSuspend && it.suspendedUntilUnixMs > now }
                ?.suspendedUntilUnixMs
                ?: 0L
            if (fullCopy.suspendPackage || strikeUntil > 0L) {
                try {
                    onSuspendPackage(packageName, strikeUntil)
                } catch (_: Exception) {
                }
            }
            return Outcome.Block(fullCopy)
        }
        // Also notify buddy when a Warn / Notify Buddy action requests notifyBuddy.
        if (parsedVerdict != null && parsedVerdict.notifyBuddy) {
            runCatching {
                val record = BlockRecord.newBuilder()
                    .setId("warn-$now-$packageName")
                    .setAtUnixMs(now)
                    .setFlowId(parsedVerdict.flowId)
                    .setDecision(parsedVerdict.decision)
                    .setAppId(packageName)
                    .setSource(HitSource.HIT_SOURCE_FOREGROUND)
                    .build()
                enqueueBuddyBlock(verdict, record.toByteArray())
            }
        }
        return Outcome.Warn(fullCopy)
    }

    private fun resolveStrikeSourceKind(bundleBytes: ByteArray, flowId: String): String {
        if (flowId.isBlank() || bundleBytes.isEmpty()) return "rule"
        val bundle = PolicyBundleFile.parseCached(bundleBytes) ?: return "rule"
        val flow = bundle.flowsList.firstOrNull { it.id == flowId } ?: return "rule"
        val isKeyword = flow.selectsList.any { it.extensionId == KEYWORD_EXTENSION_ID }
        return if (isKeyword) "keyword" else "rule"
    }

    private fun parseSurfacePlan(
        bundle: ByteArray,
        snapBytes: ByteArray,
        verdict: ByteArray,
    ): SurfaceActionPlan? {
        val raw = runCatching { surfaceAction(bundle, snapBytes, verdict) }.getOrNull()
        if (raw == null || raw.isEmpty()) return null
        return runCatching { SurfaceActionPlan.parseFrom(raw) }.getOrNull()
    }

    private fun snapshot(
        packageName: String,
        activityClass: String?,
        nodes: List<CapturedNode>,
    ): ByteArray {
        val builder = WindowSnapshot.newBuilder()
            .setPackageName(packageName)
            .setActivityClass(activityClass.orEmpty())
        for (node in nodes) {
            builder.addNodes(
                ScreenNode.newBuilder()
                    .setText(node.text)
                    .setContentDesc(node.contentDesc)
                    .setViewId(node.viewId)
                    .setClassName(node.className)
                    .setPackageName(node.packageName)
                    .setFocused(node.focused)
                    .setSelected(node.selected)
                    .setVisibleToUser(node.visibleToUser)
                    .setBoundsLeft(node.boundsLeft)
                    .setBoundsTop(node.boundsTop)
                    .setBoundsRight(node.boundsRight)
                    .setBoundsBottom(node.boundsBottom)
                    .setParentIndex(node.parentIndex)
                    .setClickable(node.clickable)
                    .setScrollable(node.scrollable)
                    .build(),
            )
        }
        return builder.build().toByteArray()
    }

    companion object {
        private const val TAG = "LockinEnforcer"
        private const val KEYWORD_EXTENSION_ID = "lockin.builtin.keyword"

        internal fun failClosedCopy(packageName: String): BlockCopy =
            BlockCopy(
                flowId = "evaluate-failed",
                explanation = "Lock-In couldn’t check this app.\nThis screen stays covered until you leave.",
                appId = packageName,
                origin = "Foreground",
            )
    }
}

/** Address bar or web view URL that is a real site. about:, chrome:, and loopback are not. */
internal fun observedWebHost(nodes: List<CapturedNode>): String? {
    for (node in nodes) {
        if (!UrlBars.matches(node.viewId)) continue
        val candidate = node.text.trim().ifEmpty { node.contentDesc.trim() }
        if (looksLikeUrlOrHost(candidate)) return candidate
    }
    for (node in nodes) {
        if (!isWebViewClass(node.className)) continue
        val candidate = node.text.trim().ifEmpty { node.contentDesc.trim() }
        if (looksLikeUrlOrHost(candidate)) return candidate
    }
    return null
}

/**
 * Catalog browser, extension not capturing. Home, settings, and the setup tab
 * are not a page to score. Fenix's bar is `host. Search or enter address`.
 */
internal fun skipNativeBrowserBackup(canCaptureViewport: Boolean, nodes: List<CapturedNode>): Boolean =
    !canCaptureViewport && screenHost(nodes) == null

private fun screenHost(nodes: List<CapturedNode>): String? {
    observedWebHost(nodes)?.let { return it }
    for (node in nodes) {
        if (!UrlBars.matches(node.viewId)) continue
        val raw = node.text.trim().ifEmpty { node.contentDesc.trim() }
        for (part in raw.split(Regex("\\s+"))) {
            val cleaned = part.trim('.')
            if (looksLikeUrlOrHost(cleaned)) return cleaned
        }
    }
    return null
}

private fun isWebViewClass(className: String): Boolean =
    className.contains("WebView", ignoreCase = true) ||
        className.contains("GeckoView", ignoreCase = true)

private fun looksLikeUrlOrHost(raw: String): Boolean {
    if (raw.length < 4 || raw.any { it.isWhitespace() }) return false
    val lower = raw.lowercase()
    if (lower.startsWith("data:") ||
        lower.startsWith("blob:") ||
        lower.startsWith("chrome:") ||
        lower.startsWith("file:") ||
        lower.startsWith("about:") ||
        lower.startsWith("javascript:") ||
        lower.startsWith("moz-extension:")
    ) {
        return false
    }
    if (lower.startsWith("http://127.0.0.1") ||
        lower.startsWith("http://localhost") ||
        lower == "127.0.0.1" ||
        lower == "localhost"
    ) {
        return false
    }
    return lower.startsWith("http://") || lower.startsWith("https://") || lower.contains('.')
}
