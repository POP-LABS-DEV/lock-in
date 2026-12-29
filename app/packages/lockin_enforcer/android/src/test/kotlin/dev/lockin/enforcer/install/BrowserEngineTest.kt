package dev.lockin.enforcer.install

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class BrowserEngineTest {
    @Test
    fun aBundledChromiumLibraryIsAnEngineAndAFlutterLibraryIsNot() {
        val dir = Files.createTempDirectory("lockin-engine")
        val engine = dir.resolve("engine.apk").toFile()
        val plain = dir.resolve("plain.apk").toFile()
        zip(engine, "lib/arm64-v8a/libmonochrome.so")
        zip(plain, "lib/arm64-v8a/libflutter.so")
        val brave = dir.resolve("brave.apk").toFile()
        zip(brave, "lib/arm64-v8a/libbrave.so")
        assertTrue(engineZip(engine.path))
        assertTrue(engineZip(brave.path))
        assertFalse(engineZip(plain.path))
        assertFalse(engineZip(null))
        assertTrue(isWebViewProvider("com.google.android.webview"))
        assertTrue(isWebViewProvider("com.google.android.trichromelibrary"))
        assertFalse(isWebViewProvider("com.example.cromite"))
        dir.toFile().deleteRecursively()
    }

    private fun zip(file: java.io.File, entry: String) {
        ZipOutputStream(file.outputStream()).use { zip ->
            zip.putNextEntry(ZipEntry(entry))
            zip.write(byteArrayOf(0))
            zip.closeEntry()
        }
    }
}
