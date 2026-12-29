package dev.lockin.enforcer.namida

import android.content.Context
import android.util.Log
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.shizuku.ShizukuShell
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.extension.v1.NamidaDownloadGuard
import dev.lockin.proto.extension.v1.NamidaInstall
import dev.lockin.proto.sync.v1.PolicyBundle
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlin.coroutines.coroutineContext

/**
 * Pins Namida YouTube to audio-only and sweeps Downloads when the companion is installed.
 * Needs a live Shizuku binder; fails closed (health bit) when Shizuku is down.
 */
object NamidaWatch {
    private const val TAG = "NamidaWatch"
    private const val LOOP_MS = 5_000L
    private const val SHIZUKU_WARN_INTERVAL_MS = 300_000L
    private const val SWEEP_CAP = 500

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))
    private val enforcing = AtomicBoolean(false)
    private val shizukuUp = AtomicBoolean(false)
    private val config = AtomicReference(NamidaInstall.getDefaultInstance())
    private var loop: Job? = null
    private val lastError = AtomicReference("")
    private val wePinned = AtomicBoolean(false)
    private val wePinnedVideoPlayback = AtomicBoolean(false)
    private val wePinnedDownloadAudioOnly = AtomicBoolean(false)
    private val needsRelease = AtomicBoolean(false)
    private val needsDownloadRelease = AtomicBoolean(false)

    /** True when the companion is active and Shizuku answered recently. */
    fun healthy(): Boolean = enforcing.get() && shizukuUp.get()

    fun lastFault(): String = lastError.get()

    fun refresh(context: Context) {
        val app = context.applicationContext
        scope.launch {
            ShizukuShell.grantApiPermission(app)
            val prevConfig = config.get()
            val prevGuard = resolvedDownloadGuard(prevConfig)
            val wasForcing = enforcing.get() && prevConfig.audioOnly
            val wasGuardingDownloads = enforcing.get() && prevGuard != DownloadGuard.Off
            val install = readInstall(app)
            val guard = install?.let(::resolvedDownloadGuard) ?: DownloadGuard.Off
            val want = install != null && (install.audioOnly || guard != DownloadGuard.Off)
            if (install != null) config.set(install) else config.set(NamidaInstall.getDefaultInstance())
            enforcing.set(want)
            if (install?.audioOnly != true) {
                val forced = wasForcing || wePinned.get() || wePinnedVideoPlayback.get() || needsRelease.get()
                if (forced) {
                    needsRelease.set(!releaseAudioOnly(force = true))
                } else {
                    releaseAudioOnly(force = false)
                }
            }
            if (guard == DownloadGuard.Off) {
                val forcedDl = wasGuardingDownloads || wePinnedDownloadAudioOnly.get() || needsDownloadRelease.get()
                needsDownloadRelease.set(!releaseDownloadAudioOnly(force = forcedDl))
            }
            if (!want && !needsRelease.get() && !needsDownloadRelease.get()) {
                loop?.cancel()
                loop = null
                shizukuUp.set(false)
                lastError.set("")
                return@launch
            }
            if (loop?.isActive == true) return@launch
            loop = scope.launch { pinLoop() }
        }
    }

    private suspend fun pinLoop() {
        while (coroutineContext.isActive && (enforcing.get() || needsRelease.get() || needsDownloadRelease.get())) {
            PowerLedger.measure(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                PowerIds.EXT_NAMIDA,
            ) {
                tick()
            }
            delay(LOOP_MS)
        }
    }

    @Volatile
    private var lastShizukuWarnAtMs: Long = 0L

    private fun tick() {
        if (!ShizukuShell.alive() || !ShizukuShell.permitted()) {
            val wasUp = shizukuUp.getAndSet(false)
            lastError.set("Shizuku is down or permission missing")
            val now = System.currentTimeMillis()
            if (wasUp || lastShizukuWarnAtMs == 0L || now - lastShizukuWarnAtMs >= SHIZUKU_WARN_INTERVAL_MS) {
                lastShizukuWarnAtMs = now
                Log.w(TAG, lastError.get())
            }
            return
        }
        lastShizukuWarnAtMs = 0L
        shizukuUp.set(true)
        val install = config.get()
        val guard = resolvedDownloadGuard(install)
        val needSettings = install.audioOnly || guard != DownloadGuard.Off
        if (!needSettings) {
            if (needsRelease.get() && releaseAudioOnly(force = true)) {
                needsRelease.set(false)
            }
            if (needsDownloadRelease.get() && releaseDownloadAudioOnly(force = true)) {
                needsDownloadRelease.set(false)
            }
            if (!needsRelease.get() && !needsDownloadRelease.get()) {
                lastError.set("")
            }
            return
        }
        val read = ShizukuShell.readFile(NAMIDA_YOUTUBE_SETTINGS)
        if (read.code != 0 && read.stderr.isNotBlank() && read.stdout.isBlank()) {
            lastError.set(read.stderr.trim())
            return
        }
        val roots = namidaSweepRoots(read.stdout)
        var forceStop = false
        if (install.audioOnly) {
            if (pinAudioOnly(read.stdout)) forceStop = true
        } else if (needsRelease.get() && releaseAudioOnly(force = true)) {
            needsRelease.set(false)
        }
        if (syncMainSettings(disableVideo = install.audioOnly, pinDownloadAudioOnly = guard != DownloadGuard.Off)) {
            forceStop = true
        }
        if (forceStop && ShizukuShell.pidOf(NAMIDA_PACKAGE)) {
            ShizukuShell.forceStop(NAMIDA_PACKAGE)
            Log.i(TAG, "force-stopped Namida after pinning settings")
        }
        if (guard != DownloadGuard.Off) {
            sweepDownloads(guard, roots)
        } else if (needsDownloadRelease.get() && releaseDownloadAudioOnly(force = true)) {
            needsDownloadRelease.set(false)
        }
    }

    /** Returns true when `namida_settings_youtube.json` was modified and Namida should restart. */
    private fun pinAudioOnly(raw: String): Boolean {
        val state = parseNamidaPinState(raw) ?: run {
            lastError.set("Namida settings JSON was not readable")
            return false
        }
        if (isAudioOnlyPinned(state)) {
            if (!wePinned.get()) markPinned()
            lastError.set("")
            return false
        }
        val pinned = pinAudioOnlyJson(state.raw) ?: run {
            lastError.set("could not pin audio-only JSON")
            return false
        }
        val write = ShizukuShell.writeFileInPlace(NAMIDA_YOUTUBE_SETTINGS, pinned)
        if (write.code != 0) {
            lastError.set(write.stderr.ifBlank { "write failed" })
            return false
        }
        markPinned()
        lastError.set("")
        return true
    }

    /**
     * Pins or releases `enableVideoPlayback` and `downloadAudioOnly` in `namida_settings.json`.
     * Returns true when `namida_settings.json` was modified.
     */
    private fun syncMainSettings(disableVideo: Boolean, pinDownloadAudioOnly: Boolean): Boolean {
        val read = ShizukuShell.readFile(NAMIDA_SETTINGS)
        val raw = read.stdout
        if (raw.trim().isEmpty()) return false
        val parsed = parseNamidaMainSettings(raw) ?: return false

        val needPinVideo = disableVideo
        val needPinDownload = pinDownloadAudioOnly
        val pinned = pinMainSettingsJson(
            raw = raw,
            disableVideoPlayback = needPinVideo,
            pinDownloadAudioOnly = needPinDownload,
        )
        var changed = false
        if (pinned != null) {
            val write = ShizukuShell.writeFileInPlace(NAMIDA_SETTINGS, pinned)
            if (write.code != 0) {
                lastError.set(write.stderr.ifBlank { "could not update namida_settings.json" })
                return false
            }
            if (needPinVideo && parsed.videoPlaybackEnabled) {
                ShizukuShell.writeFileInPlace(NAMIDA_VIDEO_PLAYBACK_MARKER, "1")
                wePinnedVideoPlayback.set(true)
            }
            if (needPinDownload && !parsed.downloadAudioOnly) {
                ShizukuShell.writeFileInPlace(NAMIDA_DOWNLOAD_AUDIO_ONLY_MARKER, "1")
                wePinnedDownloadAudioOnly.set(true)
            }
            changed = true
        }
        if (!disableVideo && (wePinnedVideoPlayback.get() || markerExists(NAMIDA_VIDEO_PLAYBACK_MARKER))) {
            val current = if (pinned != null) pinned else raw
            val released = releaseMainSettingsJson(
                raw = current,
                releaseVideoPlayback = true,
                releaseDownloadAudioOnly = false,
            )
            if (released != null) {
                val write = ShizukuShell.writeFileInPlace(NAMIDA_SETTINGS, released)
                if (write.code != 0) {
                    lastError.set(write.stderr.ifBlank { "could not release enableVideoPlayback" })
                    return changed
                }
                changed = true
            }
            ShizukuShell.deleteFile(NAMIDA_VIDEO_PLAYBACK_MARKER)
            wePinnedVideoPlayback.set(false)
        }
        if (!pinDownloadAudioOnly && (wePinnedDownloadAudioOnly.get() || markerExists(NAMIDA_DOWNLOAD_AUDIO_ONLY_MARKER))) {
            val current = ShizukuShell.readFile(NAMIDA_SETTINGS).stdout.ifBlank { raw }
            val released = releaseMainSettingsJson(
                raw = current,
                releaseVideoPlayback = false,
                releaseDownloadAudioOnly = true,
            )
            if (released != null) {
                val write = ShizukuShell.writeFileInPlace(NAMIDA_SETTINGS, released)
                if (write.code != 0) {
                    lastError.set(write.stderr.ifBlank { "could not release downloadAudioOnly" })
                    return changed
                }
                changed = true
            }
            ShizukuShell.deleteFile(NAMIDA_DOWNLOAD_AUDIO_ONLY_MARKER)
            wePinnedDownloadAudioOnly.set(false)
        }
        return changed
    }

    private fun markerExists(path: String): Boolean =
        ShizukuShell.readFile(path).stdout.trim().isNotEmpty()

    /**
     * Clears a pin Lock-In wrote. [force] is the off switch after this process
     * was enforcing audio-only, including pins written before the marker existed.
     * Returns false when Shizuku could not finish the write.
     */
    private fun releaseAudioOnly(force: Boolean): Boolean {
        if (!ShizukuShell.alive() || !ShizukuShell.permitted()) return false
        var shouldStop = false
        val ytMarked = wePinned.get() || markerExists(NAMIDA_AUDIO_ONLY_MARKER)
        if (force || ytMarked) {
            val read = ShizukuShell.readFile(NAMIDA_YOUTUBE_SETTINGS)
            val cleared = unpinAudioOnlyJson(read.stdout)
            if (cleared != null) {
                val write = ShizukuShell.writeFileInPlace(NAMIDA_YOUTUBE_SETTINGS, cleared)
                if (write.code != 0) {
                    lastError.set(write.stderr.ifBlank { "could not release audio-only" })
                    return false
                }
                shouldStop = true
            }
            ShizukuShell.deleteFile(NAMIDA_AUDIO_ONLY_MARKER)
            wePinned.set(false)
        }
        val videoMarked = wePinnedVideoPlayback.get() || markerExists(NAMIDA_VIDEO_PLAYBACK_MARKER)
        if (force || videoMarked) {
            val readMain = ShizukuShell.readFile(NAMIDA_SETTINGS)
            val clearedMain = releaseMainSettingsJson(
                raw = readMain.stdout,
                releaseVideoPlayback = true,
                releaseDownloadAudioOnly = false,
            )
            if (clearedMain != null) {
                val writeMain = ShizukuShell.writeFileInPlace(NAMIDA_SETTINGS, clearedMain)
                if (writeMain.code != 0) {
                    lastError.set(writeMain.stderr.ifBlank { "could not release enableVideoPlayback" })
                    return false
                }
                shouldStop = true
            }
            ShizukuShell.deleteFile(NAMIDA_VIDEO_PLAYBACK_MARKER)
            wePinnedVideoPlayback.set(false)
        }
        if (shouldStop && ShizukuShell.pidOf(NAMIDA_PACKAGE)) {
            ShizukuShell.forceStop(NAMIDA_PACKAGE)
            Log.i(TAG, "force-stopped Namida after releasing audio-only")
        }
        lastError.set("")
        return true
    }

    private fun releaseDownloadAudioOnly(force: Boolean): Boolean {
        if (!ShizukuShell.alive() || !ShizukuShell.permitted()) return !force
        val marked = wePinnedDownloadAudioOnly.get() || markerExists(NAMIDA_DOWNLOAD_AUDIO_ONLY_MARKER)
        if (!force && !marked) return true
        val readMain = ShizukuShell.readFile(NAMIDA_SETTINGS)
        val clearedMain = releaseMainSettingsJson(
            raw = readMain.stdout,
            releaseVideoPlayback = false,
            releaseDownloadAudioOnly = true,
        )
        if (clearedMain != null) {
            val writeMain = ShizukuShell.writeFileInPlace(NAMIDA_SETTINGS, clearedMain)
            if (writeMain.code != 0) {
                lastError.set(writeMain.stderr.ifBlank { "could not release downloadAudioOnly" })
                return false
            }
            if (ShizukuShell.pidOf(NAMIDA_PACKAGE)) {
                ShizukuShell.forceStop(NAMIDA_PACKAGE)
            }
        }
        ShizukuShell.deleteFile(NAMIDA_DOWNLOAD_AUDIO_ONLY_MARKER)
        wePinnedDownloadAudioOnly.set(false)
        return true
    }

    private fun markPinned() {
        ShizukuShell.writeFileInPlace(NAMIDA_AUDIO_ONLY_MARKER, "1")
        wePinned.set(true)
    }

    private fun sweepDownloads(guard: DownloadGuard, roots: List<String>) {
        var removed = 0
        for (root in roots) {
            if (!isSafeNamidaSweepRoot(root)) continue
            val files = ShizukuShell.findFiles(root, SWEEP_CAP)
            for (path in files) {
                if (!isSafeNamidaSweepRoot(path)) continue
                if (!shouldDeleteDownload(path, guard)) continue
                val result = ShizukuShell.deleteFile(path)
                if (result.code == 0) {
                    removed++
                } else {
                    lastError.set(result.stderr.ifBlank { "could not delete ${path.substringAfterLast('/')}" })
                    return
                }
            }
        }
        if (removed > 0) {
            Log.i(TAG, "removed $removed download(s) guard=$guard roots=$roots")
        }
        lastError.set("")
    }

    private fun readInstall(context: Context): NamidaInstall? {
        val bytes = try {
            dev.lockin.enforcer.PolicyBundleFile.read(context)
        } catch (error: Exception) {
            Log.w(TAG, "bundle was not read", error)
            return null
        }
        return namidaInstall(bytes)
    }
}

internal fun namidaInstall(bundleBytes: ByteArray): NamidaInstall? {
    val bundle = try {
        PolicyBundle.parseFrom(bundleBytes)
    } catch (_: Exception) {
        return null
    }
    for (row in bundle.extensionsList) {
        if (!row.hasManifest() || row.manifest.id != NAMIDA_EXTENSION_ID || !row.enabled) {
            continue
        }
        if (row.config.isEmpty) {
            return NamidaInstall.newBuilder()
                .setAppId(NAMIDA_PACKAGE)
                .setAudioOnly(true)
                .setDeleteVideoDownloads(true)
                .setDownloadGuard(NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY)
                .build()
        }
        return try {
            NamidaInstall.parseFrom(row.config)
        } catch (_: Exception) {
            NamidaInstall.newBuilder()
                .setAppId(NAMIDA_PACKAGE)
                .setAudioOnly(true)
                .setDeleteVideoDownloads(true)
                .setDownloadGuard(NamidaDownloadGuard.NAMIDA_DOWNLOAD_GUARD_AUDIO_ONLY)
                .build()
        }
    }
    return null
}

internal fun namidaAudioOnly(bundleBytes: ByteArray): Boolean =
    namidaInstall(bundleBytes)?.audioOnly == true

internal fun namidaDownloadGuard(bundleBytes: ByteArray): DownloadGuard =
    namidaInstall(bundleBytes)?.let(::resolvedDownloadGuard) ?: DownloadGuard.Off
