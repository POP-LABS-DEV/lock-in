package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.graphics.Path
import android.graphics.Rect
import android.os.Handler
import android.view.WindowManager
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo

/** One application window copied off the accessibility callback. */
internal data class AppWindow(
    val windowId: Int,
    val packageName: String,
    val activityClass: String?,
    val active: Boolean,
    val bounds: PaneRect,
    val nodes: List<CapturedNode> = emptyList(),
    val isPictureInPicture: Boolean = false,
    val floating: Boolean = false,
    val otherWindowVisible: Boolean = false,
) {
    fun withNodes(nodes: List<CapturedNode>): AppWindow = copy(nodes = nodes)

    fun visible(): VisiblePane = VisiblePane(
        windowId = windowId,
        packageName = packageName,
        active = active,
        bounds = bounds,
        activityClass = activityClass,
        isPictureInPicture = isPictureInPicture,
        floating = floating,
    )
}

/**
 * Every application window currently on screen, including a split pane and a popout.
 * Lock-In, the divider, and the status bar are left out. Picture-in-picture is an
 * application window with a smaller rectangle, so it comes along.
 */
internal object VisiblePanes {
    fun capture(
        service: AccessibilityService,
        selfPackage: String,
        eventPackage: String = "",
        eventClass: String? = null,
        captureNodes: Boolean = false,
        activeRoot: AccessibilityNodeInfo? = service.rootInActiveWindow,
        roots: MutableMap<Int, AccessibilityNodeInfo>? = null,
    ): List<AppWindow> {
        val listed = fromWindows(service, selfPackage, eventPackage, eventClass, captureNodes, activeRoot, roots)
        if (listed.isNotEmpty()) return listed
        if (activeRoot != null) roots?.put(activeRoot.windowId, activeRoot)
        return fromActive(activeRoot, selfPackage, eventPackage, eventClass, captureNodes)
    }

    /**
     * Fast-path URL-bar node lookup for browsers. Queries known toolbar view IDs via
     * [AccessibilityNodeInfo.findAccessibilityNodeInfosByViewId] (~2 ms) instead of
     * walking hundreds of DOM/page nodes (~500+ ms). Returns null if no known URL bar
     * node matched so the caller can fall back to [WindowNodes.capture].
     */
    fun captureUrlBarNodesFor(
        root: AccessibilityNodeInfo,
        packageName: String,
    ): List<CapturedNode>? {
        val ids = UrlBars.viewIdsFor(packageName) ?: return null
        val found = mutableListOf<CapturedNode>()
        for (viewId in ids) {
            val matches = runCatching { root.findAccessibilityNodeInfosByViewId(viewId) }
                .getOrDefault(emptyList())
            for (node in matches) {
                if (!node.isVisibleToUser) continue
                val rect = Rect()
                node.getBoundsInScreen(rect)
                if (rect.width() <= 0 || rect.height() <= 0) continue
                val text = node.text?.toString().orEmpty()
                val desc = node.contentDescription?.toString().orEmpty()
                if (text.isEmpty() && desc.isEmpty()) continue
                found += CapturedNode(
                    text = text,
                    contentDesc = desc,
                    viewId = node.viewIdResourceName.orEmpty(),
                    className = node.className?.toString().orEmpty(),
                    packageName = packageName,
                    focused = node.isFocused,
                    visibleToUser = true,
                    boundsLeft = rect.left,
                    boundsTop = rect.top,
                    boundsRight = rect.right,
                    boundsBottom = rect.bottom,
                )
            }
            if (found.isNotEmpty()) return found
        }
        return null
    }

    private data class RawAppWindow(
        val window: AccessibilityWindowInfo,
        val root: AccessibilityNodeInfo?,
        val packageName: String,
        val bounds: PaneRect,
        val isPictureInPicture: Boolean,
    )

    private fun fromWindows(
        service: AccessibilityService,
        selfPackage: String,
        eventPackage: String,
        eventClass: String?,
        captureNodes: Boolean,
        activeRoot: AccessibilityNodeInfo?,
        roots: MutableMap<Int, AccessibilityNodeInfo>?,
    ): List<AppWindow> {
        val activeId = activeRoot?.windowId
        val windows = service.windows
        val hasSplitDivider = windows.any { it.type == AccessibilityWindowInfo.TYPE_SPLIT_SCREEN_DIVIDER }
        val screen = displayBounds(service)
        val raw = ArrayList<RawAppWindow>(windows.size)
        for (window in windows) {
            if (window.type != AccessibilityWindowInfo.TYPE_APPLICATION) continue
            val bounds = boundsOf(window) ?: continue
            val root = activeRoot?.takeIf { it.windowId == window.id } ?: window.root
            val packageName = root?.packageName?.toString().orEmpty()
            val isPip = runCatching { window.isInPictureInPictureMode }.getOrDefault(false)
            raw += RawAppWindow(
                window = window,
                root = root,
                packageName = packageName,
                bounds = bounds,
                isPictureInPicture = isPip,
            )
        }
        val panes = mutableListOf<AppWindow>()
        for (entry in raw) {
            val root = entry.root ?: continue
            val packageName = entry.packageName
            if (packageName.isEmpty() || packageName == selfPackage) continue
            val window = entry.window
            roots?.put(window.id, root)
            val activity = if (packageName == eventPackage && !eventClass.isNullOrEmpty()) {
                eventClass
            } else {
                root.className?.toString()
            }
            val others = raw.filter { other ->
                other.window.id != window.id &&
                    (other.packageName.isEmpty() || other.packageName != packageName)
            }
            val otherVisible = others.isNotEmpty()
            val overlapsOther = others.any { rectsOverlap(entry.bounds, it.bounds) }
            val floating = isFloatingWindow(
                bounds = entry.bounds,
                screen = screen,
                isPictureInPicture = entry.isPictureInPicture,
                hasSplitDivider = hasSplitDivider,
                overlapsOtherWindow = overlapsOther,
                otherWindowVisible = otherVisible,
            )
            panes += AppWindow(
                windowId = window.id,
                packageName = packageName,
                activityClass = activity,
                active = window.isActive || window.id == activeId,
                bounds = entry.bounds,
                nodes = if (captureNodes) WindowNodes.capture(root) else emptyList(),
                isPictureInPicture = entry.isPictureInPicture,
                floating = floating,
                otherWindowVisible = otherVisible,
            )
        }
        return panes
    }

    private fun displayBounds(service: AccessibilityService): PaneRect {
        val wm = runCatching { service.getSystemService(WindowManager::class.java) }.getOrNull()
        val metrics = runCatching { wm?.currentWindowMetrics?.bounds }.getOrNull()
        if (metrics != null && metrics.width() > 0 && metrics.height() > 0) {
            return PaneRect(metrics.left, metrics.top, metrics.right, metrics.bottom)
        }
        val display = service.resources.displayMetrics
        return PaneRect(0, 0, display.widthPixels, display.heightPixels)
    }

    private fun fromActive(
        activeRoot: AccessibilityNodeInfo?,
        selfPackage: String,
        eventPackage: String,
        eventClass: String?,
        captureNodes: Boolean,
    ): List<AppWindow> {
        val root = activeRoot ?: return emptyList()
        val packageName = root.packageName?.toString().orEmpty()
        if (packageName.isEmpty() || packageName == selfPackage) return emptyList()
        val rect = Rect()
        root.getBoundsInScreen(rect)
        if (rect.width() <= 0 || rect.height() <= 0) return emptyList()
        val activity = if (packageName == eventPackage && !eventClass.isNullOrEmpty()) {
            eventClass
        } else {
            root.className?.toString()
        }
        return listOf(
            AppWindow(
                windowId = root.windowId,
                packageName = packageName,
                activityClass = activity,
                active = true,
                bounds = PaneRect(rect.left, rect.top, rect.right, rect.bottom),
                nodes = if (captureNodes) WindowNodes.capture(root) else emptyList(),
            ),
        )
    }

    private fun boundsOf(window: AccessibilityWindowInfo): PaneRect? {
        val rect = Rect()
        window.getBoundsInScreen(rect)
        if (rect.width() <= 0 || rect.height() <= 0) return null
        return PaneRect(rect.left, rect.top, rect.right, rect.bottom)
    }
}

/**
 * Clicks a close control for one pane, or drags a Picture-in-Picture window to the
 * bottom-center dismiss target when no explicit close button is visible.
 * Inside that window, any close label/view id is enough. On another window, the control
 * has to sit on the pane, which is where split, freeform, and PiP captions live.
 */
internal object PaneClose {
    private const val PIP_DISMISS_BOTTOM_MARGIN_DP = 72f
    private const val PIP_DISMISS_DURATION_MS = 380L

    fun click(service: AccessibilityService, pane: PaneRect, windowId: Int): Boolean {
        val selfPackage = service.packageName
        for (window in service.windows) {
            if (window.type == AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY) continue
            val root = window.root ?: continue
            val pkg = root.packageName?.toString().orEmpty()
            if (pkg == selfPackage) continue
            val systemWindow = window.type == AccessibilityWindowInfo.TYPE_SYSTEM ||
                pkg == SYSTEM_UI ||
                pkg == "android"
            if (clickIn(root, pane, window.id == windowId, systemWindow, 0)) return true
        }
        return false
    }

    fun dismissPipByDrag(
        service: AccessibilityService,
        pane: PaneRect,
        screen: PaneRect,
        handler: Handler,
        onFinished: (Boolean) -> Unit,
    ): Boolean {
        val bottomMarginPx = (service.resources.displayMetrics.density * PIP_DISMISS_BOTTOM_MARGIN_DP).toInt()
        val spec = pipDismissGesture(pane, screen, bottomMarginPx) ?: return false
        val path = Path().apply {
            moveTo(spec.startX, spec.startY)
            lineTo(spec.endX, spec.endY)
        }
        val stroke = GestureDescription.StrokeDescription(path, 0L, PIP_DISMISS_DURATION_MS)
        val gesture = GestureDescription.Builder().addStroke(stroke).build()
        val callback = object : AccessibilityService.GestureResultCallback() {
            override fun onCompleted(gestureDescription: GestureDescription?) {
                onFinished(true)
            }

            override fun onCancelled(gestureDescription: GestureDescription?) {
                onFinished(false)
            }
        }
        return runCatching { service.dispatchGesture(gesture, callback, handler) }.getOrDefault(false)
    }

    private fun clickIn(
        node: AccessibilityNodeInfo,
        pane: PaneRect,
        sameWindow: Boolean,
        systemWindow: Boolean,
        depth: Int,
    ): Boolean {
        if (depth > 14) return false
        val label = node.contentDescription?.toString().orEmpty()
            .ifBlank { node.text?.toString().orEmpty() }
        val viewId = node.viewIdResourceName.orEmpty()
        val isCloseMatch = isPaneCloseLabel(label) || isPaneCloseViewId(viewId, systemWindow)
        if (isCloseMatch) {
            val target = clickableTarget(node)
            if (target != null) {
                val rect = Rect()
                target.getBoundsInScreen(rect)
                val control = PaneRect(rect.left, rect.top, rect.right, rect.bottom)
                if (control.width > 0 && control.height > 0 &&
                    (sameWindow || closeControlServes(pane, control))
                ) {
                    if (target.performAction(AccessibilityNodeInfo.ACTION_CLICK)) return true
                }
            }
        }
        if (canDismissNode(node)) {
            val rect = Rect()
            node.getBoundsInScreen(rect)
            val control = PaneRect(rect.left, rect.top, rect.right, rect.bottom)
            if (control.width > 0 && control.height > 0 &&
                (sameWindow || closeControlServes(pane, control))
            ) {
                if (node.performAction(AccessibilityNodeInfo.ACTION_DISMISS)) return true
            }
        }
        val count = node.childCount
        for (index in 0 until count) {
            val child = node.getChild(index) ?: continue
            if (clickIn(child, pane, sameWindow, systemWindow, depth + 1)) return true
        }
        return false
    }

    private fun clickableTarget(node: AccessibilityNodeInfo): AccessibilityNodeInfo? {
        if (node.isClickable) return node
        val parent = node.parent ?: return null
        return if (parent.isClickable) parent else null
    }

    private fun canDismissNode(node: AccessibilityNodeInfo): Boolean =
        node.actionList.any { it.id == AccessibilityNodeInfo.ACTION_DISMISS }
}
