package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.DownloadProtectionConfig
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DownloadProtectionConfigTest {
    @Test
    fun defaultsWhenConfigMissing() {
        val settings = downloadProtectionSettings(PolicyBundle.getDefaultInstance())
        assertEquals(THREAT_NEW_ONLY, settings.threatMode)
        assertTrue(settings.detectYoutubeMedia)
        assertEquals(30, settings.graceSeconds)
        assertEquals(200, settings.libraryScanMaxFiles)
        assertEquals(DEFAULT_MIME_WATCH, settings.mimeWatch)
    }

    @Test
    fun readsSavedThreatAndShizuku() {
        val bundle = PolicyBundle.newBuilder()
            .setDownloadProtection(
                DownloadProtectionConfig.newBuilder()
                    .setThreatMode(THREAT_NEW_AND_LIBRARY)
                    .setUseShizukuWhenAvailable(true)
                    .setDetectYoutubeMedia(false)
                    .setGraceSeconds(10)
                    .setLibraryScanMaxFiles(50)
                    .addMimeWatch("video/*")
                    .build(),
            )
            .build()
        val settings = downloadProtectionSettings(bundle)
        assertEquals(THREAT_NEW_AND_LIBRARY, settings.threatMode)
        assertTrue(settings.useShizuku)
        assertFalse(settings.detectYoutubeMedia)
        assertEquals(10, settings.graceSeconds)
        assertEquals(50, settings.libraryScanMaxFiles)
        assertEquals(listOf("video/*"), settings.mimeWatch)
    }

    @Test
    fun installedFlagFollowsExtensionRow() {
        val empty = PolicyBundle.getDefaultInstance().toByteArray()
        assertFalse(downloadProtectionInstalled(empty))
        val installed = PolicyBundle.newBuilder()
            .addExtensions(
                InstalledExtension.newBuilder()
                    .setEnabled(true)
                    .setManifest(
                        ExtensionManifest.newBuilder()
                            .setId(DOWNLOAD_PROTECTION_EXTENSION_ID),
                    ),
            )
            .build()
            .toByteArray()
        assertTrue(downloadProtectionInstalled(installed))
    }
}
