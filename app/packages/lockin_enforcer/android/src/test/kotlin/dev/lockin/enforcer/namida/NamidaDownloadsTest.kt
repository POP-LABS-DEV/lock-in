package dev.lockin.enforcer.namida

import dev.lockin.proto.extension.v1.NamidaDownloadGuard
import dev.lockin.proto.extension.v1.NamidaInstall
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NamidaDownloadsTest {
    @Test
    fun audioOnlyKeepsAudioDeletesVideo() {
        assertFalse(shouldDeleteDownload("track.m4a", DownloadGuard.AudioOnly))
        assertFalse(shouldDeleteDownload("song.opus", DownloadGuard.AudioOnly))
        assertTrue(shouldDeleteDownload("clip.mp4", DownloadGuard.AudioOnly))
        assertTrue(shouldDeleteDownload("clip.webm", DownloadGuard.AudioOnly))
        assertTrue(shouldDeleteDownload("mystery.bin", DownloadGuard.AudioOnly))
    }

    @Test
    fun blockAllDeletesEverything() {
        assertTrue(shouldDeleteDownload("track.m4a", DownloadGuard.BlockAll))
        assertTrue(shouldDeleteDownload("clip.mp4", DownloadGuard.BlockAll))
    }

    @Test
    fun offDeletesNothing() {
        assertFalse(shouldDeleteDownload("clip.mp4", DownloadGuard.Off))
    }

    @Test
    fun downloadLocationReadsYtSetting() {
        assertEquals(
            "/storage/emulated/0/Music/YT",
            downloadLocationFromYoutubeSettings(
                """{"ytDownloadLocation":"/storage/emulated/0/Music/YT/","isAudioOnlyMode":true}""",
            ),
        )
        assertEquals(NAMIDA_DOWNLOADS, downloadLocationFromYoutubeSettings(""))
        assertEquals(NAMIDA_DOWNLOADS, downloadLocationFromYoutubeSettings("{not-json"))
        assertEquals(NAMIDA_DOWNLOADS, downloadLocationFromYoutubeSettings("""{"other":1}"""))
    }

    @Test
    fun resolvedGuardPrefersEnumOverLegacyBool() {
        val audio = NamidaInstall.newBuilder()
            .setDeleteVideoDownloads(false)
            .setDownloadGuard(NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY)
            .build()
        assertEquals(DownloadGuard.AudioOnly, resolvedDownloadGuard(audio))

        val all = NamidaInstall.newBuilder()
            .setDownloadGuard(NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL)
            .build()
        assertEquals(DownloadGuard.BlockAll, resolvedDownloadGuard(all))

        val legacy = NamidaInstall.newBuilder()
            .setDeleteVideoDownloads(true)
            .build()
        assertEquals(DownloadGuard.AudioOnly, resolvedDownloadGuard(legacy))

        val off = NamidaInstall.getDefaultInstance()
        assertEquals(DownloadGuard.Off, resolvedDownloadGuard(off))
    }

    @Test
    fun tempPrefixesAndPartSegmentsFollowNamidaSemantics() {
        assertFalse(shouldDeleteDownload("/storage/emulated/0/Namida/Downloads/.tempa_1_2.mp4", DownloadGuard.AudioOnly))
        assertTrue(shouldDeleteDownload("/storage/emulated/0/Namida/Downloads/.tempa_1_2.mp4", DownloadGuard.BlockAll))
        assertTrue(shouldDeleteDownload("/storage/emulated/0/Namida/Downloads/.tempv_1_2.mp4", DownloadGuard.AudioOnly))
        assertTrue(shouldDeleteDownload("/storage/emulated/0/Namida/Downloads/.tempv_1_2.mp4.parts/0", DownloadGuard.AudioOnly))
        assertTrue(shouldDeleteDownload("/storage/emulated/0/Namida/Downloads/video.mp4.part", DownloadGuard.AudioOnly))
        assertFalse(shouldDeleteDownload("/storage/emulated/0/Namida/Downloads/song.m4a.part", DownloadGuard.AudioOnly))
    }

    @Test
    fun sweepRootsRejectUnsafePathsAndIncludeDefault() {
        assertEquals(
            listOf("/storage/emulated/0/Music/YT", NAMIDA_DOWNLOADS),
            namidaSweepRoots("""{"ytDownloadLocation":"/storage/emulated/0/Music/YT/"}"""),
        )
        assertEquals(
            listOf(NAMIDA_DOWNLOADS),
            namidaSweepRoots("""{"ytDownloadLocation":"/storage/emulated/0"}"""),
        )
        assertEquals(
            listOf(NAMIDA_DOWNLOADS),
            namidaSweepRoots("""{"ytDownloadLocation":"/"}"""),
        )
        assertFalse(isSafeNamidaSweepRoot("/storage/emulated/0/DCIM"))
        assertFalse(isSafeNamidaSweepRoot("/storage/emulated/0/Documents/secret"))
        assertFalse(isSafeNamidaSweepRoot("/storage/emulated/0/Android/data"))
        assertFalse(isSafeNamidaSweepRoot("/data/local/tmp"))
        assertFalse(isSafeNamidaSweepRoot("/storage/emulated/0/Music/../DCIM"))
        assertTrue(isSafeNamidaSweepRoot("/storage/emulated/0/Namida/Downloads"))
        assertTrue(isSafeNamidaSweepRoot("/storage/emulated/0/Download/YT"))
        assertTrue(isSafeNamidaSweepRoot("/storage/emulated/0/Downloads"))
    }
}
