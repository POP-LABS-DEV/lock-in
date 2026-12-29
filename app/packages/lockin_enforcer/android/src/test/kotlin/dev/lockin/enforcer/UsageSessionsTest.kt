package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class UsageSessionsTest {
    @Test
    fun systemUiThatNeverPausesAddsNoSpan() {
        val folded = UsageSessions.fold(
            listOf(
                UsageEdge("com.android.systemui", 0, resume = true),
                UsageEdge("com.google.android.apps.nexuslauncher", 1_000, resume = true),
                UsageEdge("com.app", 2_000, resume = true),
                UsageEdge("com.app", 5_000, resume = false),
            ),
            "chrisalexanderpop.lockin.app",
            60_000,
            LiveForeground("com.android.systemui", 0),
            CarriedOpen("com.android.systemui", 0, 0),
            0,
        )
        assertEquals(1, folded.spans.size)
        assertEquals("com.app", folded.spans[0].packageName)
        assertEquals(3_000L, folded.spans[0].foregroundMs)
        assertEquals("", folded.openPackage)
    }

    @Test
    fun resumeAndMoveToForegroundAtTheSameTimeAreOneOpen() {
        val events = listOf(
            UsageEdge("com.app", 1_000, resume = true),
            UsageEdge("com.app", 1_000, resume = true),
            UsageEdge("chrisalexanderpop.lockin.app", 1_000, resume = true),
            UsageEdge("com.app", 5_000, resume = false),
            UsageEdge("com.app", 5_000, resume = false),
        )
        val folded = UsageSessions.fold(events, "chrisalexanderpop.lockin.app", 8_000, null, null, 0)
        assertEquals(1, folded.spans.size)
        assertEquals(4_000L, folded.spans[0].foregroundMs)
        assertEquals(1, folded.spans[0].opens)
        assertEquals("com.app", folded.spans[0].packageName)
    }

    @Test
    fun aChunkBoundaryDoesNotDoubleCount() {
        val hour = UsageSessions.HOUR_MS
        val source = object : UsageEventsSource {
            override fun granted() = true

            override fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge> {
                val edges = ArrayList<UsageEdge>()
                if (fromInclusive <= 1_000 && 1_000 <= toExclusive) {
                    edges.add(UsageEdge("com.app", 1_000, resume = true))
                }
                if (fromInclusive <= hour && hour <= toExclusive) {
                    edges.add(UsageEdge("com.app", hour, resume = true))
                    edges.add(UsageEdge("com.app", hour, resume = true))
                }
                return edges
            }
        }
        val edges = UsageSessions.collect(source, 0, hour * 2)
        assertEquals(1, edges.count { it.atUnixMs == hour })
        assertEquals(1, edges.count { it.atUnixMs == 1_000L })
        val folded = UsageSessions.fold(edges, "chrisalexanderpop.lockin.app", hour + 1_000, null, null, 0)
        assertEquals(1, folded.spans.size)
        assertEquals(hour, folded.spans[0].foregroundMs)
    }

    @Test
    fun deniedUsageAccessYieldsNoSamples() {
        val source = object : UsageEventsSource {
            override fun granted() = false

            override fun query(fromInclusive: Long, toExclusive: Long): List<UsageEdge> {
                error("usage was queried")
            }
        }
        assertTrue(UsageSessions.collect(source, 0, 10_000).isEmpty())
    }

    @Test
    fun theLiveTailAfterTheLastStatsEventIsCountedOnce() {
        val open = UsageSessions.fold(
            listOf(UsageEdge("com.app", 0, resume = true)),
            "chrisalexanderpop.lockin.app",
            10_000,
            LiveForeground("com.app", 0),
            null,
            0,
        )
        assertEquals(1, open.spans.size)
        assertEquals(10_000L, open.spans[0].foregroundMs)
        assertEquals(1, open.spans[0].opens)

        val paused = UsageSessions.fold(
            listOf(
                UsageEdge("com.app", 0, resume = true),
                UsageEdge("com.app", 5_000, resume = false),
            ),
            "chrisalexanderpop.lockin.app",
            10_000,
            LiveForeground("com.app", 7_000),
            null,
            0,
        )
        assertEquals(2, paused.spans.size)
        assertEquals(5_000L, paused.spans[0].foregroundMs)
        assertEquals(1, paused.spans[0].opens)
        assertEquals(7_000L, paused.spans[1].startUnixMs)
        assertEquals(3_000L, paused.spans[1].foregroundMs)
        assertEquals(0, paused.spans[1].opens)
    }

    @Test
    fun unmatchedResumesDoNotOverlapAcrossAppsAndNeverExceedWallClock() {
        val hour = UsageSessions.HOUR_MS
        // 5 different apps emit RESUME with NO PAUSE events across 5 hours.
        val events = listOf(
            UsageEdge("com.one", 0L, resume = true),
            UsageEdge("com.two", hour, resume = true),
            UsageEdge("com.three", hour * 2, resume = true),
            UsageEdge("com.four", hour * 3, resume = true),
            UsageEdge("com.five", hour * 4, resume = true),
        )
        val folded = UsageSessions.fold(events, "chrisalexanderpop.lockin.app", hour * 5, null, null, 0L)
        assertEquals(5, folded.spans.size)
        assertEquals(hour * 5, folded.spans.sumOf { it.foregroundMs })
        assertEquals("com.five", folded.openPackage)
    }

    @Test
    fun screenOffAndLauncherAndDeviceStartupCloseOpenSessions() {
        val hour = UsageSessions.HOUR_MS
        val events = listOf(
            // App A resumes, then screen turns off 10 min later without ACTIVITY_PAUSED.
            UsageEdge("com.a", 0L, resume = true),
            UsageEdge("", 600_000L, resume = false, kind = UsageEventKind.SCREEN_OFF),
            // App B resumes, then user presses home (OEM launcher) 5 min later without PAUSED.
            UsageEdge("com.b", hour, resume = true),
            UsageEdge("com.custom.launcher", hour + 300_000L, resume = true),
            // App C resumes, then phone hard-reboots 4 hours later -> pre-crash span dropped.
            UsageEdge("com.c", hour * 2, resume = true),
            UsageEdge("", hour * 6, resume = false, kind = UsageEventKind.DEVICE_STARTUP),
        )
        val folded = UsageSessions.fold(
            events = events,
            selfPackage = "chrisalexanderpop.lockin.app",
            nowUnixMs = hour * 7,
            live = null,
            carried = null,
            floorUnixMs = 0L,
            extraHidden = setOf("com.custom.launcher"),
        )
        assertEquals(2, folded.spans.size)
        assertEquals("com.a", folded.spans[0].packageName)
        assertEquals(600_000L, folded.spans[0].foregroundMs)
        assertEquals("com.b", folded.spans[1].packageName)
        assertEquals(300_000L, folded.spans[1].foregroundMs)
        assertEquals("", folded.openPackage)
    }

    @Test
    fun staleLiveForegroundAfterPauseOrScreenOffDoesNotFabricateOvernightUsage() {
        val events = listOf(
            UsageEdge("com.ig", 1_000L, resume = true),
            UsageEdge("com.ig", 5_000L, resume = false),
            UsageEdge("", 5_000L, resume = false, kind = UsageEventKind.SCREEN_OFF),
        )
        // liveSince (1_000) is BEFORE the pause/screen-off at 5_000 -> must NOT emit [5_000, 100_000).
        val folded = UsageSessions.fold(
            events = events,
            selfPackage = "chrisalexanderpop.lockin.app",
            nowUnixMs = 100_000L,
            live = LiveForeground("com.ig", 1_000L),
            carried = null,
            floorUnixMs = 0L,
            screenInteractive = false,
        )
        assertEquals(1, folded.spans.size)
        assertEquals(4_000L, folded.spans[0].foregroundMs)
        assertEquals("", folded.openPackage)
    }

    @Test
    fun intraAppActivityTransitionKeepsSingleContinuousSession() {
        val events = listOf(
            UsageEdge("com.yt", 1_000L, resume = true, className = "MainActivity"),
            UsageEdge("com.yt", 3_000L, resume = true, className = "WatchActivity"),
            UsageEdge("com.yt", 3_100L, resume = false, className = "MainActivity"),
            UsageEdge("com.yt", 8_000L, resume = false, className = "WatchActivity"),
        )
        val folded = UsageSessions.fold(events, "chrisalexanderpop.lockin.app", 10_000L, null, null, 0L)
        assertEquals(1, folded.spans.size)
        assertEquals(7_000L, folded.spans[0].foregroundMs)
        assertEquals(1, folded.spans[0].opens)
    }
}
