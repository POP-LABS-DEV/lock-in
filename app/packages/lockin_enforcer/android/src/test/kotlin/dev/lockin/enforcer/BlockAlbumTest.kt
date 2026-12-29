package dev.lockin.enforcer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class BlockAlbumTest {
    @Test
    fun onePhotoStaysOnZero() {
        assertEquals(0, nextAlbumIndex(1, 0, emptyList()) { error("no roll") })
    }

    @Test
    fun twoPhotosFlipAwayFromCurrent() {
        val next = nextAlbumIndex(2, 0, emptyList()) { 0 }
        assertEquals(1, next)
    }

    @Test
    fun recentThreeAreSkippedWhenThePoolAllows() {
        // 0 current, recent 1/2/3 → only 4 left
        val next = nextAlbumIndex(5, 0, listOf(1, 2, 3)) { until ->
            assertEquals(1, until)
            0
        }
        assertEquals(4, next)
    }

    @Test
    fun tinyAlbumFallsBackToAnythingButCurrent() {
        // current 0, recent covers everyone else → pool collapses to {1}
        val next = nextAlbumIndex(2, 0, listOf(1, 0, 1)) { 0 }
        assertEquals(1, next)
    }

    @Test
    fun rollPicksInsideThePool() {
        val seen = mutableSetOf<Int>()
        repeat(20) { roll ->
            seen += nextAlbumIndex(4, 0, listOf(1)) { until ->
                assertTrue(until in 1..2)
                roll % until
            }
        }
        assertFalse(seen.contains(0))
        assertFalse(seen.contains(1))
        assertTrue(seen.contains(2) || seen.contains(3))
    }
}
