package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import dev.lockin.enforcer.install.BrowserHost
import dev.lockin.enforcer.install.HoldInstall
import dev.lockin.enforcer.install.InstallEvents
import dev.lockin.enforcer.install.InstallOutcome
import dev.lockin.enforcer.install.InstallRegistry
import dev.lockin.enforcer.install.InstalledApp
import dev.lockin.proto.alarm.v1.AlarmPlay
import dev.lockin.proto.alarm.v1.AlarmRing
import dev.lockin.proto.policy.v1.Decision as PolicyDecision
import dev.lockin.proto.policy.v1.Lockout
import java.io.File
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicReference

/**
 * Evaluates every visible app window off the accessibility callback.
 * A block covers that window's rectangle. A close keeps the cover up and sends Home.
 * A package add calls [installEvents]. The harness service and the prod service both use this.
 */
internal fun passEndDelay(endsAtUnixMs: Long, nowUnixMs: Long): Long = endsAtUnixMs - nowUnixMs

class ForegroundEnforcer(
    private val service: AccessibilityService,
    private val onDecided: (Decision) -> Unit = {},
    private val onOverlay: (String) -> Unit = {},
) {
    sealed interface Decision {
        /** Our own window, including the overlay. Leave whatever is on screen. */
        data object Ignore : Decision

        data class Allow(val traceId: String) : Decision

        data class Block(
            val flowId: String,
            val explanation: String,
            val traceId: String,
        ) : Decision
    }

    private data class Batch(
        val windows: List<AppWindow>,
        val traceId: String,
        val scrolled: Boolean,
        val eventPackage: String,
        val activePackage: String,
        val overview: Boolean,
        val previousPackage: String,
        val retryPackage: String,
    )

    private data class OfferRequest(
        val packageName: String,
        val activityClass: String?,
        val traceId: String,
        val scrolled: Boolean,
        val content: AccessibilityEvent? = null,
    )

    @Volatile private var reads: LatestRead<OfferRequest>? = null
    private val panes = PaneSession()
    @Volatile private var stopped = false
    private val wake = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (stopped) return
            overlay?.setInteractive(intent.action != Intent.ACTION_SCREEN_OFF)
            if (intent.action == Intent.ACTION_SCREEN_OFF) {
                screen?.pauseRecents()
                main.removeCallbacks(followUp)
            } else {
                screen?.resumeRecents()
                recheckForeground()
                // The keyguard may still own focus on the first, immediate read.
                main.removeCallbacks(followUp)
                main.postDelayed(followUp, FOLLOW_UP_MS)
            }
        }
    }
    private val main = Handler(Looper.getMainLooper())
    @Volatile private var worker: ExecutorService? = null
    private var overlay: BlockOverlay? = null
    private var blockActions: BlockActions? = null
    private var evaluator: WindowEvaluator? = null
    @Volatile private var coveredPackage = ""
    private val lastForegroundApp = AtomicReference(
        service.getSharedPreferences(RECENTS_PREFS, Context.MODE_PRIVATE)
            .getString(LAST_FOREGROUND_APP, "").orEmpty(),
    )
    private var coveredFlow = ""
    private var coveredClass: String? = null
    private var installEvents: InstallEvents? = null
    private var screen: ScreenCapture? = null
    private val packageHolds = PackageHolds()
    private val foregroundLockouts by lazy {
        ForegroundLockoutStore(
            File(service.createDeviceProtectedStorageContext().filesDir, "foreground_lockouts.pb"),
        )
    }
    private val sessionTracker = ContinuousSessionTracker()
    private val attemptTracker = FlowAttemptTracker()
    private val displayFriction = DisplayFriction(service)
    private val surfaceHideOverlay = SurfaceHideOverlay(service)
    private val inAppRedirector = InAppRedirector()
    private val browserBlockFallback = BrowserBlockFallback()

    fun start() {
        UnknownBrowsers.start(service)
        BrowserHost.start(service)
        val actions = BlockActions(
            back = { service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK) },
            goHome = { service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME) },
            launch = { launchBlockedPackage(service, it) },
            openAsk = { openAskScreen(service, askRoute(coveredFlow, coveredPackage)) },
            freshIsBlock = { freshIsBlock() },
            hide = {
                // Called from the overlay click thread; releaseLatch/hide must run on main.
                val run = Runnable {
                    val latched = screen?.latchedPackage().orEmpty()
                    screen?.releaseLatch()
                    if (coveredPackage.isNotEmpty() && coveredPackage != latched) {
                        overlay?.hidePackage(coveredPackage)
                    }
                }
                if (Looper.myLooper() == main.looper) run.run() else main.post(run)
            },
            foregroundPackage = { coveredPackage },
        )
        blockActions = actions
        val blockOverlay = BlockOverlay(
            service,
            actions,
            { runnable ->
                val pool = worker
                if (pool == null) runnable.run() else pool.execute(runnable)
            },
            onTarget = { packageName, activityClass ->
                coveredPackage = packageName
                coveredClass = activityClass
            },
            onBack = { slot ->
                coveredPackage = slot.packageName
                coveredClass = slot.activityClass
                // The cover button and a close rule both leave the app. Back stays inside it.
                screen?.releaseLatch()
                if (slot.floating || slot.isPictureInPicture) {
                    dismissFloatingWindow(
                        windowId = slot.windowId,
                        bounds = slot.bounds,
                        isPictureInPicture = slot.isPictureInPicture,
                        screenRect = currentScreenRect(),
                        userInitiated = true,
                    )
                } else {
                    service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
                }
            },
            onRecentsDismissed = { pkg ->
                screen?.onRecentsCardDismissed(pkg)
                lastForegroundApp.compareAndSet(pkg, "")
            },
        )
        blockOverlay.inflate()
        overlay = blockOverlay
        screen = ScreenCapture(
            service,
            main,
            { worker },
            { packageName, bounds, copy ->
                coveredFlow = copy.flowId
                blockOverlay.showPackage(packageName, bounds, copy)
            },
            { packageName -> blockOverlay.hidePackage(packageName) },
            onHold = { packageName, hold -> packageHolds.note(packageName, hold) },
            showRecentsCard = { card, sourcePackage, copy ->
                blockOverlay.showRecentsCard(card, sourcePackage, copy)
            },
            trackedRecentsBounds = { blockOverlay.trackedRecentsBounds() },
            hasRecentsBlock = { packageName -> blockOverlay.hasRecentsBlock(packageName) },
            hideScreenOrigin = { packageName -> blockOverlay.hideScreenOrigin(packageName) },
            evaluatePackageBlock = { packageName ->
                (evaluator?.onWindow(packageName, null, emptyList()) as? WindowEvaluator.Outcome.Block)?.copy
            },
        )
        val settingsPackages = SettingsPackages.resolve(service)
        val capture = screen
        evaluator = WindowEvaluator(
            selfPackage = service.packageName,
            loadBundle = { PolicyBundleFile.read(service) },
            windowEvent = { bundle, snapshot, atUnixMs ->
                val event = uniffi.lockin_ffi.windowEvent(
                    bundle,
                    snapshot,
                    settingsPackages,
                    atUnixMs,
                )
                val held = HoldInstall.withCategories(service, event)
                InstallRegistry.annotate(service, held, atUnixMs)
            },
            evaluate = { bundle, context, event ->
                uniffi.lockin_ffi.evaluate(bundle, context, event)
            },
            nowUnixMs = { decisionInstant() },
            utcOffsetMinutes = { offsetMinutes() },
            sensorOutages = { SensorWatch.outages(capture?.outages().orEmpty()) },
            trustedUnixMs = { SensorWatch.trustedUnixMs() },
            nightGrants = { wall ->
                val trusted = SensorWatch.trustedUnixMs()
                val at = if (SensorWatch.dateTimeLocked() && trusted != 0L) trusted else wall
                evalGrants(service, at)
            },
            packageHold = { packageName -> packageHolds.forPackage(packageName) },
            blockMoment = { bundle, verdict, now, appId ->
                uniffi.lockin_ffi.blockMoment(bundle, verdict, now, appId)
            },
            surfaceAction = { bundle, snapshot, verdict ->
                uniffi.lockin_ffi.windowSurfaceAction(bundle, snapshot, verdict)
            },
            usage = UsageRuntime.host(service),
            enqueueBuddyBlock = { verdict, block ->
                try {
                    uniffi.lockin_ffi.enqueueBuddyBlock(
                        service.createDeviceProtectedStorageContext().filesDir.absolutePath,
                        verdict,
                        block,
                    )
                } catch (e: Exception) {
                    Log.e(TAG, "enqueueBuddyBlock failed", e)
                    ""
                }
            },
            persistedLockouts = { now -> foregroundLockouts.active(now) },
            sessionMinutes = { pkg, now, hasLockout ->
                sessionTracker.observeAndMinutes(pkg, now, hasLockout)
            },
            flowAttempts = { attemptTracker.snapshot() },
            onVerdictRecorded = { pkg, parsed, now ->
                val triggered = parsed.decision == PolicyDecision.DECISION_BLOCK ||
                    parsed.decision == PolicyDecision.DECISION_FRICTION ||
                    parsed.decision == PolicyDecision.DECISION_WARN
                attemptTracker.noteOutcome(pkg, parsed.flowId, triggered, now)
                if (parsed.triggeredLockoutsCount > 0) {
                    foregroundLockouts.record(parsed.triggeredLockoutsList, now)
                    LockinNotificationListener.sweepActive()
                } else if (parsed.lockoutUntilUnixMs > now && parsed.flowId.isNotEmpty()) {
                    foregroundLockouts.record(
                        listOf(
                            Lockout.newBuilder()
                                .setFlowId(parsed.flowId)
                                .setBranchId(parsed.branchId)
                                .setUntilUnixMs(parsed.lockoutUntilUnixMs)
                                .build(),
                        ),
                        now,
                    )
                    LockinNotificationListener.sweepActive()
                }
            },
            onRingAlarm = { flowId, title, body, soundId, volumePercent ->
                val play = AlarmPlay.newBuilder()
                    .setPlanId(flowId.ifEmpty { "rule-alarm" })
                    .setRing(
                        AlarmRing.newBuilder()
                            .setTitle(title.ifEmpty { "Lock-In Alarm" })
                            .setBody(body)
                            .setSoundId(soundId.ifEmpty { "morning_bell" })
                            .setVolumePercent(volumePercent)
                            .build(),
                    )
                    .build()
                AlarmRingService.start(service, listOf(play))
            },
            evaluateSignalLockouts = { bundle, context ->
                uniffi.lockin_ffi.evaluateSignalLockouts(bundle, context)
            },
            onSignalLockoutsRecorded = { lockouts, now ->
                foregroundLockouts.record(lockouts, now)
                if (lockouts.isNotEmpty()) {
                    LockinNotificationListener.sweepActive()
                }
            },
        )
        val pool = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "lockin-enforcer")
        }
        worker = pool
        reads = LatestRead(pool, ::drain)
        extensionAckExecutor = Executors.newFixedThreadPool(2) { runnable ->
            Thread(runnable, "lockin-ext-ack").apply { isDaemon = true }
        }
        BrowserHost.onPageBlockRedirected = { appId, flowId ->
            if (browserBlockFallback.onExtensionRedirected(appId, flowId)) {
                recheckForeground()
            }
        }
        BrowserHost.onViewportReady = { appId ->
            screen?.onBrowserViewportReady(appId)
        }
        installEvents = InstallRegistry.events(service)

        service.registerReceiver(wake, IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_USER_PRESENT)
        }, Context.RECEIVER_NOT_EXPORTED)
        live.set(this)
        recheckForeground()
    }

    fun offer(
        packageName: String,
        activityClass: String?,
        traceId: String = packageName,
        scrolled: Boolean = false,
        windowEvent: Boolean = false,
    ) {
        if (packageName.isEmpty() && !windowEvent) return
        val request = OfferRequest(packageName, activityClass, traceId, scrolled)
        if (!scrolled) armFollowUp(request)
        reads?.offer(request)
    }

    internal fun offerContent(packageName: String, event: AccessibilityEvent, traceId: String) {
        val request = OfferRequest(packageName, event.className?.toString(), traceId, false, event)
        // A possible keystroke must never replace a pending wake or window change.
        reads?.offer(request) { it.content != null }
    }

    fun stop() {
        if (stopped) return
        stopped = true
        reads?.close()
        if (live.compareAndSet(this, null)) {
            BrowserHost.onPageBlockRedirected = null
            BrowserHost.onViewportReady = null
        }
        service.unregisterReceiver(wake)
        browserBlockFallback.clear()
        displayFriction.close()
        inAppRedirector.reset()
        surfaceHideOverlay.clear()
        overlay?.close()
        screen?.close()
        main.removeCallbacksAndMessages(null)
        worker?.shutdownNow()
        worker = null
        extensionAckExecutor?.shutdownNow()
        extensionAckExecutor = null
    }

    private fun onPackageAdded(app: InstalledApp) {
        val task = Runnable { acceptInstall(app) }
        val pool = worker
        if (pool == null) {
            task.run()
            return
        }
        try {
            pool.execute(task)
        } catch (_: RejectedExecutionException) {
            task.run()
        }
    }

    private fun acceptInstall(app: InstalledApp) {
        HoldInstall.onPackageAdded(service, app.appId)
        val events = installEvents ?: return
        val decision = synchronized(InstallRegistry.lock) { events.onInstall(app) } ?: return
        InstallOutcome.record(service, decision)
    }

    private fun armOpenPass() {
        val now = decisionInstant()
        val ends = NightGrants.nextEnd(service, now) ?: return
        armPassEnd(ends, now)
    }

    private fun armPassEnd(endsAtUnixMs: Long, nowUnixMs: Long = decisionInstant()) {
        val delay = passEndDelay(endsAtUnixMs, nowUnixMs)
        if (delay <= 0 || stopped) return
        main.removeCallbacks(passEnd)
        main.postDelayed(passEnd, delay)
    }

    private fun recheckForeground() {
        // A signal or wake needs a fresh window, not another main-thread root read.
        reads?.offer(OfferRequest("", null, "", false)) { it.content != null }
    }

    /** One re-eval when the open night pass ends, plus one now so the overlay can drop. */
    private fun notePass(endsAtUnixMs: Long) {
        armPassEnd(endsAtUnixMs)
        recheckForeground()
    }

    private val passEnd = Runnable { recheckForeground() }

    /**
     * State and the first content event often run before the view ids exist.
     * One later read of the same window picks up the settled tree.
     */
    @Volatile private var followUpRequest = OfferRequest("", null, "", false)
    private val followUp = Runnable { reads?.offer(followUpRequest) { it.content != null } }

    private fun armFollowUp(request: OfferRequest) {
        if (stopped) return
        followUpRequest = request
        main.removeCallbacks(followUp)
        main.postDelayed(followUp, FOLLOW_UP_MS)
    }

    private fun drain(request: OfferRequest) {
        val gate = evaluator ?: return
        if (stopped) return
        if (request.content != null) {
            val previous = followUpRequest
            val source = request.content.source
            if (source != null && TypingDebounce.isTypingNoise(
                    source.isEditable, source.className?.toString().orEmpty(),
                )
            ) return
            main.post {
                if (followUpRequest === previous) armFollowUp(request.copy(content = null))
            }
        }
        val policy = PolicyBundleFile.read(service)
        screen?.sync(policy)
        refreshNodeInspectionPlan(policy)
        if (stopped) return
        val retryPackage = pendingHomeRetry
        val active = service.rootInActiveWindow
        val activePkg = active?.packageName?.toString().orEmpty()
        val activeCls = active?.className?.toString()
        val req = if (request.packageName.isEmpty()) {
            if (activePkg.isNotEmpty()) CalendarWatch.onVisible(service, activePkg)
            val last = followUpRequest
            val activity = if (activePkg == last.packageName) last.activityClass else activeCls
            OfferRequest(activePkg, activity, request.traceId.ifEmpty { activePkg }, false)
        } else {
            request
        }
        val ownWindow = activePkg == service.packageName || req.packageName == service.packageName
        val askCls = if (req.packageName == service.packageName) req.activityClass else activeCls
        if (ownWindow &&
            (blockActions?.hideForAsk(askCls) == true || blockActions?.hideForAsk(activeCls) == true)
        ) {
            main.post {
                if (stopped) return@post
                screen?.releaseLatch()
                overlay?.hide()
                surfaceHideOverlay.clear()
            }
            return
        }

        // Reuse this one window listing for Tier 0 and any subsequent tree walk.
        // The roots never leave this worker read; Batch contains detached values.
        val roots = HashMap<Int, AccessibilityNodeInfo>()
        val initialWindows = VisiblePanes.capture(
            service,
            service.packageName,
            req.packageName,
            req.activityClass,
            captureNodes = false,
            activeRoot = active,
            roots = roots,
        )

        val blocked = linkedMapOf<Int, BlockCopy>()
        val hideRects = ArrayList<PaneRect>()
        var nudgeScroll = false
        var nudgeScrollContainer: PaneRect? = null
        var watch: AppWindow? = null
        var watchRank = -1
        var watchBlock = false
        val foregroundBefore = coveredPackage
        val evaluatedWindows = ArrayList<AppWindow>(initialWindows.size)
        var hasDisplayFilter = false

        for (window in initialWindows) {
            if (stopped) return
            // Tier 0 fast check: evaluate with empty nodes
            // UniFFI faults fail closed inside WindowEvaluator (cover, not Allow).
            var outcome = gate.onWindow(window.packageName, window.activityClass, emptyList())

            var evaluatedWindow = window
            // Only inspect tree nodes on the worker thread if Tier 0 did not yield a block.
            // For browsers when no keyword/surface rule needs full DOM text, query only the
            // address-bar view IDs (~2 ms) instead of walking hundreds of DOM nodes (~500+ ms).
            if (outcome is WindowEvaluator.Outcome.Allow) {
                val nodes = captureNodesForWindow(roots[window.windowId], window.packageName)
                if (nodes.isNotEmpty()) {
                    outcome = gate.onWindow(window.packageName, window.activityClass, nodes)
                    evaluatedWindow = window.withNodes(nodes)
                }
            }
            evaluatedWindows.add(evaluatedWindow)

            val traceId = if (window.packageName == req.packageName) {
                req.traceId
            } else {
                window.packageName
            }
            onDecided(decision(outcome, traceId))
            val allowedShade = window.packageName == SYSTEM_UI &&
                outcome is WindowEvaluator.Outcome.Allow
            if (window.active && !allowedShade) {
                coveredPackage = window.packageName
                coveredClass = window.activityClass
                if (window.packageName != service.packageName &&
                    window.packageName != SYSTEM_UI &&
                    screen?.isHomePackage(window.packageName) != true
                ) {
                    val previousApp = lastForegroundApp.getAndSet(window.packageName)
                    if (previousApp != window.packageName) {
                        UnknownBrowsers.consider(service, window.packageName)
                        service.getSharedPreferences(RECENTS_PREFS, Context.MODE_PRIVATE)
                            .edit()
                            .putString(LAST_FOREGROUND_APP, window.packageName)
                            .apply()
                    }
                }
            }
            if (!allowedShade) blockActions?.noteForeground(window.packageName)
            val watching = window.packageName == req.packageName ||
                (req.packageName.isEmpty() && window.active)
            when (outcome) {
                is WindowEvaluator.Outcome.Block -> {
                    val browserHandlesBlock = BrowserHost.canHandleFlow(
                        service,
                        window.packageName,
                        outcome.copy.flowId,
                    )
                    if (!browserHandlesBlock && AppSuspender.isDeviceOwner(service)) {
                        val hold = packageHolds.forPackage(window.packageName)
                        val until = hold?.lockoutUntilUnixMs ?: 0L
                        val now = System.currentTimeMillis()
                        // Timed dismiss/lockout or explicit suspendPackage. Bare close
                        // without a lockout still Homes via PaneSettle; do not DO-suspend
                        // forever with until=0 (reconcile would race-lift it anyway).
                        if (outcome.copy.suspendPackage ||
                            (outcome.copy.dismiss && until > now)
                        ) {
                            AppSuspender.suspendPackage(service, window.packageName, until)
                        }
                    }
                    // Stop media playback if the block action requests it
                    if (outcome.copy.stopMedia) {
                        MediaController.pausePackage(service, window.packageName, outcome.copy.abandonAudioFocus)
                    }
                    if (browserHandlesBlock) {
                        val fallbackPkg = window.packageName
                        val fallbackBounds = window.bounds
                        val fallbackCopy = outcome.copy
                        val (action, token) = browserBlockFallback.onBlocked(
                            fallbackPkg,
                            fallbackCopy.flowId,
                        )
                        when (action) {
                            BrowserBlockFallback.Action.NativeCover -> {
                                if (blockActions?.coverSuppressed(fallbackPkg) != true) {
                                    blocked[window.windowId] = fallbackCopy
                                }
                            }
                            BrowserBlockFallback.Action.AlreadyWaiting -> Unit
                            BrowserBlockFallback.Action.WaitForExtension -> {
                                // Do not block the ForegroundEnforcer worker for 3s waiting on
                                // extension ack; wait off-thread once per (app, flow) and latch
                                // native cover only if the extension fails/times out.
                                val ackPool = extensionAckExecutor
                                if (ackPool != null && !ackPool.isShutdown) {
                                    runCatching {
                                        ackPool.execute {
                                            val extensionRedirected = BrowserHost.awaitPageBlockRedirect(
                                                fallbackPkg,
                                                fallbackCopy.flowId,
                                            )
                                            val latchNative = browserBlockFallback.onExtensionResult(
                                                fallbackPkg,
                                                fallbackCopy.flowId,
                                                token,
                                                extensionRedirected,
                                            )
                                            if (extensionRedirected) {
                                                Log.i(
                                                    TAG,
                                                    "browser block owner=extension app=$fallbackPkg " +
                                                        "flow=${fallbackCopy.flowId} native_cover=unneeded",
                                                )
                                            } else if (latchNative) {
                                                Log.w(
                                                    TAG,
                                                    "browser block fallback=native app=$fallbackPkg " +
                                                        "flow=${fallbackCopy.flowId} reason=extension_failed_or_timeout",
                                                )
                                                main.post {
                                                    if (stopped) return@post
                                                    val stillActive = coveredPackage == fallbackPkg &&
                                                        browserBlockFallback.isFallbackNative(
                                                            fallbackPkg,
                                                            fallbackCopy.flowId,
                                                        ) &&
                                                        blockActions?.coverSuppressed(fallbackPkg) != true
                                                    if (stillActive) {
                                                        overlay?.showPackage(
                                                            fallbackPkg,
                                                            fallbackBounds,
                                                            fallbackCopy,
                                                        )
                                                        recheckForeground()
                                                    }
                                                }
                                            }
                                        }
                                    }
                                } else if (blockActions?.coverSuppressed(fallbackPkg) != true) {
                                    blocked[window.windowId] = fallbackCopy
                                }
                            }
                        }
                    } else {
                        browserBlockFallback.onAllowed(window.packageName)
                        if (BrowserHost.isKnownBrowser(service, window.packageName)) {
                            Log.i(
                                TAG,
                                "browser block owner=native app=${window.packageName} " +
                                    "flow=${outcome.copy.flowId} " +
                                    "reason=extension_unavailable_or_unsupported",
                            )
                        } else {
                            Log.i(
                                TAG,
                                "app block owner=native app=${window.packageName} " +
                                    "flow=${outcome.copy.flowId} " +
                                    "dismiss=${outcome.copy.dismiss} " +
                                    "stop_media=${outcome.copy.stopMedia}",
                            )
                        }
                        if (blockActions?.coverSuppressed(window.packageName) != true) {
                            blocked[window.windowId] = outcome.copy
                        }
                    }
                    if (watching && !screenWatchFlow(outcome.copy.flowId)) {
                        watchBlock = true
                    }
                }
                is WindowEvaluator.Outcome.HideSurface -> {
                    browserBlockFallback.onAllowed(window.packageName)
                    hideRects.addAll(outcome.rects)
                    if (outcome.nudgeScroll) {
                        nudgeScroll = true
                        if (nudgeScrollContainer == null) {
                            nudgeScrollContainer = outcome.nudgeScrollContainer
                        }
                    }
                }
                is WindowEvaluator.Outcome.Redirect -> {
                    browserBlockFallback.onAllowed(window.packageName)
                    if (outcome.navSteps.isNotEmpty() || outcome.inAppViewIds.isNotEmpty() || outcome.redirectBack) {
                        val result = inAppRedirector.redirectWithPlan(
                            service = service,
                            packageName = window.packageName,
                            navSteps = outcome.navSteps,
                            legacyViewIds = outcome.inAppViewIds,
                            redirectBack = outcome.redirectBack,
                            activeSurfaceKey = outcome.activeSurfaceKey,
                            flowId = outcome.copy.flowId,
                        )
                        if (result == InAppRedirector.Result.FALLBACK_TO_COVER &&
                            blockActions?.coverSuppressed(window.packageName) != true
                        ) {
                            blocked[window.windowId] = outcome.copy
                        }
                    } else {
                        AppRedirector.redirect(service, outcome.targetPackage, outcome.copy)
                    }
                }
                is WindowEvaluator.Outcome.DisplayFilter -> {
                    browserBlockFallback.onAllowed(window.packageName)
                    hasDisplayFilter = true
                    displayFriction.apply(
                        grayscale = outcome.grayscale,
                        dimPercent = outcome.dimPercent,
                        muteNotifications = outcome.copy.muteNotifications,
                    )
                }
                is WindowEvaluator.Outcome.Warn -> {
                    browserBlockFallback.onAllowed(window.packageName)
                    postWarningNotification(window.packageName, outcome.copy)
                }
                WindowEvaluator.Outcome.Allow -> {
                    browserBlockFallback.onAllowed(window.packageName)
                    val priority = screen?.watchPriority(window.packageName) ?: -1
                    if (priority >= 0) {
                        val metrics = service.resources.displayMetrics
                        val screenArea = metrics.widthPixels.toLong() * metrics.heightPixels
                        val windowArea = window.bounds.width.toLong() * window.bounds.height
                        val floatingBonus = if (screenArea > 0 && windowArea * 4 < screenArea * 3) 3 else 0
                        val rank = priority * 10 + floatingBonus + if (window.active) 2 else 0
                        if (rank > watchRank) {
                            watch = evaluatedWindow
                            watchRank = rank
                        }
                    } else if (watching && watch == null) {
                        watch = evaluatedWindow
                    }
                }
                WindowEvaluator.Outcome.Ignore -> Unit
            }
        }
        val visiblePackages = evaluatedWindows.map { it.packageName }.toSet()
        val transientForeground = activePkg == SYSTEM_UI ||
            (activePkg == service.packageName && evaluatedWindows.any { it.packageName != SYSTEM_UI })
        browserBlockFallback.retainVisible(visiblePackages, transientForeground)
        if (!hasDisplayFilter && displayFriction.isActive) {
            displayFriction.clear()
        }
        if (coveredPackage != foregroundBefore) {
            inAppRedirector.reset()
            AlarmRegistrar.noteForeground(service, coveredPackage)
        }
        armOpenPass()
        if (watchBlock) screen?.cancel()
        val now = SystemClock.uptimeMillis()
        val settle = panes.plan(evaluatedWindows, blocked, now)
        val shot = watch
        val possibleOverview = activePkg.isEmpty() || activePkg == service.packageName ||
            activePkg == SYSTEM_UI || screen?.isHomePackage(activePkg) == true
        val batch = Batch(
            windows = evaluatedWindows,
            traceId = req.traceId,
            scrolled = req.scrolled,
            eventPackage = req.packageName,
            activePackage = activePkg,
            overview = possibleOverview && screen?.isRecentsOverview() == true,
            previousPackage = lastForegroundApp.get().ifBlank { foregroundBefore },
            retryPackage = retryPackage,
        )
        val finalHideRects = if (blocked.isEmpty()) hideRects.toList() else emptyList()
        val finalNudge = blocked.isEmpty() && nudgeScroll
        val finalNudgeContainer = if (finalNudge) nudgeScrollContainer else null
        main.post {
            if (stopped) return@post
            surfaceHideOverlay.show(finalHideRects, finalNudge, finalNudgeContainer)
            apply(batch, settle, shot, watchBlock, now)
        }
    }

    private fun apply(
        batch: Batch,
        settle: PaneSettle,
        watch: AppWindow?,
        watchBlock: Boolean,
        now: Long,
    ) {
        val shown = overlay ?: return
        if (batch.retryPackage.isNotEmpty() && batch.retryPackage == pendingHomeRetry) {
            pendingHomeRetry = ""
            retryDismissHome(batch)
        }
        shown.note(batch.windows)
        val visiblePackages = batch.windows.map { it.packageName }.toSet()
        val overview = batch.overview
        val selfPackage = service.packageName
        val appInFront = realAppInFront(batch.windows.map { it.packageName }, selfPackage) { pkg ->
            screen?.isHomePackage(pkg) == true
        }
        if (!keepRecentsCover(
                batch.activePackage,
                screen?.isHomePackage(batch.activePackage) == true,
                overview,
                selfPackage = selfPackage,
                appInFront = appInFront,
            )
        ) {
            // The app is in front, or the launcher is on the workspace. Drop the card
            // cover so the next place() uses the full window, not the recents rectangle.
            val dropped = shown.recentsSourcePackages()
            shown.clearRecents()
            screen?.onOverviewClosed(dropped, batch.activePackage, visiblePackages)
        } else {
            screen?.considerRecents(
                scrolled = batch.scrolled,
                preferredSourcePackage = batch.previousPackage,
            )
        }
        if (!overview) screen?.clearOverviewCovers(batch.activePackage, visiblePackages)
        screen?.observeForeground(batch.activePackage, visiblePackages)
        val merged = mergeScreenCovers(
            settle.covers,
            shown.screenCovers(),
            visiblePackages,
            batch.activePackage,
            screen?.latchedPackage().orEmpty(),
        )
        val placed = preserveCoversOnSystemUi(
            merged,
            shown.currentCovers(),
            visiblePackages,
            batch.activePackage,
            batch.eventPackage,
        )
        // BlockOverlay skips remissing cards just placed by considerRecents on this tick.
        shown.place(placed)
        if (placed.isNotEmpty()) onOverlay(batch.traceId)
        val screenRect = currentScreenRect()
        if (settle.closeIds.isNotEmpty()) {
            panes.markTried(settle.closeIds, now)
            for (id in settle.closeIds) {
                val window = batch.windows.find { it.windowId == id } ?: continue
                if (window.floating || window.isPictureInPicture) {
                    dismissFloatingWindow(
                        windowId = window.windowId,
                        bounds = window.bounds,
                        isPictureInPicture = window.isPictureInPicture,
                        screenRect = screenRect,
                        userInitiated = false,
                    )
                } else if (closeLeavesTheApp(window.active, window.bounds, screenRect, floating = false)) {
                    // Cover stays. Latch drops only after a confirmed foreground change.
                    armDismissHome(window.packageName)
                } else {
                    PaneClose.click(service, window.bounds, window.windowId)
                }
            }
        }
        val dismissStillForeground = settle.covers.any { slot ->
            slot.copy.dismiss &&
                !slot.floating &&
                !slot.isPictureInPicture &&
                (slot.packageName == batch.activePackage || slot.active || slot.packageName == coveredPackage)
        }
        // The follow-up is our timer, not a window event. Keep it armed while a close
        // rule's app is still on screen, or the cover sits until something like a UI dump.
        if (settle.closeIds.isNotEmpty() || dismissStillForeground) {
            main.removeCallbacks(followUp)
            val retrying = dismissHomeTries in 1 until DISMISS_HOME_TRIES
            val delay = if (retrying) DISMISS_HOME_RETRY_MS else CLOSE_AGAIN_MS
            main.postDelayed(followUp, delay)
        }
        if (!watchBlock && watch != null) {
            screen?.consider(
                watch.packageName,
                watch.nodes,
                batch.scrolled && watch.packageName == batch.eventPackage,
                watch.bounds,
            )
        }
    }

    /** A screen-watch block still needs a frame. Cancelling capture would drop it. */
    private fun screenWatchFlow(flowId: String): Boolean {
        if (flowId.isEmpty()) return false
        val bundle = PolicyBundleFile.readParsed(service) ?: return false
        return bundle.flowsList.any { flow -> flow.id == flowId && flow.screenWatch }
    }

    private fun decision(outcome: WindowEvaluator.Outcome, traceId: String): Decision =
        when (outcome) {
            WindowEvaluator.Outcome.Ignore -> Decision.Ignore
            WindowEvaluator.Outcome.Allow -> Decision.Allow(traceId)
            is WindowEvaluator.Outcome.Warn -> Decision.Allow(traceId)
            is WindowEvaluator.Outcome.HideSurface -> Decision.Allow(traceId)
            is WindowEvaluator.Outcome.Redirect -> Decision.Block(
                flowId = outcome.copy.flowId,
                explanation = outcome.copy.explanation,
                traceId = traceId,
            )
            is WindowEvaluator.Outcome.DisplayFilter -> Decision.Allow(traceId)
            is WindowEvaluator.Outcome.Block -> Decision.Block(
                flowId = outcome.copy.flowId,
                explanation = outcome.copy.explanation,
                traceId = traceId,
            )
        }

    private fun postWarningNotification(packageName: String, copy: BlockCopy) {
        try {
            val title = packageName
            val text = copy.explanation.ifBlank { "Warning for $packageName" }
            LockinNotificationHub.post(
                context = service,
                source = "warning:$packageName",
                title = title,
                detail = text,
                channelId = CHANNEL_WARN,
                channelName = "Warnings",
                importance = NotificationManager.IMPORTANCE_HIGH,
                priority = 30,
                smallIcon = android.R.drawable.ic_dialog_alert,
            )
        } catch (e: Exception) {
            Log.e(TAG, "post warning notification failed", e)
        }
    }

    private fun freshIsBlock(): Boolean {
        val packageName = coveredPackage
        if (packageName.isEmpty()) return true
        // Screen latch is content-based; Tier0 package recheck would false-Allow Continue.
        if (screen?.isLatched(packageName) == true) return true
        val gate = evaluator ?: return true
        return gate.onWindow(packageName, coveredClass, emptyList()) is WindowEvaluator.Outcome.Block
    }

    private fun decisionInstant(): Long {
        val trusted = SensorWatch.trustedUnixMs()
        return if (SensorWatch.dateTimeLocked() && trusted != 0L) trusted else System.currentTimeMillis()
    }

    private fun offsetMinutes(): Int = SensorWatch.offsetMinutes()

    private var extensionAckExecutor: ExecutorService? = null
    private var nodePlanBundleHash: Int = 0
    private var nodePlanBundleLen: Int = -1
    private var nodePlanNeedsFullTree: Boolean = true
    private var nodePlanNeedsUrlWalk: Boolean = true

    private fun captureNodesForWindow(root: AccessibilityNodeInfo?, packageName: String): List<CapturedNode> {
        if (root == null || (!nodePlanNeedsFullTree && !nodePlanNeedsUrlWalk)) return emptyList()
        if (!nodePlanNeedsBrowserTree) {
            // A surface selector in another app need not force a full DOM walk.
            VisiblePanes.captureUrlBarNodesFor(root, packageName)?.let { return it }
        }
        return if (nodePlanNeedsFullTree) WindowNodes.capture(root) else emptyList()
    }

    private var nodePlanNeedsBrowserTree: Boolean = false

    private fun refreshNodeInspectionPlan(bytes: ByteArray) {
        val hash = bytes.contentHashCode()
        val len = bytes.size
        if (len == nodePlanBundleLen && hash == nodePlanBundleHash) return
        val bundle = PolicyBundleFile.parseCached(bytes)
        if (bundle == null) {
            nodePlanNeedsFullTree = true
            nodePlanNeedsUrlWalk = true
            nodePlanNeedsBrowserTree = true
            nodePlanBundleLen = len
            nodePlanBundleHash = hash
            return
        }
        var hasSurface = false
        var hasKeyword = false
        var hasWebOrList = false
        var hasBrowserExtension = false
        for (flow in bundle.flowsList) {
            if (!flow.enabled) continue
            for (sel in flow.selectsList) {
                when {
                    sel.kind == "surface" || sel.extensionId.contains("surface") || sel.extensionId.contains(".social.") -> hasSurface = true
                    sel.extensionId == "lockin.builtin.keyword" || sel.kind == "keyword" -> hasKeyword = true
                    sel.extensionId == "lockin.builtin.web" || sel.extensionId.startsWith("lock-in.extension.list.") -> hasWebOrList = true
                    sel.kind == "browser_extension" || flow.id == "browser-extension" -> hasBrowserExtension = true
                }
            }
            if (flow.id == "browser-extension") hasBrowserExtension = true
        }
        val readWebViews = bundle.hasWeb() && bundle.web.readWebviewUrls
        // WebView navigation uses this same worker walk and applies its verdict once.
        nodePlanNeedsBrowserTree = hasKeyword || readWebViews
        nodePlanNeedsFullTree = hasSurface || hasKeyword || readWebViews
        // Extension-capable browsers only block on a real host, so URL capture must stay on.
        nodePlanNeedsUrlWalk = hasWebOrList || hasKeyword || hasBrowserExtension
        nodePlanBundleLen = len
        nodePlanBundleHash = hash
    }

    private var dismissHomePackage = ""
    private var dismissHomeTries = 0
    @Volatile private var pendingHomeRetry = ""
    private val dismissHomeRetry = Runnable {
        pendingHomeRetry = dismissHomePackage
        recheckForeground()
    }

    /** Home, then a few short retries, while Close it is still the foreground app. */
    private fun armDismissHome(packageName: String) {
        if (packageName.isEmpty()) return
        if (dismissHomePackage != packageName) {
            pendingHomeRetry = ""
            dismissHomePackage = packageName
            dismissHomeTries = 0
            main.removeCallbacks(dismissHomeRetry)
        }
        if (dismissHomeTries == 0) {
            dismissHomeTries = 1
            service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        }
        if (dismissHomeTries < DISMISS_HOME_TRIES) {
            main.removeCallbacks(dismissHomeRetry)
            main.postDelayed(dismissHomeRetry, DISMISS_HOME_RETRY_MS)
        }
    }

    private fun retryDismissHome(batch: Batch) {
        val pkg = dismissHomePackage
        if (pkg != batch.retryPackage || dismissHomeTries >= DISMISS_HOME_TRIES) return
        val foreground = batch.activePackage
        val uncertain = foreground.isEmpty() || foreground == service.packageName
        val stillThere = foreground == pkg ||
            (uncertain && (batch.windows.isEmpty() || batch.windows.any { it.packageName == pkg }))
        if (!stillThere) {
            dismissHomePackage = ""
            dismissHomeTries = 0
            return
        }
        dismissHomeTries += 1
        service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_HOME)
        if (dismissHomeTries < DISMISS_HOME_TRIES) {
            main.postDelayed(dismissHomeRetry, DISMISS_HOME_RETRY_MS)
        }
    }

    private fun currentScreenRect(): PaneRect {
        val wm = runCatching { service.getSystemService(WindowManager::class.java) }.getOrNull()
        val metrics = runCatching { wm?.currentWindowMetrics?.bounds }.getOrNull()
        if (metrics != null && metrics.width() > 0 && metrics.height() > 0) {
            return PaneRect(metrics.left, metrics.top, metrics.right, metrics.bottom)
        }
        val display = service.resources.displayMetrics
        return PaneRect(0, 0, display.widthPixels, display.heightPixels)
    }

    private fun dismissFloatingWindow(
        windowId: Int,
        bounds: PaneRect,
        isPictureInPicture: Boolean,
        screenRect: PaneRect,
        userInitiated: Boolean,
    ) {
        if (PaneClose.click(service, bounds, windowId)) {
            recheckForeground()
            return
        }
        if (!isPictureInPicture) return
        if (!panes.consumePipGestureAttempt(windowId, force = userInitiated)) return
        val shown = overlay ?: return
        shown.setWindowTouchThrough(windowId, true)
        var restored = false
        val restore = Runnable {
            if (restored) return@Runnable
            restored = true
            if (!stopped) {
                overlay?.setWindowTouchThrough(windowId, false)
                recheckForeground()
            }
        }
        main.postDelayed(restore, PIP_GESTURE_RESTORE_MS)
        val started = PaneClose.dismissPipByDrag(service, bounds, screenRect, main) {
            main.removeCallbacks(restore)
            restore.run()
        }
        if (!started) {
            main.removeCallbacks(restore)
            restore.run()
        }
    }

    internal companion object {
        private const val TAG = "LockinEnforcer"
        private const val FOLLOW_UP_MS = 400L
        private const val DISMISS_HOME_RETRY_MS = 320L
        private const val DISMISS_HOME_TRIES = 4
        private const val PIP_GESTURE_RESTORE_MS = 650L
        private const val RECENTS_PREFS = "lockin_recents"
        private const val LAST_FOREGROUND_APP = "last_foreground_app"
        private const val CHANNEL_WARN = "rule_warnings"
        private val live = AtomicReference<ForegroundEnforcer?>(null)

        fun noteNightPass(endsAtUnixMs: Long) {
            val enforcer = live.get() ?: return
            enforcer.notePass(endsAtUnixMs)
            refreshNetworkRulesAsync(enforcer.service)
        }

        /** True when [packageName] is currently the active foreground app. */
        fun isForeground(packageName: String): Boolean {
            if (packageName.isEmpty()) return false
            val enforcer = live.get() ?: return false
            if (enforcer.coveredPackage == packageName) return true
            return runCatching {
                enforcer.service.rootInActiveWindow?.packageName?.toString() == packageName
            }.getOrDefault(false)
        }

        /** Re-read the foreground window and VPN rules after a signal fact changes. */
        fun reconsider() {
            val enforcer = live.get() ?: return
            enforcer.recheckForeground()
            refreshNetworkRulesAsync(enforcer.service)
        }

        fun deliverInstall(context: Context, app: InstalledApp) {
            val enforcer = live.get()
            if (enforcer != null) {
                enforcer.onPackageAdded(app)
                return
            }
            InstallRegistry.acceptDetached(context, app)
        }
    }
}
