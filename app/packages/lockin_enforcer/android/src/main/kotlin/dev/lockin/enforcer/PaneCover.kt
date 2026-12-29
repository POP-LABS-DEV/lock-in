package dev.lockin.enforcer

/** A window rectangle in screen pixels. */
internal data class PaneRect(
    val left: Int,
    val top: Int,
    val right: Int,
    val bottom: Int,
) {
    val width: Int get() = (right - left).coerceAtLeast(0)
    val height: Int get() = (bottom - top).coerceAtLeast(0)
}

internal data class VisiblePane(
    val windowId: Int,
    val packageName: String,
    val active: Boolean,
    val bounds: PaneRect,
    val activityClass: String? = null,
    val isPictureInPicture: Boolean = false,
    val floating: Boolean = false,
)

/** One cover, sized to the window it belongs to. */
internal data class CoverSlot(
    val windowId: Int,
    val packageName: String,
    val active: Boolean,
    val bounds: PaneRect,
    val copy: BlockCopy,
    val activityClass: String? = null,
    val isPictureInPicture: Boolean = false,
    val floating: Boolean = false,
)

internal data class PaneSettle(
    val covers: List<CoverSlot>,
    val closeIds: List<Int>,
)

/** How long to wait before the same window is asked to close again. */
internal const val CLOSE_AGAIN_MS = 1_500L

/** Maximum automatic drag-to-dismiss gestures tried for one PiP window id. */
internal const val MAX_PIP_GESTURE_TRIES = 2

/** Maximum automatic close retries for a floating window on a non-close block rule. */
internal const val MAX_FLOATING_AUTO_CLOSE_TRIES = 3

internal fun rectsOverlap(a: PaneRect, b: PaneRect): Boolean =
    a.width > 0 && a.height > 0 && b.width > 0 && b.height > 0 &&
        a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom

/**
 * True when a window is a floating window (Picture-in-Picture, freeform/popout, or bubble)
 * rather than a fullscreen app or a docked split-screen pane.
 */
internal fun isFloatingWindow(
    bounds: PaneRect,
    screen: PaneRect,
    isPictureInPicture: Boolean,
    hasSplitDivider: Boolean = false,
    overlapsOtherWindow: Boolean = false,
    otherWindowVisible: Boolean = false,
): Boolean {
    if (isPictureInPicture) return true
    if (screen.width <= 0 || screen.height <= 0) return false
    if (bleedToScreen(bounds, screen) == screen) return false
    if (hasSplitDivider && !overlapsOtherWindow) return false
    return overlapsOtherWindow || (otherWindowVisible && !hasSplitDivider)
}

/**
 * A first sight always tries. A later try waits [CLOSE_AGAIN_MS], including our own
 * follow-up. A window event is not required: sitting on the blocked app must still close it.
 * [lastAtMs] of 0 means this window has not been asked yet.
 */
internal fun closeDue(lastAtMs: Long, nowMs: Long): Boolean {
    if (lastAtMs <= 0L) return true
    return nowMs - lastAtMs >= CLOSE_AGAIN_MS
}

/** System bars inset a full-screen window by less than this. A real split pane is farther in. */
internal const val COVER_BLEED_PX = 240

/** A near-fullscreen pane covers the whole display. Split panes and PiP stay on their rectangle. */
internal fun bleedToScreen(pane: PaneRect, screen: PaneRect, slop: Int = COVER_BLEED_PX): PaneRect {
    if (screen.width <= 0 || screen.height <= 0) return pane
    val inset = pane.left - screen.left <= slop &&
        pane.top - screen.top <= slop &&
        screen.right - pane.right <= slop &&
        screen.bottom - pane.bottom <= slop
    val mostly = pane.width * 2 > screen.width && pane.height * 2 > screen.height
    return if (inset && mostly) screen else pane
}

/**
 * Home leaves a fullscreen app even when the cover has taken the active window.
 * Floating windows (PiP, freeform, bubbles) remain over the home screen, so Home
 * does not dismiss them; they must be closed via pane/window controls instead.
 */
internal fun closeLeavesTheApp(
    active: Boolean,
    bounds: PaneRect,
    screen: PaneRect,
    floating: Boolean = false,
): Boolean {
    if (floating) return false
    return active || bleedToScreen(bounds, screen) == screen
}

/**
 * A recents card cover stays only while Overview is up.
 * A real app in front drops it, including when the active root is empty, systemui,
 * or Lock-In itself during a transition. That focus is the cover, not the app.
 */
internal fun keepRecentsCover(
    activePackage: String,
    activeIsHome: Boolean,
    overview: Boolean,
    selfPackage: String = "",
    appInFront: Boolean = false,
): Boolean {
    val selfFocused = selfPackage.isNotEmpty() && activePackage == selfPackage
    val transitional = activePackage.isEmpty() ||
        activePackage == "com.android.systemui" ||
        selfFocused
    if (transitional) {
        if (appInFront) return false
        return overview
    }
    if (!activeIsHome) return false
    return overview
}

/** True when some other real app window is on screen (not home, systemui, or Lock-In). */
internal fun realAppInFront(
    packages: Collection<String>,
    selfPackage: String,
    isHome: (String) -> Boolean,
): Boolean = packages.any { pkg ->
    pkg.isNotEmpty() &&
        pkg != selfPackage &&
        pkg != "com.android.systemui" &&
        !isHome(pkg)
}

/**
 * Full-screen block covers use the display. A floating window (PiP, freeform, bubble)
 * or a second visible window (another app, the home launcher, or Lock-In) keeps its own
 * rectangle (bleeding to the display only if the pane itself is already near-fullscreen).
 * Recents cards stay card-sized.
 */
internal fun coverBoundsFor(
    origin: String,
    pane: PaneRect,
    screen: PaneRect,
    blockedIsForeground: Boolean,
    anotherAppVisible: Boolean,
    floating: Boolean = false,
): PaneRect {
    if (origin == "RecentsCard") return pane
    if (floating) return pane
    if (anotherAppVisible) return bleedToScreen(pane, screen)
    if (blockedIsForeground && screen.width > 0 && screen.height > 0) {
        return screen
    }
    return pane
}

/**
 * Self-package focus and an empty window dump are not "the user left".
 * Release only when a different app is confirmed in front and the latched package
 * is missing from a non-empty window set.
 */
internal fun shouldReleaseLatch(
    latchedPackage: String,
    observedForeground: String,
    visiblePackages: Set<String>,
    currentForeground: String,
    selfPackage: String,
): Boolean {
    if (latchedPackage.isEmpty() || visiblePackages.isEmpty()) return false
    if (latchedPackage in visiblePackages) return false
    if (!confirmedOtherForeground(observedForeground, latchedPackage, selfPackage)) return false
    if (confirmedOtherForeground(currentForeground, latchedPackage, selfPackage)) return true
    // When our own fullscreen block overlay still holds focus after GLOBAL_ACTION_HOME,
    // rootInActiveWindow reports selfPackage while VisiblePanes already shows the launcher
    // (or another app) underneath and no longer contains latchedPackage.
    return selfPackage.isNotEmpty() &&
        currentForeground == selfPackage &&
        observedForeground in visiblePackages
}

internal const val SYSTEM_UI = "com.android.systemui"

internal fun confirmedOtherForeground(
    packageName: String,
    latchedPackage: String,
    selfPackage: String,
): Boolean {
    if (packageName.isEmpty() || packageName == latchedPackage) return false
    if (selfPackage.isNotEmpty() && packageName == selfPackage) return false
    if (packageName == SYSTEM_UI) return false
    return true
}

/**
 * The shade and the fingerprint sheet hide the blocked app. Keep that cover
 * until a real window is back. A new block, such as a quick-settings tile, replaces it.
 */
internal fun preserveCoversOnSystemUi(
    merged: List<CoverSlot>,
    currentCovers: List<CoverSlot>,
    visiblePackages: Collection<String>,
    activePackage: String,
    eventPackage: String,
): List<CoverSlot> {
    if (merged.isNotEmpty()) return merged
    val shade = activePackage == SYSTEM_UI || eventPackage == SYSTEM_UI
    if (!shade) return merged
    if (visiblePackages.any { it.isNotEmpty() && it != SYSTEM_UI }) return merged
    val kept = currentCovers.filter { it.copy.origin != "RecentsCard" }
    return kept.ifEmpty { merged }
}

/**
 * Window-eval covers win on the same window/package. Screen-watch covers stay while that
 * package is still visible, or while it remains latched. ScreenCapture releases that latch
 * only after a sustained foreground change confirms the package is no longer visible.
 */
internal fun mergeScreenCovers(
    windowCovers: List<CoverSlot>,
    screenCovers: List<CoverSlot>,
    visiblePackages: Set<String>,
    activePackage: String,
    latchedPackage: String,
): List<CoverSlot> {
    val recentsHosts = screenCovers
        .filter { it.copy.origin == "RecentsCard" }
        .map { it.packageName }
        .toSet()
    // A Recents card is hosted by the launcher, but represents the source app only.
    // A package-wide launcher cover would otherwise replace the card-sized cover.
    val effectiveWindowCovers = windowCovers.filterNot { it.packageName in recentsHosts }
    val windowIds = effectiveWindowCovers.map { it.windowId }.toSet()
    val windowPackages = effectiveWindowCovers.map { it.packageName }.toSet()
    // RecentsCard slots are owned by BlockOverlay.resolveRecentsSlots / showRecentsCard.
    // Keeping them here resurrects covers via place() while the launcher stays visible.
    val kept = screenCovers.filter { slot ->
        slot.copy.origin != "RecentsCard" &&
            slot.windowId !in windowIds &&
            slot.packageName !in windowPackages &&
            (
                slot.packageName in visiblePackages || slot.packageName == latchedPackage
            )
    }
    return effectiveWindowCovers + kept
}

/**
 * Close rules always try to dismiss the window. Hard blocks on floating windows (PiP,
 * freeform, bubbles) also attempt to dismiss the floating window outright so it does
 * not linger over the home screen or another app. Friction/warn blocks keep their cover.
 */
internal fun shouldDismissPane(pane: VisiblePane, copy: BlockCopy): Boolean =
    copy.dismiss || ((pane.floating || pane.isPictureInPicture) && !copy.isFriction && !copy.isWarn)

/**
 * Cover every blocked window on this pass, including one this pass is trying to close.
 * Taking the cover down while Home is in flight leaves the app visible.
 */
internal fun settlePanes(
    visible: List<VisiblePane>,
    blocked: Map<Int, BlockCopy>,
    tryClose: Set<Int>,
): PaneSettle {
    val covers = mutableListOf<CoverSlot>()
    val closeIds = mutableListOf<Int>()
    for (pane in visible) {
        val copy = blocked[pane.windowId] ?: continue
        if (shouldDismissPane(pane, copy) && pane.windowId in tryClose) closeIds += pane.windowId
        covers += CoverSlot(
            windowId = pane.windowId,
            packageName = pane.packageName,
            active = pane.active,
            bounds = pane.bounds,
            copy = copy,
            activityClass = pane.activityClass,
            isPictureInPicture = pane.isPictureInPicture,
            floating = pane.floating,
        )
    }
    return PaneSettle(covers, closeIds)
}

internal fun isPaneCloseLabel(raw: String): Boolean {
    val label = raw.trim().lowercase()
    return label == "close" ||
        label == "close app" ||
        label == "close window" ||
        label == "close floating window" ||
        label == "close popup" ||
        label == "close pop-up" ||
        label == "close player" ||
        label == "close bubble" ||
        label == "dismiss" ||
        label == "dismiss picture-in-picture" ||
        label == "close picture-in-picture" ||
        label == "close pip" ||
        label == "exit picture-in-picture" ||
        label == "exit pip"
}

internal fun isPaneCloseViewId(raw: String, systemWindow: Boolean): Boolean {
    val id = raw.trim().lowercase().substringAfterLast('/')
    if (id.isEmpty()) return false
    if (systemWindow && id == "dismiss") return true
    return id == "close_window" ||
        id == "close_button" ||
        id == "pip_close" ||
        id == "btn_close" ||
        id == "button_close"
}

/** Coordinates for dragging a Picture-in-Picture window to the bottom-center dismiss target. */
internal data class PipDismissGesture(
    val startX: Float,
    val startY: Float,
    val endX: Float,
    val endY: Float,
)

internal fun pipDismissGesture(
    pane: PaneRect,
    screen: PaneRect,
    bottomMarginPx: Int,
): PipDismissGesture? {
    if (pane.width < 2 || pane.height < 2 || screen.width < 2 || screen.height < 2) return null
    val visibleLeft = pane.left.coerceIn(screen.left + 1, screen.right - 1)
    val visibleRight = pane.right.coerceIn(screen.left + 1, screen.right - 1)
    val visibleTop = pane.top.coerceIn(screen.top + 1, screen.bottom - 1)
    val visibleBottom = pane.bottom.coerceIn(screen.top + 1, screen.bottom - 1)
    val startX = (visibleLeft + visibleRight) / 2f
    val startY = (visibleTop + visibleBottom) / 2f
    val endX = (screen.left + screen.right) / 2f
    val endY = (screen.bottom - bottomMarginPx).coerceIn(screen.top + 1, screen.bottom - 1).toFloat()
    return PipDismissGesture(startX = startX, startY = startY, endX = endX, endY = endY)
}

/** A system caption sits just outside the app rectangle. [slop] is that margin, in pixels. */
internal class PaneSession {
    private val tried = HashMap<Int, Long>()
    private val autoCloseTries = HashMap<Int, Int>()
    private val pipGestureTries = HashMap<Int, Int>()

    fun plan(
        windows: List<AppWindow>,
        blocked: Map<Int, BlockCopy>,
        nowMs: Long,
    ): PaneSettle {
        synchronized(tried) {
            val liveIds = windows.map { it.windowId }.toSet()
            tried.keys.retainAll(liveIds)
            autoCloseTries.keys.retainAll(liveIds)
            pipGestureTries.keys.retainAll(liveIds)
            val panesById = windows.associate { it.windowId to it.visible() }
            val tryClose = mutableSetOf<Int>()
            for ((id, copy) in blocked) {
                val pane = panesById[id] ?: continue
                if (!shouldDismissPane(pane, copy)) continue
                if (!copy.dismiss && (autoCloseTries[id] ?: 0) >= MAX_FLOATING_AUTO_CLOSE_TRIES) continue
                if (closeDue(tried[id] ?: 0L, nowMs)) tryClose += id
            }
            return settlePanes(windows.map { it.visible() }, blocked, tryClose)
        }
    }

    fun markTried(ids: Collection<Int>, nowMs: Long) {
        synchronized(tried) {
            for (id in ids) {
                tried[id] = nowMs
                autoCloseTries[id] = (autoCloseTries[id] ?: 0) + 1
            }
        }
    }

    fun consumePipGestureAttempt(windowId: Int, force: Boolean = false): Boolean {
        synchronized(tried) {
            val used = pipGestureTries[windowId] ?: 0
            if (!force && used >= MAX_PIP_GESTURE_TRIES) return false
            pipGestureTries[windowId] = used + 1
            return true
        }
    }
}

internal fun closeControlServes(pane: PaneRect, control: PaneRect, slop: Int = 128): Boolean {
    val grown = PaneRect(
        pane.left - slop,
        pane.top - slop,
        pane.right + slop,
        pane.bottom + slop,
    )
    return grown.left < control.right &&
        control.left < grown.right &&
        grown.top < control.bottom &&
        control.top < grown.bottom
}
