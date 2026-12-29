package dev.lockin.enforcer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DownloadScanTest {
    private val settings = DownloadProtectionSettings(
        threatMode = THREAT_NEW_ONLY,
        useShizuku = false,
        mimeWatch = DEFAULT_MIME_WATCH,
        detectNsfwImages = false,
        detectYoutubeMedia = true,
        detectAudioFingerprints = false,
        graceSeconds = 30,
        libraryScanMaxFiles = 200,
    )

    @Test
    fun youtubePathIsRisky() {
        val tags = DownloadScan.tags(
            "/storage/emulated/0/Download/ytimg-watch-abc.mp4",
            "video/mp4",
            "",
            settings,
        )
        assertTrue(tags.contains("youtube"))
        assertTrue(DownloadScan.isRisky(tags))
    }

    @Test
    fun plainAudioIsNotRisky() {
        val tags = DownloadScan.tags(
            "/storage/emulated/0/Download/song.m4a",
            "audio/mp4",
            "",
            settings,
        )
        assertTrue(tags.contains("audio"))
        assertFalse(DownloadScan.isRisky(tags))
    }

    @Test
    fun nsfwNameIsRisky() {
        val tags = DownloadScan.tags(
            "/storage/emulated/0/Download/pornhub-clip.mp4",
            "video/mp4",
            "",
            settings,
        )
        assertTrue(tags.contains("nsfw_name"))
        assertTrue(DownloadScan.isRisky(tags))
    }

    @Test
    fun mimeWatchFiltersOutsideTypes() {
        val narrow = settings.copy(mimeWatch = listOf("audio/*"))
        val tags = DownloadScan.tags(
            "/storage/emulated/0/Download/clip.mp4",
            "video/mp4",
            "",
            narrow,
        )
        assertTrue(tags.isEmpty())
    }

    @Test
    fun namidaVideoAndTempvAreRiskyAndAutoQuarantined() {
        val tempvPath = "/storage/emulated/0/Namida/Downloads/.tempv_12_34.mp4.parts/0"
        val tempvTags = DownloadScan.tags(tempvPath, "application/octet-stream", "", settings)
        assertTrue(tempvTags.contains("video"))
        assertTrue(tempvTags.contains("tempv"))
        assertTrue(tempvTags.contains("source_namida"))
        assertTrue(DownloadScan.isRisky(tempvTags))

        val row = DownloadQueueRow(
            id = "1",
            path = tempvPath,
            displayName = "0",
            mime = "application/octet-stream",
            sourcePackage = "com.msob7y.namida",
            tags = tempvTags,
            observedAtUnixMs = 0L,
            risky = true,
        )
        assertTrue(
            DownloadScan.shouldAutoQuarantineNamida(
                row,
                settings,
                dev.lockin.enforcer.namida.DownloadGuard.AudioOnly,
            ),
        )
        assertTrue(
            DownloadScan.shouldAutoQuarantineNamida(
                row,
                settings,
                dev.lockin.enforcer.namida.DownloadGuard.Off,
            ),
        )

        val audioRow = row.copy(
            id = "2",
            path = "/storage/emulated/0/Namida/Downloads/song.m4a",
            displayName = "song.m4a",
            mime = "audio/mp4",
            tags = listOf("audio", "source_namida"),
            risky = false,
        )
        assertFalse(
            DownloadScan.shouldAutoQuarantineNamida(
                audioRow,
                settings,
                dev.lockin.enforcer.namida.DownloadGuard.AudioOnly,
            ),
        )
        assertTrue(
            DownloadScan.shouldAutoQuarantineNamida(
                audioRow,
                settings,
                dev.lockin.enforcer.namida.DownloadGuard.BlockAll,
            ),
        )
    }
}
