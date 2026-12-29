package dev.lockin.enforcer

import dev.lockin.enforcer.namida.DownloadGuard
import dev.lockin.enforcer.namida.NAMIDA_PACKAGE
import dev.lockin.enforcer.namida.isNamidaVideoDownload
import dev.lockin.enforcer.namida.shouldDeleteDownload
import java.util.Locale

/** Cheap detectors for restricted download content. Returns tag ids. */
internal object DownloadScan {
    private val youtubePath =
        Regex(
            "(youtube|ytimg|googlevideo|youtu\\.be|yt-dlp|ytdl|NA-\\d)",
            RegexOption.IGNORE_CASE,
        )
    private val nsfwPath =
        Regex(
            "(porn|xxx|nsfw|onlyfans|xvideos|pornhub|xhamster|redtube|spankbang)",
            RegexOption.IGNORE_CASE,
        )
    private val playlistExt = Regex("\\.(m3u8|mpd)(\\?|$)", RegexOption.IGNORE_CASE)
    private val archiveExt = Regex("\\.(zip|7z|rar)(\\?|$)", RegexOption.IGNORE_CASE)
    private val videoExt =
        Regex("\\.(mp4|mkv|webm|avi|mov|m4v)(\\?|$)", RegexOption.IGNORE_CASE)
    private val audioExt =
        Regex("\\.(m4a|mp3|aac|opus|ogg|flac|wav)(\\?|$)", RegexOption.IGNORE_CASE)
    private val imageExt =
        Regex("\\.(jpe?g|png|webp|gif|heic|bmp)(\\?|$)", RegexOption.IGNORE_CASE)

    fun tags(
        path: String,
        mime: String,
        sourcePackage: String,
        settings: DownloadProtectionSettings,
    ): List<String> {
        val out = linkedSetOf<String>()
        val lowerPath = path.lowercase(Locale.US)
        val lowerMime = mime.lowercase(Locale.US)
        val isNamidaTempVideo = lowerPath.contains("/.tempv_") || lowerPath.startsWith(".tempv_")
        val isNamidaTempAudio = lowerPath.contains("/.tempa_") || lowerPath.startsWith(".tempa_")
        if (!isNamidaTempVideo && !mimeWatched(lowerMime, lowerPath, settings.mimeWatch)) {
            return emptyList()
        }
        if (lowerMime.startsWith("video/") || videoExt.containsMatchIn(lowerPath) ||
            playlistExt.containsMatchIn(lowerPath) || (isNamidaTempVideo && !isNamidaTempAudio)
        ) {
            out += "video"
        }
        if (isNamidaTempVideo && !isNamidaTempAudio) {
            out += "tempv"
        }
        if (lowerMime.startsWith("audio/") || audioExt.containsMatchIn(lowerPath) || isNamidaTempAudio) {
            out += "audio"
        }
        if (lowerMime.startsWith("image/") || imageExt.containsMatchIn(lowerPath)) {
            out += "image"
        }
        if (archiveExt.containsMatchIn(lowerPath) || lowerMime.contains("zip")) {
            out += "archive"
        }
        if (settings.detectYoutubeMedia && youtubePath.containsMatchIn(lowerPath)) {
            out += "youtube"
        }
        if (nsfwPath.containsMatchIn(lowerPath)) {
            out += "nsfw_name"
        }
        when {
            sourcePackage == NAMIDA_PACKAGE || lowerPath.contains("/namida/") -> out += "source_namida"
            sourcePackage == "org.telegram.messenger" || sourcePackage == "org.telegram.messenger.web" ->
                out += "source_telegram"
            sourcePackage == "org.schabi.newpipe" || sourcePackage == "free.rm.skytube.oss" ->
                out += "source_yt_client"
        }
        // NSFW image ML is gated; without weights we only keep the setting flag unused.
        if (settings.detectNsfwImages && out.contains("image")) {
            out += "nsfw_pending"
        }
        if (settings.detectAudioFingerprints && out.contains("audio")) {
            out += "audio_fp_pending"
        }
        return out.toList()
    }

    fun isRisky(tags: Collection<String>): Boolean {
        if (tags.any {
                it == "youtube" || it == "nsfw_name" || it == "nsfw_pending" ||
                    it == "source_yt_client" || it == "tempv"
            }
        ) {
            return true
        }
        return tags.contains("source_namida") &&
            tags.any { it == "video" || it == "archive" || it == "image" }
    }

    /**
     * True when Download Protection should immediately quarantine [row] so a
     * disallowed Namida download never stays openable.
     */
    fun shouldAutoQuarantineNamida(
        row: DownloadQueueRow,
        settings: DownloadProtectionSettings,
        namidaGuard: DownloadGuard,
    ): Boolean {
        val isNamida = row.sourcePackage == NAMIDA_PACKAGE ||
            row.tags.contains("source_namida") ||
            row.path.lowercase(Locale.US).contains("/namida/")
        if (!isNamida) return false
        return when (namidaGuard) {
            DownloadGuard.BlockAll -> true
            DownloadGuard.AudioOnly -> shouldDeleteDownload(row.path, DownloadGuard.AudioOnly)
            DownloadGuard.Off -> settings.detectYoutubeMedia && isNamidaVideoDownload(row.path)
        }
    }

    private fun mimeWatched(mime: String, path: String, watch: List<String>): Boolean {
        if (watch.isEmpty()) return true
        for (pattern in watch) {
            val p = pattern.lowercase(Locale.US)
            when {
                p.endsWith("/*") -> {
                    val prefix = p.removeSuffix("*")
                    if (mime.startsWith(prefix)) return true
                }
                p == mime -> return true
                p == "image/*" && imageExt.containsMatchIn(path) -> return true
                p == "video/*" &&
                    (videoExt.containsMatchIn(path) || playlistExt.containsMatchIn(path)) ->
                    return true
                p == "audio/*" && audioExt.containsMatchIn(path) -> return true
            }
        }
        return false
    }
}
