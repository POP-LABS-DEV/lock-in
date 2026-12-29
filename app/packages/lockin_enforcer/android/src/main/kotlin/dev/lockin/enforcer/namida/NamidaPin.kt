package dev.lockin.enforcer.namida

import org.json.JSONObject

internal const val NAMIDA_EXTENSION_ID = "lock-in.extension.com.msob7y.namida"
internal const val NAMIDA_PACKAGE = "com.msob7y.namida"
internal const val NAMIDA_YOUTUBE_SETTINGS =
    "/storage/emulated/0/Android/data/$NAMIDA_PACKAGE/files/namida_settings_youtube.json"
internal const val NAMIDA_SETTINGS =
    "/storage/emulated/0/Android/data/$NAMIDA_PACKAGE/files/namida_settings.json"

/** Written beside Namida's settings only after Lock-In pins audio-only. */
internal const val NAMIDA_AUDIO_ONLY_MARKER =
    "/storage/emulated/0/Android/data/$NAMIDA_PACKAGE/files/.lockin-audio-only"

/** Written beside Namida's main settings only after Lock-In disables enableVideoPlayback. */
internal const val NAMIDA_VIDEO_PLAYBACK_MARKER =
    "/storage/emulated/0/Android/data/$NAMIDA_PACKAGE/files/.lockin-video-playback"

/** Written beside Namida's main settings only after Lock-In pins downloadAudioOnly. */
internal const val NAMIDA_DOWNLOAD_AUDIO_ONLY_MARKER =
    "/storage/emulated/0/Android/data/$NAMIDA_PACKAGE/files/.lockin-download-audio-only"

/** Result of reading or pinning Namida's YouTube settings JSON. */
internal data class NamidaPinState(
    val audioOnly: Boolean,
    val rememberAudioOnly: Boolean,
    val raw: String,
)

/** Result of reading Namida's main settings JSON (`namida_settings.json`). */
internal data class NamidaMainSettingsState(
    val videoPlaybackEnabled: Boolean,
    val hasVideoPlaybackKey: Boolean,
    val downloadAudioOnly: Boolean,
    val hasDownloadAudioOnlyKey: Boolean,
    val raw: String,
)

private fun stampModified(obj: JSONObject, key: String, nowMs: Long) {
    if (obj.optInt("_v", 0) >= 2 || obj.has("_m")) {
        val modified = obj.optJSONObject("_m") ?: JSONObject().also { obj.put("_m", it) }
        modified.put(key, nowMs)
    }
}

/**
 * Forces audio-only flags. Returns null when [raw] is not an object.
 * Keeps other keys and bumps Namida v2 `_m` timestamps when present.
 * Caller writes the string back in place.
 */
internal fun pinAudioOnlyJson(raw: String, nowMs: Long = System.currentTimeMillis()): String? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) {
        return JSONObject()
            .put("isAudioOnlyMode", true)
            .put("rememberAudioOnly", true)
            .toString()
    }
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return null
    }
    obj.put("isAudioOnlyMode", true)
    obj.put("rememberAudioOnly", true)
    stampModified(obj, "isAudioOnlyMode", nowMs)
    stampModified(obj, "rememberAudioOnly", nowMs)
    return obj.toString()
}

internal fun parseNamidaPinState(raw: String): NamidaPinState? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) {
        return NamidaPinState(audioOnly = false, rememberAudioOnly = false, raw = raw)
    }
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return null
    }
    return NamidaPinState(
        audioOnly = obj.optBoolean("isAudioOnlyMode", false),
        rememberAudioOnly = obj.optBoolean("rememberAudioOnly", false),
        raw = raw,
    )
}

/** True when audio-only is already pinned. */
internal fun isAudioOnlyPinned(state: NamidaPinState): Boolean =
    state.audioOnly && state.rememberAudioOnly

/**
 * Clears audio-only flags. Returns null when [raw] is missing, not an object,
 * or already allows video, so the caller does not rewrite a file it does not own.
 */
internal fun unpinAudioOnlyJson(raw: String, nowMs: Long = System.currentTimeMillis()): String? {
    val state = parseNamidaPinState(raw) ?: return null
    if (!state.audioOnly && !state.rememberAudioOnly) return null
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return null
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return null
    }
    obj.put("isAudioOnlyMode", false)
    obj.put("rememberAudioOnly", false)
    stampModified(obj, "isAudioOnlyMode", nowMs)
    stampModified(obj, "rememberAudioOnly", nowMs)
    return obj.toString()
}

internal fun parseNamidaMainSettings(raw: String): NamidaMainSettingsState? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return null
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return null
    }
    return NamidaMainSettingsState(
        videoPlaybackEnabled = obj.optBoolean("enableVideoPlayback", true),
        hasVideoPlaybackKey = obj.has("enableVideoPlayback"),
        downloadAudioOnly = obj.optBoolean("downloadAudioOnly", false),
        hasDownloadAudioOnlyKey = obj.has("downloadAudioOnly"),
        raw = raw,
    )
}

/**
 * Pins `enableVideoPlayback: false` and/or `downloadAudioOnly: true` on an existing
 * `namida_settings.json`. Returns null when [raw] is missing, invalid, or already
 * matches the requested pins.
 */
internal fun pinMainSettingsJson(
    raw: String,
    disableVideoPlayback: Boolean,
    pinDownloadAudioOnly: Boolean,
    nowMs: Long = System.currentTimeMillis(),
): String? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return null
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return null
    }
    var changed = false
    if (disableVideoPlayback && (!obj.has("enableVideoPlayback") || obj.optBoolean("enableVideoPlayback", true))) {
        obj.put("enableVideoPlayback", false)
        stampModified(obj, "enableVideoPlayback", nowMs)
        changed = true
    }
    if (pinDownloadAudioOnly && !obj.optBoolean("downloadAudioOnly", false)) {
        obj.put("downloadAudioOnly", true)
        stampModified(obj, "downloadAudioOnly", nowMs)
        changed = true
    }
    return if (changed) obj.toString() else null
}

/**
 * Restores `enableVideoPlayback: true` and/or `downloadAudioOnly: false` on an existing
 * `namida_settings.json`. Returns null when [raw] is missing, invalid, or unchanged.
 */
internal fun releaseMainSettingsJson(
    raw: String,
    releaseVideoPlayback: Boolean,
    releaseDownloadAudioOnly: Boolean,
    nowMs: Long = System.currentTimeMillis(),
): String? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return null
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return null
    }
    var changed = false
    if (releaseVideoPlayback && obj.has("enableVideoPlayback") && !obj.optBoolean("enableVideoPlayback", true)) {
        obj.put("enableVideoPlayback", true)
        stampModified(obj, "enableVideoPlayback", nowMs)
        changed = true
    }
    if (releaseDownloadAudioOnly && obj.optBoolean("downloadAudioOnly", false)) {
        obj.put("downloadAudioOnly", false)
        stampModified(obj, "downloadAudioOnly", nowMs)
        changed = true
    }
    return if (changed) obj.toString() else null
}
