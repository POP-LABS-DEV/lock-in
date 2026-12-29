package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class CalendarCoalescerTest {
    private val minute = CALENDAR_MINUTE_MS
    private val config = CalendarCoalesceConfig(
        buckets = listOf(
            ActivityBucket("work", "Work", packageIds = setOf("com.cursor")),
            ActivityBucket(
                "entertainment",
                "Entertainment",
                packageIds = setOf("com.youtube", "com.reddit"),
            ),
            ActivityBucket("gym", "Gym", placeIds = setOf("gym")),
        ),
    )

    @Test
    fun rapidSwitchingBecomesOneScatteredBlock() {
        val slices = (0 until 10).map { index ->
            val start = index * 2 * minute
            ForegroundInterval(
                packageName = if (index % 2 == 0) "com.cursor" else "com.youtube",
                startMs = start,
                endMs = start + 2 * minute,
            )
        }
        val blocks = coalesceCalendar(slices, emptyList(), config)

        assertEquals(1, blocks.size)
        assertEquals("Scattered", blocks.single().title)
        assertEquals(0L, blocks.single().startMs)
        assertEquals(20 * minute, blocks.single().endMs)
        assertTrue(blocks.single().description.contains(CALENDAR_AUTO_MARKER))
        assertTrue(blocks.single().description.contains(CALENDAR_SOURCE_PHONE))
        assertTrue(blocks.single().description.contains("com.cursor 10m"))
        assertTrue(blocks.single().description.contains("com.youtube 10m"))
    }

    @Test
    fun fourMinuteInterruptionIsAbsorbed() {
        val blocks = coalesceCalendar(
            listOf(
                ForegroundInterval("com.cursor", 0, 20 * minute),
                ForegroundInterval("com.messages", 20 * minute, 24 * minute),
                ForegroundInterval("com.cursor", 24 * minute, 44 * minute),
            ),
            emptyList(),
            config,
        )

        assertEquals(1, blocks.size)
        assertEquals("Work", blocks.single().title)
        assertEquals(0L, blocks.single().startMs)
        assertEquals(44 * minute, blocks.single().endMs)
        assertTrue(blocks.single().description.contains("com.cursor 40m"))
        assertTrue(blocks.single().description.contains("com.messages 4m"))
    }

    @Test
    fun dominantBucketNamesTheBlock() {
        val blocks = coalesceCalendar(
            listOf(
                ForegroundInterval("com.youtube", 0, 40 * minute),
                ForegroundInterval("com.messages", 40 * minute, 50 * minute),
            ),
            emptyList(),
            config,
        )
        assertEquals("Entertainment", blocks.single().title)
    }

    @Test
    fun stretchUnderTheMinimumIsDropped() {
        val blocks = coalesceCalendar(
            listOf(ForegroundInterval("com.cursor", 0, 10 * minute)),
            emptyList(),
            config,
        )
        assertTrue(blocks.isEmpty())
    }

    @Test
    fun gapShorterThanTheMergeWindowStaysOneBlock() {
        val blocks = coalesceCalendar(
            listOf(
                ForegroundInterval("com.cursor", 0, 20 * minute),
                ForegroundInterval("com.cursor", 24 * minute, 44 * minute),
            ),
            emptyList(),
            config,
        )
        assertEquals(1, blocks.size)
        assertEquals(44 * minute, blocks.single().endMs - blocks.single().startMs)
    }

    @Test
    fun longGapSplitsBlocks() {
        val blocks = coalesceCalendar(
            listOf(
                ForegroundInterval("com.cursor", 0, 20 * minute),
                ForegroundInterval("com.cursor", 30 * minute, 50 * minute),
            ),
            emptyList(),
            config,
        )
        assertEquals(2, blocks.size)
        assertEquals("Work", blocks[0].title)
        assertEquals("Work", blocks[1].title)
    }

    @Test
    fun placeStretchLogsThePlaceBucket() {
        val blocks = coalesceCalendar(
            emptyList(),
            listOf(PlaceInterval("gym", 0, 40 * minute)),
            config,
        )
        assertEquals("Gym", blocks.single().title)
        assertTrue(blocks.single().description.contains("place:gym 40m"))
    }

    @Test
    fun bucketWithoutAutoLogFallsThroughToScattered() {
        val quiet = config.copy(
            buckets = listOf(ActivityBucket("work", "Work", packageIds = setOf("com.cursor"), autoLog = false)),
        )
        val blocks = coalesceCalendar(
            listOf(ForegroundInterval("com.cursor", 0, 30 * minute)),
            emptyList(),
            quiet,
        )
        assertEquals("Scattered", blocks.single().title)
    }

    @Test
    fun repeatedReconcileUpdatesTheSameEvent() {
        val first = CalendarBlock(0, 20 * minute, "Work", calendarDescription(mapOf("com.cursor" to 20 * minute), emptyMap()))
        val inserted = reconcileAutoBlocks(listOf(first), emptyList())
        assertEquals(1, inserted.size)
        assertEquals("", inserted.single().eventId)

        val stored = StoredCalendarEvent(
            eventId = "9",
            startMs = first.startMs,
            endMs = first.endMs,
            title = first.title,
            description = first.description,
        )
        val grown = first.copy(
            endMs = 40 * minute,
            description = calendarDescription(mapOf("com.cursor" to 40 * minute), emptyMap()),
        )
        val updated = reconcileAutoBlocks(listOf(grown), listOf(stored))
        assertEquals(1, updated.size)
        assertEquals("9", updated.single().eventId)
        assertEquals(40 * minute, updated.single().endMs)

        val after = stored.copy(endMs = grown.endMs, description = grown.description)
        assertTrue(reconcileAutoBlocks(listOf(grown), listOf(after)).isEmpty())
    }

    @Test
    fun userEditedEventWithoutTheMarkerIsLeftAlone() {
        val desired = CalendarBlock(
            0,
            30 * minute,
            "Work",
            calendarDescription(mapOf("com.cursor" to 30 * minute), emptyMap()),
        )
        val edited = StoredCalendarEvent(
            eventId = "4",
            startMs = 0,
            endMs = 30 * minute,
            title = "Study: ECE351",
            description = "notes",
        )
        assertTrue(reconcileAutoBlocks(listOf(desired), listOf(edited)).isEmpty())
        assertEquals("Study: ECE351", manualCalendarNote("Study: ECE351\n$CALENDAR_AUTO_MARKER\n$CALENDAR_SOURCE_PHONE"))
    }
}
