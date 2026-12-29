package dev.lockin.enforcer.install

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ExtensionExporterTest {
    @Test
    fun exportingWritesAReadableFile() {
        val data = "lockin-firefox-xpi-bytes".toByteArray()
        val target = File.createTempFile("lockin-xpi", ".xpi")
        target.deleteOnExit()

        val copied = ByteArrayInputStream(data).use { input ->
            target.outputStream().use { output -> copyStream(input, output) }
        }

        assertTrue(copied)
        assertTrue(target.canRead())
        assertArrayEquals(data, target.readBytes())
    }

    @Test
    fun aCopyThatFailsIsNotReportedAsExported() {
        val target = File.createTempFile("lockin-xpi", ".xpi")
        target.deleteOnExit()

        val copied = failingStream().use { input ->
            target.outputStream().use { output -> copyStream(input, output) }
        }

        assertFalse(copied)
    }

    private fun failingStream(): InputStream =
        object : InputStream() {
            override fun read(): Int = throw IOException("boom")
        }
}
