package dev.lockin.enforcer

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.enforcer.shizuku.ShizukuShell
import dev.lockin.proto.activity.v1.ResourceScopeKind
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlin.coroutines.coroutineContext
import dev.lockin.proto.extension.v1.SignalValue

/**
 * Watches downloads and MediaStore, publishes Download Protection signals.
 * Fail-closed: clears signals when the extension is off, storage is denied,
 * or Use Shizuku is on and the binder is down.
 */
object DownloadProtectionWatch {
    private const val TAG = "DownloadProtect"
    private const val LOOP_MS = 60_000L
    private const val OBSERVER_DEBOUNCE_MS = 5_000L
    private const val QUARANTINE_FAILURE_COOLDOWN_MS = 10L * 60_000L

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO.limitedParallelism(1))
    private val enforcing = AtomicBoolean(false)
    private var loop: Job? = null
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private var lastNewOnlyFloorMs = 0L
    private val lastObserverRefreshMs = AtomicLong(0L)
    private val quarantineCooldownUntil = ConcurrentHashMap<String, Long>()

    fun current(): List<SignalValue> = latest.get()

    fun snapshotBytes(): ByteArray = DownloadProtectionFacts.snapshot().toByteArray()

    fun lastFault(): String = DownloadProtectionFacts.snapshot().fault

    fun refresh(context: Context) = refresh(context) {}

    internal fun refresh(context: Context, onComplete: () -> Unit) {
        val app = context.applicationContext
        scope.launch {
            try {
                if (!CredentialUnlock.ready(app)) return@launch
                refreshNow(app)
            } catch (error: Exception) {
                Log.w(TAG, "download refresh failed", error)
                failClosed("download refresh failed")
            } finally {
                onComplete()
            }
        }
    }

    fun requestAccess(context: Context) {
        if (!CredentialUnlock.ready(context)) return
        val intent = Intent(context, DownloadProtectionPermissionActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        context.startActivity(intent)
    }

    fun clearItem(context: Context, id: String) {
        if (!CredentialUnlock.ready(context)) return
        DownloadProtectionFacts.clear(context.applicationContext, id)
        publish()
        ForegroundEnforcer.reconsider()
    }

    fun quarantineItem(context: Context, id: String) {
        val app = context.applicationContext
        if (!CredentialUnlock.ready(app)) return
        val row = DownloadProtectionFacts.take(id) ?: return
        val settings = try {
            downloadProtectionSettings(PolicyBundleFile.read(app))
        } catch (_: Exception) {
            downloadProtectionSettings(byteArrayOf())
        }
        val moved = DownloadQuarantine.quarantine(app, row.path, settings.useShizuku)
        if (moved != null) {
            DownloadProtectionFacts.clear(app, id)
        }
        publish()
        ForegroundEnforcer.reconsider()
    }

    private fun refreshNow(context: Context) {
        val installed = try {
            downloadProtectionInstalled(PolicyBundleFile.read(context))
        } catch (error: Exception) {
            Log.w(TAG, "bundle was not read", error)
            failClosed("policy bundle unreadable")
            return
        }
        enforcing.set(installed)
        DownloadQuarantine.enforceBudget(context)
        if (!installed) {
            loop?.cancel()
            loop = null
            DownloadIngress.stop(context)
            DownloadProtectionFacts.clearAllSignals()
            latest.set(emptyList())
            quarantineCooldownUntil.clear()
            ForegroundEnforcer.reconsider()
            return
        }
        ShizukuShell.grantApiPermission(context)
        DownloadIngress.start(context) {
            val now = System.currentTimeMillis()
            val prev = lastObserverRefreshMs.get()
            if (now - prev >= OBSERVER_DEBOUNCE_MS &&
                lastObserverRefreshMs.compareAndSet(prev, now)
            ) {
                refresh(context)
            }
        }
        if (loop?.isActive != true) {
            loop = scope.launch { tickLoop(context) }
        }
        tick(context)
    }

    private suspend fun tickLoop(context: Context) {
        while (coroutineContext.isActive && enforcing.get()) {
            delay(LOOP_MS)
            PowerLedger.measure(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                PowerIds.EXT_DOWNLOAD_PROTECTION,
            ) {
                tick(context)
            }
        }
    }

    private fun tick(context: Context) {
        if (!enforcing.get() || !CredentialUnlock.ready(context)) return
        try {
            if (!DownloadProtectionFacts.load(context)) {
                failClosed("download queue unreadable")
                return
            }
            scan(context)
        } catch (error: Exception) {
            Log.w(TAG, "download scan failed", error)
            failClosed("download scan failed")
        }
    }

    private fun scan(context: Context) {
        AppStorageGuard.enforceIfDue(context)
        DownloadQuarantine.enforceBudget(context)
        val bundleBytes = try {
            PolicyBundleFile.read(context)
        } catch (error: Exception) {
            Log.w(TAG, "settings read failed", error)
            failClosed("policy bundle unreadable")
            return
        }
        val settings = downloadProtectionSettings(bundleBytes)
        val namidaGuard = dev.lockin.enforcer.namida.namidaDownloadGuard(bundleBytes)
        if (!hasStoragePermission(context)) {
            failClosed("storage permission missing")
            requestAccess(context)
            return
        }
        val shizukuAlive = ShizukuShell.alive() && ShizukuShell.permitted()
        if (settings.useShizuku && !shizukuAlive) {
            failClosed("Shizuku is down or permission missing")
            return
        }
        DownloadProtectionFacts.setHealth(true, shizukuAlive, "")
        val now = System.currentTimeMillis()
        val graceFloor = now - settings.graceSeconds * 1000L
        val since = when (settings.threatMode) {
            THREAT_NEW_AND_LIBRARY -> 0L
            else -> {
                if (lastNewOnlyFloorMs <= 0L) lastNewOnlyFloorMs = now - 5 * 60_000L
                lastNewOnlyFloorMs
            }
        }
        val limit = settings.libraryScanMaxFiles
        val found = ArrayList<DownloadQueueRow>()
        found += DownloadIngress.scanDownloadManager(context, settings, since)
        found += DownloadIngress.scanMediaStore(context, settings, since, limit)
        if (settings.useShizuku && shizukuAlive) {
            found += DownloadIngress.scanElevated(settings, limit, namidaGuard)
        } else if (settings.threatMode == THREAT_NEW_AND_LIBRARY ||
            namidaGuard != dev.lockin.enforcer.namida.DownloadGuard.Off
        ) {
            for (path in DownloadIngress.appReadableDownloads().take(limit)) {
                val sourcePkg = DownloadIngress.packageForRoot(path)
                val forceNamida = sourcePkg == dev.lockin.enforcer.namida.NAMIDA_PACKAGE &&
                    namidaGuard != dev.lockin.enforcer.namida.DownloadGuard.Off
                if (!forceNamida && settings.threatMode != THREAT_NEW_AND_LIBRARY) continue
                val tags = DownloadScan.tags(path, "", sourcePkg, settings)
                val allTags = if (tags.isNotEmpty()) {
                    tags
                } else if (forceNamida) {
                    listOf("source_namida")
                } else {
                    continue
                }
                val mtime = java.io.File(path).lastModified().takeIf { it > 0L } ?: 0L
                found += DownloadQueueRow(
                    id = DownloadProtectionFacts.idForPath(path),
                    path = path,
                    displayName = path.substringAfterLast('/'),
                    mime = "",
                    sourcePackage = sourcePkg,
                    tags = allTags,
                    observedAtUnixMs = mtime,
                    risky = DownloadScan.isRisky(allTags),
                )
            }
        }
        val remaining = ArrayList<DownloadQueueRow>(found.size)
        pruneCooldowns(now)
        for (row in found) {
            if (DownloadScan.shouldAutoQuarantineNamida(row, settings, namidaGuard)) {
                val key = "${row.path}|${row.observedAtUnixMs}"
                val blockedUntil = quarantineCooldownUntil[key] ?: 0L
                if (now < blockedUntil) {
                    remaining += row.copy(risky = true)
                    continue
                }
                val moved = DownloadQuarantine.quarantine(
                    context,
                    row.path,
                    settings.useShizuku && shizukuAlive,
                )
                if (moved != null) {
                    quarantineCooldownUntil.remove(key)
                    Log.i(TAG, "quarantined disallowed Namida download path=${row.path} guard=$namidaGuard")
                    continue
                }
                quarantineCooldownUntil[key] = now + QUARANTINE_FAILURE_COOLDOWN_MS
                remaining += row.copy(risky = true)
            } else {
                remaining += row
            }
        }
        val ready = remaining.filter { row ->
            row.observedAtUnixMs <= graceFloor &&
                (settings.threatMode != THREAT_NEW_ONLY || row.observedAtUnixMs <= 0L || row.observedAtUnixMs >= since)
        }
        DownloadProtectionFacts.enqueue(context, ready)
        if (settings.threatMode == THREAT_NEW_ONLY) {
            lastNewOnlyFloorMs = graceFloor
        }
        publish()
        ForegroundEnforcer.reconsider()
    }

    private fun publish() {
        latest.set(DownloadProtectionFacts.signals(System.currentTimeMillis()))
    }

    private fun pruneCooldowns(nowMs: Long) {
        if (quarantineCooldownUntil.size <= 512) return
        val it = quarantineCooldownUntil.entries.iterator()
        while (it.hasNext()) {
            if (it.next().value <= nowMs) it.remove()
        }
        if (quarantineCooldownUntil.size > 1024) {
            quarantineCooldownUntil.clear()
        }
    }

    private fun failClosed(message: String) {
        DownloadProtectionFacts.setHealth(false, false, message)
        latest.set(emptyList())
        Log.w(TAG, message)
        ForegroundEnforcer.reconsider()
    }

    private fun hasStoragePermission(context: Context): Boolean {
        if (Build.VERSION.SDK_INT >= 33) {
            val images = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.READ_MEDIA_IMAGES,
            ) == PackageManager.PERMISSION_GRANTED
            val video = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.READ_MEDIA_VIDEO,
            ) == PackageManager.PERMISSION_GRANTED
            val audio = ContextCompat.checkSelfPermission(
                context,
                Manifest.permission.READ_MEDIA_AUDIO,
            ) == PackageManager.PERMISSION_GRANTED
            return images || video || audio
        }
        return ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.READ_EXTERNAL_STORAGE,
        ) == PackageManager.PERMISSION_GRANTED
    }
}
