package dev.lockin.enforcer

internal enum class UsageEventKind {
    RESUME,
    PAUSE,
    SCREEN_OFF,
    DEVICE_STARTUP,
}

/** One foreground, background, or screen/device lifecycle edge from UsageStats. */
internal data class UsageEdge(
    val packageName: String,
    val atUnixMs: Long,
    val resume: Boolean,
    val kind: UsageEventKind = if (resume) UsageEventKind.RESUME else UsageEventKind.PAUSE,
    val className: String = "",
)

/** Accessibility says this package is in front, starting at [sinceUnixMs]. */
internal data class LiveForeground(
    val packageName: String,
    val sinceUnixMs: Long,
)

/**
 * A session that was already stored up to [cursorUnixMs].
 * The next span starts at the cursor so the stored prefix is not counted again.
 */
internal data class CarriedOpen(
    val packageName: String,
    val sinceUnixMs: Long,
    val cursorUnixMs: Long,
)

internal data class UsageSpan(
    val packageName: String,
    val startUnixMs: Long,
    val foregroundMs: Long,
    val opens: Int,
)

internal data class FoldedSessions(
    val spans: List<UsageSpan>,
    val openPackage: String,
    val openSinceUnixMs: Long,
)

internal interface UsageEventsSource {
    fun granted(): Boolean

    /** Edges whose timestamp is in `[fromInclusive, toExclusive)`. */
    fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge>
}

/**
 * Status bar, shade, and volume panels can report RESUME transiently without pausing the
 * underlying app, so they never count toward usage and never close an active app session.
 */
internal fun isOverlayUsagePackage(packageName: String): Boolean =
    packageName == "com.android.systemui"

/**
 * Status bar, lock screen, shade, recents, and home launchers.
 * These are excluded from screen-time totals.
 */
internal fun isHiddenUsagePackage(
    packageName: String,
    extraHidden: Set<String> = emptySet(),
): Boolean = packageName in DEFAULT_HIDDEN_USAGE_PACKAGES || packageName in extraHidden

private val DEFAULT_HIDDEN_USAGE_PACKAGES = setOf(
    "com.android.systemui",
    "com.google.android.apps.nexuslauncher",
    "com.android.launcher",
    "com.android.launcher3",
    "com.sec.android.app.launcher",
    "com.miui.home",
    "com.oneplus.launcher",
    "com.oppo.launcher",
    "com.huawei.android.launcher",
    "com.nothing.launcher",
    "com.motorola.launcher3",
)

/** Pure event folding. No UsageStatsManager and no clock of its own. */
internal object UsageSessions {
    const val HOUR_MS = 3_600_000L

    fun collect(source: UsageEventsSource, fromUnixMs: Long, toUnixMs: Long): List<UsageEdge> {
        if (!source.granted() || fromUnixMs >= toUnixMs) return emptyList()
        val seen = HashSet<String>()
        val out = ArrayList<UsageEdge>()
        var cursor = fromUnixMs
        while (cursor < toUnixMs) {
            val end = minOf(cursor + HOUR_MS, toUnixMs)
            for (edge in source.query(cursor, end)) {
                if (edge.atUnixMs < cursor || edge.atUnixMs >= end) continue
                val key = "${edge.kind}|${edge.packageName}|${edge.className}|${edge.atUnixMs}"
                if (seen.add(key)) out.add(edge)
            }
            if (end == cursor) break
            cursor = end
        }
        return out
    }

    /**
     * Folds usage events along a single foreground timeline so unmatched RESUME events
     * (app crashes, dropped PAUSE events, screen-off, reboots) cannot accumulate parallel
     * multi-day foreground spans across packages.
     */
    fun fold(
        events: List<UsageEdge>,
        selfPackage: String,
        nowUnixMs: Long,
        live: LiveForeground?,
        carried: CarriedOpen?,
        floorUnixMs: Long,
        extraHidden: Set<String> = emptySet(),
        screenInteractive: Boolean = true,
    ): FoldedSessions {
        val deduped = LinkedHashMap<String, UsageEdge>()
        for (edge in events) {
            if (edge.atUnixMs < floorUnixMs || edge.atUnixMs > nowUnixMs) continue
            if (edge.kind == UsageEventKind.RESUME || edge.kind == UsageEventKind.PAUSE) {
                if (edge.packageName.isEmpty() || isOverlayUsagePackage(edge.packageName)) continue
            }
            val key = "${edge.kind}|${edge.packageName}|${edge.className}|${edge.atUnixMs}"
            deduped.putIfAbsent(key, edge)
        }

        fun isVisible(packageName: String): Boolean =
            packageName.isNotEmpty() &&
                packageName != selfPackage &&
                !isHiddenUsagePackage(packageName, extraHidden)

        fun sortOrder(edge: UsageEdge): Int = when (edge.kind) {
            UsageEventKind.DEVICE_STARTUP -> 0
            UsageEventKind.SCREEN_OFF -> 1
            UsageEventKind.PAUSE -> 2
            UsageEventKind.RESUME -> if (isVisible(edge.packageName)) 4 else 3
        }

        val ordered = deduped.values.sortedWith(
            compareBy<UsageEdge>({ it.atUnixMs }, { sortOrder(it) }, { it.packageName }, { it.className }),
        )

        val spans = ArrayList<UsageSpan>()
        var activePackage: String? = null
        val activeClasses = HashSet<String>()
        var openAt = 0L
        var countedOpen = false
        var origin = 0L

        var lastScreenOffAt = Long.MIN_VALUE
        val lastPauseByPackage = HashMap<String, Long>()
        var lastResumeAt = Long.MIN_VALUE
        var lastResumePackage: String? = null

        val carriedOk = carried?.takeIf {
            isVisible(it.packageName) && it.cursorUnixMs < nowUnixMs
        }
        if (carriedOk != null) {
            activePackage = carriedOk.packageName
            openAt = maxOf(carriedOk.cursorUnixMs, floorUnixMs)
            countedOpen = true
            origin = carriedOk.sinceUnixMs
        }

        fun clearActive() {
            activePackage = null
            activeClasses.clear()
            openAt = 0L
            countedOpen = false
            origin = 0L
        }

        fun closeActive(endUnixMs: Long) {
            val pkg = activePackage ?: return
            val end = maxOf(openAt, endUnixMs.coerceAtMost(nowUnixMs))
            if (end > openAt || !countedOpen) {
                spans.add(span(pkg, openAt, end, countedOpen))
            }
            clearActive()
        }

        for (edge in ordered) {
            when (edge.kind) {
                UsageEventKind.DEVICE_STARTUP -> {
                    // Device restarted without a prior shutdown/pause; drop the unclosed pre-crash span.
                    clearActive()
                    lastScreenOffAt = edge.atUnixMs
                }

                UsageEventKind.SCREEN_OFF -> {
                    closeActive(edge.atUnixMs)
                    lastScreenOffAt = edge.atUnixMs
                }

                UsageEventKind.PAUSE -> {
                    lastPauseByPackage[edge.packageName] = edge.atUnixMs
                    if (edge.packageName == activePackage && edge.atUnixMs >= openAt) {
                        if (edge.className.isEmpty() || activeClasses.isEmpty()) {
                            closeActive(edge.atUnixMs)
                        } else {
                            activeClasses.remove(edge.className)
                            if (activeClasses.isEmpty()) {
                                closeActive(edge.atUnixMs)
                            }
                        }
                    }
                }

                UsageEventKind.RESUME -> {
                    lastResumeAt = edge.atUnixMs
                    lastResumePackage = edge.packageName
                    if (!isVisible(edge.packageName)) {
                        // Switching to home launcher or Lock-In ends the previous foreground app.
                        if (activePackage != null && edge.atUnixMs > openAt) {
                            closeActive(edge.atUnixMs)
                        }
                        continue
                    }
                    if (edge.packageName == activePackage) {
                        if (edge.className.isNotEmpty()) activeClasses.add(edge.className)
                        continue
                    }
                    if (activePackage != null && edge.atUnixMs >= openAt) {
                        closeActive(edge.atUnixMs)
                    }
                    activePackage = edge.packageName
                    activeClasses.clear()
                    if (edge.className.isNotEmpty()) activeClasses.add(edge.className)
                    openAt = edge.atUnixMs
                    countedOpen = false
                    origin = edge.atUnixMs
                }
            }
        }

        var openPackage = ""
        var openSince = 0L
        val lingering = activePackage
        if (lingering != null) {
            val liveSupersedes = live != null &&
                live.packageName.isNotEmpty() &&
                !isOverlayUsagePackage(live.packageName) &&
                live.packageName != lingering &&
                live.sinceUnixMs in openAt until nowUnixMs
            if (liveSupersedes) {
                closeActive(live.sinceUnixMs)
            } else if (!screenInteractive) {
                // Screen is currently off; do not carry an unclosed app open while asleep.
                clearActive()
            } else {
                val since = origin
                closeActive(nowUnixMs)
                openPackage = lingering
                openSince = since
            }
        }

        if (screenInteractive && openPackage.isEmpty() && live != null) {
            val tail = liveTail(
                live = live,
                isVisible = ::isVisible,
                lastScreenOffAt = lastScreenOffAt,
                lastPauseByPackage = lastPauseByPackage,
                lastResumeAt = lastResumeAt,
                lastResumePackage = lastResumePackage,
                floorUnixMs = floorUnixMs,
                nowUnixMs = nowUnixMs,
            )
            if (tail != null) {
                spans.add(tail)
                openPackage = tail.packageName
                openSince = live.sinceUnixMs
            }
        }

        return FoldedSessions(spans, openPackage, openSince)
    }

    private fun span(packageName: String, start: Long, end: Long, countedOpen: Boolean): UsageSpan {
        return UsageSpan(
            packageName = packageName,
            startUnixMs = start,
            foregroundMs = (end - start).coerceAtLeast(0),
            opens = if (countedOpen) 0 else 1,
        )
    }

    private fun liveTail(
        live: LiveForeground,
        isVisible: (String) -> Boolean,
        lastScreenOffAt: Long,
        lastPauseByPackage: Map<String, Long>,
        lastResumeAt: Long,
        lastResumePackage: String?,
        floorUnixMs: Long,
        nowUnixMs: Long,
    ): UsageSpan? {
        val packageName = live.packageName
        if (!isVisible(packageName)) return null
        if (live.sinceUnixMs <= lastScreenOffAt) return null
        val lastPause = lastPauseByPackage[packageName] ?: Long.MIN_VALUE
        if (live.sinceUnixMs <= lastPause) return null
        if (lastResumePackage != null && lastResumePackage != packageName && lastResumeAt >= live.sinceUnixMs) {
            return null
        }
        val start = maxOf(live.sinceUnixMs, floorUnixMs)
        if (start >= nowUnixMs) return null
        return UsageSpan(packageName, start, nowUnixMs - start, 0)
    }
}
