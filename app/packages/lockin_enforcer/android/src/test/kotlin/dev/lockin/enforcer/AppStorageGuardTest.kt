package dev.lockin.enforcer

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class AppStorageGuardTest {
    @get:Rule
    val tmp = TemporaryFolder()

    @Test
    fun emergencyPurgeClearsBloatedQuarantineWhilePreservingCoreState() {
        val filesDir = tmp.newFolder("files")
        val cacheDir = tmp.newFolder("cache")
        val externalDir = tmp.newFolder("external")

        // Protected core files that must never be touched.
        val policy = File(filesDir, "policy_bundle.pb").apply { writeBytes(ByteArray(256) { 7 }) }
        val visionDir = File(filesDir, "vision").apply { mkdirs() }
        val model = File(visionDir, "adult.onnx").apply { writeBytes(ByteArray(1024) { 9 }) }

        // Bloated quarantine (simulating low free space on device).
        val qDir = File(filesDir, DownloadQuarantine.DIR_NAME).apply { mkdirs() }
        val leaked1 = File(qDir, "100-song.m4a").apply { writeBytes(ByteArray(8192) { 1 }) }
        val leaked2 = File(qDir, "200-song.m4a").apply { writeBytes(ByteArray(8192) { 2 }) }
        val partialTmp = File(qDir, ".quarantine-300.tmp").apply { writeBytes(ByteArray(4096) { 3 }) }

        val report = AppStorageGuard.enforceDirectories(
            filesDir = filesDir,
            cacheDir = cacheDir,
            externalFilesDir = externalDir,
            nowMs = 10_000L,
            minFreeBytes = 1024L * 1024L * 1024L,
            usableSpaceProvider = { 512L * 1024L }, // Simulate critically low disk space (< 1 GiB)
        )

        assertTrue("emergency purge must trigger on low disk space", report.quarantine.emergencyPurged)
        assertEquals(3, report.quarantine.removedFiles)
        assertEquals(8192L * 2 + 4096L, report.quarantine.freedBytes)
        assertFalse(leaked1.exists())
        assertFalse(leaked2.exists())
        assertFalse(partialTmp.exists())

        // Core state must remain intact.
        assertTrue("policy bundle must be preserved", policy.isFile)
        assertTrue("vision model must be preserved", model.isFile)
    }

    @Test
    fun trimBucketRemovesStaleTmpOldAgeAndEvictsByLru() {
        val dir = tmp.newFolder("bucket")
        val staleTmp = File(dir, ".partial.tmp").apply { writeBytes(ByteArray(100)) }
        val expired = File(dir, "expired.bin").apply {
            writeBytes(ByteArray(500))
            setLastModified(1_000L)
        }
        val old = File(dir, "old.bin").apply {
            writeBytes(ByteArray(600))
            setLastModified(90_000L)
        }
        val newest = File(dir, "newest.bin").apply {
            writeBytes(ByteArray(600))
            setLastModified(99_000L)
        }

        val report = AppStorageGuard.trimBucket(
            dir = dir,
            maxBytes = 700L,
            maxFiles = 5,
            maxAgeMs = 50_000L,
            emergencyPurgeBytes = 10_000L,
            nowMs = 100_000L,
            minFreeBytes = 100L,
            purgeTempFiles = true,
            usableSpaceProvider = { 10_000_000L },
        )

        assertFalse(report.emergencyPurged)
        assertFalse(staleTmp.exists())
        assertFalse(expired.exists())
        assertFalse("old file should be evicted to fit maxBytes=700", old.exists())
        assertTrue("newest file should remain", newest.exists())
        assertEquals(600L, report.remainingBytes)
        assertEquals(1, report.remainingFiles)
    }
}
