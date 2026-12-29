package dev.lockin.enforcer

import android.graphics.Rect
import android.view.accessibility.AccessibilityNodeInfo
import java.util.ArrayDeque
import java.util.PriorityQueue

/** One accessibility node, detached from the platform object so it can leave the callback thread. */
internal data class CapturedNode(
    val text: String,
    val contentDesc: String,
    val viewId: String,
    val className: String,
    val packageName: String,
    val focused: Boolean,
    val selected: Boolean = false,
    val visibleToUser: Boolean = true,
    val boundsLeft: Int = 0,
    val boundsTop: Int = 0,
    val boundsRight: Int = 0,
    val boundsBottom: Int = 0,
    val parentIndex: Int = -1,
    val clickable: Boolean = false,
    val scrollable: Boolean = false,
)

/**
 * Copies the active window into plain nodes using a hybrid BFS + priority traversal.
 * Level 0-2: BFS to capture toolbar, tabs, primary content area.
 * Remaining budget: priority queue on frontier (semantic nodes first).
 * `recycle` is a no-op on API 34, which is this module's minimum.
 */
internal object WindowNodes {
    const val MAX_NODES = 500

    private val LAYOUT_CLASSES = setOf(
        "android.widget.FrameLayout",
        "android.widget.LinearLayout",
        "android.widget.RelativeLayout",
        "androidx.constraintlayout.widget.ConstraintLayout",
        "android.widget.RecyclerView",
        "android.widget.ListView",
        "android.widget.GridView",
        "android.view.ViewGroup",
    )

    private val BASELINE_ID_HINTS = listOf(
        "_tab",
        "tab_bar",
        "action_bar",
        "toolbar",
        "header_title",
        "header_subtitle",
        "url_bar",
    )

    @Volatile
    private var dynamicPackHints: List<String> = emptyList()

    @Volatile
    private var cachedHintsRevision: Long = Long.MIN_VALUE

    /** Updates dynamic view-id hints extracted from enabled extension packs in the policy bundle. */
    fun updatePackHints(revision: Long, hints: List<String>) {
        if (revision == cachedHintsRevision && dynamicPackHints.isNotEmpty()) return
        cachedHintsRevision = revision
        dynamicPackHints = hints.filter { it.isNotBlank() }.distinct()
    }

    private fun activeHints(): List<String> {
        val dyn = dynamicPackHints
        return if (dyn.isEmpty()) BASELINE_ID_HINTS else dyn + BASELINE_ID_HINTS
    }

    fun capture(root: AccessibilityNodeInfo?): List<CapturedNode> {
        if (root == null) return emptyList()
        val nodes = ArrayList<CapturedNode>(MAX_NODES)
        val hints = activeHints()

        // Phase 1: BFS for top 3 levels (0, 1, 2) — captures toolbar, tabs, main content container
        // Tracks parentIndex so tree-aware matchers can resolve enclosing containers.
        val queue = ArrayDeque<Triple<AccessibilityNodeInfo, Int, Int>>()
        queue.add(Triple(root, 0, -1))
        val bfsBudget = MAX_NODES / 2
        val frontier = ArrayDeque<Pair<AccessibilityNodeInfo, Int>>()

        while (queue.isNotEmpty() && nodes.size < bfsBudget) {
            val (node, depth, parentIdx) = queue.removeFirst()
            val myIndex = nodes.size
            nodes.add(captureNode(node, parentIdx))
            if (depth < 2) { // BFS levels 0, 1, 2
                for (i in 0 until node.childCount) {
                    node.getChild(i)?.let { queue.add(Triple(it, depth + 1, myIndex)) }
                }
            } else if (depth == 2) {
                for (i in 0 until node.childCount) {
                    node.getChild(i)?.let { frontier.add(it to myIndex) }
                }
            }
        }

        // Phase 2: Priority queue on frontier — semantic nodes first, keeping tree links.
        val remaining = MAX_NODES - nodes.size
        if (remaining > 0 && frontier.isNotEmpty()) {
            val pq = PriorityQueue<ScoredNode>(compareByDescending<ScoredNode> { it.score })
            val capturedKeys =
                nodes.map {
                    "${it.viewId}|${it.text}|${it.contentDesc}|${it.className}|${it.selected}|${it.boundsTop / 32}"
                }.toMutableSet()
            val candidateParentMap = java.util.IdentityHashMap<AccessibilityNodeInfo, Int>()
            for ((f, parentIdx) in frontier) {
                walkPriorityFrom(f, parentIdx, pq, capturedKeys, hints)
            }
            while (pq.isNotEmpty() && nodes.size < MAX_NODES) {
                val entry = pq.remove()
                val resolvedParent = resolveCapturedParent(entry, candidateParentMap)
                val myIndex = nodes.size
                candidateParentMap[entry.node] = myIndex
                nodes.add(captureNode(entry.node, resolvedParent))
            }
        }

        return nodes
    }

    private fun resolveCapturedParent(
        entry: ScoredNode,
        captured: java.util.IdentityHashMap<AccessibilityNodeInfo, Int>,
    ): Int {
        var cur: AccessibilityNodeInfo? = entry.parentNode
        var hops = 0
        while (cur != null && hops < 12) {
            captured[cur]?.let { return it }
            cur = cur.parent
            hops += 1
        }
        return entry.fallbackParentIndex
    }

    private fun walkPriorityFrom(
        node: AccessibilityNodeInfo,
        fallbackParentIndex: Int,
        pq: PriorityQueue<ScoredNode>,
        capturedKeys: MutableSet<String>,
        hints: List<String>,
        parentNode: AccessibilityNodeInfo? = null,
    ) {
        if (pq.size + capturedKeys.size >= MAX_NODES * 2) return // bound queue growth
        val rect = Rect()
        runCatching { node.getBoundsInScreen(rect) }
        val key = "${node.viewIdResourceName.orEmpty()}|${node.text?.toString().orEmpty()}|${node.contentDescription?.toString().orEmpty()}|${node.className?.toString().orEmpty()}|${node.isSelected}|${rect.top / 32}"
        if (key !in capturedKeys) {
            pq.add(ScoredNode(node, score(node, hints), fallbackParentIndex, parentNode))
        }
        for (i in 0 until node.childCount) {
            node.getChild(i)?.let {
                walkPriorityFrom(it, fallbackParentIndex, pq, capturedKeys, hints, node)
            }
        }
    }

    private fun captureNode(node: AccessibilityNodeInfo, parentIndex: Int = -1): CapturedNode {
        val rect = Rect()
        runCatching { node.getBoundsInScreen(rect) }
        return CapturedNode(
            text = node.text?.toString().orEmpty(),
            contentDesc = node.contentDescription?.toString().orEmpty(),
            viewId = node.viewIdResourceName.orEmpty(),
            className = node.className?.toString().orEmpty(),
            packageName = node.packageName?.toString().orEmpty(),
            focused = node.isFocused,
            selected = node.isSelected,
            visibleToUser = node.isVisibleToUser,
            boundsLeft = rect.left,
            boundsTop = rect.top,
            boundsRight = rect.right,
            boundsBottom = rect.bottom,
            parentIndex = parentIndex,
            clickable = node.isClickable,
            scrollable = node.isScrollable,
        )
    }

    private fun score(node: AccessibilityNodeInfo, hints: List<String>): Int {
        var s = 0
        val className = node.className?.toString() ?: ""
        val viewId = node.viewIdResourceName.orEmpty()
        if (node.text?.isNotEmpty() == true) s += 100
        if (node.contentDescription?.isNotEmpty() == true) s += 80
        if (viewId.isNotEmpty()) s += 60
        if (node.isClickable) s += 50
        if (node.isScrollable) s += 45
        if (node.isFocused) s += 40
        if (node.isSelected) s += 250
        if (viewId.isNotEmpty() && hints.any { viewId.contains(it) }) s += 300
        if (!node.isVisibleToUser) s -= 500
        if (className.contains("WebView") || className.contains("GeckoView")) s += 200
        if (className.contains("EditText") || className.contains("AutoCompleteTextView")) s += 150
        if (className.contains("Button") || className.contains("ImageButton")) s += 30
        if (viewId.isEmpty() && !node.isSelected && !node.isScrollable && LAYOUT_CLASSES.contains(className)) s -= 1000
        return s
    }

    private data class ScoredNode(
        val node: AccessibilityNodeInfo,
        val score: Int,
        val fallbackParentIndex: Int,
        val parentNode: AccessibilityNodeInfo?,
    )
}
