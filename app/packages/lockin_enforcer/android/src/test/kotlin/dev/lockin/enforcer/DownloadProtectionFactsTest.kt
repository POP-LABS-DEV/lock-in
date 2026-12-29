package dev.lockin.enforcer

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DownloadProtectionFactsTest {
    @get:Rule
    val dir = TemporaryFolder()

    @After
    fun reset() = DownloadProtectionFacts.clearAllSignals()

    @Test
    fun lockedBootNeverRequestsFilesAndUnlockKeepsPendingRows() {
        val file = dir.newFile("download-protection-queue.json")
        val saved = """{"last_ingress_ms":123,"items":[{"id":"pending","path":"/Download/test","risky":true}]}"""
        file.writeText(saved)
        assertFalse(DownloadProtectionFacts.load(false) { error("credential storage touched") })
        assertEquals(saved, file.readText())
        assertTrue(DownloadProtectionFacts.load(true) { dir.root })
        assertEquals("pending", DownloadProtectionFacts.snapshot().itemsList.single().id)
        assertTrue(DownloadProtectionFacts.snapshot().itemsList.single().risky)
        assertFalse(DownloadProtectionFacts.load(false) { error("credential storage touched") })
        assertEquals("pending", DownloadProtectionFacts.snapshot().itemsList.single().id)
    }

    @Test
    fun unreadableQueueIsNotReplacedWithAnEmptyOne() {
        val file = dir.newFile("download-protection-queue.json")
        file.writeText("{")
        assertFalse(DownloadProtectionFacts.load(true) { dir.root })
        assertEquals("{", file.readText())
        file.writeText("""{"items":[{"id":"saved","path":"/Download/one"}]}""")
        assertTrue(DownloadProtectionFacts.load(true) { dir.root })
        assertEquals("saved", DownloadProtectionFacts.snapshot().itemsList.single().id)
    }
}
