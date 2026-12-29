package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.graphics.Color
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.os.SystemClock
import android.util.Log
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityNodeInfo

/**
 * Draws lightweight, non-focusable, touch-consuming masks over specific in-app UI rectangles
 * (e.g., Instagram's Reels tab, Explore tab, or Stories tray) while leaving the rest of the app
 * fully interactive.
 *
 * Must be called on the main thread.
 */
internal class SurfaceHideOverlay(
    private val service: AccessibilityService,
) {
    private val windowManager: WindowManager? =
        service.getSystemService(WindowManager::class.java)
    private val masks = mutableListOf<MaskEntry>()
    private var currentRects: List<PaneRect> = emptyList()
    private var nudgeFirstSeenMs: Long = 0L
    private var lastNudgeAtMs: Long = 0L
    private var consecutiveNudges: Int = 0

    private data class MaskEntry(
        val view: View,
        val params: WindowManager.LayoutParams,
    )

    fun show(
        rects: List<PaneRect>,
        nudgeScroll: Boolean = false,
        nudgeScrollContainer: PaneRect? = null,
    ) {
        val valid = rects.filter { it.width > 0 && it.height > 0 }
        if (valid.isEmpty()) {
            clear()
            return
        }
        if (nudgeScroll) {
            maybeNudgeScrollPast(valid, nudgeScrollContainer)
        } else {
            resetNudge()
        }
        if (valid == currentRects) return
        val wm = windowManager ?: return
        val density = service.resources.displayMetrics.density

        // Trim extra masks
        while (masks.size > valid.size) {
            val removed = masks.removeAt(masks.lastIndex)
            runCatching { wm.removeViewImmediate(removed.view) }
        }

        // Update existing or add new masks
        for (index in valid.indices) {
            val rect = valid[index]
            if (index < masks.size) {
                val entry = masks[index]
                entry.params.x = rect.left
                entry.params.y = rect.top
                entry.params.width = rect.width
                entry.params.height = rect.height
                runCatching { wm.updateViewLayout(entry.view, entry.params) }
                    .onFailure { Log.w(TAG, "updateViewLayout failed for mask $index", it) }
            } else {
                val view = View(service).apply {
                    background = GradientDrawable().apply {
                        setColor(Color.parseColor("#FA121214"))
                        cornerRadius = 8f * density
                        setStroke((1f * density).toInt().coerceAtLeast(1), Color.parseColor("#22FFFFFF"))
                    }
                    contentDescription = "Hidden by Lock-In"
                    isClickable = true
                    isFocusable = false
                }
                val params = WindowManager.LayoutParams(
                    rect.width,
                    rect.height,
                    rect.left,
                    rect.top,
                    WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                        WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                        WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                    PixelFormat.TRANSLUCENT,
                ).apply {
                    gravity = Gravity.TOP or Gravity.START
                }
                runCatching { wm.addView(view, params) }
                    .onSuccess { masks.add(MaskEntry(view, params)) }
                    .onFailure { Log.w(TAG, "addView failed for mask $index", it) }
            }
        }
        currentRects = valid
    }

    fun clear() {
        resetNudge()
        if (masks.isEmpty() && currentRects.isEmpty()) return
        val wm = windowManager
        for (entry in masks) {
            runCatching { wm?.removeViewImmediate(entry.view) }
        }
        masks.clear()
        currentRects = emptyList()
    }

    private fun resetNudge() {
        nudgeFirstSeenMs = 0L
        consecutiveNudges = 0
    }

    /**
     * Option A inline element blocking: while the mask covers a lingering feed card (e.g.,
     * Instagram Home Reels or YouTube Shorts shelf), gently scroll the enclosing scrollable
     * container past it after a brief settle window, with cooldown + max-nudge protection.
     */
    private fun maybeNudgeScrollPast(rects: List<PaneRect>, container: PaneRect?) {
        val now = SystemClock.uptimeMillis()
        if (nudgeFirstSeenMs == 0L) {
            nudgeFirstSeenMs = now
            return
        }
        if (now - nudgeFirstSeenMs < NUDGE_LINGER_MS) return
        if (lastNudgeAtMs > 0L && now - lastNudgeAtMs < NUDGE_COOLDOWN_MS) return
        if (consecutiveNudges >= MAX_CONSECUTIVE_NUDGES) return

        val scrolled = scrollEnclosingContainer(container) || dispatchNudgeSwipe(rects.first(), container)
        if (scrolled) {
            lastNudgeAtMs = now
            consecutiveNudges += 1
            Log.i(TAG, "nudged scrollable feed past masked inline element (nudge $consecutiveNudges/$MAX_CONSECUTIVE_NUDGES)")
        }
    }

    private fun scrollEnclosingContainer(container: PaneRect?): Boolean {
        val root = service.rootInActiveWindow ?: return false
        val stack = ArrayDeque<AccessibilityNodeInfo>()
        stack.addLast(root)
        val rect = Rect()
        var visited = 0
        while (stack.isNotEmpty() && visited < 200) {
            val node = stack.removeLast()
            visited += 1
            if (node.isScrollable && node.isVisibleToUser) {
                if (container == null) {
                    if (runCatching { node.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) }
                            .getOrDefault(false)
                    ) {
                        return true
                    }
                } else {
                    node.getBoundsInScreen(rect)
                    val overlaps = rect.right > container.left && rect.left < container.right &&
                        rect.bottom > container.top && rect.top < container.bottom
                    if (overlaps &&
                        runCatching { node.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) }
                            .getOrDefault(false)
                    ) {
                        return true
                    }
                }
            }
            for (i in 0 until node.childCount) {
                node.getChild(i)?.let { stack.addLast(it) }
            }
        }
        return false
    }

    private fun dispatchNudgeSwipe(target: PaneRect, container: PaneRect?): Boolean {
        val metrics = service.resources.displayMetrics
        val cx = ((container?.left ?: 0) + (container?.right ?: metrics.widthPixels)) / 2f
        val startY = (target.bottom.coerceAtMost((container?.bottom ?: metrics.heightPixels) - 40))
            .coerceAtLeast(metrics.heightPixels / 3)
            .toFloat()
        val endY = (startY - (target.height.coerceIn(250, metrics.heightPixels / 2))).coerceAtLeast(120f)
        if (startY <= endY + 40f) return false
        val path = Path().apply {
            moveTo(cx, startY)
            lineTo(cx, endY)
        }
        val stroke = GestureDescription.StrokeDescription(path, 0L, 220L)
        return runCatching {
            service.dispatchGesture(GestureDescription.Builder().addStroke(stroke).build(), null, null)
        }.getOrDefault(false)
    }

    companion object {
        private const val TAG = "SurfaceHideOverlay"
        private const val NUDGE_LINGER_MS = 350L
        private const val NUDGE_COOLDOWN_MS = 1_200L
        private const val MAX_CONSECUTIVE_NUDGES = 2
    }
}
