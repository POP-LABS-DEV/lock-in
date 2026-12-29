package dev.lockin.enforcer

import dev.lockin.proto.activity.v1.ActivityLog
import dev.lockin.proto.activity.v1.BlockRecord
import dev.lockin.proto.activity.v1.UsageSample
import org.junit.Assert.assertEquals
import org.junit.Test

class BlockFactsTest {
    @Test
    fun statsCountThisRuleAndThisAppForTheUsageDay() {
        val now = 1_700_000_000_000L
        val log = ActivityLog.newBuilder()
            .addBlocks(block("night", now))
            .addBlocks(block("night", now - 86_400_000L))
            .addBlocks(block("other", now))
            .addSamples(sample("com.instagram.android", now, 90_000))
            .build()
        assertEquals(
            "1 block today · 1 min in this app",
            BlockFacts.statsLine(log, "night", "com.instagram.android", now, 0, 0),
        )
    }

    @Test
    fun anOpenVisitCountsTowardToday() {
        val now = 1_700_000_000_000L
        val log = ActivityLog.newBuilder()
            .setOpenPackage("com.instagram.android")
            .setOpenSinceUnixMs(now - 120_000L)
            .build()
        assertEquals(
            "0 blocks today · 2 min in this app",
            BlockFacts.statsLine(log, "night", "com.instagram.android", now, 0, 0),
        )
    }

    @Test
    fun aShortVisitSaysUnderAMinute() {
        assertEquals(
            "2 blocks today · under a minute in this app",
            BlockFacts.formatStats(2, 30_000),
        )
    }

    @Test
    fun sourceNamesTheRuleThePathAndTheOtherMatches() {
        assertEquals(
            "Night\nForeground · com.instagram.android\nAlso Work",
            BlockFacts.sourceLine(
                mapOf("night" to "Night", "work" to "Work"),
                "night",
                listOf("work"),
                "Foreground",
                "com.instagram.android",
            ),
        )
    }

    @Test
    fun aMissingTitleFallsBackToTheId() {
        assertEquals(
            "No rule",
            BlockFacts.sourceLine(emptyMap(), "", emptyList(), "", ""),
        )
    }

    private fun block(flowId: String, at: Long): BlockRecord {
        return BlockRecord.newBuilder().setFlowId(flowId).setAtUnixMs(at).build()
    }

    private fun sample(appId: String, at: Long, foregroundMs: Long): UsageSample {
        return UsageSample.newBuilder()
            .setAppId(appId)
            .setStartUnixMs(at)
            .setForegroundMs(foregroundMs)
            .build()
    }
}
