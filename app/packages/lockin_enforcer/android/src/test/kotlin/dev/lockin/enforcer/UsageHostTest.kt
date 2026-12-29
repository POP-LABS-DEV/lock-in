package dev.lockin.enforcer

import dev.lockin.proto.activity.v1.ActivityLog
import dev.lockin.proto.alarm.v1.AlarmPlan
import dev.lockin.proto.alarm.v1.AlarmPlans
import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.Gate
import dev.lockin.proto.policy.v1.QuotaGate
import dev.lockin.proto.policy.v1.UsageCounter
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.settings.v1.LockinSettings
import dev.lockin.proto.settings.v1.NotificationSettings
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class UsageHostTest {
    @Test
    fun fakeEventsPutForegroundOnTheContextAndHonorDayStart() {
        val dir = tempDir()
        val notes = RecordingNotes()
        val host = host(dir, granted = true, notes = notes, thresholds = listOf(10))
        val fill = host.fill(bundle(240, listOf(10)), 60_000, 0, "com.app")
        val context = WindowHit.context(
            nowUnixMs = 60_000,
            utcOffsetMinutes = 0,
            dayStartsMinute = fill.dayStartsMinute,
            usage = fill.usage,
        )
        assertEquals(240, context.dayStartsMinute)
        assertEquals(60_000L, context.getUsage(0).foregroundMsDay)
        assertEquals(1, notes.limits)
    }

    @Test
    fun deniedUsageAccessPostsNothingAndDoesNotCrash() {
        val dir = tempDir()
        val notes = RecordingNotes()
        val host = host(dir, granted = false, notes = notes, thresholds = listOf(5))
        val fill = host.fill(bundle(240, listOf(5)), 60_000, 0, "com.app")
        val broken = host.fill(byteArrayOf(9), 60_000, 0, "com.app")
        assertEquals(240, fill.dayStartsMinute)
        assertTrue(fill.usage.isEmpty())
        assertEquals(0, broken.dayStartsMinute)
        assertTrue(broken.usage.isEmpty())
        assertEquals(0, notes.limits)
        val context = WindowHit.context(
            nowUnixMs = 60_000,
            utcOffsetMinutes = 0,
            dayStartsMinute = broken.dayStartsMinute,
            usage = broken.usage,
        )
        assertEquals(0, context.usageCount)
    }

    @Test
    fun anEmptyWarnListPostsNothingAndAWarnPostsOnce() {
        val dir = tempDir()
        val notes = RecordingNotes()
        var now = 60_000L
        val host = host(dir, granted = true, notes = notes, thresholds = emptyList(), now = { now })
        host.fill(bundle(0, emptyList()), now, 0, "com.app")
        assertEquals(0, notes.limits)
        val warned = host(dir, granted = true, notes = notes, thresholds = listOf(5), now = { now })
        warned.fill(bundle(0, listOf(5)), now, 0, "com.app")
        assertEquals(1, notes.limits)
        now += 60_000
        warned.fill(bundle(0, listOf(5)), now, 0, "com.app")
        assertEquals(1, notes.limits)
    }

    @Test
    fun aBlockEdgeAppendsOnceAndWhyStaysEmptyUntilAnswered() {
        val dir = tempDir()
        val host = host(dir, granted = false, notes = RecordingNotes(), thresholds = emptyList())
        val block = verdict(Decision.DECISION_BLOCK)
        host.noteVerdict(bundle(0, emptyList()), "com.app", block, 1_000, 0)
        host.noteVerdict(bundle(0, emptyList()), "com.app", block, 2_000, 0)
        var log = ActivityLog.parseFrom(host.read())
        assertEquals(1, log.blocksCount)
        assertEquals("", log.getBlocks(0).why)
        host.noteVerdict(bundle(0, emptyList()), "com.app", verdict(Decision.DECISION_ALLOW), 3_000, 0)
        host.noteVerdict(bundle(0, emptyList()), "com.app", verdict(Decision.DECISION_FRICTION), 4_000, 0)
        log = ActivityLog.parseFrom(host.read())
        assertEquals(2, log.blocksCount)
        assertEquals(Decision.DECISION_FRICTION, log.getBlocks(1).decision)
        host.noteBlockAnswer(log.getBlocks(0).id, "tired")
        log = ActivityLog.parseFrom(host.read())
        assertEquals("tired", log.getBlocks(0).why)
    }

    @Test
    fun aGrantIsStoredOnce() {
        val dir = tempDir()
        val host = host(dir, granted = false, notes = RecordingNotes(), thresholds = emptyList())
        val grant = Grant.newBuilder().setId("g1").setReason("a night pass").setStartsAtUnixMs(4_000).build()
        host.recordGrant(grant.toByteArray())
        host.recordGrant(grant.toByteArray())
        val log = ActivityLog.parseFrom(host.read())
        assertEquals(1, log.grantsCount)
        assertEquals("g1", log.getGrants(0).grant.id)
        assertEquals("a night pass", log.getGrants(0).grant.reason)
    }

    @Test
    fun aQuotaRequireResyncsOncePerRefresh() {
        val dir = tempDir()
        val plans = AlarmPlans.newBuilder()
            .addPlans(
                AlarmPlan.newBuilder()
                    .setId("q")
                    .setRequire(Gate.newBuilder().setQuota(QuotaGate.newBuilder().setLimit(30)))
                    .build(),
            )
            .build()
        File(dir, "policy_alarms.pb").outputStream().use { plans.writeTo(it) }
        var syncs = 0
        val host = host(
            dir,
            granted = true,
            notes = RecordingNotes(),
            thresholds = emptyList(),
            onQuotaUsage = { syncs += 1 },
        )
        host.fill(bundle(0, emptyList()), 60_000, 0, "com.app")
        host.fill(bundle(0, emptyList()), 90_000, 0, "com.app")
        assertEquals(1, syncs)
    }

    @Test
    fun snapshotReusesCacheAndHoistsOffsetResolver() {
        val dir = tempDir()
        var queries = 0
        var resolverCalls = 0
        val host = UsageHost(
            filesDir = dir,
            selfPackage = "chrisalexanderpop.lockin.app",
            source = object : UsageEventsSource {
                override fun granted() = true

                override fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge> {
                    queries += 1
                    return listOf(
                        UsageEdge("com.app", 1_000, resume = true),
                        UsageEdge("com.app", 10_000, resume = false),
                        UsageEdge("com.other", 15_000, resume = true),
                        UsageEdge("com.other", 25_000, resume = false),
                    ).filter { it.atUnixMs in fromInclusive until toExclusive }
                }
            },
            nowUnixMs = { 60_000 },
            offsetAt = { error("offsetResolver should be used instead of per-row offsetAt") },
            offsetResolver = {
                resolverCalls += 1
                { 0 }
            },
            fold = UsageFold { samples, _, _, _, _ ->
                listOf(
                    UsageCounter.newBuilder()
                        .setForegroundMsDay(samples.sumOf { it.foregroundMs })
                        .build(),
                )
            },
            warn = UsageWarn { _, _, _, _, _, _, _ -> emptyList() },
            derive = UsageDerive { log, _, _, _, _, _, _, _, _, _ -> log },
            notes = RecordingNotes(),
        )
        val encoded = bundle(0, emptyList())
        host.fill(encoded, 60_000, 0, "com.app")
        host.snapshot(encoded, 70_000, 0)
        host.snapshot(encoded, 80_000, 0)
        assertEquals(1, queries)
        // Once in foldCounters and once in safeDerive, not once per sample.
        assertEquals(2, resolverCalls)
    }

    @Test
    fun readAndRefreshSelfHealCorruptedParallelUsageHistory() {
        val dir = tempDir()
        val hour = UsageSessions.HOUR_MS
        val now = hour * 30
        // Seed corrupted activity.pb with 15 overlapping 20-hour spans (= 300h in one day!).
        val corrupted = ActivityLog.newBuilder()
            .setSyncedThroughUnixMs(now - 1_000L)
            .addSamples(
                dev.lockin.proto.activity.v1.UsageSample.newBuilder()
                    .setAppId("com.browser")
                    .setHost("example.com")
                    .setStartUnixMs(now - hour)
                    .setForegroundMs(120_000L)
                    .build(),
            )
            .apply {
                for (i in 1..15) {
                    addSamples(
                        dev.lockin.proto.activity.v1.UsageSample.newBuilder()
                            .setAppId("com.app$i")
                            .setStartUnixMs(now - hour * 20)
                            .setForegroundMs(hour * 20)
                            .setOpens(1)
                            .build(),
                    )
                }
            }
            .build()
        ActivityLogFile.write(dir, corrupted)

        val host = UsageHost(
            filesDir = dir,
            selfPackage = "chrisalexanderpop.lockin.app",
            source = object : UsageEventsSource {
                override fun granted() = true

                override fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge> {
                    return listOf(
                        UsageEdge("com.app1", now - hour * 2, resume = true),
                        UsageEdge("com.app1", now - hour, resume = false),
                    ).filter { it.atUnixMs in fromInclusive until toExclusive }
                }
            },
            nowUnixMs = { now },
            offsetAt = { 0 },
            fold = UsageFold { samples, _, _, _, _ ->
                listOf(
                    UsageCounter.newBuilder()
                        .setForegroundMsDay(samples.filter { it.host.isEmpty() }.sumOf { it.foregroundMs })
                        .build(),
                )
            },
            warn = UsageWarn { _, _, _, _, _, _, _ -> emptyList() },
            derive = UsageDerive { log, _, _, _, _, _, _, _, _, _ -> log },
            notes = RecordingNotes(),
        )

        val healed = ActivityLog.parseFrom(host.read())
        val appSamples = healed.samplesList.filter { it.host.isEmpty() }
        val hostSamples = healed.samplesList.filter { it.host.isNotEmpty() }
        assertEquals(1, appSamples.size)
        assertEquals(hour, appSamples[0].foregroundMs)
        assertEquals(1, hostSamples.size)
        assertEquals("example.com", hostSamples[0].host)
    }

    private fun host(
        dir: File,
        granted: Boolean,
        notes: RecordingNotes,
        thresholds: List<Int>,
        now: () -> Long = { 60_000 },
        onQuotaUsage: () -> Unit = {},
    ): UsageHost {
        return UsageHost(
            filesDir = dir,
            selfPackage = "chrisalexanderpop.lockin.app",
            source = object : UsageEventsSource {
                override fun granted() = granted

                override fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge> {
                    return listOf(UsageEdge("com.app", 0, resume = true))
                        .filter { it.atUnixMs in fromInclusive until toExclusive }
                }
            },
            nowUnixMs = now,
            offsetAt = { 0 },
            fold = UsageFold { samples, _, _, _, _ ->
                listOf(
                    UsageCounter.newBuilder()
                        .setForegroundMsDay(samples.sumOf { it.foregroundMs })
                        .build(),
                )
            },
            warn = UsageWarn { _, _, _, limits, _, _, _ ->
                if (limits.isEmpty() || thresholds.isEmpty()) {
                    emptyList()
                } else {
                    listOf(UsageWarningKey("limit", limits.first(), 0))
                }
            },
            derive = UsageDerive { log, _, _, _, _, _, _, _, _, _ -> log },
            notes = notes,
            onQuotaUsage = onQuotaUsage,
        )
    }

    private fun bundle(dayStarts: Int, warnings: List<Int>): ByteArray {
        val notifications = NotificationSettings.newBuilder()
        warnings.forEach { notifications.addQuotaWarningMinutes(it) }
        return PolicyBundle.newBuilder()
            .setSettings(
                LockinSettings.newBuilder()
                    .setDayStartsMinute(dayStarts)
                    .setNotifications(notifications)
                    .build(),
            )
            .build()
            .toByteArray()
    }

    private fun verdict(decision: Decision): ByteArray {
        return Verdict.newBuilder().setDecision(decision).setFlowId("limit").build().toByteArray()
    }

    private fun tempDir(): File {
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-usage-${System.nanoTime()}")
        dir.mkdirs()
        return dir
    }

    private class RecordingNotes : LimitNotesSink {
        var limits = 0

        override fun postLimit(flowId: String, thresholdMinutes: Int, title: String): Boolean {
            limits += 1
            return true
        }

        override fun postReview(): Boolean = false
    }
}
