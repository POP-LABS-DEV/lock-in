package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class NetDesireFileTest {
    @Test
    fun desireFileKeepsAlwaysOnFiltersAndDoesNotStartWhenDisabled() {
        val dir = Files.createTempDirectory("lockin-desire").toFile()
        val file = File(dir, "net_desire.json")
        val written = NetDesire(
            networking = "disabled",
            hold = "manual_disconnect",
            alwaysOn = "enabled",
            privacyFiltering = "unspecified",
            privacyFilter = listOf("ads", "trackers"),
            replacePrivacyFilter = true,
            forceSlot = true,
        )
        file.writeText(encodeNetDesire(written))
        val text = file.readText()
        file.delete()
        dir.delete()
        val read = decodeNetDesire(text)
        assertEquals("enabled", read.alwaysOn)
        assertEquals(listOf("ads", "trackers"), read.privacyFilter)
        assertTrue(read.replacePrivacyFilter)
        assertTrue(read.forceSlot)
        assertEquals("manual_disconnect", read.hold)
        assertEquals("disabled", read.networking)
        assertEquals("unspecified", read.privacyFiltering)
        assertFalse(captureRequested(read))
        assertFalse(text.contains("PrivateKey"))
        assertTrue(text.contains("\"always_on\""))
        assertTrue(text.contains("\"privacy_filter\""))
        assertTrue(text.contains("\"replace_privacy_filter\""))

        val missing = decodeNetDesire(null)
        assertEquals("unspecified", missing.networking)
        assertEquals("unspecified", missing.alwaysOn)
        assertTrue(missing.privacyFilter.isEmpty())
        assertFalse(missing.replacePrivacyFilter)
        assertFalse(missing.forceSlot)
        assertFalse(captureRequested(missing))
    }

    @Test
    fun oldFileWithoutPrivacyDoesNotInventFilters() {
        val desire = decodeNetDesire("""{"networking":"enabled","hold":"manual_disconnect"}""")
        assertEquals("enabled", desire.networking)
        assertEquals("manual_disconnect", desire.hold)
        assertEquals("unspecified", desire.alwaysOn)
        assertTrue(desire.privacyFilter.isEmpty())
        assertFalse(desire.replacePrivacyFilter)
        assertFalse(desire.forceSlot)
        assertTrue(captureRequested(desire))
        assertFalse(captureRequested(decodeNetDesire("""{"networking":"disabled","hold":"manual_disconnect"}""")))
    }

    @Test
    fun commitWritesBeforeActivationAndAFailedWriteKeepsThePreviousFile() {
        val dir = Files.createTempDirectory("lockin-desire-order").toFile()
        val file = File(dir, DesireStore.FILE_NAME)
        assertTrue(DesireStore.update(dir) {
            NetDesire(networking = "disabled", hold = "manual_disconnect")
        })
        var saw = ""
        val committed = DesireStore.commitThen(
            dir,
            { current -> current.copy(networking = "enabled", egress = "local_direct") },
            {
                saw = file.readText()
                "started"
            },
            { false },
        )
        assertEquals("started", committed.value)
        assertFalse(committed.rollbackFailed)
        assertTrue(saw.contains("\"networking\":\"enabled\""))
        assertEquals("disabled", DesireStore.read(dir).networking)
        assertEquals("manual_disconnect", DesireStore.read(dir).hold)

        val staged = File(dir, "${DesireStore.FILE_NAME}.tmp")
        assertTrue(staged.mkdir())
        var ran = false
        val failed = DesireStore.commitThen(
            dir,
            { current -> current.copy(networking = "enabled") },
            {
                ran = true
                "no"
            },
            { true },
        )
        assertFalse(ran)
        assertNull(failed.value)
        assertEquals("disabled", DesireStore.read(dir).networking)
        file.delete()
        staged.delete()
        dir.delete()
    }

    @Test
    fun concurrentDesireUpdatesKeepBothFields() {
        val dir = Files.createTempDirectory("lockin-desire-race").toFile()
        assertTrue(DesireStore.update(dir) { NetDesire() })
        val start = java.util.concurrent.CountDownLatch(1)
        val done = java.util.concurrent.CountDownLatch(2)
        Thread {
            start.await()
            repeat(40) { DesireStore.update(dir) { it.copy(networking = "enabled") } }
            done.countDown()
        }.start()
        Thread {
            start.await()
            repeat(40) { DesireStore.update(dir) { it.copy(hold = "manual_disconnect") } }
            done.countDown()
        }.start()
        start.countDown()
        assertTrue(done.await(10, java.util.concurrent.TimeUnit.SECONDS))
        val read = DesireStore.read(dir)
        assertEquals("enabled", read.networking)
        assertEquals("manual_disconnect", read.hold)
        File(dir, DesireStore.FILE_NAME).delete()
        dir.delete()
    }

    @Test
    fun rejectedCommitRestoresItsFieldAfterAnotherFieldIsWritten() {
        val dir = Files.createTempDirectory("lockin-desire-field-rollback").toFile()
        assertTrue(DesireStore.update(dir) {
            NetDesire(networking = "disabled", alwaysOn = "enabled")
        })
        val committed = DesireStore.commitThen(
            dir,
            { current -> current.copy(networking = "enabled") },
            {
                assertEquals("enabled", DesireStore.read(dir).networking)
                assertTrue(DesireStore.update(dir) { it.copy(hold = "manual_disconnect") })
                "rejected"
            },
            { false },
        )
        assertEquals("rejected", committed.value)
        assertFalse(committed.rollbackFailed)
        val read = DesireStore.read(dir)
        assertEquals("disabled", read.networking)
        assertEquals("manual_disconnect", read.hold)
        assertEquals("enabled", read.alwaysOn)
        File(dir, DesireStore.FILE_NAME).delete()
        dir.delete()
    }
}
