package dev.lockin.enforcer

import java.io.ByteArrayInputStream
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class SiteListSyncTest {
    @Test
    fun bodyOverTheCapLeavesTheIndex() {
        val root = File(System.getProperty("java.io.tmpdir"), "lockin-list-cap-${System.nanoTime()}")
        val index = File(root, "site-lists/ad.idx")
        index.parentFile.mkdirs()
        index.writeBytes("keep".toByteArray())
        val body = File(root, "site-lists/ad.body.tmp")
        val error = writeCapped(ByteArrayInputStream(ByteArray(8)), body, cap = 4)
        assertEquals("too_large", error)
        assertFalse(body.exists())
        assertEquals("keep", index.readBytes().decodeToString())
        assertEquals("too_large", listFetchError(200, SITE_LIST_BODY_CAP + 1))
        root.deleteRecursively()
    }
}
