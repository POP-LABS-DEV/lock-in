package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.DownloadProtectionConfig
import dev.lockin.proto.sync.v1.PolicyBundle

internal const val DOWNLOAD_PROTECTION_EXTENSION_ID =
    "lock-in.extension.download_protection"

internal const val THREAT_NEW_ONLY = 0
internal const val THREAT_NEW_AND_LIBRARY = 1

internal data class DownloadProtectionSettings(
    val threatMode: Int,
    val useShizuku: Boolean,
    val mimeWatch: List<String>,
    val detectNsfwImages: Boolean,
    val detectYoutubeMedia: Boolean,
    val detectAudioFingerprints: Boolean,
    val graceSeconds: Int,
    val libraryScanMaxFiles: Int,
)

internal val DEFAULT_MIME_WATCH = listOf(
    "image/*",
    "video/*",
    "audio/*",
    "application/zip",
    "application/x-mpegURL",
    "application/vnd.apple.mpegurl",
)

internal fun downloadProtectionInstalled(bytes: ByteArray): Boolean {
    if (bytes.isEmpty()) return false
    val bundle = try {
        PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        return false
    }
    return bundle.extensionsList.any { row ->
        row.enabled && row.hasManifest() && row.manifest.id == DOWNLOAD_PROTECTION_EXTENSION_ID
    }
}

internal fun downloadProtectionSettings(bundle: PolicyBundle): DownloadProtectionSettings {
    val raw = if (bundle.hasDownloadProtection()) {
        bundle.downloadProtection
    } else {
        DownloadProtectionConfig.getDefaultInstance()
    }
    return DownloadProtectionSettings(
        threatMode = raw.threatMode,
        useShizuku = raw.useShizukuWhenAvailable,
        mimeWatch = if (raw.mimeWatchCount == 0) DEFAULT_MIME_WATCH else raw.mimeWatchList,
        detectNsfwImages = raw.detectNsfwImages,
        detectYoutubeMedia = if (!bundle.hasDownloadProtection()) true else raw.detectYoutubeMedia,
        detectAudioFingerprints = raw.detectAudioFingerprints,
        graceSeconds = if (raw.graceSeconds <= 0) 30 else raw.graceSeconds,
        libraryScanMaxFiles = if (raw.libraryScanMaxFiles <= 0) 200 else raw.libraryScanMaxFiles,
    )
}

internal fun downloadProtectionSettings(bytes: ByteArray): DownloadProtectionSettings {
    val bundle = try {
        PolicyBundle.parseFrom(bytes)
    } catch (_: Exception) {
        return downloadProtectionSettings(PolicyBundle.getDefaultInstance())
    }
    return downloadProtectionSettings(bundle)
}
