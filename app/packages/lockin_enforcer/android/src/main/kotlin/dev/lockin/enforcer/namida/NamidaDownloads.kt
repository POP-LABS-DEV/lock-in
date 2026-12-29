package dev.lockin.enforcer.namida

import dev.lockin.proto.extension.v1.NamidaDownloadGuard
import dev.lockin.proto.extension.v1.NamidaInstall
import java.io.File
import org.json.JSONObject

internal const val NAMIDA_DOWNLOADS =
    "/storage/emulated/0/Namida/Downloads"
private const val STORAGE_ROOT = "/storage/emulated/0"
private const val AUDIO_TEMP = ".tempa_"
private const val VIDEO_TEMP = ".tempv_"

internal enum class DownloadGuard {
    Off,
    AudioOnly,
    BlockAll,
}

private fun normalizeAbsolutePath(raw: String): String? {
    val trimmed = raw.trim()
    if (trimmed.isEmpty() || trimmed.contains('\u0000') || !trimmed.startsWith("/")) return null
    val parts = ArrayDeque<String>()
    for (segment in trimmed.split('/')) {
        when (segment) {
            "", "." -> Unit
            ".." -> if (parts.isEmpty()) return null else parts.removeLast()
            else -> parts.addLast(segment)
        }
    }
    if (parts.isEmpty()) return "/"
    return parts.joinToString(separator = "/", prefix = "/")
}

private val NAMIDA_SWEEP_ALLOWLIST = listOf(
    "$STORAGE_ROOT/Namida",
    "$STORAGE_ROOT/Download",
    "$STORAGE_ROOT/Downloads",
    "$STORAGE_ROOT/Music",
)

private val NAMIDA_SWEEP_DENYLIST = listOf(
    "$STORAGE_ROOT/Android",
    "$STORAGE_ROOT/DCIM",
    "$STORAGE_ROOT/Documents",
)

internal fun isSafeNamidaSweepRoot(path: String): Boolean {
    if (path.contains('\u0000') || path.split('/').any { it == ".." }) return false
    val normalized = normalizeAbsolutePath(path) ?: return false
    val canonical = try {
        File(normalized).canonicalPath
    } catch (_: Exception) {
        return false
    }
    val checked = normalizeAbsolutePath(canonical) ?: return false
    if (checked == "/" || checked == STORAGE_ROOT) return false
    if (!checked.startsWith("$STORAGE_ROOT/")) return false
    if (NAMIDA_SWEEP_DENYLIST.any { checked == it || checked.startsWith("$it/") }) return false
    return NAMIDA_SWEEP_ALLOWLIST.any { checked == it || checked.startsWith("$it/") }
}

/**
 * Namida's Default Download Location (`ytDownloadLocation`).
 * Falls back to [NAMIDA_DOWNLOADS] when missing, unreadable, or unsafe.
 */
internal fun downloadLocationFromYoutubeSettings(raw: String): String {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return NAMIDA_DOWNLOADS
    val obj = try {
        JSONObject(trimmed)
    } catch (_: Exception) {
        return NAMIDA_DOWNLOADS
    }
    val path = obj.optString("ytDownloadLocation", "").trim()
    val normalized = normalizeAbsolutePath(path) ?: return NAMIDA_DOWNLOADS
    return if (isSafeNamidaSweepRoot(normalized)) normalized else NAMIDA_DOWNLOADS
}

/** Configured `ytDownloadLocation` (when safe) plus the default Namida downloads root. */
internal fun namidaSweepRoots(rawYoutubeSettings: String): List<String> {
    val out = LinkedHashSet<String>()
    val configured = downloadLocationFromYoutubeSettings(rawYoutubeSettings)
    if (isSafeNamidaSweepRoot(configured)) out += configured
    out += NAMIDA_DOWNLOADS
    return out.toList()
}

private val videoExt = setOf(
    "mp4", "webm", "mkv", "avi", "mov", "flv", "3gp", "m4v", "ts", "mpeg", "mpg",
)

private val audioExt = setOf(
    "m4a", "mp3", "opus", "flac", "ogg", "aac", "wav", "wma", "aiff", "alac",
)

internal fun resolvedDownloadGuard(install: NamidaInstall): DownloadGuard =
    when (install.downloadGuard) {
        NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY -> DownloadGuard.AudioOnly
        NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_BLOCK_ALL -> DownloadGuard.BlockAll
        NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_UNSPECIFIED,
        NamidaDownloadGuard.UNRECOGNIZED,
        -> if (install.deleteVideoDownloads) DownloadGuard.AudioOnly else DownloadGuard.Off
    }

/**
 * True when [filePathOrName] is a Namida video download (`.tempv_*`, segments
 * inside `.tempv_*.parts/`, or a video extension with optional `.part`/`.metadata`).
 * `.tempa_*` always stays false so audio temps named `.mp4` are kept under AudioOnly.
 */
internal fun isNamidaVideoDownload(filePathOrName: String): Boolean {
    val segments = filePathOrName.split('/').filter { it.isNotEmpty() }
    if (segments.isEmpty()) return false
    if (segments.any { it.startsWith(AUDIO_TEMP) }) return false
    if (segments.any { it.startsWith(VIDEO_TEMP) }) return true
    val name = segments.last()
    val base = when {
        name.endsWith(".metadata", ignoreCase = true) -> name.dropLast(".metadata".length)
        name.endsWith(".part", ignoreCase = true) -> name.dropLast(".part".length)
        else -> name
    }
    val ext = base.substringAfterLast('.', missingDelimiterValue = "").lowercase()
    return ext in videoExt
}

/** True when [filePathOrName] should be deleted for [guard]. */
internal fun shouldDeleteDownload(filePathOrName: String, guard: DownloadGuard): Boolean {
    if (guard == DownloadGuard.Off) return false
    if (guard == DownloadGuard.BlockAll) return true
    val segments = filePathOrName.split('/').filter { it.isNotEmpty() }
    if (segments.isEmpty()) return false
    if (segments.any { it.startsWith(AUDIO_TEMP) }) return false
    if (segments.any { it.startsWith(VIDEO_TEMP) }) return true
    val name = segments.last()
    val base = when {
        name.endsWith(".metadata", ignoreCase = true) -> name.dropLast(".metadata".length)
        name.endsWith(".part", ignoreCase = true) -> name.dropLast(".part".length)
        else -> name
    }
    val ext = base.substringAfterLast('.', missingDelimiterValue = "").lowercase()
    if (ext.isEmpty()) return false
    if (ext in audioExt) return false
    if (ext in videoExt) return true
    // Unknown extension under Downloads: treat as non-audio and remove.
    return true
}
