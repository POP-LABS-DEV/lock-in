package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.content.Intent
import android.graphics.Bitmap
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Display
import dev.lockin.enforcer.install.BrowserHost
import dev.lockin.enforcer.power.LocalPowerPrefsStore
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.commitment.v1.Sensor
import dev.lockin.proto.commitment.v1.SensorOutage
import dev.lockin.proto.detect.v1.DetectionSource
import dev.lockin.proto.detect.v1.FrameObservation
import dev.lockin.proto.common.v1.Platform
import dev.lockin.proto.policy.v1.EvalContext
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import java.io.FileOutputStream
import java.util.Locale
import java.io.IOException
import java.security.SecureRandom
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import uniffi.lockin_ffi.screenClearLastHash
import uniffi.lockin_ffi.screenObserve
import uniffi.lockin_ffi.screenSetChromeMask
import uniffi.lockin_ffi.screenSetSkipHashFloor
import uniffi.lockin_ffi.screenOpen
import uniffi.lockin_ffi.screenSetContext

/**
 * Settles, takes one screenshot, and hands RGBA to the Rust screen session.
 * The overlay is the same [BlockCopy] path as a window block. A dropped frame does not touch it.
 * `since` is 0 when the model is down, so the level's grace does not keep a missing file open.
 */
internal class ScreenCapture(
    private val service: AccessibilityService,
    private val main: Handler,
    private val worker: () -> ExecutorService?,
    private val show: (String, PaneRect?, BlockCopy) -> Unit,
    private val hide: (String) -> Unit,
    private val sessions: () -> List<Playback> = { MediaSessions.active(service) },
    private val onHold: (String, ShotHold) -> Unit = { _, _ -> },
    private val showRecentsCard: (RecentsCard, String, BlockCopy) -> Unit = { _, _, _ -> },
    private val trackedRecentsBounds: () -> Map<String, PaneRect> = { emptyMap() },
    private val hasRecentsBlock: (String) -> Boolean = { false },
    private val hideScreenOrigin: (String) -> Unit = hide,
    private val evaluatePackageBlock: (String) -> BlockCopy? = { null },
) {
    private val schedule = ScreenSchedule()
    private val shot = AtomicLong(0)
    /** Separate from [shot] so foreground accessibility samples cannot drop Recents onSuccess. */
    private val recents = RecentsSession()
    private val recentsReads = LatestRead<() -> Unit>(Executor { task ->
        worker()?.execute(task) ?: throw RejectedExecutionException()
    }) { it() }
    private val shotInFlight = AtomicBoolean(false)
    private val reshoot = AtomicBoolean(false)
    private val models by lazy { ScreenModels.get(service).worker }
    private val catalog by lazy { ScreenFiles.catalog(service) }
    private val fixture by lazy { ScreenFiles.fixture(service) }
    private var modelVariant: String? = null
    private val confirm = ScreenConfirm()
    private val confirmShot = Runnable {
        val packageName = confirm.packageName
        if (!confirm.pending || packageName.isEmpty()) return@Runnable
        runCatching { screenClearLastHash(packageName) }
        consider(packageName, armedNodes, false, shotBounds)
    }
    private val shotIndex = AtomicInteger(0)
    private val recentsLastSample = HashMap<String, Long>()
    private var recentsPreferredPackage = ""
    private var cachedLaunchableAtMs = 0L
    private var cachedLaunchable = emptySet<String>()
    private val recentsTick = Runnable {
        considerRecents(scrolled = false, preferredSourcePackage = recentsPreferredPackage)
    }
    /** Random per process: logs can correlate identical frames during this session only. */
    private val fingerprintKey = ByteArray(32).also { SecureRandom().nextBytes(it) }
    private val lastPerceptualHash = HashMap<String, Long>()
    private val shots = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "lockin-screen")
    }
    private var bundle = PolicyBundle.getDefaultInstance()
    private var bundleBytes = ByteArray(0)
    private var protection = false
    private var watchDown = false
    private var since = 0L
    private var reason = "not_open"
    private var weightFile = ""
    private var stamp = ""
    private var armedPackage = ""
    private var armedToken = 0L
    private var armedNodes: List<CapturedNode> = emptyList()
    private var shotBounds: PaneRect? = null
    private var shotScreenW = 0
    private var shotScreenH = 0
    private var blackFrames = 0
    private val browserBackupRetry = BrowserBackupRetry()
    private var blockToken = 0L
    private val holdToken = HashMap<String, Long>()
    /** Package whose Screen cover stays up until it leaves the foreground. */
    private var latchedPackage = ""
    /** Timed lockout recorded with the latch. Null means until the app is closed. */
    private var latchedHold: ShotHold? = null
    private val shotHolds = HashMap<String, ShotHold>()

    fun latchedPackage(): String = latchedPackage

    fun isLatched(packageName: String): Boolean =
        packageName.isNotEmpty() && packageName == latchedPackage

    fun watchPriority(packageName: String): Int {
        if (isHomePackage(packageName) ||
            packageName == "com.android.systemui" ||
            packageName in exemptCompanionPackages(bundle)
        ) return -1
        val flow = visionFlow(bundle, packageName) ?: return -1
        return if (flow.selectsList.any { it.kind == "app" }) 2 else 1
    }

    private var latchedCopy: BlockCopy? = null
    private var latchedBounds: PaneRect? = null
    private val pendingBlocks = HashMap<String, PendingScreenBlock>()
    /** Block copy kept only while Overview is up, so a card can be found without a reopen ghost. */
    private val overviewCovers = HashMap<String, BlockCopy>()
    private val lastBlockedByPackage = ConcurrentHashMap<String, Pair<String, BlockCopy>>()
    @Volatile
    private var recentsScrolledSinceEntry = false
    private val homePackages: Set<String> by lazy {
        val packages = runCatching {
            service.packageManager.queryIntentActivities(
                Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME),
                0,
            ).mapNotNull { it.activityInfo?.packageName }.toSet()
        }.getOrDefault(emptySet())
        Log.i(TAG, "LOCKIN_SCREEN_HOME packages=${packages.sorted().joinToString(",")}")
        packages
    }
    private var observedForeground = ""
    private var observedVisiblePackages = emptySet<String>()
    private var latchReleaseGraced = false
    private var dismissRetryPackage = ""
    private val dismissTries = HashMap<String, Int>()
    private val confirmLatchRelease: Runnable = Runnable {
        if (recents.current() == null) return@Runnable
        val pkg = latchedPackage
        val self = service.packageName
        val root = service.rootInActiveWindow
        val currentForeground = root?.packageName?.toString().orEmpty()
        val captured = runCatching {
            VisiblePanes.capture(service, self, activeRoot = root).map { it.packageName }.toSet()
        }.getOrDefault(emptySet())
        // A UI dump can report no windows for a moment. One grace, then require a real set.
        if (captured.isEmpty() && observedVisiblePackages.isNotEmpty() && !latchReleaseGraced) {
            latchReleaseGraced = true
            main.postDelayed(confirmLatchRelease, LATCH_RELEASE_CONFIRM_MS)
            return@Runnable
        }
        val visible = if (captured.isEmpty()) emptySet() else captured
        if (shouldReleaseLatch(pkg, observedForeground, visible, currentForeground, self)) {
            Log.i(TAG, "LOCKIN_SCREEN_LATCH action=release package=$pkg reason=foreground_changed")
            releaseLatch()
        }
    }
    private val dismissRetry = Runnable { retryDismissHome() }

    /** Require a different, non-self foreground and a non-empty window set before release. */
    fun observeForeground(activePackage: String, visiblePackages: Set<String>) {
        if (recents.current() == null) return
        observedForeground = activePackage
        observedVisiblePackages = visiblePackages
        val pkg = latchedPackage
        val self = service.packageName
        if (!shouldReleaseLatch(pkg, activePackage, visiblePackages, activePackage, self)) {
            latchReleaseGraced = false
            main.removeCallbacks(confirmLatchRelease)
            return
        }
        latchReleaseGraced = false
        main.removeCallbacks(confirmLatchRelease)
        // Recents/home: hand off quickly so the card cover tracks the swipe-up.
        val delay = if (isHomePackage(activePackage) || activePackage == "com.android.systemui") {
            RECENTS_HANDOFF_RETRY_MS
        } else {
            LATCH_RELEASE_CONFIRM_MS
        }
        main.postDelayed(confirmLatchRelease, delay)
    }

    /** Clear latch state only (cover already dropped by merge, or about to be). */
    fun clearLatch() {
        main.removeCallbacks(confirmLatchRelease)
        latchedPackage = ""
        latchedCopy = null
        latchedBounds = null
        latchedHold = null
    }

    /** Drops a pending block when the user dismisses the app card from Recents. */
    fun clearPendingBlock(packageName: String) {
        if (packageName.isEmpty()) return
        pendingBlocks.remove(packageName)
        runCatching { screenClearLastHash(packageName) }
    }

    /**
     * Full cleanup when the user swipe-dismisses a Recents card: pending block, latch,
     * preferred-center attribution, and screen hash so the cover cannot re-bind to the
     * next center card.
     */
    fun onRecentsCardDismissed(packageName: String) {
        if (packageName.isEmpty()) return
        recents.leave()
        recentsLastSample.remove(packageName)
        forgetUntilClosed(packageName)
        overviewCovers.remove(packageName)
        if (latchedPackage == packageName) {
            clearLatch()
        }
        if (recentsPreferredPackage == packageName) {
            recentsPreferredPackage = ""
        }
        runCatching { screenClearLastHash(packageName) }
    }

    /**
     * Overview closed onto Home or another app. Until-closed state ends with the card.
     * Coming back to the same app puts the fullscreen cover back up.
     * A timed lockout stays in [shotHolds] / PackageHolds.
     */
    fun onOverviewClosed(packages: Collection<String>, foreground: String, visible: Set<String>) {
        stopRecents()
        finishOverview(packages, foreground, visible)
    }

    private fun stopRecents(pause: Boolean = false) {
        if (pause) recents.pause() else recents.leave()
        main.removeCallbacks(recentsTick)
        recentsLastSample.clear()
        recentsPreferredPackage = ""
        recentsScrolledSinceEntry = false
    }

    fun pauseRecents() {
        stopRecents(pause = true)
        main.removeCallbacks(confirmLatchRelease)
    }

    fun resumeRecents() = recents.resume()

    /** Overview is gone. Drop card memory so reopening cannot reuse it. */
    fun clearOverviewCovers(foreground: String, visible: Set<String>) {
        if (overviewCovers.isEmpty()) return
        finishOverview(overviewCovers.keys.toList(), foreground, visible)
    }

    /**
     * A package still on screen keeps its cover. Home or a different app clears until-closed.
     * An empty window list or Lock-In's own focus is not a leave.
     */
    private fun finishOverview(packages: Collection<String>, foreground: String, visible: Set<String>) {
        val self = service.packageName
        val dumpOrSelf = visible.isEmpty() || foreground.isEmpty() || foreground == self
        for (pkg in packages.distinct()) {
            if (pkg.isEmpty()) continue
            val copy = overviewCovers[pkg]
            val stillOpen = pkg == foreground || pkg in visible
            if (dumpOrSelf && foreground != pkg) continue
            if (stillOpen && copy != null && !isHomePackage(pkg)) {
                overviewCovers.remove(pkg)
                relatchFromOverview(pkg, copy)
                continue
            }
            if (stillOpen) continue
            overviewCovers.remove(pkg)
            forgetUntilClosed(pkg)
            if (latchedPackage == pkg) clearLatch()
            if (recentsPreferredPackage == pkg) recentsPreferredPackage = ""
        }
    }

    private fun relatchFromOverview(packageName: String, copy: BlockCopy) {
        val screenCopy = screenCopy(copy)
        latchedPackage = packageName
        latchedCopy = screenCopy
        latchedBounds = null
        latchedHold = shotHolds[packageName]
        show(packageName, null, screenCopy)
        if (!screenCopy.dismiss) return
        dismissTries.remove(packageName)
        armDismissHome(packageName)
    }

    /** True when the launcher Overview / Recents host is currently visible. */
    fun isRecentsOverview(): Boolean =
        recents.current() != null && RecentsCardFinder.snapshot(
            service = service,
            homePackages = homePackages,
            packages = emptySet(),
            preferredPackages = emptySet(),
            previousBounds = emptyMap(),
            verbose = false,
            allowPreferredCenter = false,
        ).inRecents

    /**
     * Drop the fullscreen latch. When Overview/Recents is up, hand the cover onto the
     * matching task card first so the swipe-up gesture never flashes blocked content.
     * The latch stays until that handoff succeeds so mergeScreenCovers cannot drop it.
     */
    fun releaseLatch() {
        val pkg = latchedPackage
        val copy = latchedCopy
        if (pkg.isEmpty() || copy == null) {
            clearLatch()
            return
        }
        if (isHomePackage(pkg)) {
            clearLatch()
            hide(pkg)
            return
        }
        val hold = latchedHold ?: shotHolds[pkg]
        val now = System.currentTimeMillis()
        // Never plant the 20s ghost. Until-closed forgets the block; timed stays in PackageHolds.
        if (!shouldArmPendingAfterLeave(hold, now)) {
            pendingBlocks.remove(pkg)
        }
        val overview = isRecentsOverview()
        if (overview) {
            recentsPreferredPackage = pkg
            recentsScrolledSinceEntry = false
            runCatching { screenClearLastHash(pkg) }
            if (handoffToRecents(pkg, copy)) {
                if (shouldClearBlockedMemory(hold, now)) {
                    lastBlockedByPackage.remove(pkg)
                }
                clearLatch()
                hideScreenOrigin(pkg)
                return
            }
            // Keep latch + fullscreen cover through Overview animation; retry card handoff.
            // Null bounds: showPackage fills the display instead of a stale card rect.
            show(pkg, null, screenCopy(copy))
            main.removeCallbacks(recentsTick)
            main.postDelayed(recentsTick, RECENTS_HANDOFF_RETRY_MS)
            main.removeCallbacks(confirmLatchRelease)
            main.postDelayed(confirmLatchRelease, RECENTS_HANDOFF_RETRY_MS)
            return
        }
        if (shouldClearBlockedMemory(hold, now)) {
            pendingBlocks.remove(pkg)
            lastBlockedByPackage.remove(pkg)
        }
        if (recentsPreferredPackage == pkg) recentsPreferredPackage = ""
        runCatching { screenClearLastHash(pkg) }
        clearLatch()
        hide(pkg)
    }

    /** True when a Recents card cover was placed for the latched block. */
    private fun handoffToRecents(packageName: String, copy: BlockCopy): Boolean {
        val foreground = service.rootInActiveWindow?.packageName?.toString().orEmpty()
        val inHost = foreground in homePackages || foreground == "com.android.systemui"
        if (!inHost) return false
        val card = RecentsCardFinder.find(
            service = service,
            sourcePackage = packageName,
            homePackages = homePackages,
            previousBounds = trackedRecentsBounds(),
            allowPreferredCenter = true,
        ) ?: return false
        showRecentsCard(
            card,
            packageName,
            copy.copy(origin = "RecentsCard", appId = packageName),
        )
        Log.i(
            TAG,
            "LOCKIN_SCREEN_LATCH action=handoff_recents package=$packageName " +
                "bounds=${card.bounds.left},${card.bounds.top},${card.bounds.right},${card.bounds.bottom}",
        )
        return true
    }

    fun sync(bytes: ByteArray) {
        if (!bytes.contentEquals(bundleBytes)) {
            bundleBytes = bytes.copyOf()
            bundle = parse(bytes)
            protection = screenProtection(bundle)
            modelVariant = if (protection) adultScreenVariant(bundle) else null
            stamp = ""
        }
        if (!protection) {
            watchDown = false
            since = 0
            reason = "disabled"
            return
        }
        val fixtureStamp = fixture.lastModified()
        if (fixtureStamp == 0L) modelVariant?.let { models.automatic(it) }
        val next = "${catalog.lastModified()}:$fixtureStamp"
        if (next == stamp) return
        val fixturePath = if (fixture.isFile) fixture.absolutePath else ""
        val status = screenOpen(
            catalog.absolutePath,
            ScreenFiles.weights(service).absolutePath,
            bundleBytes,
            fixturePath,
            0,
        )
        watchDown = status.watchDown
        since = status.sinceUnixMs
        reason = status.reason
        weightFile = status.weightFile
        stamp = next
        logLine(
            "status",
            if (watchDown) "down" else "ready",
            "",
            false,
            false,
            0,
            0,
            0,
            reason = if (watchDown) reason.take(80).replace(Regex("\\s+"), "_") else "",
        )
    }

    fun outages(): List<SensorOutage> {
        if (!protection || !watchDown || reason == "disabled") return emptyList()
        return listOf(
            outage(Sensor.SENSOR_SCREEN_WATCH, since),
            outage(Sensor.SENSOR_DETECTION_MODEL, since),
        )
    }

    /** Arms a capture. False means this window is not being sampled. */
    fun consider(
        packageName: String,
        nodes: List<CapturedNode>,
        scrolled: Boolean,
        bounds: PaneRect? = null,
    ): Boolean {
        val pending = pendingBlocks.remove(packageName)
        if (pending != null && SystemClock.uptimeMillis() - pending.atUptimeMs <= PENDING_BLOCK_MS) {
            val copy = screenCopy(pending.copy)
            latchedPackage = packageName
            latchedCopy = copy
            // Live window only. pending.bounds may still be a Recents card rectangle.
            latchedBounds = bounds
            latchedHold = shotHolds[packageName]
            main.post { show(packageName, bounds, copy) }
            return true
        }
        // A latched screen block stays covered until this package leaves. Re-arming would
        // hide the cover for a clean shot and flash the blocked content. Re-assert the
        // cover in case a place() race dropped it while this package is still active.
        if (isLatched(packageName)) {
            val copy = latchedCopy?.let { screenCopy(it) }
            if (copy != null) {
                if (bounds != null) latchedBounds = bounds
                latchedCopy = copy
                main.post { show(packageName, bounds ?: latchedBounds, copy) }
            }
            return true
        }
        val flow = visionFlow(bundle, packageName)
        val capture = protection &&
            flow != null &&
            watchPriority(packageName) >= 0 &&
            !watchDown &&
            !ScreenPolicy.exempt(bundle, packageName)
        if (!capture || flow == null) {
            if (!shotInFlight.get()) shot.incrementAndGet()
            reshoot.set(false)
            main.post {
                main.removeCallbacks(fire)
                main.removeCallbacks(videoTick)
            }
            return false
        }
        if (shotInFlight.get()) {
            reshoot.set(true)
            return true
        }
        val token = shot.incrementAndGet()
        if (scrolled) droppedStreak = 0
        val delay = schedule.delayMs(
            scrolled,
            SystemClock.uptimeMillis(),
            flow.settleMs,
            flow.scrollSampleMs,
        )
        val metrics = service.resources.displayMetrics
        // Extension viewport captures the tab, not the Android overlay. Hiding would
        // flash blocked content for no gain when that path is live.
        val hideForShot = !BrowserHost.catalogBrowserNeedsExtensionFrame(service, packageName) ||
            !BrowserHost.canCaptureViewport(service, packageName)
        main.post {
            if (hideForShot) hide(packageName)
            main.removeCallbacks(fire)
            main.removeCallbacks(videoTick)
            armedPackage = packageName
            armedToken = token
            armedNodes = nodes
            shotBounds = bounds
            shotScreenW = metrics.widthPixels
            shotScreenH = metrics.heightPixels
            main.postDelayed(fire, delay)
        }
        // An unlatched package returning to foreground must re-score fresh rather than
        // hitting a stale unchanged_frame hash from a prior block.
        if (lastBlockedByPackage.containsKey(packageName)) {
            runCatching { screenClearLastHash(packageName) }
        }
        return true
    }

    private fun launchablePackages(): Set<String> {
        val now = SystemClock.uptimeMillis()
        if (cachedLaunchable.isNotEmpty() && now - cachedLaunchableAtMs < LAUNCHABLE_CACHE_TTL_MS) {
            return cachedLaunchable
        }
        val fresh = runCatching {
            service.packageManager.queryIntentActivities(
                Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER),
                0,
            ).mapNotNull { it.activityInfo?.packageName }.toSet()
        }.getOrDefault(emptySet())
        cachedLaunchable = fresh
        cachedLaunchableAtMs = now
        return fresh
    }

    private fun activeBlockCopyFor(packageName: String, nowMs: Long): BlockCopy? {
        if (packageName.isEmpty()) return null
        if (packageName == latchedPackage && latchedCopy != null) {
            return latchedCopy
        }
        val pending = pendingBlocks[packageName]
        if (pending != null) {
            if (nowMs - pending.atUptimeMs <= PENDING_BLOCK_MS) {
                return pending.copy
            }
            pendingBlocks.remove(packageName)
        }
        return overviewCovers[packageName]
    }

    /** Scores visible Recents task crops under their uniquely resolved owning packages. */
    fun considerRecents(scrolled: Boolean, preferredSourcePackage: String = "") {
        val epoch = recents.current() ?: return
        if (!recentsScrolledSinceEntry && preferredSourcePackage.isNotBlank() && preferredSourcePackage !in homePackages) {
            recentsPreferredPackage = preferredSourcePackage
        }
        val tracked = trackedRecentsBounds()
        val now = SystemClock.uptimeMillis()
        pendingBlocks.entries.removeIf { now - it.value.atUptimeMs > PENDING_BLOCK_MS }
        val pendingPreferred = buildSet {
            pendingBlocks.keys.forEach(::add)
            if (latchedPackage.isNotBlank()) add(latchedPackage)
        }
        // Pending/latched packages must stay preferred even after carousel scroll so a known
        // block can rebind to the center card when Pixel omits a matching title.
        val preferred = buildSet {
            if (!recentsScrolledSinceEntry) {
                recentsPreferredPackage.takeIf { it.isNotBlank() }?.let(::add)
            }
            addAll(pendingPreferred)
        }
        val allowPreferred = preferred.isNotEmpty() && (tracked.isEmpty() || pendingPreferred.isNotEmpty())
        // Keep package queries, the launcher tree walk and policy evaluations on the
        // enforcer worker. The maps above and overlay operations belong to main.
        val known = pendingPreferred + overviewCovers.keys + tracked.keys
        recentsReads.offer({
            if (!recents.valid(epoch)) return@offer
            val foreground = service.rootInActiveWindow?.packageName?.toString().orEmpty()
            if (foreground !in homePackages && foreground != "com.android.systemui") {
                main.post { if (recents.valid(epoch)) stopRecents() }
                return@offer
            }
            val policyPackages = bundle.flowsList.asSequence()
                .filter { it.enabled }
                .flatMap { it.selectsList.asSequence() }
                .filter { it.kind == "app" }
                .map { it.key }
                .toSet()
            val candidates = (launchablePackages() + policyPackages) - service.packageName
            val snapshot = RecentsCardFinder.snapshot(
                service, homePackages, candidates, preferred, tracked,
                verbose = scrolled, allowPreferredCenter = allowPreferred,
            )
            if (!snapshot.inRecents) {
                main.post { if (recents.valid(epoch)) stopRecents() }
                return@offer
            }
            val blocks = snapshot.cards.map { it.sourcePackage }.distinct()
                .filter { it !in known && recents.valid(epoch) }.associateWith(evaluatePackageBlock)
            main.post {
                if (!recents.valid(epoch)) return@post
                applyRecentsCards(snapshot.cards, tracked, preferred, candidates, blocks, scrolled)
            }
        })
    }

    private fun applyRecentsCards(
        allCards: List<RecentsCard>,
        tracked: Map<String, PaneRect>,
        preferred: Set<String>,
        candidates: Set<String>,
        blocks: Map<String, BlockCopy?>,
        scrolled: Boolean,
    ) {
        val now = SystemClock.uptimeMillis()
        // Entry zoom fires TYPE_VIEW_SCROLLED; only real carousel motion clears preferred.
        if (scrolled && recentsCarouselMoved(tracked, allCards)) {
            recentsScrolledSinceEntry = true
            recentsPreferredPackage = ""
        }
        // Immediately cover any card whose package is already known to be blocked (latched,
        // pending screen block, or blocked by a package/schedule/quota rule).
        for (card in allCards) {
            if (hasRecentsBlock(card.sourcePackage)) {
                if (latchedPackage == card.sourcePackage) {
                    clearLatch()
                    hideScreenOrigin(card.sourcePackage)
                }
                continue
            }
            val knownCopy = activeBlockCopyFor(card.sourcePackage, now) ?: blocks[card.sourcePackage] ?: continue
            showRecentsCard(
                card,
                card.sourcePackage,
                knownCopy.copy(origin = "RecentsCard", appId = card.sourcePackage),
            )
            if (knownCopy.dismiss) {
                RecentsCardFinder.tryDismissCard(service, card)
            }
            if (latchedPackage == card.sourcePackage) {
                clearLatch()
                hideScreenOrigin(card.sourcePackage)
            }
        }
        if (!protection || watchDown) return
        val eligibleCards = allCards
            .filter { card ->
                !hasRecentsBlock(card.sourcePackage) &&
                    visionFlow(bundle, card.sourcePackage) != null &&
                    !ScreenPolicy.exempt(bundle, card.sourcePackage)
            }
        eligibleCards.forEach { card ->
            Log.i(
                TAG,
                "LOCKIN_RECENTS_CARD action=candidate source=${card.sourcePackage} " +
                    "window=${card.windowId} bounds=${card.bounds.left},${card.bounds.top}," +
                    "${card.bounds.right},${card.bounds.bottom}",
            )
        }
        // Keep polling while Overview is up. Entry animations often yield zero cards on the
        // first pass; canceling the tick left Recents uncovered until another a11y event.
        val tickMs = eligibleCards.minOfOrNull {
            captureFloorMs(bundle, it.sourcePackage).coerceAtLeast(RECENTS_CAPTURE_FLOOR_MS)
        } ?: RECENTS_CAPTURE_FLOOR_MS
        main.removeCallbacks(recentsTick)
        main.postDelayed(recentsTick, tickMs)
        if (eligibleCards.isEmpty()) {
            Log.i(
                TAG,
                "LOCKIN_RECENTS_CARD action=waiting cards=${allCards.size} " +
                    "preferred=$recentsPreferredPackage pending=${pendingBlocks.keys.joinToString(",")}",
            )
            return
        }
        val realCarousel = scrolled && recentsScrolledSinceEntry
        val cards = eligibleCards
            .filter { card ->
                val lastAt = recentsLastSample[card.sourcePackage] ?: 0L
                val floorMs = captureFloorMs(bundle, card.sourcePackage).coerceAtLeast(RECENTS_CAPTURE_FLOOR_MS)
                realCarousel || lastAt == 0L || now - lastAt >= floorMs
            }
        if (cards.isEmpty()) return
        val token = recents.begin(realCarousel) ?: return
        val metrics = service.resources.displayMetrics
        try {
            service.takeScreenshot(
                Display.DEFAULT_DISPLAY,
                // A callback delivered after unbind must still close its HardwareBuffer.
                Executor { callback ->
                    try {
                        shots.execute(callback)
                    } catch (_: RejectedExecutionException) {
                        callback.run()
                    }
                },
                object : AccessibilityService.TakeScreenshotCallback {
                    override fun onSuccess(result: AccessibilityService.ScreenshotResult) {
                        try {
                            if (!recents.valid(token)) return
                            val frame = copyFrame(result) ?: return
                            for (card in cards) {
                                if (!recents.valid(token)) return
                                val crop = FrameCrop.crop(
                                    frame.bytes,
                                    frame.width,
                                    frame.height,
                                    card.bounds,
                                    metrics.widthPixels,
                                    metrics.heightPixels,
                                ) ?: continue
                                val captured = System.currentTimeMillis()
                                screenSetContext(liveContext())
                                // A Recents card is a cropped thumbnail, not the full screen, so it
                                // has no status or navigation bar to mask.
                                applyChromeMask(0, 0)
                                applySkipFloor()
                                val verdict = screenObserve(
                                    card.sourcePackage,
                                    crop.bytes,
                                    crop.width.toUInt(),
                                    crop.height.toUInt(),
                                    captured,
                                )
                                // Stamp only after a scored crop so a dropped callback cannot
                                // starve the next Recents sample for this package.
                                if (!recents.valid(token)) return
                                main.post {
                                    if (recents.valid(token)) recentsLastSample[card.sourcePackage] = SystemClock.uptimeMillis()
                                }
                                val perceptualHash = runCatching {
                                    FrameObservation.parseFrom(verdict.observation).phash
                                }.getOrNull()
                                val phashHex = perceptualHash?.let {
                                    java.lang.Long.toUnsignedString(it, 16).padStart(16, '0')
                                }
                                Log.i(
                                    TAG,
                                    "LOCKIN_RECENTS_SCORE app=${card.sourcePackage} " +
                                        "decision=${verdict.decision} size=${crop.width}x${crop.height} " +
                                        "window=${card.windowId} dropped=${verdict.dropped}",
                                )
                                if (verdict.dropped) {
                                    val prior = if (phashHex != null) {
                                        lastBlockedByPackage[card.sourcePackage]
                                    } else {
                                        null
                                    }
                                    if (prior != null && prior.first == phashHex) {
                                        applyRecentsBlock(
                                            token = token,
                                            card = card,
                                            copy = prior.second.copy(
                                                origin = "RecentsCard",
                                                appId = card.sourcePackage,
                                            ),
                                            candidates = candidates,
                                            preferred = preferred,
                                            hold = null,
                                            captured = captured,
                                        )
                                    }
                                    continue
                                }
                                if (verdict.decision != "block") {
                                    if (phashHex != null) {
                                        lastBlockedByPackage.remove(card.sourcePackage)
                                    }
                                    continue
                                }
                                if (verdict.watchDown) continue
                                val base = BlockCopy.fromVerdict(verdict.verdict) ?: continue
                                val moment = runCatching {
                                    uniffi.lockin_ffi.blockMoment(
                                        bundleBytes,
                                        verdict.verdict,
                                        captured,
                                        card.sourcePackage,
                                    )
                                }.getOrDefault(ByteArray(0))
                                val copy = BlockCopy.withMoment(base, moment).copy(
                                    origin = "RecentsCard",
                                    appId = card.sourcePackage,
                                )
                                val hold = ScreenFollow.holdOf(verdict.verdict, verdict.flowId)
                                if (!recents.valid(token)) return
                                if (phashHex != null) {
                                    lastBlockedByPackage[card.sourcePackage] = phashHex to copy.copy(origin = "Screen")
                                }
                                applyRecentsBlock(
                                    token = token,
                                    card = card,
                                    copy = copy,
                                    candidates = candidates,
                                    preferred = preferred,
                                    hold = hold,
                                    captured = captured,
                                )
                            }
                        } catch (error: Exception) {
                            Log.w(TAG, "LOCKIN_RECENTS_CAPTURE outcome=failure reason=${error.javaClass.simpleName}")
                        } finally {
                            runCatching { result.hardwareBuffer.close() }
                            finishRecentsScan(token)
                        }
                    }

                    override fun onFailure(errorCode: Int) {
                        Log.w(TAG, "LOCKIN_RECENTS_CAPTURE outcome=failure code=$errorCode token=$token")
                        finishRecentsScan(token, retry = errorCode == AccessibilityService.ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT)
                    }
                },
            )
        } catch (error: Exception) {
            finishRecentsScan(token)
            Log.w(TAG, "LOCKIN_RECENTS_CAPTURE outcome=failure reason=${error.javaClass.simpleName}")
        }
    }

    private fun applyRecentsBlock(
        token: Long,
        card: RecentsCard,
        copy: BlockCopy,
        candidates: Set<String>,
        preferred: Set<String>,
        hold: ShotHold?,
        captured: Long,
    ) {
        if (!recents.valid(token)) return
        val until = hold?.lockoutUntilUnixMs ?: 0L
        if (copy.suspendPackage || (copy.dismiss && until > captured)) {
            StrikeRuntimeBridge.suspendPackage(card.sourcePackage, until)
        } else {
            StrikeRuntimeBridge.reconcileNowAsync(captured)
        }
        hold?.let { onHold(card.sourcePackage, it) }
        main.post {
            if (!recents.valid(token)) return@post
            if (hold != null && isTimedLockout(hold, captured)) shotHolds[card.sourcePackage] = hold
            val now = System.currentTimeMillis()
            if (shouldArmPendingAfterLeave(hold, now)) {
                pendingBlocks[card.sourcePackage] = PendingScreenBlock(
                    copy = copy.copy(origin = "Screen"),
                    bounds = null,
                    atUptimeMs = SystemClock.uptimeMillis(),
                )
            } else if (shouldClearBlockedMemory(hold, now)) {
                pendingBlocks.remove(card.sourcePackage)
            }
            val current = service.rootInActiveWindow?.packageName?.toString().orEmpty()
            val stillInRecents = current in homePackages || current == "com.android.systemui"
            if (!stillInRecents && shouldClearBlockedMemory(hold, now)) {
                lastBlockedByPackage.remove(card.sourcePackage)
            }
            if (stillInRecents) {
                val latestCard = RecentsCardFinder.findAll(
                    service = service,
                    homePackages = homePackages,
                    packages = candidates,
                    preferredPackages = preferred,
                    previousBounds = trackedRecentsBounds() + (card.sourcePackage to card.bounds),
                    verbose = false,
                ).firstOrNull { it.sourcePackage == card.sourcePackage } ?: return@post
                overviewCovers[card.sourcePackage] = copy.copy(origin = "Screen")
                showRecentsCard(latestCard, card.sourcePackage, copy)
                if (copy.dismiss) {
                    RecentsCardFinder.tryDismissCard(service, latestCard)
                }
                if (copy.stopMedia) {
                    MediaController.pausePackage(
                        service,
                        card.sourcePackage,
                        copy.abandonAudioFocus,
                    )
                }
            }
        }
    }

    /** True when tracked Recents cards shifted horizontally enough to count as carousel motion. */
    private fun recentsCarouselMoved(
        previous: Map<String, PaneRect>,
        cards: List<RecentsCard>,
    ): Boolean {
        if (previous.isEmpty() || cards.isEmpty()) return false
        val displayWidth = service.resources.displayMetrics.widthPixels
        if (displayWidth <= 0) return false
        val threshold = (displayWidth * RECENTS_CAROUSEL_MOVE_PERCENT) / 100
        for (card in cards) {
            val prior = previous[card.sourcePackage] ?: continue
            if (RecentsCardFinder.horizontalCardShift(prior, card.bounds, displayWidth) > threshold) {
                return true
            }
        }
        return false
    }

    private fun finishRecentsScan(token: Long, retry: Boolean = false) {
        main.post {
            if (!recents.valid(token)) return@post
            val rescan = recents.finish(token)
            if (retry) {
                main.removeCallbacks(recentsTick)
                main.postDelayed(recentsTick, RECENTS_SCREENSHOT_RETRY_MS)
            } else if (rescan) {
                considerRecents(scrolled = true, preferredSourcePackage = recentsPreferredPackage)
            }
        }
    }

    fun cancel() {
        shot.incrementAndGet()
        reshoot.set(false)
        confirm.reset()
        browserBackupRetry.reset()
        main.post {
            main.removeCallbacks(fire)
            main.removeCallbacks(videoTick)
            main.removeCallbacks(dismissRetry)
            main.removeCallbacks(confirmShot)
        }
    }

    fun close() {
        cancel()
        recentsReads.close()
        recents.close()
        main.removeCallbacks(recentsTick)
        main.removeCallbacks(confirmLatchRelease)
        // Drain already-delivered screenshots so their finally blocks release buffers.
        shots.shutdown()
    }

    private val fire = Runnable {
        val token = armedToken
        val packageName = armedPackage
        if (token != shot.get()) return@Runnable
        if (!shotInFlight.compareAndSet(false, true)) {
            reshoot.set(true)
            return@Runnable
        }
        val bounds = shotBounds
        val screenW = shotScreenW
        val screenH = shotScreenH
        val nodes = armedNodes
        val preferViewport = BrowserHost.catalogBrowserNeedsExtensionFrame(service, packageName) &&
            BrowserHost.canCaptureViewport(service, packageName)
        // Native shots include the overlay; extension viewport does not.
        // A latched cover stays up. Hiding it for the shot lets a concurrent place() leave the app naked.
        if (!preferViewport && !isLatched(packageName)) hide(packageName)
        val pool = worker() ?: run {
            releaseShot(token)
            return@Runnable
        }
        try {
            pool.execute {
                if (token != shot.get()) {
                    releaseShot(token)
                    return@execute
                }
                schedule.markCaptured(SystemClock.uptimeMillis())
                shoot(packageName, token, bounds, screenW, screenH, nodes)
            }
        } catch (_: RejectedExecutionException) {
            releaseShot(token)
        }
    }

    /** Clears the in-flight shot. One follow-up runs when a sample arrived during it. */
    private fun releaseShot(token: Long) {
        shotInFlight.set(false)
        if (token != shot.get()) reshoot.set(false)
        if (!reshoot.compareAndSet(true, false)) return
        val packageName = armedPackage
        val bounds = shotBounds
        val nodes = armedNodes
        main.post {
            if (shotInFlight.get()) return@post
            consider(packageName, nodes, false, bounds)
        }
    }

    private fun shoot(
        packageName: String,
        token: Long,
        bounds: PaneRect?,
        screenW: Int,
        screenH: Int,
        nodes: List<CapturedNode>,
    ) {
        val started = SystemClock.elapsedRealtime()
        if (BrowserHost.catalogBrowserNeedsExtensionFrame(service, packageName)) {
            if (BrowserHost.canCaptureViewport(service, packageName)) {
                when (val capture = BrowserHost.requestViewport(packageName)) {
                    is BrowserHost.ViewportCaptureOutcome.Frame -> {
                        val frame = capture.value
                        val rgba = FrameBuffer.fromJpeg(frame.jpeg)
                        if (rgba != null) {
                            browserBackupRetry.reset()
                            deliver(
                                packageName,
                                token,
                                rgba.bytes,
                                rgba.width,
                                rgba.height,
                                started,
                                bounds,
                                frame.requestId,
                            )
                            return
                        }
                        Log.w(TAG, "LOCKIN_SCREEN_CAPTURE trace_id=$token outcome=fallback reason=viewport_decode_failed")
                    }
                    is BrowserHost.ViewportCaptureOutcome.BrowserUi -> {
                        browserBackupRetry.reset()
                        clearBrowserUi(packageName, token, capture.reason)
                        return
                    }
                    is BrowserHost.ViewportCaptureOutcome.Unavailable -> {
                        Log.w(
                            TAG,
                            "LOCKIN_SCREEN_CAPTURE trace_id=$token outcome=fallback reason=viewport_${capture.reason}",
                        )
                    }
                }
            } else if (skipNativeBrowserBackup(canCaptureViewport = false, nodes)) {
                clearBrowserUi(packageName, token, "no_web_host")
                return
            }
            // Extension could not send a frame: native backup. Mostly-black → fail closed.
            hideForNativeBackup(packageName)
            shootNative(
                packageName,
                token,
                bounds,
                screenW,
                screenH,
                started,
                browserBackup = true,
            )
            return
        }
        shootNative(packageName, token, bounds, screenW, screenH, started, browserBackup = false)
    }

    /** A connected extension positively identified Firefox chrome with no web page to check. */
    private fun clearBrowserUi(packageName: String, token: Long, reason: String) {
        main.post {
            val foreground = service.rootInActiveWindow?.packageName?.toString().orEmpty()
            val windowVisible = VisiblePanes.capture(service, service.packageName)
                .any { it.packageName == packageName }
            val targetVisible = foreground == packageName ||
                windowVisible ||
                observedForeground == packageName ||
                packageName in observedVisiblePackages
            if (token != shot.get() || !targetVisible) {
                Log.i(
                    TAG,
                    "LOCKIN_SCREEN_ACTION trace_id=$token action=browser_ui_stale app=$packageName " +
                        "foreground=$foreground captured_visible=$targetVisible reason=$reason",
                )
                return@post
            }
            if (latchedPackage == packageName) clearLatch()
            hide(packageName)
            logAction(token, "browser_ui", packageName, foreground, targetVisible)
        }
        releaseShot(token)
    }

    private fun hideForNativeBackup(packageName: String) {
        if (isLatched(packageName)) return
        val done = CountDownLatch(1)
        main.post {
            if (!isLatched(packageName)) hide(packageName)
            done.countDown()
        }
        runCatching { done.await(200, TimeUnit.MILLISECONDS) }
    }

    private fun shootNative(
        packageName: String,
        token: Long,
        bounds: PaneRect?,
        screenW: Int,
        screenH: Int,
        started: Long,
        browserBackup: Boolean,
    ) {
        try {
            service.takeScreenshot(
                Display.DEFAULT_DISPLAY,
                shots,
                object : AccessibilityService.TakeScreenshotCallback {
                    override fun onSuccess(result: AccessibilityService.ScreenshotResult) {
                        var rgba = ByteArray(0)
                        var width = 0
                        var height = 0
                        try {
                            val frame = copyFrame(result)
                            if (frame != null) {
                                val cropped = FrameCrop.crop(
                                    frame.bytes,
                                    frame.width,
                                    frame.height,
                                    bounds,
                                    screenW,
                                    screenH,
                                )
                                val used = cropped ?: frame
                                rgba = used.bytes
                                width = used.width
                                height = used.height
                            }
                        } catch (_: Exception) {
                            rgba = ByteArray(0)
                            width = 0
                            height = 0
                        } finally {
                            runCatching { result.hardwareBuffer.close() }
                        }
                        if (browserBackup && BlankFrame.mostlyBlack(rgba, width, height)) {
                            if (browserBackupRetry.consumeBlackFrame(packageName)) {
                                Log.i(
                                    TAG,
                                    "LOCKIN_SCREEN_CAPTURE trace_id=$token outcome=retry reason=browser_black_frame",
                                )
                                reshoot(BROWSER_BACKUP_RETRY_MS)
                                releaseShot(token)
                                return
                            }
                            failClosedBrowser(
                                packageName,
                                token,
                                bounds,
                                started,
                                reason = "browser_black_frame",
                            )
                            return
                        }
                        if (browserBackup) browserBackupRetry.reset()
                        deliver(packageName, token, rgba, width, height, started, bounds)
                    }

                    override fun onFailure(errorCode: Int) {
                        if (browserBackup) {
                            val intervalShort =
                                errorCode == AccessibilityService.ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT
                            if (browserBackupRetry.consumeFailure(packageName, intervalShort)) {
                                Log.i(
                                    TAG,
                                    "LOCKIN_SCREEN_CAPTURE trace_id=$token outcome=retry " +
                                        "reason=browser_native_interval code=$errorCode",
                                )
                                reshoot(BROWSER_INTERVAL_RETRY_MS)
                                releaseShot(token)
                                return
                            }
                            failClosedBrowser(
                                packageName,
                                token,
                                bounds,
                                started,
                                reason = "browser_native_shot_failed",
                            )
                            return
                        }
                        Log.w(
                            TAG,
                            "LOCKIN_SCREEN_CAPTURE trace_id=$token outcome=failure reason=screenshot_failed code=$errorCode",
                        )
                        deliver(packageName, token, ByteArray(0), 0, 0, started, bounds)
                    }
                },
            )
        } catch (_: Exception) {
            if (browserBackup) {
                failClosedBrowser(
                    packageName,
                    token,
                    bounds,
                    started,
                    reason = "browser_native_shot_failed",
                )
                return
            }
            Log.w(TAG, "LOCKIN_SCREEN_CAPTURE trace_id=$token outcome=failure reason=screenshot_request_failed")
            deliver(packageName, token, ByteArray(0), 0, 0, started, bounds)
        }
    }

    private fun failClosedBrowser(
        packageName: String,
        token: Long,
        bounds: PaneRect?,
        started: Long,
        reason: String,
    ) {
        browserBackupRetry.reset()
        val copy = BlockCopy(
            flowId = BROWSER_NO_FRAME_FLOW_ID,
            explanation = "Browser screen check failed.\nThis page stays covered until you leave.",
            appId = packageName,
            origin = "Screen",
        )
        logLine(
            "decided",
            "block",
            packageName,
            true,
            false,
            0,
            0,
            SystemClock.elapsedRealtime() - started,
            flow = copy.flowId,
            traceId = token,
            reason = reason,
        )
        main.post {
            val foreground = service.rootInActiveWindow?.packageName?.toString().orEmpty()
            if (token != shot.get() || foreground != packageName) {
                continueVideo()
                return@post
            }
            if (token > blockToken) blockToken = token
            shot.incrementAndGet()
            main.removeCallbacks(videoTick)
            main.removeCallbacks(fire)
            latchedPackage = packageName
            latchedCopy = copy
            latchedBounds = bounds
            logAction(token, "show_fail_closed", packageName)
            show(packageName, bounds, copy)
        }
        releaseShot(token)
    }

    private fun copyFrame(result: AccessibilityService.ScreenshotResult): FrameBuffer.Rgba? {
        return FrameBuffer.copy(result.hardwareBuffer, result.colorSpace)
    }

    private fun deliver(
        packageName: String,
        token: Long,
        rgba: ByteArray,
        width: Int,
        height: Int,
        started: Long,
        bounds: PaneRect?,
        viewportRequestId: String? = null,
    ) {
        try {
        if (token != shot.get()) return
        if (BlankFrame.isBlank(rgba, width, height)) {
            // A newer shot already owns the screen. This splash is not its picture.
            if (token != shot.get()) return
            // Bound splash/blank retries to avoid endless 400ms polling loops.
            if (blackFrames < MAX_BLANK_RETRIES) {
                blackFrames += 1
                logLine(
                    "retry",
                    "reshoot",
                    packageName,
                    false,
                    false,
                    0,
                    0,
                    SystemClock.elapsedRealtime() - started,
                )
                reshoot()
                return
            }
            // Retries exhausted for this splash: proceed to normal Rust scoring and reset.
            blackFrames = 0
        } else {
            blackFrames = 0
        }
        val captured = System.currentTimeMillis()
        val preview = if (diagnosticRetentionEnabled()) FrameBuffer.preview(rgba, width, height) else null
        val idx = preview?.let { keepShot(it.bytes, it.width, it.height) }
        screenSetContext(liveContext())
        applyChromeMask(
            frameBarPx(systemBarPx("status_bar_height"), height),
            frameBarPx(systemBarPx("navigation_bar_height"), height),
        )
        applySkipFloor()
        val cpuBefore = PowerLedger.safeThreadCpuNanos()
        val result = screenObserve(packageName, rgba, width.toUInt(), height.toUInt(), captured)
        val cpuDelta = (PowerLedger.safeThreadCpuNanos() - cpuBefore).coerceAtLeast(0L)
        val shotWallMs = (SystemClock.elapsedRealtime() - started).coerceAtLeast(0L)
        PowerLedger.record(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            PowerIds.FEATURE_SCREEN_WATCH,
            cpuDelta,
            shotWallMs,
            1L,
        )
        if (bundle.extensionsList.any { it.manifest.id == PowerIds.EXT_VISION_ADULT }) {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                PowerIds.EXT_VISION_ADULT,
                cpuDelta,
                shotWallMs,
                1L,
            )
        }
        val attributedFlowId = result.flowId.ifBlank { visionFlow(bundle, packageName)?.id.orEmpty() }
        if (attributedFlowId.isNotBlank()) {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_RULE,
                attributedFlowId,
                cpuDelta,
                shotWallMs,
                1L,
            )
        }
        if (!LocalPowerPrefsStore.skipUnchangedFrames()) {
            runCatching { screenClearLastHash(packageName) }
        }
        noteShot(packageName, result.dropped)
        val perceptualHash = runCatching {
            FrameObservation.parseFrom(result.observation).phash
        }.getOrNull()
        val previousPerceptualHash = perceptualHash?.let { lastPerceptualHash.put(packageName, it) }
        val perceptualDistance = if (perceptualHash != null && previousPerceptualHash != null) {
            java.lang.Long.bitCount(perceptualHash xor previousPerceptualHash)
        } else {
            null
        }
        val phashHex = perceptualHash?.let { java.lang.Long.toUnsignedString(it, 16).padStart(16, '0') }
        val falcons = pictureScore(result.observation, "adult")
        val five = pictureScore(result.observation, "five")
        val clip = otherPictureScore(result.observation)
        val crop = cropLabel(result.observation)
        logLine(
            result.fate,
            result.decision,
            packageName,
            result.secureWindow,
            result.ocrRan,
            result.elapsedMs,
            result.observation.size,
            SystemClock.elapsedRealtime() - started,
            flow = result.flowId,
            falcons = falcons,
            five = five,
            other = clip,
            width = width,
            height = height,
            frameFingerprint = if (fingerprintEnabled()) frameFingerprint(rgba, width, height) else "",
            perceptualHash = phashHex,
            perceptualDistance = perceptualDistance,
            traceId = token,
            dropped = result.dropped,
            reason = if (result.dropped) "unchanged_frame" else "",
            idx = idx,
            crop = crop,
        )
        if (result.dropped) {
            if (confirm.pending && confirm.packageName == packageName) {
                scheduleConfirmShot(packageName)
                return
            }
            // If this unchanged frame matches our last blocked frame for this package and
            // the cover is not currently up, re-apply the block instead of leaving it open.
            val priorBlock = if (phashHex != null) lastBlockedByPackage[packageName] else null
            if (priorBlock != null && priorBlock.first == phashHex && !isLatched(packageName)) {
                val reCopy = priorBlock.second
                main.post {
                    val fg = service.rootInActiveWindow?.packageName?.toString().orEmpty()
                    if (fg == packageName && !isLatched(packageName)) {
                        latchedPackage = packageName
                        latchedCopy = reCopy
                        latchedBounds = bounds
                        show(packageName, bounds, reCopy)
                    }
                }
                return
            }
            // An unchanged frame is not a safe verdict. The next shot still happens.
            continueVideo()
            return
        }
        if (result.watchDown) {
            watchDown = true
            since = 0
            reason = result.explanation.ifBlank { "down" }
            main.post { main.removeCallbacks(videoTick) }
            return
        }
        val base = BlockCopy.fromVerdict(result.verdict)
        val copy = if (base == null) {
            null
        } else {
            val moment = try {
                uniffi.lockin_ffi.blockMoment(bundleBytes, result.verdict, captured, packageName)
            } catch (_: Exception) {
                ByteArray(0)
            }
            BlockCopy.withMoment(base, moment).copy(
                origin = "Screen",
                appId = packageName,
            )
        }
        // The policy core owns category IDs and response severity. Any block verdict stops the
        // captured package; the overlay still waits until we know that package is in front.
        var block = result.decision == "block" && copy != null
        if (block) {
            val instant = ScreenConfirm.instant(
                falcons?.toFloatOrNull(),
                ScreenConfirm.freepikHigh(fiveParts(result.observation).orEmpty()),
            )
            if (!confirm.onBlock(packageName, instant)) {
                Log.i(TAG, "LOCKIN_SCREEN_CONFIRM action=candidate app=$packageName")
                scheduleConfirmShot(packageName)
                return
            }
            AdultFlags.saveBlock(
                service,
                rgba,
                width,
                height,
                token,
                packageName,
                result.flowId,
                falcons,
                five,
                clip,
                crop,
                result.secureWindow,
                result.ocrRan,
                phashHex,
                captured,
            )
        } else if (confirm.pending && confirm.packageName == packageName) {
            if (confirm.onMiss(packageName)) {
                Log.i(TAG, "LOCKIN_SCREEN_CONFIRM action=recheck app=$packageName")
                scheduleConfirmShot(packageName)
                return
            }
            Log.i(TAG, "LOCKIN_SCREEN_CONFIRM action=cleared app=$packageName")
        }
        val hold = ScreenFollow.holdOf(result.verdict, result.flowId)
        if (block && copy != null) {
            if (phashHex != null) {
                lastBlockedByPackage[packageName] = phashHex to copy
            }
            val until = hold?.lockoutUntilUnixMs ?: 0L
            if (copy.suspendPackage || (copy.dismiss && until > captured)) {
                StrikeRuntimeBridge.suspendPackage(packageName, until)
            } else {
                StrikeRuntimeBridge.reconcileNowAsync(captured)
            }
        } else if (!result.dropped && phashHex != null && result.decision == "allow") {
            lastBlockedByPackage.remove(packageName)
        }
        main.post {
            val foreground = service.rootInActiveWindow?.packageName?.toString().orEmpty()
            val visiblePackages = VisiblePanes.capture(service, service.packageName)
                .map { it.packageName }
                .toSet()
            val capturedVisible = packageName in visiblePackages
            if (isHomePackage(packageName) || packageName == "com.android.systemui") {
                logAction(token, "ignore_host_ui", packageName, foreground, capturedVisible)
                return@post
            }
            when (
                val effect = ScreenFollow.apply(
                    token,
                    shot.get(),
                    packageName,
                    foreground,
                    block,
                    hold,
                    blockToken,
                    visiblePackages,
                )
            ) {
                is ShotApply.Show -> {
                    if (viewportRequestId != null && copy != null) {
                        if (token > blockToken) blockToken = token
                        shot.incrementAndGet()
                        main.removeCallbacks(videoTick)
                        main.removeCallbacks(fire)
                        noteHold(packageName, token, hold)
                        val pool = worker()
                        if (pool == null) {
                            logAction(token, "redirect_unavailable", packageName, foreground, capturedVisible)
                            latchedPackage = packageName
                            latchedCopy = copy
                            latchedBounds = bounds
                            show(packageName, bounds, copy)
                            enforceScreenBlockActions(packageName, copy)
                        } else {
                            pool.execute {
                                val redirected = BrowserHost.redirectScreenBlock(
                                    packageName,
                                    viewportRequestId,
                                    copy.flowId,
                                    "Lock-In blocked this page.",
                                    copy.explanation,
                                )
                                main.post {
                                    val stillVisible =
                                        service.rootInActiveWindow?.packageName?.toString() == packageName ||
                                            VisiblePanes.capture(service, service.packageName)
                                                .any { it.packageName == packageName }
                                    if (token < blockToken || !stillVisible) return@post
                                    if (redirected) {
                                        logAction(token, "extension_redirect", packageName, foreground, capturedVisible)
                                    } else {
                                        logAction(token, "native_fallback", packageName, foreground, capturedVisible)
                                        latchedPackage = packageName
                                        latchedCopy = copy
                                        latchedBounds = bounds
                                        show(packageName, bounds, copy)
                                        enforceScreenBlockActions(packageName, copy)
                                    }
                                }
                            }
                        }
                        return@post
                    }
                    logAction(token, "show", packageName, foreground, capturedVisible)
                    if (token > blockToken) blockToken = token
                    if (token == shot.get()) {
                        shot.incrementAndGet()
                        main.removeCallbacks(videoTick)
                        main.removeCallbacks(fire)
                    }
                    latchedPackage = packageName
                    latchedCopy = copy
                    latchedBounds = bounds
                    noteHold(packageName, token, hold)
                    if (copy != null) {
                        show(packageName, bounds, copy)
                        enforceScreenBlockActions(packageName, copy)
                    }
                }
                is ShotApply.Away -> {
                    val homeOrRecents = foreground in homePackages || foreground == "com.android.systemui"
                    val defer = block && homeOrRecents && !isHomePackage(effect.packageName)
                    val shotFreshForCenter = !recentsScrolledSinceEntry &&
                        (System.currentTimeMillis() - captured) <= RECENTS_CENTER_MAX_AGE_MS
                    val recentsCard = if (defer && copy != null) {
                        RecentsCardFinder.find(
                            service = service,
                            sourcePackage = effect.packageName,
                            homePackages = homePackages,
                            previousBounds = trackedRecentsBounds(),
                            allowPreferredCenter = shotFreshForCenter,
                        )
                    } else {
                        null
                    }
                    logAction(
                        token,
                        when {
                            recentsCard != null -> "recents_card"
                            defer && copy != null -> "pending_recents_card_not_found"
                            defer -> "pending"
                            else -> "away"
                        },
                        effect.packageName,
                        foreground,
                        capturedVisible,
                    )
                    if (token > blockToken) blockToken = token
                    if (latchedPackage == effect.packageName) clearLatch()
                    val nowLeave = System.currentTimeMillis()
                    if (defer && copy != null && shouldArmPendingAfterLeave(hold, nowLeave)) {
                        pendingBlocks[effect.packageName] =
                            PendingScreenBlock(screenCopy(copy), null, SystemClock.uptimeMillis())
                    } else if (shouldClearBlockedMemory(hold, nowLeave)) {
                        pendingBlocks.remove(effect.packageName)
                        lastBlockedByPackage.remove(effect.packageName)
                    }
                    if (defer && copy != null) {
                        overviewCovers[effect.packageName] = screenCopy(copy)
                    }
                    if (recentsCard != null && copy != null) {
                        showRecentsCard(recentsCard, effect.packageName, copy)
                        if (copy.dismiss) RecentsCardFinder.tryDismissCard(service, recentsCard)
                    }
                    val away = effect.hold
                    val prior = holdToken[effect.packageName] ?: 0L
                    if (away != null && token >= prior) {
                        holdToken[effect.packageName] = token
                        if (isTimedLockout(away, nowLeave)) shotHolds[effect.packageName] = away
                        onHold(effect.packageName, away)
                    }
                }
                ShotApply.Keep -> {
                    logAction(token, "keep", packageName, foreground, capturedVisible)
                    continueSampling()
                }
                ShotApply.Clear -> {
                    logAction(token, "clear", packageName, foreground, capturedVisible)
                    if (latchedPackage == packageName) clearLatch()
                    hide(packageName)
                    continueSampling()
                }
            }
        }
        } finally {
            releaseShot(token)
        }
    }

    private val videoTick = Runnable {
        val root = service.rootInActiveWindow
        val packageName = root?.packageName?.toString().orEmpty()
        val nodes = WindowNodes.capture(root)
        val playing = VideoSample.playing(packageName, nodes, sessions())
        val blocked = isLatched(packageName)
        // Screen-watch interval sampling continues while idle; playing is informational.
        if (!VideoSample.keepGoing(packageName, armedPackage, playing, blocked)) return@Runnable
        if (watchPriority(packageName) < 0) return@Runnable
        if (watchDown || !ScreenPolicy.shouldCapture(bundle, packageName, nodes)) return@Runnable
        if (shotInFlight.get()) {
            reshoot.set(true)
            return@Runnable
        }
        if (packageName != streakPackage) {
            streakPackage = packageName
            droppedStreak = 0
        }
        val base = VideoSample.intervalMs(bundle, packageName)
        // Playback keeps the base cadence. An idle run of unchanged frames backs off.
        val interval = if (playing) {
            base
        } else {
            CaptureBackoff.intervalMs(base, CaptureBackoff.tierFor(appCategory(packageName)), droppedStreak)
        }
        val delay = schedule.videoDelayMs(SystemClock.uptimeMillis(), interval)
        val token = shot.incrementAndGet()
        armedToken = token
        main.postDelayed(fire, delay)
    }

    /** Schedule the next screen-watch sample at the flow interval while this app stays front. */
    private fun continueSampling() {
        main.post {
            main.removeCallbacks(videoTick)
            main.post(videoTick)
        }
    }

    private fun continueVideo() = continueSampling()

    private var droppedStreak = 0
    private var streakPackage = ""
    private val appCategories = HashMap<String, String?>()

    private fun noteShot(packageName: String, dropped: Boolean) {
        if (packageName != streakPackage) {
            streakPackage = packageName
            droppedStreak = 0
        }
        droppedStreak = if (dropped) droppedStreak + 1 else 0
    }

    private fun appCategory(packageName: String): String? {
        if (appCategories.containsKey(packageName)) return appCategories[packageName]
        val category = runCatching {
            @Suppress("DEPRECATION")
            val info = service.packageManager.getApplicationInfo(packageName, 0)
            OsAppCategories.categoryFor(packageName, info.category, null)
        }.getOrNull()
        appCategories[packageName] = category
        return category
    }

    private fun noteHold(packageName: String, token: Long, hold: ShotHold?) {
        val now = System.currentTimeMillis()
        if (!isTimedLockout(hold, now)) {
            if (latchedPackage == packageName) latchedHold = null
            if (hold == null || hold.lockoutUntilUnixMs <= 0L) shotHolds.remove(packageName)
        }
        if (hold == null || !hold.locksOrWaits()) return
        val prior = holdToken[packageName] ?: 0L
        if (token < prior) return
        holdToken[packageName] = token
        if (isTimedLockout(hold, now)) {
            shotHolds[packageName] = hold
            if (latchedPackage == packageName) latchedHold = hold
        }
        onHold(packageName, hold)
    }

    /**
     * Stop media, then Home, when the block says Close it.
     * The cover stays up. Home is retried a few times while this package is still in front.
     * Block at launch (`dismiss == false`) does not close.
     */
    private fun enforceScreenBlockActions(packageName: String, copy: BlockCopy) {
        if (copy.stopMedia) {
            MediaController.pausePackage(service, packageName, copy.abandonAudioFocus)
        }
        if (!copy.dismiss) return
        armDismissHome(packageName)
    }

    private fun armDismissHome(packageName: String) {
        if (packageName.isEmpty()) return
        dismissRetryPackage = packageName
        val tries = dismissTries[packageName] ?: 0
        if (tries == 0) {
            dismissTries[packageName] = 1
            service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        }
        main.removeCallbacks(dismissRetry)
        if ((dismissTries[packageName] ?: 0) < DISMISS_RETRY_TRIES) {
            main.postDelayed(dismissRetry, DISMISS_RETRY_MS)
        }
    }

    private fun retryDismissHome() {
        val pkg = dismissRetryPackage
        if (pkg.isEmpty()) return
        val tries = dismissTries[pkg] ?: 0
        if (tries >= DISMISS_RETRY_TRIES) return
        if (!blockedStillForeground(pkg)) {
            dismissTries.remove(pkg)
            if (dismissRetryPackage == pkg) dismissRetryPackage = ""
            return
        }
        dismissTries[pkg] = tries + 1
        service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        if (tries + 1 < DISMISS_RETRY_TRIES) {
            main.postDelayed(dismissRetry, DISMISS_RETRY_MS)
        }
    }

    /** Overlay focus and an empty dump still count as "the blocked app is here". */
    private fun blockedStillForeground(packageName: String): Boolean {
        val foreground = service.rootInActiveWindow?.packageName?.toString().orEmpty()
        val self = service.packageName
        if (foreground == packageName) return true
        val windows = runCatching { VisiblePanes.capture(service, self) }.getOrDefault(emptyList())
        if (windows.isEmpty()) {
            return foreground.isEmpty() || foreground == self || foreground == packageName
        }
        if (windows.none { it.packageName == packageName }) return false
        return foreground.isEmpty() ||
            foreground == self ||
            foreground == packageName ||
            foreground == "com.android.systemui"
    }

    private fun forgetUntilClosed(packageName: String) {
        val hold = if (latchedPackage == packageName) latchedHold ?: shotHolds[packageName] else shotHolds[packageName]
        if (!shouldClearBlockedMemory(hold, System.currentTimeMillis())) return
        pendingBlocks.remove(packageName)
        lastBlockedByPackage.remove(packageName)
    }

    private fun screenCopy(copy: BlockCopy): BlockCopy =
        if (copy.origin == "RecentsCard") copy.copy(origin = "Screen") else copy

    internal fun isHomePackage(packageName: String): Boolean =
        packageName.isNotEmpty() && packageName in homePackages

    private data class PendingScreenBlock(
        val copy: BlockCopy,
        val bounds: PaneRect?,
        val atUptimeMs: Long,
    )

    /**
     * Extension just reported viewport capture ready: re-score a latched fail-closed browser
     * through the extension viewport without hiding the cover first, so clean pages recover
     * automatically instead of staying stuck until the user closes and reopens the browser.
     */
    fun onBrowserViewportReady(packageName: String) {
        if (packageName.isEmpty()) return
        main.post {
            browserBackupRetry.reset()
            val canCapture = BrowserHost.canCaptureViewport(service, packageName)
            if (!BrowserBackupRetry.shouldRecoverFailClosed(
                    latchedPackage = latchedPackage,
                    latchedFlowId = latchedCopy?.flowId.orEmpty(),
                    readyPackage = packageName,
                    canCaptureViewport = canCapture,
                )
            ) {
                return@post
            }
            val bounds = latchedBounds
            val nodes = armedNodes
            clearLatch()
            Log.i(TAG, "LOCKIN_SCREEN_ACTION trace_id=${shot.get()} action=viewport_recover app=$packageName")
            if (!consider(packageName, nodes, scrolled = false, bounds = bounds)) {
                hide(packageName)
            }
        }
    }

    private fun reshoot(delayMs: Long = BLANK_GAP_MS) {
        main.post {
            if (armedToken != shot.get()) return@post
            val preferViewport = BrowserHost.catalogBrowserNeedsExtensionFrame(service, armedPackage) &&
                BrowserHost.canCaptureViewport(service, armedPackage)
            if (!preferViewport && !isLatched(armedPackage)) hide(armedPackage)
            main.removeCallbacks(fire)
            main.postDelayed(fire, delayMs)
        }
    }

    private fun logLine(
        fate: String,
        decision: String,
        packageName: String,
        secure: Boolean,
        ocr: Boolean,
        latency: Long,
        observation: Int,
        shotMs: Long,
        flow: String = "",
        falcons: String? = null,
        five: String? = null,
        other: String = "0.0000",
        width: Int = 0,
        height: Int = 0,
        frameFingerprint: String = "",
        perceptualHash: String? = null,
        perceptualDistance: Int? = null,
        traceId: Long? = null,
        dropped: Boolean = false,
        reason: String = "",
        idx: Int? = null,
        crop: String = "",
    ) {
        // latency is the cascade span from the moment the bytes are handed to Rust.
        // shot is takeScreenshot through that verdict. Elapsed time does not change the verdict.
        // adult and other are scores. The line has no pixels. idx names the saved jpeg.
        val saved = idx?.let { " idx=$it" }.orEmpty()
        val line =
            "LOCKIN_SCREEN trace_id=${traceId ?: ""} fate=$fate decision=$decision app=$packageName secure=$secure " +
                "ocr=$ocr latency=$latency shot=$shotMs obs=$observation pixels=0 " +
                "size=${width}x$height frame=$frameFingerprint phash=${perceptualHash.orEmpty()} " +
                "phash_dist=${perceptualDistance ?: ""} dropped=$dropped " +
                "flow=$flow falcons=${falcons ?: ""} five=${five ?: ""} clip=$other crop=$crop " +
                "reason=$reason file=$weightFile$saved"
        if (decision == "allow" && !dropped) Log.d(TAG, line) else Log.i(TAG, line)
    }

    private fun logAction(
        traceId: Long,
        action: String,
        packageName: String,
        foreground: String = "",
        capturedVisible: Boolean = false,
    ) {
        Log.i(
            TAG,
            "LOCKIN_SCREEN_ACTION trace_id=$traceId action=$action app=$packageName " +
                "foreground=$foreground captured_visible=$capturedVisible",
        )
    }

    /** Status and navigation bar rows in the frame's own pixels, so a clock tick cannot change
     * the hash. The model still sees the original frame. */
    private fun applyChromeMask(topPx: Int, bottomPx: Int) {
        runCatching {
            screenSetChromeMask(topPx.coerceAtLeast(0).toUInt(), bottomPx.coerceAtLeast(0).toUInt())
        }
    }

    private fun frameBarPx(screenBarPx: Int, frameHeight: Int): Int {
        val screenHeight = service.resources.displayMetrics.heightPixels
        if (screenBarPx <= 0 || screenHeight <= 0 || frameHeight <= 0) return 0
        return (screenBarPx.toLong() * frameHeight / screenHeight).toInt()
    }

    private fun systemBarPx(name: String): Int {
        val id = service.resources.getIdentifier(name, "dimen", "android")
        return if (id > 0) service.resources.getDimensionPixelSize(id) else 0
    }

    /** An unset skip distance drops near-identical frames. Exact matching stays available. */
    private fun applySkipFloor() {
        val floor = if (LocalPowerPrefsStore.skipUnchangedFrames()) 2 else 0
        runCatching { screenSetSkipHashFloor(floor.toUInt()) }
    }

    private fun fingerprintEnabled(): Boolean =
        diagnosticRetentionEnabled() || Log.isLoggable(TAG, Log.DEBUG)

    /** Exact same-pixels check without logging a reusable hash of the captured content. */
    private fun frameFingerprint(rgba: ByteArray, width: Int, height: Int): String {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(fingerprintKey, "HmacSHA256"))
        mac.update("${width}x$height:".toByteArray(Charsets.US_ASCII))
        val digest = mac.doFinal(rgba)
        return digest.take(8).joinToString("") { byte -> "%02x".format(Locale.US, byte.toInt() and 0xff) }
    }

    private fun diagnosticRetentionEnabled(): Boolean {
        val dir = File(service.filesDir, "eval-shots")
        return dir.isDirectory || File(service.filesDir, "eval-shots.enabled").isFile
    }

    private fun keepShot(rgba: ByteArray, width: Int, height: Int): Int? {
        if (!diagnosticRetentionEnabled()) return null
        if (width <= 0 || height <= 0 || rgba.size < width * height * 4) return null
        val dir = File(service.filesDir, "eval-shots")
        if (!dir.isDirectory && !dir.mkdirs()) return null
        pruneOldShots(dir, MAX_DIAGNOSTIC_SHOTS)
        val idx = shotIndex.incrementAndGet()
        val file = File(dir, String.format(Locale.US, "shot-%04d.jpg", idx))
        val count = width * height
        val pixels = IntArray(count)
        var offset = 0
        for (pixel in 0 until count) {
            val red = rgba[offset].toInt() and 0xff
            val green = rgba[offset + 1].toInt() and 0xff
            val blue = rgba[offset + 2].toInt() and 0xff
            pixels[pixel] = (0xff shl 24) or (red shl 16) or (green shl 8) or blue
            offset += 4
        }
        val bitmap = Bitmap.createBitmap(pixels, width, height, Bitmap.Config.ARGB_8888)
        val wrote = try {
            FileOutputStream(file).use { out -> bitmap.compress(Bitmap.CompressFormat.JPEG, 70, out) }
        } catch (_: IOException) {
            false
        } finally {
            bitmap.recycle()
        }
        return if (wrote) idx else null
    }

    private fun pruneOldShots(dir: File, maxShots: Int) {
        val files = dir.listFiles { f -> f.isFile && f.name.startsWith("shot-") && f.name.endsWith(".jpg") } ?: return
        if (files.size < maxShots) return
        files.sortBy { it.lastModified() }
        val toDelete = files.size - maxShots + 1
        for (i in 0 until toDelete) {
            files[i].delete()
        }
    }

    private fun parse(bytes: ByteArray): PolicyBundle = try {
        PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        PolicyBundle.getDefaultInstance()
    }

    private fun pictureScore(observation: ByteArray, category: String): String? =
        scoreOf(observation) { detection -> detection.categoryId == category }

    private fun otherPictureScore(observation: ByteArray): String =
        scoreOf(observation) { detection ->
            detection.categoryId != "adult" && detection.categoryId != "five"
        } ?: "0.0000"

    private fun scoreOf(
        observation: ByteArray,
        accept: (dev.lockin.proto.detect.v1.Detection) -> Boolean,
    ): String? {
        if (observation.isEmpty()) return null
        return try {
            val parsed = FrameObservation.parseFrom(observation)
            val score = parsed.detectionsList
                .asSequence()
                .filter { detection ->
                    detection.sourceValue == DetectionSource.DETECTION_SOURCE_SCREEN_IMAGE_VALUE &&
                        accept(detection)
                }
                .map { detection -> detection.confidence }
                .maxOrNull() ?: return null
            String.format(Locale.US, "%.4f", score)
        } catch (_: Exception) {
            null
        }
    }

    private fun liveContext(): ByteArray {
        val builder = EvalContext.newBuilder()
            .setUtcOffsetMinutes(SensorWatch.offsetMinutes())
            .setPlatform(Platform.PLATFORM_ANDROID)
            .addAllSignals(SignalHub.current())
        if (WindowHit.localDeviceId.isNotEmpty()) {
            builder.setDeviceId(WindowHit.localDeviceId)
        }
        return builder.build().toByteArray()
    }

    private fun cropLabel(observation: ByteArray): String {
        if (observation.isEmpty()) return ""
        return try {
            FrameObservation.parseFrom(observation).detectionsList.firstOrNull { detection ->
                detection.categoryId == "adult" && CROP_SIZE.matches(detection.modelId)
            }?.modelId.orEmpty()
        } catch (_: Exception) {
            ""
        }
    }

    private fun outage(sensor: Sensor, sinceUnixMs: Long): SensorOutage =
        SensorOutage.newBuilder()
            .setSensor(sensor)
            .setSinceUnixMs(sinceUnixMs)
            .build()

    private fun scheduleConfirmShot(packageName: String) {
        main.post {
            if (!confirm.pending || confirm.packageName != packageName) return@post
            main.removeCallbacks(confirmShot)
            armedPackage = packageName
            main.postDelayed(confirmShot, ScreenConfirm.SPACING_MS)
        }
    }

    private fun fiveParts(observation: ByteArray): String? {
        if (observation.isEmpty()) return null
        return try {
            FrameObservation.parseFrom(observation).detectionsList
                .firstOrNull { it.categoryId == "five" }
                ?.modelId
        } catch (_: Exception) {
            null
        }
    }

    private companion object {
        const val TAG = "LockinScreen"
        val CROP_SIZE = Regex("""\d+x\d+""")
        const val LATCH_RELEASE_CONFIRM_MS = 700L
        const val DISMISS_RETRY_MS = 320L
        const val DISMISS_RETRY_TRIES = 4
        const val BLANK_GAP_MS = 400L
        const val BROWSER_BACKUP_RETRY_MS = 450L
        const val BROWSER_INTERVAL_RETRY_MS = 1_100L
        const val MAX_BLANK_RETRIES = 2
        const val MAX_DIAGNOSTIC_SHOTS = 50
        const val PENDING_BLOCK_MS = 20_000L
        const val RECENTS_CAPTURE_FLOOR_MS = 250L
        const val RECENTS_SCREENSHOT_RETRY_MS = 250L
        const val RECENTS_HANDOFF_RETRY_MS = 120L
        const val RECENTS_CENTER_MAX_AGE_MS = 2_500L
        const val RECENTS_CAROUSEL_MOVE_PERCENT = 3
        const val LAUNCHABLE_CACHE_TTL_MS = 30_000L
    }

}
