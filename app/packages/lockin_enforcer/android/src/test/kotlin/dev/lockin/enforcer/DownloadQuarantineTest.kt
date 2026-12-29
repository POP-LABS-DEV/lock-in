package dev.lockin.enforcer

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DownloadQuarantineTest {
    @get:Rule
    val tmp = TemporaryFolder()

    @Test
    fun undeletableSourceNeverLeavesOrphanedCopiesOnRepeatedRuns() {
        val qDir = tmp.newFolder("download-quarantine")
        val src = File(tmp.newFolder("namida"), "track.m4a").apply {
            writeBytes(ByteArray(4096) { 0x42 })
        }

        // Simulate Android scoped storage: cross-mount rename fails and local delete fails.
        for (tick in 1..5) {
            val result = DownloadQuarantine.quarantineFile(
                dir = qDir,
                source = src,
                useShizuku = false,
                shizukuReady = { false },
                shizukuDelete = { false },
                shizukuStat = { null },
                shizukuMove = { _, _ -> false },
                nowMs = 1_000_000L + tick * 60_000L,
                maxTotalBytes = 1024L * 1024L,
                maxFileBytes = 512L * 1024L,
                maxFiles = 10,
                minFreeBytes = 1024L,
                usableSpaceProvider = { 10L * 1024L * 1024L },
                allowDirectRename = false,
                deleteSource = { false },
            )
            assertNull("must fail closed when source cannot be deleted", result)
            assertTrue("source should still exist", src.exists())
            assertEquals("quarantine dir must remain completely empty", 0, qDir.listFiles()?.size ?: 0)
        }
    }

    @Test
    fun crossMountCopyCommitsWhenShizukuDeletesSource() {
        val qDir = tmp.newFolder("download-quarantine")
        val src = File(tmp.newFolder("namida"), "clip.mp4").apply {
            writeBytes(ByteArray(2048) { 0x11 })
        }

        val moved = DownloadQuarantine.quarantineFile(
            dir = qDir,
            source = src,
            useShizuku = true,
            shizukuReady = { true },
            shizukuDelete = { path -> File(path).delete() },
            shizukuStat = { null },
            shizukuMove = { _, _ -> false },
            nowMs = 2_000_000L,
            maxTotalBytes = 1024L * 1024L,
            maxFileBytes = 512L * 1024L,
            maxFiles = 10,
            minFreeBytes = 1024L,
            usableSpaceProvider = { 10L * 1024L * 1024L },
            allowDirectRename = false,
            deleteSource = { false },
        )

        assertNotNull(moved)
        assertFalse("source must be removed", src.exists())
        assertTrue("quarantined destination must exist", File(moved!!).isFile)
        assertEquals(2048L, File(moved).length())
    }

    @Test
    fun refusesOversizedFileBeforeCopying() {
        val qDir = tmp.newFolder("download-quarantine")
        val big = File(tmp.newFolder("namida"), "huge.mp4").apply {
            writeBytes(ByteArray(5000) { 0x55 })
        }

        val moved = DownloadQuarantine.quarantineFile(
            dir = qDir,
            source = big,
            useShizuku = false,
            shizukuReady = { false },
            shizukuDelete = { false },
            shizukuStat = { null },
            shizukuMove = { _, _ -> false },
            maxTotalBytes = 10_000L,
            maxFileBytes = 4096L,
            maxFiles = 10,
            minFreeBytes = 1024L,
            usableSpaceProvider = { 10L * 1024L * 1024L },
            allowDirectRename = false,
        )

        assertNull(moved)
        assertTrue(big.exists())
        assertEquals(0, qDir.listFiles()?.size ?: 0)
    }

    @Test
    fun refusesCopyWhenFreeSpaceBelowFloor() {
        val qDir = tmp.newFolder("download-quarantine")
        val src = File(tmp.newFolder("namida"), "clip.mp4").apply {
            writeBytes(ByteArray(2048) { 0x22 })
        }

        val moved = DownloadQuarantine.quarantineFile(
            dir = qDir,
            source = src,
            useShizuku = false,
            shizukuReady = { false },
            shizukuDelete = { false },
            shizukuStat = { null },
            shizukuMove = { _, _ -> false },
            maxTotalBytes = 100_000L,
            maxFileBytes = 50_000L,
            maxFiles = 10,
            minFreeBytes = 10_000L,
            usableSpaceProvider = { 11_000L }, // 11_000 - 2048 < 10_000
            allowDirectRename = false,
        )

        assertNull(moved)
        assertTrue(src.exists())
        assertEquals(0, qDir.listFiles()?.size ?: 0)
    }

    @Test
    fun evictsOldestQuarantineFilesToStayUnderCap() {
        val qDir = tmp.newFolder("download-quarantine")
        val old1 = File(qDir, "1000-old1.mp4").apply {
            writeBytes(ByteArray(3000) { 1 })
            setLastModified(1000L)
        }
        val old2 = File(qDir, "2000-old2.mp4").apply {
            writeBytes(ByteArray(3000) { 2 })
            setLastModified(2000L)
        }
        val src = File(tmp.newFolder("namida"), "new.mp4").apply {
            writeBytes(ByteArray(3000) { 3 })
        }

        val moved = DownloadQuarantine.quarantineFile(
            dir = qDir,
            source = src,
            useShizuku = false,
            shizukuReady = { false },
            shizukuDelete = { false },
            shizukuStat = { null },
            shizukuMove = { _, _ -> false },
            nowMs = 5000L,
            maxTotalBytes = 6500L,
            maxFileBytes = 4000L,
            maxFiles = 10,
            minFreeBytes = 1024L,
            usableSpaceProvider = { 10L * 1024L * 1024L },
        )

        assertNotNull(moved)
        assertFalse("oldest file must be evicted", old1.exists())
        assertTrue("newer file stays within budget", old2.exists())
        assertTrue("incoming file moved cleanly", File(moved!!).isFile)
        val total = qDir.listFiles()?.sumOf { it.length() } ?: 0L
        assertTrue("total bytes $total must stay <= 6500", total <= 6500L)
    }

    @Test
    fun elevatedSourcesStayInsidePublicDownloadRoots() {
        assertTrue(DownloadQuarantine.isAllowedQuarantineSource("/storage/emulated/0/Download/a.mp4"))
        assertTrue(DownloadQuarantine.isAllowedQuarantineSource("/storage/emulated/0/Namida/Downloads/a.mp4"))
        assertFalse(DownloadQuarantine.isAllowedQuarantineSource("/storage/emulated/0/Android/data/x"))
        assertFalse(DownloadQuarantine.isAllowedQuarantineSource("/data/local/tmp/x"))
        assertFalse(DownloadQuarantine.isAllowedQuarantineSource("/storage/emulated/0/Download/../Android/x"))
    }
}
