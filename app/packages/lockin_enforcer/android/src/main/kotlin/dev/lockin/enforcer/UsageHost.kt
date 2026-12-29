package dev.lockin.enforcer

import dev.lockin.proto.activity.v1.ActivityLog
import dev.lockin.proto.activity.v1.BlockRecord
import dev.lockin.proto.activity.v1.GrantRecord
import dev.lockin.proto.activity.v1.PostedWarning
import dev.lockin.proto.activity.v1.TamperLog
import dev.lockin.proto.activity.v1.UsageSample
import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.moment.v1.Review
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.UsageCounter
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.settings.v1.LockinSettings
import dev.lockin.proto.sync.v1.PolicyBundle

internal data class UsageFill(
    val dayStartsMinute: Int,
    val usage: List<UsageCounter>,
)

internal data class UsageWarningKey(
    val flowId: String,
    val thresholdMinutes: Int,
    val windowStartUnixMs: Long,
)

internal fun interface UsageFold {
    fun counters(
        samples: List<UsageSample>,
        offsets: List<Int>,
        dayStartsMinute: Int,
        nowUnixMs: Long,
        nowOffsetMinutes: Int,
    ): List<UsageCounter>
}

internal fun interface UsageWarn {
    fun warnings(
        bundle: ByteArray,
        usage: List<UsageCounter>,
        foregroundPackage: String,
        thresholds: List<Int>,
        nowUnixMs: Long,
        offsetMinutes: Int,
        dayStartsMinute: Int,
    ): List<UsageWarningKey>
}

internal fun interface UsageDerive {
    fun derive(
        log: ActivityLog,
        bundle: ByteArray,
        tampers: ByteArray,
        sampleOffsets: List<Int>,
        blockOffsets: List<Int>,
        grantOffsets: List<Int>,
        tamperOffsets: List<Int>,
        labels: Map<String, String>,
        nowUnixMs: Long,
        nowOffsetMinutes: Int,
    ): ActivityLog
}

internal interface LimitNotesSink {
    fun postLimit(flowId: String, thresholdMinutes: Int, title: String): Boolean

    fun postReview(): Boolean
}

/**
 * Reads usage on the enforcer worker, warns once per window, and rewrites the activity file.
 * The fold, the warning list, and the rollup stay in the policy crate.
 */
internal interface UsageWindow {
    fun saw(packageName: String)

    fun fill(bundle: ByteArray, now: Long, offset: Int, packageName: String): UsageFill

    fun noteVerdict(bundle: ByteArray, packageName: String, verdict: ByteArray, now: Long, offset: Int)
}

internal object NoUsage : UsageWindow {
    override fun saw(packageName: String) = Unit

    override fun fill(bundle: ByteArray, now: Long, offset: Int, packageName: String): UsageFill {
        return UsageFill(0, emptyList())
    }

    override fun noteVerdict(
        bundle: ByteArray,
        packageName: String,
        verdict: ByteArray,
        now: Long,
        offset: Int,
    ) = Unit
}

internal class UsageHost(
    private val filesDir: java.io.File,
    private val selfPackage: String,
    private val source: UsageEventsSource,
    private val nowUnixMs: () -> Long,
    private val offsetAt: (Long) -> Int,
    private val fold: UsageFold,
    private val warn: UsageWarn,
    private val derive: UsageDerive,
    private val notes: LimitNotesSink,
    private val labelsFor: (Set<String>) -> Map<String, String> = { emptyMap() },
    private val tampers: () -> ByteArray = { ByteArray(0) },
    private val onQuotaUsage: () -> Unit = {},
    private val offsetResolver: () -> ((Long) -> Int) = { offsetAt },
    private val extraHiddenPackages: () -> Set<String> = { emptySet() },
    private val isScreenInteractive: () -> Boolean = { true },
) : UsageWindow {
    private var livePackage = ""
    private var liveSince = 0L
    private var cachedAt = Long.MIN_VALUE
    private var cachedPackage = ""
    private var cachedDayStarts = 0
    private var cachedUsage: List<UsageCounter> = emptyList()
    private var edge: String? = null
    private var blockSeq = 0

    override fun saw(packageName: String) {
        if (packageName == livePackage) return
        livePackage = packageName
        liveSince = nowUnixMs()
        if (packageName == selfPackage) edge = null
    }

    override fun fill(bundle: ByteArray, now: Long, offset: Int, packageName: String): UsageFill {
        saw(packageName)
        val dayStarts = dayStartsOf(bundle)
        if (!source.granted()) {
            cachedUsage = emptyList()
            return UsageFill(dayStarts, emptyList())
        }
        val fresh = packageName == cachedPackage && cachedAt >= 0 && now - cachedAt < REFRESH_MS
        if (fresh && cachedDayStarts == dayStarts) {
            return UsageFill(
                dayStarts,
                MediaUsageMeter.mergeInto(cachedUsage, now, offset, dayStarts),
            )
        }
        val usage = try {
            refresh(bundle, now, offset, packageName, dayStarts)
        } catch (_: Exception) {
            emptyList()
        }
        cachedAt = now
        cachedPackage = packageName
        cachedDayStarts = dayStarts
        cachedUsage = usage
        if (SavedAlarms.requireIsQuota(filesDir)) onQuotaUsage()
        return UsageFill(dayStarts, usage)
    }

    /**
     * Reads usage counters for background callers (such as notification filtering) without
     * mutating foreground tracking or thrashing refreshes across distinct packages.
     */
    fun snapshot(bundle: ByteArray, now: Long, offset: Int): UsageFill {
        val dayStarts = dayStartsOf(bundle)
        if (!source.granted()) {
            cachedUsage = emptyList()
            return UsageFill(dayStarts, emptyList())
        }
        if (cachedAt >= 0 && now - cachedAt < REFRESH_MS && cachedDayStarts == dayStarts) {
            return UsageFill(
                dayStarts,
                MediaUsageMeter.mergeInto(cachedUsage, now, offset, dayStarts),
            )
        }
        val usage = try {
            refresh(bundle, now, offset, livePackage ?: "", dayStarts)
        } catch (_: Exception) {
            emptyList()
        }
        cachedAt = now
        cachedDayStarts = dayStarts
        cachedUsage = usage
        if (SavedAlarms.requireIsQuota(filesDir)) onQuotaUsage()
        return UsageFill(dayStarts, usage)
    }

    override fun noteVerdict(bundle: ByteArray, packageName: String, verdict: ByteArray, now: Long, offset: Int) {
        val parsed = try {
            Verdict.parseFrom(verdict)
        } catch (_: Exception) {
            edge = null
            return
        }
        val decision = parsed.decision
        if (decision != Decision.DECISION_BLOCK && decision != Decision.DECISION_FRICTION) {
            edge = null
            return
        }
        val key = "$packageName|${parsed.flowId}|${decision.number}"
        if (key == edge) return
        edge = key
        blockSeq += 1
        val record = BlockRecord.newBuilder()
            .setId("block-$now-$blockSeq")
            .setAtUnixMs(now)
            .setFlowId(parsed.flowId)
            .setDecision(decision)
            .setAppId(packageName)
            .setSource(HitSource.HIT_SOURCE_FOREGROUND)
            .build()
        ActivityLogFile.exclusive {
            val current = ActivityLogFile.readUnlocked(filesDir).toBuilder().addBlocks(record).build()
            ActivityLogFile.writeUnlocked(filesDir, safeDerive(current, bundle, now, offset))
        }
        NotificationTelemetryStore.requestRefresh()
    }

    fun recordGrant(bytes: ByteArray) {
        val grant = try {
            Grant.parseFrom(bytes)
        } catch (_: Exception) {
            return
        }
        if (grant.id.isEmpty()) return
        val now = nowUnixMs()
        val offset = offsetAt(now)
        ActivityLogFile.exclusive {
            val current = ActivityLogFile.readUnlocked(filesDir)
            if (current.grantsList.any { it.hasGrant() && it.grant.id == grant.id }) return@exclusive
            val next = current.toBuilder()
                .addGrants(GrantRecord.newBuilder().setGrant(grant))
                .build()
            ActivityLogFile.writeUnlocked(filesDir, safeDerive(next, bundleBytes(), now, offset))
        }
    }

    fun noteBlockAnswer(id: String, why: String) {
        if (id.isEmpty()) return
        val now = nowUnixMs()
        val offset = offsetAt(now)
        ActivityLogFile.exclusive {
            val builder = ActivityLogFile.readUnlocked(filesDir).toBuilder()
            var found = false
            for (index in 0 until builder.blocksCount) {
                val block = builder.getBlocks(index)
                if (block.id != id) continue
                builder.setBlocks(index, block.toBuilder().setWhy(why).build())
                found = true
            }
            if (!found) return@exclusive
            ActivityLogFile.writeUnlocked(filesDir, safeDerive(builder.build(), bundleBytes(), now, offset))
        }
    }

    fun writeReflection(text: String) {
        val now = nowUnixMs()
        val offset = offsetAt(now)
        ActivityLogFile.exclusive {
            val builder = ActivityLogFile.readUnlocked(filesDir).toBuilder()
            val review = if (builder.hasReview()) builder.review else Review.getDefaultInstance()
            builder.review = review.toBuilder().setReflection(text).build()
            ActivityLogFile.writeUnlocked(filesDir, safeDerive(builder.build(), bundleBytes(), now, offset))
        }
    }

    fun read(): ByteArray {
        val current = ActivityLogFile.read(filesDir)
        if (source.granted() && current.samplesCount > 0) {
            val bundle = bundleBytes()
            val dayStarts = dayStartsOf(bundle)
            val extraHidden = extraHiddenPackages()
            if (hasCorruptedUsageSamples(current, offsetResolver(), dayStarts, extraHidden)) {
                val now = nowUnixMs()
                val offset = offsetAt(now)
                try {
                    refresh(bundle, now, offset, livePackage, dayStarts)
                } catch (_: Exception) {
                }
                return ActivityLogFile.read(filesDir).toByteArray()
            }
        }
        return current.toByteArray()
    }

    private fun refresh(
        bundle: ByteArray,
        now: Long,
        offset: Int,
        packageName: String,
        dayStarts: Int,
    ): List<UsageCounter> {
        return ActivityLogFile.exclusive {
            val rawCurrent = ActivityLogFile.readUnlocked(filesDir)
            val extraHidden = extraHiddenPackages()
            val corrupted = rawCurrent.samplesCount > 0 &&
                hasCorruptedUsageSamples(rawCurrent, offsetResolver(), dayStarts, extraHidden)
            val current = if (corrupted) {
                stripCorruptedAppSamples(rawCurrent)
            } else {
                rawCurrent
            }
            val settings = settingsOf(bundle)
            val retention = settings?.retentionDays ?: 0
            val from = queryFrom(current, now, offset, dayStarts, retention)
            val events = if (now > from) UsageSessions.collect(source, from, now) else emptyList()
            val carried = if (current.openPackage.isNotEmpty() && current.syncedThroughUnixMs > 0) {
                CarriedOpen(current.openPackage, current.openSinceUnixMs, current.syncedThroughUnixMs)
            } else {
                null
            }
            val live = if (packageName.isNotEmpty() && packageName != selfPackage) {
                LiveForeground(packageName, liveSince)
            } else {
                null
            }
            val folded = UsageSessions.fold(
                events = events,
                selfPackage = selfPackage,
                nowUnixMs = now,
                live = live,
                carried = carried,
                floorUnixMs = from,
                extraHidden = extraHidden,
                screenInteractive = isScreenInteractive(),
            )
            val builder = current.toBuilder()
            for (span in folded.spans) {
                if (span.foregroundMs <= 0 && span.opens <= 0) continue
                builder.addSamples(
                    UsageSample.newBuilder()
                        .setAppId(span.packageName)
                        .setStartUnixMs(span.startUnixMs)
                        .setForegroundMs(span.foregroundMs)
                        .setOpens(span.opens)
                        .build(),
                )
            }
            builder.syncedThroughUnixMs = maxOf(current.syncedThroughUnixMs, now)
            builder.openPackage = folded.openPackage
            builder.openSinceUnixMs = folded.openSinceUnixMs
            val drafted = builder.build()
            val counters = foldCounters(drafted, dayStarts, now, offset)
            val warned = postWarnings(bundle, drafted, counters, packageName, now, offset, dayStarts)
            val reviewed = markReview(warned, settings, now, offset, dayStarts)
            ActivityLogFile.writeUnlocked(filesDir, safeDerive(reviewed, bundle, now, offset))
            counters
        }
    }

    private fun foldCounters(
        log: ActivityLog,
        dayStarts: Int,
        now: Long,
        offset: Int,
    ): List<UsageCounter> {
        val resolveOffset = offsetResolver()
        return try {
            fold.counters(
                log.samplesList,
                log.samplesList.map { resolveOffset(it.startUnixMs) },
                dayStarts,
                now,
                offset,
            )
        } catch (_: Exception) {
            emptyList()
        }
    }

    private fun postWarnings(
        bundle: ByteArray,
        log: ActivityLog,
        counters: List<UsageCounter>,
        foreground: String,
        now: Long,
        offset: Int,
        dayStarts: Int,
    ): ActivityLog {
        val thresholds = settingsOf(bundle)?.notifications?.quotaWarningMinutesList ?: emptyList()
        if (thresholds.isEmpty() || foreground.isEmpty() || foreground == selfPackage) return log
        val keys = try {
            warn.warnings(bundle, counters, foreground, thresholds, now, offset, dayStarts)
        } catch (_: Exception) {
            emptyList()
        }
        if (keys.isEmpty()) return log
        val builder = log.toBuilder()
        var changed = false
        for (key in keys) {
            val seen = builder.postedWarningsList.any {
                it.flowId == key.flowId &&
                    it.thresholdMinutes == key.thresholdMinutes &&
                    it.windowStartUnixMs == key.windowStartUnixMs
            }
            if (seen) continue
            if (!notes.postLimit(key.flowId, key.thresholdMinutes, flowTitle(bundle, key.flowId))) continue
            builder.addPostedWarnings(
                PostedWarning.newBuilder()
                    .setFlowId(key.flowId)
                    .setThresholdMinutes(key.thresholdMinutes)
                    .setWindowStartUnixMs(key.windowStartUnixMs)
                    .build(),
            )
            changed = true
        }
        return if (changed) builder.build() else log
    }

    private fun markReview(
        log: ActivityLog,
        settings: LockinSettings?,
        now: Long,
        offset: Int,
        dayStarts: Int,
    ): ActivityLog {
        val psychology = settings?.psychology ?: return log
        if (!psychology.weeklyReview || psychology.reviewDay.number == 0) return log
        if (UsageClock.calendarWeekday(now, offset) != psychology.reviewDay.number) return log
        if (UsageClock.minuteOfDay(now, offset) < psychology.reviewMinute) return log
        val week = UsageClock.weekStart(now, offset, dayStarts)
        if (log.reviewNotifiedUnixMs == week) return log
        if (!notes.postReview()) return log
        return log.toBuilder().setReviewNotifiedUnixMs(week).build()
    }

    private fun safeDerive(log: ActivityLog, bundle: ByteArray, now: Long, offset: Int): ActivityLog {
        val tamperBytes = try {
            tampers()
        } catch (_: Exception) {
            ByteArray(0)
        }
        val resolveOffset = offsetResolver()
        return try {
            derive.derive(
                log,
                bundle,
                tamperBytes,
                log.samplesList.map { resolveOffset(it.startUnixMs) },
                log.blocksList.map { resolveOffset(it.atUnixMs) },
                log.grantsList.map { grantOffset(it, resolveOffset) },
                tamperOffsets(tamperBytes, resolveOffset),
                labelsFor(log.samplesList.map { it.appId }.toSet()),
                now,
                offset,
            )
        } catch (_: Exception) {
            log
        }
    }

    private fun grantOffset(record: GrantRecord, resolveOffset: (Long) -> Int): Int {
        val at = if (record.hasGrant()) record.grant.startsAtUnixMs else 0L
        return resolveOffset(at)
    }

    private fun tamperOffsets(bytes: ByteArray, resolveOffset: (Long) -> Int): List<Int> {
        if (bytes.isEmpty()) return emptyList()
        return try {
            TamperLog.parseFrom(bytes).recordsList.map { resolveOffset(it.atUnixMs) }
        } catch (_: Exception) {
            emptyList()
        }
    }

    private fun queryFrom(
        log: ActivityLog,
        now: Long,
        offset: Int,
        dayStarts: Int,
        retention: Int,
    ): Long {
        val keep = if (retention <= 0) DEFAULT_RETENTION_DAYS else retention
        val today = UsageClock.epoch(now, offset, dayStarts)
        val oldest = UsageClock.dayStart(today - (keep - 1), offset, dayStarts)
        val cursor = log.syncedThroughUnixMs
        val from = if (cursor > oldest) cursor else oldest
        return from.coerceAtMost(now)
    }

    private fun bundleBytes(): ByteArray = try {
        PolicyBundleFile.read(filesDir)
    } catch (_: Exception) {
        ByteArray(0)
    }

    private fun dayStartsOf(bundle: ByteArray): Int = settingsOf(bundle)?.dayStartsMinute ?: 0

    private fun settingsOf(bundle: ByteArray): LockinSettings? =
        PolicyBundleFile.parseCached(bundle)?.settings

    private fun flowTitle(bundle: ByteArray, flowId: String): String {
        val title = PolicyBundleFile.parseCached(bundle)
            ?.flowsList
            ?.firstOrNull { it.id == flowId }
            ?.title
        return if (title.isNullOrEmpty()) flowId else title
    }

    internal companion object {
        const val REFRESH_MS = 60_000L
        const val DEFAULT_RETENTION_DAYS = 14
        private const val DAY_MS = 86_400_000L
        private const val MAX_ALLOWED_OVERLAP_MS = 300_000L

        /**
         * Detects impossible legacy usage histories caused by parallel/unclosed foreground spans
         * (e.g. a single sample > 24h, any day summing > 24h, or substantial overlapping app spans).
         */
        fun hasCorruptedUsageSamples(
            log: ActivityLog,
            resolveOffset: (Long) -> Int,
            dayStarts: Int,
            extraHidden: Set<String> = emptySet(),
        ): Boolean {
            if (log.samplesCount == 0) return false
            val intervals = ArrayList<Pair<Long, Long>>()
            val dayTotals = HashMap<Long, Long>()
            for (sample in log.samplesList) {
                if (sample.host.isNotEmpty()) continue
                if (sample.appId.isEmpty() || isHiddenUsagePackage(sample.appId, extraHidden)) continue
                val fg = sample.foregroundMs
                if (fg <= 0L) continue
                if (fg > DAY_MS) return true
                val start = sample.startUnixMs
                val end = start + fg
                intervals.add(start to end)
                val offset = resolveOffset(start)
                var cursor = start
                var guard = 0
                while (cursor < end && guard < 16) {
                    val day = UsageClock.epoch(cursor, offset, dayStarts)
                    val dayEnd = UsageClock.dayStart(day + 1, offset, dayStarts)
                    val slice = minOf(end, dayEnd)
                    if (slice <= cursor) break
                    val nextTotal = (dayTotals[day] ?: 0L) + (slice - cursor)
                    if (nextTotal > DAY_MS) return true
                    dayTotals[day] = nextTotal
                    cursor = slice
                    guard++
                }
            }
            if (intervals.size < 2) return false
            intervals.sortBy { it.first }
            var overlapMs = 0L
            var maxEnd = intervals[0].second
            for (i in 1 until intervals.size) {
                val (start, end) = intervals[i]
                if (start < maxEnd) {
                    overlapMs += minOf(end, maxEnd) - start
                    if (overlapMs > MAX_ALLOWED_OVERLAP_MS) return true
                }
                if (end > maxEnd) maxEnd = end
            }
            return false
        }

        private fun stripCorruptedAppSamples(log: ActivityLog): ActivityLog {
            val hostSamples = log.samplesList.filter { it.host.isNotEmpty() }
            return log.toBuilder()
                .clearSamples()
                .addAllSamples(hostSamples)
                .setSyncedThroughUnixMs(0L)
                .setOpenPackage("")
                .setOpenSinceUnixMs(0L)
                .build()
        }
    }
}
