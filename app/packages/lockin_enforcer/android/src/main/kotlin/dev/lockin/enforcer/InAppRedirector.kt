package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Intent
import android.graphics.Path
import android.net.Uri
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityNodeInfo
import dev.lockin.proto.builtin.v1.NavActionKind
import dev.lockin.proto.policy.v1.NavStep

/**
 * Navigates away from a blocked in-app surface without leaving the host app using the
 * pack's navigation graph ([NavStep]s: click view id, click content-desc, deep-link intent,
 * horizontal swipe, or BACK).
 *
 * Enforces a cooldown plus progress-aware hop & stall guards: multi-hop navigation (e.g.,
 * Comments -> Home -> DMs) succeeds as long as the active surface advances, while a stalled
 * modal falls back cleanly to a full [BlockOverlay].
 */
internal class InAppRedirector(
    private val nowUptimeMs: () -> Long = { SystemClock.uptimeMillis() },
) {
    enum class Result {
        /** A navigation step was dispatched (or is still within cooldown). */
        DISPATCHED,

        /** Redirect could not navigate or tripped the stall/hop guard; show full cover. */
        FALLBACK_TO_COVER,
    }

    private var lastKey: String = ""
    private var lastSurfaceKey: String = ""
    private var lastAttemptAtMs: Long = 0L
    private var windowStartAtMs: Long = 0L
    private var consecutiveAttempts: Int = 0
    private var stallsOnSurface: Int = 0

    fun reset() {
        lastKey = ""
        lastSurfaceKey = ""
        lastAttemptAtMs = 0L
        windowStartAtMs = 0L
        consecutiveAttempts = 0
        stallsOnSurface = 0
    }

    fun redirect(
        service: AccessibilityService,
        packageName: String,
        targetViewIds: List<String>,
        redirectBack: Boolean,
        flowId: String,
    ): Result = redirectWithPlan(
        service = service,
        packageName = packageName,
        navSteps = emptyList(),
        legacyViewIds = targetViewIds,
        redirectBack = redirectBack,
        activeSurfaceKey = "",
        flowId = flowId,
    )

    fun redirectWithPlan(
        service: AccessibilityService,
        packageName: String,
        navSteps: List<NavStep>,
        legacyViewIds: List<String>,
        redirectBack: Boolean,
        activeSurfaceKey: String,
        flowId: String,
    ): Result = evaluateProgress(
        packageName = packageName,
        flowId = flowId,
        activeSurfaceKey = activeSurfaceKey,
        multiHop = navSteps.isNotEmpty(),
    ) {
        val root = service.rootInActiveWindow
        var acted = false
        for (step in navSteps) {
            acted = executeStep(service, root, packageName, step)
            if (acted) break
        }
        if (!acted && legacyViewIds.isNotEmpty()) {
            acted = clickAnyTarget(root, legacyViewIds)
        }
        if (!acted && redirectBack) {
            acted = service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
        }
        if (acted) {
            runCatching {
                Log.i(
                    TAG,
                    "in-app redirect dispatched pkg=$packageName flow=$flowId surface=$activeSurfaceKey " +
                        "hop=$consecutiveAttempts/$MAX_HOPS stalls=$stallsOnSurface",
                )
            }
        } else {
            runCatching {
                Log.w(TAG, "in-app redirect found no target for $packageName|$flowId; falling back to cover")
            }
        }
        acted
    }

    /** Pure loop-guard helper exposed for JVM unit testing without Android framework mocks. */
    internal fun evaluateAttempt(
        packageName: String,
        flowId: String,
        performAction: () -> Boolean,
    ): Result = evaluateProgress(
        packageName = packageName,
        flowId = flowId,
        activeSurfaceKey = "",
        multiHop = false,
        performAction = performAction,
    )

    /** Progress-aware multi-hop guard exposed for JVM unit testing. */
    internal fun evaluateProgress(
        packageName: String,
        flowId: String,
        activeSurfaceKey: String,
        multiHop: Boolean,
        performAction: () -> Boolean,
    ): Result {
        val now = nowUptimeMs()
        val key = "$packageName|$flowId"
        if (key != lastKey || now - windowStartAtMs > LOOP_WINDOW_MS) {
            lastKey = key
            lastSurfaceKey = ""
            windowStartAtMs = now
            consecutiveAttempts = 0
            stallsOnSurface = 0
            lastAttemptAtMs = 0L
        }
        if (lastAttemptAtMs > 0L && now - lastAttemptAtMs < COOLDOWN_MS) {
            return Result.DISPATCHED
        }

        val maxAttempts = if (multiHop) MAX_HOPS else MAX_ATTEMPTS
        if (consecutiveAttempts >= maxAttempts) {
            runCatching {
                Log.w(TAG, "in-app redirect hop guard tripped for $key ($consecutiveAttempts/$maxAttempts)")
            }
            return Result.FALLBACK_TO_COVER
        }
        if (multiHop && activeSurfaceKey.isNotEmpty() && activeSurfaceKey == lastSurfaceKey) {
            if (stallsOnSurface >= MAX_STALLS_PER_SURFACE) {
                runCatching {
                    Log.w(TAG, "in-app redirect stall guard tripped on $activeSurfaceKey for $key")
                }
                return Result.FALLBACK_TO_COVER
            }
        }

        if (!performAction()) {
            return Result.FALLBACK_TO_COVER
        }

        if (activeSurfaceKey.isNotEmpty() && activeSurfaceKey == lastSurfaceKey) {
            stallsOnSurface += 1
        } else {
            lastSurfaceKey = activeSurfaceKey
            stallsOnSurface = 0
        }
        lastAttemptAtMs = now
        consecutiveAttempts += 1
        return Result.DISPATCHED
    }

    private fun executeStep(
        service: AccessibilityService,
        root: AccessibilityNodeInfo?,
        packageName: String,
        step: NavStep,
    ): Boolean = when (step.action) {
        NavActionKind.NAV_ACTION_KIND_CLICK_VIEW_ID -> clickAnyTarget(root, listOf(step.target))
        NavActionKind.NAV_ACTION_KIND_CLICK_CONTENT_DESC -> clickByContentDesc(root, step.target)
        NavActionKind.NAV_ACTION_KIND_BACK ->
            service.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
        NavActionKind.NAV_ACTION_KIND_DEEP_LINK -> launchDeepLink(service, packageName, step.target)
        NavActionKind.NAV_ACTION_KIND_SWIPE_LEFT -> dispatchHorizontalSwipe(service, left = true)
        NavActionKind.NAV_ACTION_KIND_SWIPE_RIGHT -> dispatchHorizontalSwipe(service, left = false)
        else -> false
    }

    private fun launchDeepLink(
        service: AccessibilityService,
        packageName: String,
        uriString: String,
    ): Boolean {
        if (uriString.isBlank() || packageName.isBlank()) return false
        return runCatching {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(uriString)).apply {
                setPackage(packageName)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            }
            service.startActivity(intent)
            true
        }.getOrDefault(false)
    }

    private fun dispatchHorizontalSwipe(service: AccessibilityService, left: Boolean): Boolean {
        val metrics = service.resources.displayMetrics
        val w = metrics.widthPixels.toFloat().coerceAtLeast(1f)
        val h = metrics.heightPixels.toFloat().coerceAtLeast(1f)
        val startX = if (left) w * 0.85f else w * 0.15f
        val endX = if (left) w * 0.15f else w * 0.85f
        val y = h * 0.5f
        val path = Path().apply {
            moveTo(startX, y)
            lineTo(endX, y)
        }
        val stroke = GestureDescription.StrokeDescription(path, 0L, 180L)
        return runCatching {
            service.dispatchGesture(GestureDescription.Builder().addStroke(stroke).build(), null, null)
        }.getOrDefault(false)
    }

    private fun clickAnyTarget(root: AccessibilityNodeInfo?, viewIds: List<String>): Boolean {
        if (root == null || viewIds.isEmpty()) return false
        for (viewId in viewIds) {
            if (viewId.isBlank()) continue
            val matches = runCatching { root.findAccessibilityNodeInfosByViewId(viewId) }
                .getOrDefault(emptyList())
            for (node in matches) {
                if (!node.isVisibleToUser) continue
                val clickable = findClickable(node) ?: continue
                if (runCatching { clickable.performAction(AccessibilityNodeInfo.ACTION_CLICK) }
                        .getOrDefault(false)
                ) {
                    return true
                }
            }
        }
        return false
    }

    private fun clickByContentDesc(root: AccessibilityNodeInfo?, needle: String): Boolean {
        if (root == null || needle.isBlank()) return false
        val wanted = needle.trim().lowercase()
        val stack = ArrayDeque<AccessibilityNodeInfo>()
        stack.addLast(root)
        var visited = 0
        while (stack.isNotEmpty() && visited < 250) {
            val node = stack.removeLast()
            visited += 1
            val desc = node.contentDescription?.toString()?.trim()?.lowercase().orEmpty()
            if (node.isVisibleToUser && desc.isNotEmpty() && desc.contains(wanted)) {
                val clickable = findClickable(node)
                if (clickable != null &&
                    runCatching { clickable.performAction(AccessibilityNodeInfo.ACTION_CLICK) }
                        .getOrDefault(false)
                ) {
                    return true
                }
            }
            for (i in 0 until node.childCount) {
                node.getChild(i)?.let { stack.addLast(it) }
            }
        }
        return false
    }

    private fun findClickable(start: AccessibilityNodeInfo): AccessibilityNodeInfo? {
        var current: AccessibilityNodeInfo? = start
        repeat(4) {
            val node = current ?: return null
            if (node.isClickable && node.isEnabled) return node
            current = node.parent
        }
        return null
    }

    companion object {
        private const val TAG = "InAppRedirector"
        internal const val COOLDOWN_MS = 450L
        internal const val LOOP_WINDOW_MS = 8_000L
        internal const val MAX_ATTEMPTS = 3
        internal const val MAX_HOPS = 6
        internal const val MAX_STALLS_PER_SURFACE = 2
    }
}
