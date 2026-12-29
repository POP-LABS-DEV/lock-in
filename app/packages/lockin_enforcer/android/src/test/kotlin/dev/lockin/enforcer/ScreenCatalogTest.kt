package dev.lockin.enforcer

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenCatalogTest {
    @Test
    fun refreshRewritesAStaleCatalog() {
        val dir = File.createTempFile("catalog", "dir").apply {
            delete()
            mkdirs()
        }
        val dest = File(dir, "models.toml")
        dest.writeText("[falcons]\n")
        assertTrue(ScreenCatalog.refresh("[marqo]\n".toByteArray(), dest))
        assertEquals("[marqo]\n", dest.readText())
        assertFalse(ScreenCatalog.refresh("[marqo]\n".toByteArray(), dest))
        dir.deleteRecursively()
    }

    @Test
    fun aVerifiedWeightChangeInvalidatesBothCatalogStampCachesOnce() {
        val dest = File.createTempFile("catalog", ".toml")
        val asset = "[marqo]\n".toByteArray()
        dest.writeBytes(asset)
        val old = dest.lastModified()
        assertTrue(ScreenCatalog.refresh(asset, dest, weightsChanged = true))
        val current = dest.lastModified()
        assertTrue(old != current)
        assertFalse(ScreenCatalog.refresh(asset, dest))
        assertEquals(current, dest.lastModified())
        assertTrue(dest.readBytes().contentEquals(asset))
        dest.delete()
    }
}
