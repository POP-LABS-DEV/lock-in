package dev.lockin.enforcer

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.content.Intent
import android.graphics.Path
import android.graphics.Rect
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import java.util.ArrayDeque
import java.util.Locale

/** A uniquely identified app-switcher card that belongs to [sourcePackage]. */
internal data class RecentsCard(
    val hostPackage: String,
    val sourcePackage: String,
    val windowId: Int,
    val bounds: PaneRect,
) {
    /** Stable identity across horizontal carousel drags for [sourcePackage] in [windowId]. */
    fun slotId(@Suppress("UNUSED_PARAMETER") displayWidth: Int = 0): Int =
        windowId * 31 + sourcePackage.hashCode()

    fun lane(displayWidth: Int): Int = recentsLane(bounds, displayWidth)
}

internal data class RecentsSnapshot(
    val inRecents: Boolean,
    val cards: List<RecentsCard>,
    val taskContainers: List<PaneRect> = emptyList(),
)

internal fun recentsLane(bounds: PaneRect, displayWidth: Int): Int {
    val width = displayWidth.coerceAtLeast(1)
    val centerX = bounds.left + bounds.width / 2
    return (centerX.toLong() * 3L / width).toInt().coerceIn(0, 2)
}

/** Finds a source app's card in a launcher accessibility tree without guessing on ambiguity. */
internal object RecentsCardFinder {
    private const val MAX_NODES_PER_WINDOW = 1_500
    private const val LABEL_CACHE_TTL_MS = 30_000L

    private data class LabelCache(
        val atMs: Long,
        val labels: Map<String, String>,
        val checked: Set<String>,
    )

    // The enforcer worker and the overlay animation both use this immutable snapshot.
    @Volatile private var cachedLabels: LabelCache? = null
    private val lastDismissAt = HashMap<String, Long>()

    /**
     * Dismiss one Overview task while its touch-through cover stays up.
     * Prefers [AccessibilityNodeInfo.ACTION_DISMISS] on the task node, then an upward swipe.
     * At most one attempt per package per [DISMISS_THROTTLE_MS].
     */
    fun tryDismissCard(
        service: AccessibilityService,
        card: RecentsCard,
        nowMs: Long = SystemClock.uptimeMillis(),
    ): Boolean {
        if (card.sourcePackage.isEmpty()) return false
        val last = lastDismissAt[card.sourcePackage] ?: 0L
        if (last > 0L && nowMs - last < DISMISS_THROTTLE_MS) return false
        lastDismissAt[card.sourcePackage] = nowMs
        if (dismissByAction(service, card)) {
            Log.i(TAG, "LOCKIN_RECENTS_CARD action=dismiss_node source=${card.sourcePackage}")
            return true
        }
        val swiped = dismissBySwipe(service, card.bounds)
        Log.i(
            TAG,
            "LOCKIN_RECENTS_CARD action=dismiss_swipe source=${card.sourcePackage} ok=$swiped",
        )
        return swiped
    }

    fun find(
        service: AccessibilityService,
        sourcePackage: String,
        homePackages: Set<String>,
        previousBounds: Map<String, PaneRect> = emptyMap(),
        allowPreferredCenter: Boolean = true,
    ): RecentsCard? {
        return findAll(
            service = service,
            homePackages = homePackages,
            packages = setOf(sourcePackage),
            preferredPackages = if (allowPreferredCenter) setOf(sourcePackage) else emptySet(),
            previousBounds = previousBounds,
            allowPreferredCenter = allowPreferredCenter,
        )
            .filter { it.sourcePackage == sourcePackage }
            .singleOrNull()
    }

    /** Enumerates uniquely attributed task cards in every visible HOME/Overview window. */
    fun findAll(
        service: AccessibilityService,
        homePackages: Set<String>,
        packages: Set<String>,
        preferredPackages: Set<String> = emptySet(),
        previousBounds: Map<String, PaneRect> = emptyMap(),
        verbose: Boolean = true,
        previousTaskContainers: List<PaneRect> = emptyList(),
        allowPreferredCenter: Boolean = true,
    ): List<RecentsCard> =
        snapshot(
            service = service,
            homePackages = homePackages,
            packages = packages,
            preferredPackages = preferredPackages,
            previousBounds = previousBounds,
            verbose = verbose,
            previousTaskContainers = previousTaskContainers,
            allowPreferredCenter = allowPreferredCenter,
        ).cards

    /** Captures whether an Overview/Recents host is active along with all attributed cards. */
    fun snapshot(
        service: AccessibilityService,
        homePackages: Set<String>,
        packages: Set<String>,
        preferredPackages: Set<String> = emptySet(),
        previousBounds: Map<String, PaneRect> = emptyMap(),
        verbose: Boolean = false,
        previousTaskContainers: List<PaneRect> = emptyList(),
        allowPreferredCenter: Boolean = true,
    ): RecentsSnapshot {
        if (homePackages.isEmpty()) return RecentsSnapshot(inRecents = false, cards = emptyList())
        val labels = labelsForPackages(service, packages, homePackages)
        val matches = linkedMapOf<Pair<String, Int>, RecentsCard>()
        val allTaskContainers = mutableListOf<PaneRect>()
        val inspected = mutableListOf<String>()
        var anyRecentsHost = false
        val display = service.resources.displayMetrics
        for (window in service.windows) {
            if (window.type != AccessibilityWindowInfo.TYPE_APPLICATION) continue
            val root = window.root ?: continue
            val hostPackage = root.packageName?.toString().orEmpty()
            if (hostPackage !in homePackages) continue
            val nodes = walk(root).toList()
            val rootClass = root.className?.toString().orEmpty()
            val nodeClasses = nodes.map { it.className?.toString().orEmpty() }
            val resourceIds = nodes.map { it.viewIdResourceName.orEmpty() }
            val recentsHost = isRecentsHost(rootClass, nodeClasses, resourceIds)
            if (recentsHost) anyRecentsHost = true
            var labelMatches = 0
            var boundsMatches = 0
            val taskContainers = nodes.asSequence()
                .filter(::isTaskContainer)
                .mapNotNull { task ->
                    boundsInScreen(task)?.takeIf {
                        isReasonableCardBounds(it, display.widthPixels, display.heightPixels)
                    }
                }
                .distinct()
                .toList()
            if (recentsHost) allTaskContainers += taskContainers
            val titlesByCard = titlesInside(nodes, taskContainers)
            if (recentsHost && packages.isNotEmpty()) {
                val claimedBounds = mutableSetOf<PaneRect>()
                for (node in nodes) {
                    val owners = matchingOwners(
                        node.text?.toString().orEmpty(),
                        node.contentDescription?.toString().orEmpty(),
                        labels,
                        preferredPackages,
                    )
                    if (owners.size != 1) continue
                    labelMatches += 1
                    val labelBounds = boundsInScreen(node)
                    val cardBounds = cardBounds(node, nodes, service)
                    if (verbose) {
                        Log.i(
                            TAG,
                            "LOCKIN_RECENTS_CARD action=label owner=${owners.single()} " +
                                "node=${node.className?.toString().orEmpty()}#${node.viewIdResourceName.orEmpty()} " +
                                "bounds=${labelBounds?.let(::formatBounds).orEmpty()} " +
                                "card=${cardBounds?.let(::formatBounds).orEmpty()}",
                        )
                    }
                    if (cardBounds == null) continue
                    boundsMatches += 1
                    val sourcePackage = owners.single()
                    val card = RecentsCard(hostPackage, sourcePackage, window.id, cardBounds)
                    matches[sourcePackage to window.id] = card
                    claimedBounds += cardBounds
                }

                // Track previously located cards by rigid carousel continuity across drags,
                // rejecting off-screen predictions and neighbor-card jumps.
                if (previousBounds.isNotEmpty() && display.widthPixels > 0 && display.heightPixels > 0) {
                    val deltaX = estimateCarouselDeltaX(
                        previousContainers = previousTaskContainers,
                        currentContainers = taskContainers,
                        displayWidth = display.widthPixels,
                    )
                    for ((trackedPackage, priorBounds) in previousBounds) {
                        if (trackedPackage !in packages) continue
                        if ((trackedPackage to window.id) in matches) continue
                        val packageLabel = labels.entries
                            .firstOrNull { trackedPackage in it.value }
                            ?.key
                            .orEmpty()
                        val continued = matchContinuityBounds(
                            priorBounds = priorBounds,
                            candidates = taskContainers.filterNot { it in claimedBounds },
                            displayWidth = display.widthPixels,
                            displayHeight = display.heightPixels,
                            carouselDeltaX = deltaX,
                        ) ?: continue
                        // A full-card swipe parks the next app in this rectangle, so the
                        // carousel delta is ~0. A title that is not this package means
                        // the slot was taken.
                        if (!titleAgrees(titlesByCard[continued].orEmpty(), packageLabel)) continue
                        val card = RecentsCard(hostPackage, trackedPackage, window.id, continued)
                        matches[trackedPackage to window.id] = card
                        claimedBounds += continued
                        if (verbose) {
                            Log.i(
                                TAG,
                                "LOCKIN_RECENTS_CARD action=continuity source=$trackedPackage " +
                                    "window=${window.id} bounds=${formatBounds(continued)}",
                            )
                        }
                    }
                }

                val preferred = if (allowPreferredCenter) {
                    preferredPackages.intersect(packages).singleOrNull()
                } else {
                    null
                }
                val preferredAlreadyLocated = preferred != null && (preferred to window.id) in matches
                val preferredWasTracked = preferred != null && preferred in previousBounds
                if (preferred != null && !preferredAlreadyLocated && !preferredWasTracked && display.widthPixels > 0) {
                    val centerX = display.widthPixels / 2
                    val centerCard = taskContainers.asSequence()
                        .filterNot { it in claimedBounds }
                        .map { bounds -> bounds to kotlin.math.abs(bounds.left + bounds.width / 2 - centerX) }
                        .filter { (_, distance) -> distance <= display.widthPixels / CENTER_CARD_SLOP_DIVISOR }
                        .minByOrNull { it.second }
                        ?.first
                    val preferredLabel = labels.entries
                        .firstOrNull { preferred in it.value }
                        ?.key
                        .orEmpty()
                    if (centerCard != null &&
                        titleAgrees(titlesByCard[centerCard].orEmpty(), preferredLabel)
                    ) {
                        val card = RecentsCard(hostPackage, preferred, window.id, centerCard)
                        matches[preferred to window.id] = card
                        claimedBounds += centerCard
                        if (verbose) {
                            Log.i(
                                TAG,
                                "LOCKIN_RECENTS_CARD action=preferred_center source=$preferred " +
                                    "window=${window.id} bounds=${formatBounds(centerCard)}",
                            )
                        }
                    }
                }
            }
            if (verbose) {
                val taskGeometry = nodes.asSequence()
                    .filter(::isTaskContainer)
                    .mapNotNull { task ->
                        boundsInScreen(task)?.takeIf {
                            isReasonableCardBounds(
                                it,
                                display.widthPixels,
                                display.heightPixels,
                            )
                        }?.let { bounds ->
                            "${task.className?.toString().orEmpty()}#${task.viewIdResourceName.orEmpty()}=" +
                                "${bounds.left},${bounds.top},${bounds.right},${bounds.bottom}"
                        }
                    }
                    .distinct()
                    .joinToString(";")
                inspected += "${window.id}:$rootClass:n=${nodes.size}:recents=$recentsHost:" +
                    "labels=$labelMatches:bounds=$boundsMatches:tasks=$taskGeometry"
            }
        }
        if (verbose) {
            inspected.forEach { Log.i(TAG, "LOCKIN_RECENTS_CARD action=inspect $it") }
        }
        return RecentsSnapshot(
            inRecents = anyRecentsHost,
            cards = matches.values.toList(),
            taskContainers = allTaskContainers,
        )
    }

    private fun labelsForPackages(
        service: AccessibilityService,
        packages: Set<String>,
        homePackages: Set<String>,
    ): Map<String, List<String>> {
        if (packages.isEmpty()) return emptyMap()
        val now = SystemClock.uptimeMillis()
        val cached = cachedLabels
        val byPackage = if (cached == null || now - cached.atMs >= LABEL_CACHE_TTL_MS ||
            packages.any { it !in homePackages && it !in cached.checked }
        ) {
            val fresh = linkedMapOf<String, String>()
            val launchable = runCatching {
                service.packageManager.queryIntentActivities(
                    Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER),
                    0,
                )
            }.getOrDefault(emptyList())
            for (resolved in launchable) {
                val info = resolved.activityInfo?.applicationInfo ?: continue
                val packageName = info.packageName ?: continue
                val label = runCatching {
                    service.packageManager.getApplicationLabel(info).toString()
                }.getOrNull()?.let(::normalize)?.takeIf { it.isNotEmpty() } ?: continue
                fresh[packageName] = label
            }
            // A policy target need not be installed. Remember negative lookups too,
            // or a single absent package forces an installed-app scan every frame.
            cachedLabels = LabelCache(now, fresh, fresh.keys + packages)
            fresh
        } else cached.labels
        val labels = linkedMapOf<String, MutableList<String>>()
        for ((packageName, label) in byPackage) {
            if (packageName !in packages || packageName in homePackages) continue
            labels.getOrPut(label) { mutableListOf() }.add(packageName)
        }
        return labels
    }

    internal fun estimateCarouselDeltaX(
        previousContainers: List<PaneRect>,
        currentContainers: List<PaneRect>,
        displayWidth: Int,
    ): Int? {
        if (previousContainers.isEmpty() || currentContainers.isEmpty() || displayWidth <= 0) return null
        val maxStep = (displayWidth * MAX_CAROUSEL_STEP_PERCENT) / 100
        val deltas = mutableListOf<Int>()
        for (prior in previousContainers) {
            var bestDelta: Int? = null
            var bestAbs = Int.MAX_VALUE
            for (curr in currentContainers) {
                val delta = signedHorizontalShift(prior, curr, displayWidth)
                val abs = kotlin.math.abs(delta)
                if (abs <= maxStep && abs < bestAbs) {
                    bestAbs = abs
                    bestDelta = delta
                }
            }
            if (bestDelta != null) deltas += bestDelta
        }
        if (deltas.isEmpty()) return null
        deltas.sort()
        return deltas[deltas.size / 2]
    }

    internal fun matchContinuityBounds(
        priorBounds: PaneRect,
        candidates: List<PaneRect>,
        displayWidth: Int,
        displayHeight: Int,
        carouselDeltaX: Int? = null,
    ): PaneRect? {
        if (candidates.isEmpty() || displayWidth <= 0 || displayHeight <= 0) return null
        val maxVerticalShift = (displayHeight * MAX_VERTICAL_SHIFT_PERCENT) / 100
        if (carouselDeltaX != null) {
            val predictedLeft = priorBounds.left + carouselDeltaX
            val predictedRight = priorBounds.right + carouselDeltaX
            // If the rigid carousel motion carried this card off-screen, do NOT snap
            // onto a neighboring app's card entering the viewport.
            if (predictedRight <= EDGE_CLIP_PX || predictedLeft >= displayWidth - EDGE_CLIP_PX) {
                return null
            }
            val predicted = PaneRect(
                predictedLeft.coerceAtLeast(0),
                priorBounds.top,
                predictedRight.coerceAtMost(displayWidth),
                priorBounds.bottom,
            )
            val maxResidual = (displayWidth * MAX_RIGID_RESIDUAL_PERCENT) / 100
            return candidates
                .mapNotNull { candidate ->
                    val vShift = minOf(
                        kotlin.math.abs(candidate.top - priorBounds.top),
                        kotlin.math.abs(candidate.bottom - priorBounds.bottom),
                    )
                    if (vShift > maxVerticalShift) return@mapNotNull null
                    val hShift = horizontalCardShift(predicted, candidate, displayWidth)
                    if (hShift > maxResidual) return@mapNotNull null
                    candidate to (hShift * 4 + vShift)
                }
                .minByOrNull { it.second }
                ?.first
        }
        val maxHorizontalShift = (displayWidth * MAX_CONTINUITY_SHIFT_PERCENT) / 100
        return candidates
            .mapNotNull { candidate ->
                val vShift = minOf(
                    kotlin.math.abs(candidate.top - priorBounds.top),
                    kotlin.math.abs(candidate.bottom - priorBounds.bottom),
                )
                if (vShift > maxVerticalShift) return@mapNotNull null
                val hShift = horizontalCardShift(priorBounds, candidate, displayWidth)
                if (hShift > maxHorizontalShift) return@mapNotNull null
                candidate to (hShift * 4 + vShift)
            }
            .minByOrNull { it.second }
            ?.first
    }

    private fun signedHorizontalShift(
        prior: PaneRect,
        candidate: PaneRect,
        displayWidth: Int,
    ): Int {
        val leftClipped = prior.left <= EDGE_CLIP_PX || candidate.left <= EDGE_CLIP_PX
        val rightClipped =
            prior.right >= displayWidth - EDGE_CLIP_PX || candidate.right >= displayWidth - EDGE_CLIP_PX
        return when {
            leftClipped && !rightClipped -> candidate.right - prior.right
            rightClipped && !leftClipped -> candidate.left - prior.left
            else -> {
                val priorCenter = prior.left + prior.width / 2
                val candidateCenter = candidate.left + candidate.width / 2
                candidateCenter - priorCenter
            }
        }
    }

    internal fun horizontalCardShift(
        prior: PaneRect,
        candidate: PaneRect,
        displayWidth: Int,
    ): Int {
        val leftClipped = prior.left <= EDGE_CLIP_PX || candidate.left <= EDGE_CLIP_PX
        val rightClipped =
            prior.right >= displayWidth - EDGE_CLIP_PX || candidate.right >= displayWidth - EDGE_CLIP_PX
        return when {
            leftClipped && !rightClipped -> kotlin.math.abs(candidate.right - prior.right)
            rightClipped && !leftClipped -> kotlin.math.abs(candidate.left - prior.left)
            else -> {
                val priorCenter = prior.left + prior.width / 2
                val candidateCenter = candidate.left + candidate.width / 2
                kotlin.math.abs(candidateCenter - priorCenter)
            }
        }
    }

    private fun dismissByAction(service: AccessibilityService, card: RecentsCard): Boolean {
        for (window in service.windows) {
            if (window.type != AccessibilityWindowInfo.TYPE_APPLICATION) continue
            if (card.windowId != 0 && window.id != card.windowId) continue
            val root = window.root ?: continue
            val host = root.packageName?.toString().orEmpty()
            if (card.hostPackage.isNotEmpty() && host != card.hostPackage) continue
            for (node in walk(root)) {
                val bounds = boundsInScreen(node) ?: continue
                if (!sameCard(bounds, card.bounds) && !boundsInside(bounds, card.bounds)) continue
                if (!canDismiss(node)) continue
                if (node.performAction(AccessibilityNodeInfo.ACTION_DISMISS)) return true
            }
        }
        return false
    }

    private fun canDismiss(node: AccessibilityNodeInfo): Boolean {
        if (node.actions and AccessibilityNodeInfo.ACTION_DISMISS != 0) return true
        return node.actionList.any { it.id == AccessibilityNodeInfo.ACTION_DISMISS }
    }

    private fun sameCard(a: PaneRect, b: PaneRect): Boolean {
        val slop = 48
        return kotlin.math.abs(a.left - b.left) <= slop &&
            kotlin.math.abs(a.top - b.top) <= slop &&
            kotlin.math.abs(a.right - b.right) <= slop &&
            kotlin.math.abs(a.bottom - b.bottom) <= slop
    }

    private fun boundsInside(inner: PaneRect, outer: PaneRect): Boolean {
        val cx = inner.left + inner.width / 2
        val cy = inner.top + inner.height / 2
        return cx in outer.left..outer.right && cy in outer.top..outer.bottom
    }

    private fun dismissBySwipe(service: AccessibilityService, bounds: PaneRect): Boolean {
        if (bounds.width < 2 || bounds.height < 2) return false
        val x = (bounds.left + bounds.right) / 2f
        val startY = bounds.top + bounds.height * 0.75f
        val endY = (bounds.top - bounds.height * 0.35f).coerceAtLeast(0f)
        val path = Path().apply {
            moveTo(x, startY)
            lineTo(x, endY)
        }
        val stroke = GestureDescription.StrokeDescription(path, 0, 220)
        val gesture = GestureDescription.Builder().addStroke(stroke).build()
        return runCatching { service.dispatchGesture(gesture, null, null) }.getOrDefault(false)
    }

    private fun walk(root: AccessibilityNodeInfo): Sequence<AccessibilityNodeInfo> = sequence {
        val queue = ArrayDeque<AccessibilityNodeInfo>()
        queue.add(root)
        var count = 0
        while (queue.isNotEmpty() && count < MAX_NODES_PER_WINDOW) {
            val node = queue.removeFirst()
            count += 1
            yield(node)
            for (index in 0 until node.childCount) {
                node.getChild(index)?.let(queue::addLast)
            }
        }
    }

    /** Empty titles stay eligible. A visible title must match [label]. */
    internal fun titleAgrees(titles: List<String>, label: String): Boolean {
        val wanted = normalize(label)
        if (wanted.isEmpty() || titles.isEmpty()) return true
        return titles.any { title -> matchesLabel(title, "", wanted) || matchesLabel("", title, wanted) }
    }

    internal fun matchesLabel(text: String, contentDescription: String, label: String): Boolean {
        val wanted = normalize(label)
        if (wanted.isEmpty()) return false
        return listOf(text, contentDescription).any { value ->
            labelMatchesNormalized(normalize(value), wanted)
        }
    }

    /**
     * Pixel Recents often shows a short icon title ("Files") while PackageManager returns
     * the long application label ("Files by Google"), and the snapshot content-desc appends
     * the short name again ("Files by Google Files"). Match those without accepting a
     * different app whose name only shares a prefix ("Files Pro").
     */
    internal fun labelMatchesNormalized(actual: String, wanted: String): Boolean {
        if (actual.isEmpty() || wanted.isEmpty()) return false
        if (actual == wanted) return true
        // "Files, 2 notifications" or multi-word label plus trailing words in content-desc.
        if (actual.startsWith(wanted)) {
            val next = actual.getOrNull(wanted.length) ?: return true
            if (next == ',' || next == '\n') return true
            // Only allow a space continuation when the label itself is multi-word, so
            // "Files Pro" does not claim the label "Files".
            if (next == ' ' && wanted.contains(' ')) return true
            return false
        }
        // Icon title is often the first word of the application label.
        if (wanted.startsWith(actual)) {
            val next = wanted.getOrNull(actual.length) ?: return true
            return !next.isLetterOrDigit()
        }
        return false
    }

    internal fun matchingOwners(
        text: String,
        contentDescription: String,
        labelsToPackages: Map<String, List<String>>,
        preferredPackages: Set<String> = emptySet(),
    ): Set<String> {
        val owners = labelsToPackages.entries
        .filter { (label, _) -> matchesLabel(text, contentDescription, label) }
        .flatMap { it.value }
        .toSet()
        val preferred = owners.intersect(preferredPackages)
        return (preferred.takeIf { it.size == 1 } ?: owners.takeIf { it.size == 1 }).orEmpty()
    }

    internal fun isRecentsHost(
        rootClass: String,
        descendantClasses: List<String>,
        resourceIds: List<String> = emptyList(),
    ): Boolean = isRecentsClass(rootClass) || descendantClasses.any(::isTaskClass) ||
        resourceIds.any(::isRecentsResource)

    private fun isRecentsClass(className: String): Boolean =
        className.contains("Recents", ignoreCase = true) ||
            className.contains("Overview", ignoreCase = true) ||
            className.contains("Quickstep", ignoreCase = true)

    private fun isTaskClass(className: String): Boolean =
        className.contains("TaskView", ignoreCase = true) ||
            className.contains("TaskCard", ignoreCase = true)

    private fun isRecentsResource(resourceId: String): Boolean =
        resourceId.endsWith("/overview_panel") || resourceId.endsWith("/task_view_single") ||
            resourceId.contains("/task_view_")

    private fun isTaskResource(resourceId: String): Boolean =
        resourceId.endsWith("/task_view_single") || resourceId.contains("/task_view_")

    private fun cardBounds(
        node: AccessibilityNodeInfo,
        nodes: List<AccessibilityNodeInfo>,
        service: AccessibilityService,
    ): PaneRect? {
        val display = service.resources.displayMetrics
        if (display.widthPixels <= 0 || display.heightPixels <= 0) return null

        val labelBounds = boundsInScreen(node) ?: return null
        var current: AccessibilityNodeInfo? = node
        var clickableFallback: PaneRect? = null
        repeat(MAX_CARD_ANCESTORS) {
            val candidate = current ?: return null
            val candidateBounds = boundsInScreen(candidate) ?: PaneRect(0, 0, 0, 0)
            val reasonable = isReasonableCardBounds(candidateBounds, display.widthPixels, display.heightPixels)
            val taskCard = isTaskContainer(candidate)
            if (reasonable && taskCard) return candidateBounds
            if (reasonable && candidate.isClickable && clickableFallback == null) clickableFallback = candidateBounds
            current = candidate.parent
        }
        // Pixel Launcher can expose the card root as a sibling instead of an accessibility
        // parent. Match by geometry so labels on any of the three visible cards get their
        // own task bounds, including the partially shown side cards.
        val labelCenterX = labelBounds.left + labelBounds.width / 2
        val labelCenterY = labelBounds.top + labelBounds.height / 2
        val siblingTasks = nodes.asSequence()
            .filter(::isTaskContainer)
            .mapNotNull { boundsInScreen(it) }
            .filter { isReasonableCardBounds(it, display.widthPixels, display.heightPixels) }
            .map { bounds -> bounds to pointDistanceSquared(labelCenterX, labelCenterY, bounds) }
            .toList()
        val siblingTask = siblingTasks
            .filter { (_, distance) -> distance == 0L }
            .minByOrNull { (bounds, _) -> bounds.width.toLong() * bounds.height }
        if (siblingTask != null) return siblingTask.first
        val nearestTask = siblingTasks.minByOrNull { it.second }
        val associationSlop = maxOf(display.widthPixels, display.heightPixels) * LABEL_TO_CARD_SLOP_PERCENT / 100
        if (nearestTask != null && nearestTask.second <= associationSlop.toLong() * associationSlop) {
            return nearestTask.first
        }
        return clickableFallback
    }

    private fun pointDistanceSquared(x: Int, y: Int, bounds: PaneRect): Long {
        val dx = when {
            x < bounds.left -> bounds.left - x
            x > bounds.right -> x - bounds.right
            else -> 0
        }
        val dy = when {
            y < bounds.top -> bounds.top - y
            y > bounds.bottom -> y - bounds.bottom
            else -> 0
        }
        return dx.toLong() * dx + dy.toLong() * dy
    }

    private fun formatBounds(bounds: PaneRect): String =
        "${bounds.left},${bounds.top},${bounds.right},${bounds.bottom}"

    private fun titlesInside(
        nodes: List<AccessibilityNodeInfo>,
        cards: List<PaneRect>,
    ): Map<PaneRect, List<String>> {
        if (cards.isEmpty()) return emptyMap()
        val found = cards.associateWith { mutableListOf<String>() }
        for (node in nodes) {
            val bits = listOfNotNull(
                node.text?.toString()?.takeIf { it.isNotBlank() },
                node.contentDescription?.toString()?.takeIf { it.isNotBlank() },
            )
            if (bits.isEmpty()) continue
            val rect = boundsInScreen(node) ?: continue
            val cx = rect.left + rect.width / 2
            val cy = rect.top + rect.height / 2
            val card = cards
                .filter { cx in it.left until it.right && cy in it.top until it.bottom }
                .minByOrNull { it.width.toLong() * it.height }
                ?: continue
            found.getValue(card) += bits
        }
        return found
    }

    private fun boundsInScreen(node: AccessibilityNodeInfo): PaneRect? {
        val rect = Rect()
        node.getBoundsInScreen(rect)
        return PaneRect(rect.left, rect.top, rect.right, rect.bottom)
    }

    private fun isTaskContainer(node: AccessibilityNodeInfo): Boolean =
        isTaskClass(node.className?.toString().orEmpty()) ||
            isTaskResource(node.viewIdResourceName.orEmpty())

    internal fun isReasonableCardBounds(bounds: PaneRect, displayWidth: Int, displayHeight: Int): Boolean {
        val area = bounds.width.toLong() * bounds.height
        val displayArea = displayWidth.toLong() * displayHeight
        if (displayArea <= 0L || area * 100 > displayArea * MAX_CARD_PERCENT) return false
        if (bounds.height.toLong() * 100 < displayHeight.toLong() * MIN_CARD_HEIGHT_PERCENT) return false
        val edgeClipped = bounds.left <= EDGE_CLIP_PX || bounds.right >= displayWidth - EDGE_CLIP_PX
        return area * 100 >= displayArea * MIN_CARD_PERCENT ||
            (edgeClipped && bounds.width >= MIN_EDGE_CARD_WIDTH_PX)
    }

    private fun normalize(value: String): String =
        value.trim().lowercase(Locale.ROOT).replace(Regex("\\s+"), " ")

    private const val MAX_CARD_ANCESTORS = 12
    private const val CENTER_CARD_SLOP_DIVISOR = 3
    private const val MIN_CARD_PERCENT = 3L
    private const val MAX_CARD_PERCENT = 90L
    private const val MIN_CARD_HEIGHT_PERCENT = 18L
    private const val EDGE_CLIP_PX = 8
    private const val MIN_EDGE_CARD_WIDTH_PX = 12
    private const val MAX_CONTINUITY_SHIFT_PERCENT = 22
    private const val MAX_CAROUSEL_STEP_PERCENT = 35
    private const val MAX_RIGID_RESIDUAL_PERCENT = 14
    // Must stay above BlockOverlay.DISMISS_UP_PERCENT (22) so upward swipe-dismiss
    // remains trackable until the dismiss threshold fires.
    private const val MAX_VERTICAL_SHIFT_PERCENT = 40
    private const val LABEL_TO_CARD_SLOP_PERCENT = 8
    private const val DISMISS_THROTTLE_MS = 800L
    private const val TAG = "LockinScreen"
}
