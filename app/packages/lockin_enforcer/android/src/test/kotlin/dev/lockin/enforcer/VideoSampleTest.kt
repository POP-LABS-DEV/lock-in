package dev.lockin.enforcer

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VideoSampleTest {
    @Test
    fun aPlayingVideoSamplesAndASafeScoreDoesNotStopIt() {
        val nodes = listOf(node("android.widget.VideoView"))
        assertTrue(VideoSample.playing("chrisalexanderpop.lockin.app.harness", nodes, emptyList()))
        assertTrue(
            VideoSample.keepGoing(
                foreground = "chrisalexanderpop.lockin.app.harness",
                armed = "chrisalexanderpop.lockin.app.harness",
                playing = true,
                blocked = false,
            ),
        )
    }

    @Test
    fun leavingTheAppStopsTheSamplerButIdleStillResamples() {
        assertFalse(
            VideoSample.keepGoing(
                foreground = "com.android.deskclock",
                armed = "chrisalexanderpop.lockin.app.harness",
                playing = true,
                blocked = false,
            ),
        )
        val paused = listOf(Playback("chrisalexanderpop.lockin.app.harness", playing = false))
        val nodes = listOf(node("android.widget.VideoView"))
        assertFalse(VideoSample.playing("chrisalexanderpop.lockin.app.harness", nodes, paused))
        // Screen-watch keeps the interval timer even when nothing is playing.
        assertTrue(
            VideoSample.keepGoing(
                foreground = "chrisalexanderpop.lockin.app.harness",
                armed = "chrisalexanderpop.lockin.app.harness",
                playing = false,
                blocked = false,
            ),
        )
    }

    @Test
    fun aBlockStopsTheSampler() {
        assertFalse(
            VideoSample.keepGoing(
                foreground = "chrisalexanderpop.lockin.app.harness",
                armed = "chrisalexanderpop.lockin.app.harness",
                playing = true,
                blocked = true,
            ),
        )
    }

    @Test
    fun aNonVideoAppDoesNotGetTheTimer() {
        val notes = listOf(node("android.widget.TextView"))
        assertFalse(VideoSample.playing("com.example.notes", notes, emptyList()))
        val music = listOf(Playback("com.example.music", playing = true))
        assertFalse(VideoSample.playing("com.example.music", notes, music))
    }

    @Test
    fun aPlayingSessionWithASurfaceCountsAndAPausedOneDoesNot() {
        val surface = listOf(node("android.view.SurfaceView"))
        val playing = listOf(Playback("com.example.player", playing = true))
        val paused = listOf(Playback("com.example.player", playing = false))
        assertTrue(VideoSample.playing("com.example.player", surface, playing))
        assertFalse(VideoSample.playing("com.example.player", surface, paused))
        assertFalse(VideoSample.playing("com.example.player", surface, emptyList()))
    }

    @Test
    fun aBlackSplashIsBlankAndAColoredFrameIsNot() {
        assertTrue(BlankFrame.isBlank(ByteArray(4), 1, 1))
        val red = byteArrayOf(255.toByte(), 0, 0, 255.toByte())
        assertFalse(BlankFrame.isBlank(red, 1, 1))
        assertTrue(BlankFrame.isBlank(ByteArray(0), 1, 1))
    }

    @Test
    fun aGrayPageIsBlankAndADarkPictureIsNot() {
        val page = fill(10, 0x44, 0x44, 0x44)
        assertTrue(BlankFrame.isBlank(page, 10, 1))
        // One chrome pixel does not make the page a picture.
        page[0] = 0xff.toByte()
        page[1] = 0xff.toByte()
        page[2] = 0xff.toByte()
        assertTrue(BlankFrame.isBlank(page, 10, 1))
        page[4] = 180.toByte()
        page[5] = 40
        page[6] = 30
        assertFalse(BlankFrame.isBlank(page, 10, 1))
        val dark = fill(6, 30, 28, 26)
        dark[0] = 48
        dark[1] = 40
        dark[2] = 36
        assertFalse(BlankFrame.isBlank(dark, 6, 1))
        assertFalse(BlankFrame.isBlank(fill(4, 16, 16, 16), 4, 1))
    }

    private fun fill(count: Int, red: Int, green: Int, blue: Int): ByteArray {
        val bytes = ByteArray(count * 4)
        var index = 0
        while (index < bytes.size) {
            bytes[index] = red.toByte()
            bytes[index + 1] = green.toByte()
            bytes[index + 2] = blue.toByte()
            bytes[index + 3] = 0xff.toByte()
            index += 4
        }
        return bytes
    }

    private fun node(className: String) = CapturedNode(
        text = "",
        contentDesc = "",
        viewId = "",
        className = className,
        packageName = "chrisalexanderpop.lockin.app.harness",
        focused = false,
    )
}
