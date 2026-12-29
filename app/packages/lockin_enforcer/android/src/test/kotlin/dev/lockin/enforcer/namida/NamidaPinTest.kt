package dev.lockin.enforcer.namida

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NamidaPinTest {
    @Test
    fun pinAudioOnlySetsBothFlags() {
        val pinned = pinAudioOnlyJson("""{"isAudioOnlyMode":false,"other":1}""")
        assertNotNull(pinned)
        val state = parseNamidaPinState(pinned!!)
        assertNotNull(state)
        assertTrue(isAudioOnlyPinned(state!!))
        assertTrue(pinned.contains("\"other\":1") || pinned.contains("\"other\": 1"))
    }

    @Test
    fun emptyJsonBecomesPinnedObject() {
        val pinned = pinAudioOnlyJson("")
        assertNotNull(pinned)
        assertTrue(isAudioOnlyPinned(parseNamidaPinState(pinned!!)!!))
    }

    @Test
    fun unpinnedDetected() {
        val state = parseNamidaPinState("""{"isAudioOnlyMode":false,"rememberAudioOnly":true}""")
        assertNotNull(state)
        assertFalse(isAudioOnlyPinned(state!!))
        assertEquals(false, state.audioOnly)
    }

    @Test
    fun unpinClearsBothFlags() {
        val cleared = unpinAudioOnlyJson("""{"isAudioOnlyMode":true,"rememberAudioOnly":true,"other":1}""")
        assertNotNull(cleared)
        val state = parseNamidaPinState(cleared!!)
        assertNotNull(state)
        assertFalse(isAudioOnlyPinned(state!!))
        assertFalse(state.audioOnly)
        assertFalse(state.rememberAudioOnly)
        assertTrue(cleared.contains("\"other\":1") || cleared.contains("\"other\": 1"))
    }

    @Test
    fun unpinLeavesAnAlreadyOpenFile() {
        assertEquals(null, unpinAudioOnlyJson("""{"isAudioOnlyMode":false,"rememberAudioOnly":false}"""))
        assertEquals(null, unpinAudioOnlyJson(""))
        assertEquals(null, unpinAudioOnlyJson("not-json"))
    }

    @Test
    fun forceStopWhenFlipped() {
        val before = parseNamidaPinState("""{"isAudioOnlyMode":true,"rememberAudioOnly":true}""")!!
        assertTrue(isAudioOnlyPinned(before))
        val after = parseNamidaPinState("""{"isAudioOnlyMode":false,"rememberAudioOnly":false}""")!!
        assertFalse(isAudioOnlyPinned(after))
    }

    @Test
    fun pinAndUnpinYoutubeUpdatesV2ModifiedTimestamps() {
        val pinned = pinAudioOnlyJson("""{"_v":2,"ytDownloadLocation":"/sdcard/YT"}""", nowMs = 1234L)!!
        val obj = org.json.JSONObject(pinned)
        assertTrue(obj.getBoolean("isAudioOnlyMode"))
        assertTrue(obj.getBoolean("rememberAudioOnly"))
        assertEquals(1234L, obj.getJSONObject("_m").getLong("isAudioOnlyMode"))
        assertEquals(1234L, obj.getJSONObject("_m").getLong("rememberAudioOnly"))

        val cleared = unpinAudioOnlyJson(pinned, nowMs = 5678L)!!
        val released = org.json.JSONObject(cleared)
        assertFalse(released.getBoolean("isAudioOnlyMode"))
        assertFalse(released.getBoolean("rememberAudioOnly"))
        assertEquals(5678L, released.getJSONObject("_m").getLong("isAudioOnlyMode"))
    }

    @Test
    fun mainSettingsPinsAndReleasesVideoPlaybackAndDownloadAudioOnly() {
        val raw = """{"_v":2,"enableVideoPlayback":true,"downloadAudioOnly":false,"pitchBlack":true}"""
        val pinned = pinMainSettingsJson(raw, disableVideoPlayback = true, pinDownloadAudioOnly = true, nowMs = 100L)!!
        val obj = org.json.JSONObject(pinned)
        assertFalse(obj.getBoolean("enableVideoPlayback"))
        assertTrue(obj.getBoolean("downloadAudioOnly"))
        assertTrue(obj.getBoolean("pitchBlack"))
        assertEquals(100L, obj.getJSONObject("_m").getLong("enableVideoPlayback"))
        assertEquals(100L, obj.getJSONObject("_m").getLong("downloadAudioOnly"))

        // Already pinned returns null so caller skips rewrite & force-stop.
        assertEquals(null, pinMainSettingsJson(pinned, disableVideoPlayback = true, pinDownloadAudioOnly = true, nowMs = 200L))

        val released = releaseMainSettingsJson(pinned, releaseVideoPlayback = true, releaseDownloadAudioOnly = true, nowMs = 300L)!!
        val relObj = org.json.JSONObject(released)
        assertTrue(relObj.getBoolean("enableVideoPlayback"))
        assertFalse(relObj.getBoolean("downloadAudioOnly"))
        assertEquals(300L, relObj.getJSONObject("_m").getLong("enableVideoPlayback"))
        assertEquals(300L, relObj.getJSONObject("_m").getLong("downloadAudioOnly"))
    }

    @Test
    fun mainSettingsRefusesEmptyOrInvalidJson() {
        assertEquals(null, pinMainSettingsJson("", disableVideoPlayback = true, pinDownloadAudioOnly = true))
        assertEquals(null, pinMainSettingsJson("not-json", disableVideoPlayback = true, pinDownloadAudioOnly = true))
    }
}
