package dev.lockin.enforcer

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class AdultFlagsTest {
    @get:Rule
    val tmp = TemporaryFolder()

    @Test
    fun pruneDeletesOldestWhenAtCap() {
        val dir = tmp.newFolder("adult-flags")
        val older = File(dir, "flag-1-1.jpg").also { it.writeText("a") }
        older.setLastModified(1_000L)
        val newer = File(dir, "flag-2-2.jpg").also { it.writeText("b") }
        newer.setLastModified(2_000L)
        File(dir, "flags.jsonl").writeText("{}\n")

        // Same as ScreenCapture: at capacity delete one slot before the next write.
        AdultFlags.prune(dir, maxShots = 2)

        assertFalse(older.exists())
        assertTrue(newer.exists())
        assertTrue(File(dir, "flags.jsonl").exists())
        assertEquals(1, AdultFlags.countJpgs(dir))
    }

    @Test
    fun clearDirRemovesJsonlAndJpgs() {
        val dir = tmp.newFolder("adult-flags")
        File(dir, "flag-1-1.jpg").writeText("a")
        File(dir, "flags.jsonl").writeText("{}\n")

        AdultFlags.clearDir(dir)

        assertEquals(0, AdultFlags.countJpgs(dir))
        assertFalse(File(dir, "flags.jsonl").exists())
        assertTrue(dir.isDirectory)
    }
}
