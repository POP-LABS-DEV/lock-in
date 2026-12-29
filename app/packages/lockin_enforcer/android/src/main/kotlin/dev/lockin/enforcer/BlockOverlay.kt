package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.graphics.PixelFormat
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Choreographer
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout

/**
 * One cover per blocked window. Each cover is the size of that window and moves with it.
 * Touches outside a cover reach the other pane. If a second overlay token is refused,
 * the covers share one full-screen host that ignores touches on empty space.
 */
internal class BlockOverlay(
    private val service: AccessibilityService,
    private val actions: BlockActions,
    private val runContinue: (Runnable) -> Unit = { it.run() },
    private val onTarget: (String, String?) -> Unit = { _, _ -> },
    private val onBack: (CoverSlot) -> Unit = {},
    private val onRecentsDismissed: (String) -> Unit = {},
) {
    private val windowManager = service.getSystemService(WindowManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val faces = LinkedHashMap<Int, BlockFace>()
    private val noted = HashMap<String, Noted>()
    private val notedById = HashMap<Int, Noted>()
    private val gestureTouchThroughIds = HashSet<Int>()
    private val recentsBlocks = LinkedHashMap<String, RecentsEntry>()
    private val recentsLastBounds = HashMap<String, PaneRect>()
    private val recentsBaselineTop = HashMap<String, Int>()
    private val recentsLastWindowId = HashMap<String, Int>()
    /** Uptime ms when the card first went missing; 0 means currently visible. */
    private val recentsMissSince = HashMap<String, Long>()
    /** Packages covered this uptime tick; skip a remiss refresh on the same place(). */
    private val recentsJustPlaced = HashSet<String>()
    private var recentsLastContainers: List<PaneRect> = emptyList()
    private var recentsHostMissSince = 0L
    private var shown = emptyList<CoverSlot>()
    private var separate = true
    private var host: HoleFrame? = null
    private var recentsHost: FrameLayout? = null
    private var visible = false
    private var tracing = false
    private var closed = false
    private var interactive = true
    private val overlayLog = HashMap<Int, String>()

    private val traceFrame = Choreographer.FrameCallback {
        if (!shouldTrace()) {
            tracing = false
            return@FrameCallback
        }
        val onlyRecents = shown.all { it.copy.origin == "RecentsCard" } && recentsBlocks.isNotEmpty()
        if (!onlyRecents) {
            val liveWindows = VisiblePanes.capture(service, service.packageName, captureNodes = false)
            if (liveWindows.isNotEmpty()) {
                note(liveWindows)
            }
        }
        place(shown, refreshRecentsCards = true)
        if (shouldTrace()) {
            postTraceFrame()
        } else {
            tracing = false
        }
    }

    private fun postTraceFrame() {
        try {
            Choreographer.getInstance().postFrameCallback(traceFrame)
        } catch (_: RuntimeException) {
            main.postDelayed({ traceFrame.doFrame(0L) }, TRACE_FALLBACK_MS)
        }
    }

    private fun cancelTraceFrame() {
        try {
            Choreographer.getInstance().removeFrameCallback(traceFrame)
        } catch (_: RuntimeException) {
        }
    }

    fun inflate() = Unit

    fun trackedRecentsBounds(): Map<String, PaneRect> = HashMap(recentsLastBounds)

    fun hasRecentsBlock(sourcePackage: String): Boolean = sourcePackage in recentsBlocks

    fun recentsSourcePackages(): Set<String> = recentsBlocks.keys.toSet()

    fun clearRecents() {
        if (recentsBlocks.isEmpty() && shown.none { it.copy.origin == "RecentsCard" }) return
        clearRecentsState()
        place(shown.filterNot { it.copy.origin == "RecentsCard" }, refreshRecentsCards = false)
    }

    private fun clearRecentsState() {
        recentsBlocks.clear()
        recentsLastBounds.clear()
        recentsBaselineTop.clear()
        recentsLastWindowId.clear()
        recentsMissSince.clear()
        recentsJustPlaced.clear()
        recentsLastContainers = emptyList()
        recentsHostMissSince = 0L
        recentsHost?.visibility = View.GONE
    }

    private fun evictRecentsPackage(sourcePackage: String, dismissed: Boolean) {
        recentsBlocks.remove(sourcePackage)
        recentsLastBounds.remove(sourcePackage)
        recentsBaselineTop.remove(sourcePackage)
        recentsLastWindowId.remove(sourcePackage)
        recentsMissSince.remove(sourcePackage)
        recentsJustPlaced.remove(sourcePackage)
        // Only swipe-dismiss / settled container drop clears pendingBlocks.
        if (dismissed) onRecentsDismissed(sourcePackage)
    }

    fun note(windows: List<AppWindow>) {
        val seenPackages = windows.map { it.packageName }.toSet()
        val seenIds = windows.map { it.windowId }.toSet()
        noted.keys.retainAll(seenPackages)
        notedById.keys.retainAll(seenIds)
        for (window in windows) {
            val entry = Noted(
                windowId = window.windowId,
                bounds = window.bounds,
                active = window.active,
                activityClass = window.activityClass,
                isPictureInPicture = window.isPictureInPicture,
                floating = window.floating,
                otherWindowVisible = window.otherWindowVisible,
            )
            notedById[window.windowId] = entry
            val current = noted[window.packageName]
            val preferNext = current == null ||
                (current.floating && !entry.floating) ||
                (current.floating == entry.floating && (entry.active || !current.active))
            if (preferNext) {
                noted[window.packageName] = entry
            }
        }
    }

    /** Temporarily passes touches through one cover (while keeping it opaque) during a PiP dismiss gesture. */
    fun setWindowTouchThrough(windowId: Int, enabled: Boolean) {
        val changed = if (enabled) gestureTouchThroughIds.add(windowId) else gestureTouchThroughIds.remove(windowId)
        if (!changed) return
        val face = faces[windowId] ?: return
        val slot = shown.firstOrNull { it.windowId == windowId } ?: return
        face.setPassThrough(enabled)
        fit(face, slot.bounds, recentsCard = slot.copy.origin == "RecentsCard")
    }

    fun place(slots: List<CoverSlot>, refreshRecentsCards: Boolean = true) {
        // Screen-watch scoring can take seconds. Rebind its result to the latest window
        // bounds so a swipe, resize, or rotation cannot leave a cover at the shot-time rect.
        val incomingRecents = HashSet<String>()
        for (slot in slots) {
            if (slot.copy.origin == "RecentsCard" && slot.copy.appId.isNotEmpty()) {
                incomingRecents += slot.copy.appId
                recentsBlocks[slot.copy.appId] = RecentsEntry(
                    hostPackage = slot.packageName,
                    sourcePackage = slot.copy.appId,
                    copy = slot.copy,
                )
                if (!refreshRecentsCards || slot.copy.appId !in recentsLastBounds) {
                    recentsLastBounds[slot.copy.appId] = slot.bounds
                }
            }
        }
        // A card just placed by considerRecents/showRecentsCard must not be remissed by the
        // same-tick ForegroundEnforcer place(merged, refresh=true) during zoom-out.
        val skipRefreshForJustPlaced = refreshRecentsCards &&
            recentsJustPlaced.isNotEmpty() &&
            incomingRecents.isEmpty() &&
            slots.none { it.copy.origin == "RecentsCard" }
        val baseSlots = slots
            .filterNot { it.copy.origin == "RecentsCard" }
            .map(::currentBounds)
            .map(::expandFullscreen)
        val recentsSlots = when {
            !refreshRecentsCards -> slots.filter { it.copy.origin == "RecentsCard" }
            skipRefreshForJustPlaced -> holdInteriorRecentsSlots(
                service.resources.displayMetrics.widthPixels,
            ).ifEmpty {
                resolveRecentsSlots(skipMissFor = recentsJustPlaced.toSet())
            }
            else -> resolveRecentsSlots()
        }
        if (incomingRecents.isEmpty()) {
            recentsJustPlaced.clear()
        }
        val currentSlots = baseSlots + recentsSlots
        shown = currentSlots
        val wanted = currentSlots.map { it.windowId }.toSet()
        gestureTouchThroughIds.retainAll(wanted)
        for (id in faces.keys.toList()) {
            if (id !in wanted) {
                faces.remove(id)?.drop()
                overlayLog.remove(id)
            }
        }
        for (slot in currentSlots) {
            val face = faces.getOrPut(slot.windowId) { newFace() }
            face.setPassThrough(slot.windowId in gestureTouchThroughIds)
            face.show(slot)
            logFrame(slot)
            if (!fit(face, slot.bounds, recentsCard = slot.copy.origin == "RecentsCard")) return
        }
        val hostView = host
        if (hostView != null) {
            hostView.visibility = if (faces.values.any { !it.windowed && it.root.parent === hostView }) {
                View.VISIBLE
            } else {
                View.GONE
            }
        }
        val recentsHostView = recentsHost
        if (recentsHostView != null) {
            recentsHostView.visibility = if (recentsSlots.isNotEmpty()) View.VISIBLE else View.GONE
        }
        logVisible(currentSlots.isNotEmpty())
        syncTracing()
    }

    private fun resolveRecentsSlots(skipMissFor: Set<String> = emptySet()): List<CoverSlot> {
        if (recentsBlocks.isEmpty()) return emptyList()
        val now = SystemClock.uptimeMillis()
        val hosts = recentsBlocks.values.map { it.hostPackage }.toSet()
        val targets = recentsBlocks.keys.toSet()
        val snap = RecentsCardFinder.snapshot(
            service = service,
            homePackages = hosts,
            packages = targets,
            preferredPackages = emptySet(),
            previousBounds = recentsLastBounds,
            verbose = false,
            previousTaskContainers = recentsLastContainers,
            allowPreferredCenter = false,
        )
        val display = service.resources.displayMetrics
        val displayWidth = display.widthPixels
        val displayHeight = display.heightPixels
        if (!snap.inRecents) {
            val hostStillVisible = hosts.any { it in noted.keys }
            if (recentsHostMissSince == 0L) recentsHostMissSince = now
            val hostMissExpired = recentsMissExpired(recentsHostMissSince, now, RECENTS_MISS_GRACE_MS)
            if (!hostStillVisible || hostMissExpired) {
                // Host left without a confirmed card swipe-dismiss: drop covers only.
                clearRecentsState()
                return emptyList()
            }
            return holdInteriorRecentsSlots(displayWidth)
        }
        val prevContainerCount = recentsLastContainers.size
        recentsLastContainers = snap.taskContainers
        recentsHostMissSince = 0L
        val resolved = mutableListOf<CoverSlot>()
        val toEvict = mutableListOf<Pair<String, Boolean>>()
        val dismissUpThresholdPx = (displayHeight * DISMISS_UP_PERCENT) / 100
        for ((sourcePackage, entry) in recentsBlocks) {
            val card = snap.cards.firstOrNull { it.sourcePackage == sourcePackage }
            if (card != null) {
                val baselineTop = recentsBaselineTop.getOrPut(sourcePackage) { card.bounds.top }
                // If the user swiped the card sharply upward past the dismiss threshold, evict it.
                if (displayHeight > 0 &&
                    (baselineTop - card.bounds.top > dismissUpThresholdPx || card.bounds.bottom <= TOP_DISMISS_PX)
                ) {
                    toEvict += sourcePackage to true
                    continue
                }
                recentsLastBounds[sourcePackage] = card.bounds
                recentsLastWindowId[sourcePackage] = card.windowId
                recentsMissSince[sourcePackage] = 0L
                resolved += CoverSlot(
                    windowId = card.slotId(displayWidth),
                    packageName = card.hostPackage,
                    active = true,
                    bounds = card.bounds,
                    copy = entry.copy,
                )
            } else if (sourcePackage in skipMissFor) {
                val lastBounds = recentsLastBounds[sourcePackage] ?: continue
                val lastWindowId = recentsLastWindowId[sourcePackage] ?: entry.hostPackage.hashCode()
                resolved += CoverSlot(
                    windowId = lastWindowId * 31 + sourcePackage.hashCode(),
                    packageName = entry.hostPackage,
                    active = true,
                    bounds = lastBounds,
                    copy = entry.copy,
                )
            } else {
                val missStarted = recentsMissSince[sourcePackage] ?: 0L
                if (missStarted == 0L) recentsMissSince[sourcePackage] = now
                val firstMissAt = recentsMissSince[sourcePackage] ?: now
                val missExpired = recentsMissExpired(firstMissAt, now, RECENTS_MISS_GRACE_MS)
                val lastBounds = recentsLastBounds[sourcePackage]
                val lastWindowId = recentsLastWindowId[sourcePackage] ?: entry.hostPackage.hashCode()
                val interior = lastBounds != null &&
                    lastBounds.left > EDGE_HOLD_PX &&
                    (displayWidth <= 0 || lastBounds.right < displayWidth - EDGE_HOLD_PX)
                val containerDropped = prevContainerCount > 0 && snap.taskContainers.size < prevContainerCount
                when {
                    // Settled container drop after grace: confirmed swipe-dismiss of the card.
                    containerDropped && interior && missExpired -> {
                        toEvict += sourcePackage to true
                    }
                    lastBounds != null && interior && !missExpired -> {
                        resolved += CoverSlot(
                            windowId = lastWindowId * 31 + sourcePackage.hashCode(),
                            packageName = entry.hostPackage,
                            active = true,
                            bounds = lastBounds,
                            copy = entry.copy,
                        )
                    }
                    missExpired -> {
                        // Gone without confirmed dismiss: drop cover, keep pendingBlocks.
                        toEvict += sourcePackage to false
                    }
                }
            }
        }
        for ((pkg, dismissed) in toEvict) {
            evictRecentsPackage(pkg, dismissed = dismissed)
        }
        return resolved
    }

    private fun holdInteriorRecentsSlots(displayWidth: Int): List<CoverSlot> {
        val held = mutableListOf<CoverSlot>()
        for ((sourcePackage, entry) in recentsBlocks) {
            val lastBounds = recentsLastBounds[sourcePackage] ?: continue
            val interior = lastBounds.left > EDGE_HOLD_PX &&
                (displayWidth <= 0 || lastBounds.right < displayWidth - EDGE_HOLD_PX)
            if (!interior) continue
            val lastWindowId = recentsLastWindowId[sourcePackage] ?: entry.hostPackage.hashCode()
            held += CoverSlot(
                windowId = lastWindowId * 31 + sourcePackage.hashCode(),
                packageName = entry.hostPackage,
                active = true,
                bounds = lastBounds,
                copy = entry.copy,
            )
        }
        return held
    }

    private fun shouldTrace(): Boolean {
        if (closed || !interactive || (shown.isEmpty() && recentsBlocks.isEmpty())) return false
        if (recentsBlocks.isNotEmpty()) return true
        val full = fullScreen()
        return shown.any { slot ->
            slot.copy.origin == "RecentsCard" || slot.bounds != full
        }
    }

    fun setInteractive(value: Boolean) {
        interactive = value
        if (!value) syncTracing()
        // A fresh foreground read on wake will place the current covers and resume tracing.
    }

    private fun syncTracing() {
        if (shouldTrace()) {
            if (!tracing) {
                tracing = true
                cancelTraceFrame()
                postTraceFrame()
            }
        } else if (tracing) {
            tracing = false
            cancelTraceFrame()
        }
    }

    /** Covers currently on screen (window + screen-watch). */
    fun currentCovers(): List<CoverSlot> = shown

    /** Screen-watch covers only (`BlockCopy.origin == "Screen"`). */
    fun screenCovers(): List<CoverSlot> = shown.filter {
        it.copy.origin == "Screen" || it.copy.origin == "RecentsCard"
    }

    fun showPackage(packageName: String, bounds: PaneRect?, copy: BlockCopy) {
        if (closed) return
        val known = noted[packageName]
        val shownCopy = if (copy.origin == "RecentsCard") copy.copy(origin = "Screen") else copy
        // Prefer the current accessibility window over bounds captured with an older
        // screenshot. A missing window uses the display, never a leftover Recents card rect.
        val raw = known?.bounds ?: bounds
        val screen = displayBounds()
        val isFloating = known?.floating == true || known?.isPictureInPicture == true
        val another = known?.otherWindowVisible == true || anotherWindowVisible(packageName)
        val foreground = known?.active ?: true
        val rect = coverBoundsFor(
            origin = shownCopy.origin,
            pane = raw ?: screen,
            screen = screen,
            blockedIsForeground = foreground || !another,
            anotherAppVisible = another,
            floating = isFloating,
        )
        val id = when {
            known != null -> known.windowId
            else -> packageName.hashCode()
        }
        val slot = CoverSlot(
            windowId = id,
            packageName = packageName,
            active = known?.active == true || known == null,
            bounds = rect,
            copy = shownCopy,
            activityClass = known?.activityClass,
            isPictureInPicture = known?.isPictureInPicture == true,
            floating = isFloating,
        )
        val next = shown.filterNot { it.windowId == id || it.packageName == packageName } + slot
        place(next)
    }

    /** Cover only the app's task-card rectangle; the launcher remains usable outside it. */
    fun showRecentsCard(card: RecentsCard, sourcePackage: String, copy: BlockCopy) {
        if (closed) return
        val cardCopy = copy.copy(
            origin = "RecentsCard",
            appId = sourcePackage,
            choices = emptyList(),
        )
        recentsBlocks[sourcePackage] = RecentsEntry(
            hostPackage = card.hostPackage,
            sourcePackage = sourcePackage,
            copy = cardCopy,
        )
        recentsLastBounds[sourcePackage] = card.bounds
        recentsBaselineTop[sourcePackage] = card.bounds.top
        recentsLastWindowId[sourcePackage] = card.windowId
        recentsMissSince[sourcePackage] = 0L
        recentsHostMissSince = 0L
        recentsJustPlaced.add(sourcePackage)
        // Seed container count so a later task-count drop can be treated as dismiss.
        val containers = RecentsCardFinder.snapshot(
            service = service,
            homePackages = setOf(card.hostPackage),
            packages = setOf(sourcePackage),
            preferredPackages = emptySet(),
            previousBounds = emptyMap(),
            verbose = false,
            allowPreferredCenter = false,
        ).taskContainers
        if (containers.isNotEmpty()) {
            recentsLastContainers = containers
        }
        val slot = CoverSlot(
            windowId = card.slotId(service.resources.displayMetrics.widthPixels),
            packageName = card.hostPackage,
            active = true,
            bounds = card.bounds,
            copy = cardCopy,
        )
        val next = shown.filterNot {
            it.copy.origin == "RecentsCard" && (it.windowId == slot.windowId || it.copy.appId == sourcePackage)
        } + slot
        place(next, refreshRecentsCards = false)
        Log.i(
            "LockinScreen",
            "LOCKIN_RECENTS_CARD action=cover source=$sourcePackage host=${card.hostPackage} " +
                "window=${card.windowId} bounds=${card.bounds.left},${card.bounds.top}," +
                "${card.bounds.right},${card.bounds.bottom}",
        )
    }

    private fun currentBounds(slot: CoverSlot): CoverSlot {
        if (slot.copy.origin == "RecentsCard") return slot
        val current = notedById[slot.windowId] ?: noted[slot.packageName] ?: return slot
        return slot.copy(
            windowId = current.windowId,
            active = current.active,
            bounds = current.bounds,
            activityClass = current.activityClass ?: slot.activityClass,
            isPictureInPicture = current.isPictureInPicture,
            floating = current.floating,
        )
    }

    fun hidePackage(packageName: String) {
        evictRecentsPackage(packageName, dismissed = false)
        place(shown.filterNot { it.packageName == packageName || it.copy.appId == packageName })
    }

    /** Drops only fullscreen/window Screen covers for [packageName]; Recents card covers stay. */
    fun hideScreenOrigin(packageName: String) {
        if (packageName.isEmpty()) return
        place(
            shown.filterNot { slot ->
                slot.copy.origin != "RecentsCard" &&
                    (slot.packageName == packageName || slot.copy.appId == packageName)
            },
            refreshRecentsCards = false,
        )
    }

    fun hide() {
        tracing = false
        cancelTraceFrame()
        clearRecentsState()
        shown = emptyList()
        gestureTouchThroughIds.clear()
        for (face in faces.values) face.drop()
        faces.clear()
        host?.visibility = View.GONE
        recentsHost?.visibility = View.GONE
        overlayLog.clear()
        logVisible(false)
    }

    /** Hiding is reusable. Unbinding must also release the two WindowManager tokens. */
    fun close() {
        if (closed) return
        closed = true
        hide()
        main.removeCallbacksAndMessages(null)
        for (view in listOfNotNull(host, recentsHost)) {
            runCatching { windowManager.removeViewImmediate(view) }
                .onFailure { Log.w(TAG, "overlay host removal failed", it) }
        }
        host = null
        recentsHost = null
        noted.clear()
        notedById.clear()
        gestureTouchThroughIds.clear()
    }

    fun show(copy: BlockCopy) {
        showPackage("", fullScreen(), copy)
    }

    private fun fit(face: BlockFace, bounds: PaneRect, recentsCard: Boolean = false): Boolean {
        if (recentsCard) {
            val container = ensureRecentsHost()
            if (container != null) {
                face.reparent(container, bounds)
                return true
            }
        }
        if (!separate) {
            val hole = ensureHost() ?: return false
            face.reparent(hole, bounds)
            return true
        }
        if (face.attach(bounds)) return true
        if (faces.values.none { it.windowed }) return false
        separate = false
        val hole = ensureHost() ?: return false
        for (existing in faces.values) {
            val rect = if (existing === face) bounds else existing.currentBounds()
            existing.reparent(hole, rect)
        }
        return true
    }

    private fun ensureRecentsHost(): FrameLayout? {
        val existing = recentsHost
        if (existing != null) return existing
        val created = FrameLayout(service).apply {
            clipChildren = false
            clipToPadding = false
        }
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            // Card bounds from a11y are screen-absolute. Fitting system bars would
            // shift the host down (~status/cutout) and make covers sit too low.
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        return try {
            windowManager.addView(created, params)
            recentsHost = created
            created
        } catch (error: RuntimeException) {
            Log.w(TAG, "recents overlay host refused", error)
            null
        }
    }

    private fun ensureHost(): HoleFrame? {
        val existing = host
        if (existing != null) return existing
        val created = HoleFrame(service)
        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.MATCH_PARENT,
            WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
            PixelFormat.TRANSLUCENT,
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        }
        return try {
            windowManager.addView(created, params)
            host = created
            created
        } catch (error: RuntimeException) {
            Log.w(TAG, "overlay host refused", error)
            null
        }
    }

    private fun fullScreen(): PaneRect = displayBounds()

    private fun displayBounds(): PaneRect {
        val metrics = runCatching { windowManager.currentWindowMetrics.bounds }.getOrNull()
        if (metrics != null && metrics.width() > 0 && metrics.height() > 0) {
            return PaneRect(metrics.left, metrics.top, metrics.right, metrics.bottom)
        }
        val display = service.resources.displayMetrics
        return PaneRect(0, 0, display.widthPixels, display.heightPixels)
    }

    /** Foreground app, alone on screen, covers the display. Split, floating, and PiP keep their pane. */
    private fun expandFullscreen(slot: CoverSlot): CoverSlot {
        if (slot.copy.origin == "RecentsCard") return slot
        val screen = displayBounds()
        val known = notedById[slot.windowId] ?: noted[slot.packageName]
        val isFloating = slot.floating || slot.isPictureInPicture ||
            known?.floating == true || known?.isPictureInPicture == true
        val another = known?.otherWindowVisible == true || anotherWindowVisible(slot.packageName)
        val bounds = coverBoundsFor(
            origin = slot.copy.origin,
            pane = slot.bounds,
            screen = screen,
            blockedIsForeground = slot.active || !another,
            anotherAppVisible = another,
            floating = isFloating,
        )
        return if (bounds == slot.bounds) slot else slot.copy(bounds = bounds)
    }

    private fun anotherWindowVisible(packageName: String): Boolean {
        for (pkg in noted.keys) {
            if (pkg == packageName || pkg.isEmpty() || pkg == SYSTEM_UI) continue
            return true
        }
        return false
    }

    private fun logFrame(slot: CoverSlot) {
        val frame = slot.bounds
        val line = "${frame.left},${frame.top},${frame.right},${frame.bottom}|${slot.copy.origin}|${slot.packageName}|1"
        if (overlayLog[slot.windowId] == line) return
        overlayLog[slot.windowId] = line
        Log.i(
            "LockinScreen",
            "LOCKIN_OVERLAY frame=${frame.left},${frame.top},${frame.right},${frame.bottom} " +
                "origin=${slot.copy.origin} app=${slot.packageName}",
        )
    }

    private fun newFace(): BlockFace = BlockFace(service, actions, runContinue, onTarget, onBack)

    private fun logVisible(now: Boolean) {
        if (now == visible) return
        visible = now
        Log.i("LockinScreen", "LOCKIN_OVERLAY visible=${if (now) 1 else 0}")
    }

    private data class Noted(
        val windowId: Int,
        val bounds: PaneRect,
        val active: Boolean,
        val activityClass: String?,
        val isPictureInPicture: Boolean,
        val floating: Boolean,
        val otherWindowVisible: Boolean,
    )

    private data class RecentsEntry(
        val hostPackage: String,
        val sourcePackage: String,
        val copy: BlockCopy,
    )

    private companion object {
        const val TAG = "LockinEnforcer"
        const val TRACE_FALLBACK_MS = 16L
        const val RECENTS_MISS_GRACE_MS = 350L
        const val EDGE_HOLD_PX = 24
        const val DISMISS_UP_PERCENT = 22
        const val TOP_DISMISS_PX = 160
    }
}

/** True once a Recents card has been missing longer than [graceMs]. */
internal fun recentsMissExpired(firstMissAtUptimeMs: Long, nowUptimeMs: Long, graceMs: Long): Boolean =
    firstMissAtUptimeMs > 0L && nowUptimeMs - firstMissAtUptimeMs >= graceMs

