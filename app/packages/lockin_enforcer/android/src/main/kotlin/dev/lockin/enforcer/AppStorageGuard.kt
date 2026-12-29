package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import java.io.File
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

/**
 * Enforces hard storage ceilings on growable app directories (quarantine, caches,
 * diagnostic captures) so a runaway loop or failed move can never fill device storage.
 *
 * Never touches core state (policy bundles, databases, keys, or verified vision models).
 */
object AppStorageGuard {
    private const val TAG = "AppStorageGuard"

    const val MIN_FREE_BYTES: Long = 1024L * 1024L * 1024L // 1 GiB free-space floor
    const val QUARANTINE_MAX_BYTES: Long = 128L * 1024L * 1024L // 128 MiB
    const val QUARANTINE_MAX_FILES: Int = 100
    const val QUARANTINE_MAX_FILE_BYTES: Long = 64L * 1024L * 1024L // 64 MiB
    const val QUARANTINE_MAX_AGE_MS: Long = 7L * 24L * 60L * 60L * 1000L // 7 days
    const val QUARANTINE_EMERGENCY_BYTES: Long = 512L * 1024L * 1024L // 512 MiB -> full purge

    const val CACHE_MAX_BYTES: Long = 128L * 1024L * 1024L // 128 MiB
    const val CACHE_MAX_FILES: Int = 500
    const val CACHE_EMERGENCY_BYTES: Long = 512L * 1024L * 1024L

    const val ADULT_FLAGS_MAX_BYTES: Long = 32L * 1024L * 1024L // 32 MiB
    const val ADULT_FLAGS_MAX_FILES: Int = 200
    const val EVAL_SHOTS_MAX_BYTES: Long = 64L * 1024L * 1024L // 64 MiB
    const val EVAL_SHOTS_MAX_FILES: Int = 200

    private const val ENFORCE_INTERVAL_MS: Long = 15L * 60L * 1000L

    private val io = Executors.newSingleThreadExecutor { r ->
        Thread(r, "lockin-storage-guard").apply { isDaemon = true }
    }
    private val lastEnforcedMs = AtomicLong(0L)
    private val running = AtomicBoolean(false)

    data class TrimReport(
        val removedFiles: Int = 0,
        val freedBytes: Long = 0L,
        val remainingFiles: Int = 0,
        val remainingBytes: Long = 0L,
        val emergencyPurged: Boolean = false,
    )

    data class GuardReport(
        val quarantine: TrimReport = TrimReport(),
        val cache: TrimReport = TrimReport(),
        val evalShots: TrimReport = TrimReport(),
        val adultFlags: TrimReport = TrimReport(),
    ) {
        val totalFreedBytes: Long
            get() = quarantine.freedBytes + cache.freedBytes +
                evalShots.freedBytes + adultFlags.freedBytes

        val totalRemovedFiles: Int
            get() = quarantine.removedFiles + cache.removedFiles +
                evalShots.removedFiles + adultFlags.removedFiles
    }

    /** Runs an immediate asynchronous storage sweep at app startup. */
    fun enforceOnStartup(context: Context) {
        val app = context.applicationContext
        io.execute {
            runCatching { enforceNow(app) }
                .onFailure { logWarn("startup storage enforcement failed", it) }
        }
    }

    /** Runs storage enforcement at most once per [ENFORCE_INTERVAL_MS]. */
    fun enforceIfDue(context: Context) {
        val now = System.currentTimeMillis()
        val prev = lastEnforcedMs.get()
        if (prev > 0L && now - prev < ENFORCE_INTERVAL_MS) return
        val app = context.applicationContext
        io.execute {
            runCatching { enforceNow(app) }
                .onFailure { logWarn("periodic storage enforcement failed", it) }
        }
    }

    /** Synchronously enforces hard ceilings across all growable app directories. */
    fun enforceNow(context: Context): GuardReport {
        if (!running.compareAndSet(false, true)) return GuardReport()
        return try {
            val app = context.applicationContext
            val report = enforceDirectories(
                filesDir = app.filesDir,
                cacheDir = app.cacheDir,
                externalFilesDir = app.getExternalFilesDir(null),
            )
            lastEnforcedMs.set(System.currentTimeMillis())
            if (report.totalRemovedFiles > 0) {
                logInfo(
                    "reclaimed ${report.totalFreedBytes} bytes across ${report.totalRemovedFiles} files " +
                        "(quarantine=${report.quarantine.freedBytes}, cache=${report.cache.freedBytes}, " +
                        "evalShots=${report.evalShots.freedBytes}, adultFlags=${report.adultFlags.freedBytes})",
                )
            }
            report
        } finally {
            running.set(false)
        }
    }

    /**
     * Returns true when [targetDir]'s volume still has at least [minFreeBytes] free
     * after writing [incomingBytes].
     */
    internal fun hasFreeSpaceHeadroom(
        targetDir: File,
        incomingBytes: Long,
        minFreeBytes: Long = MIN_FREE_BYTES,
        usableSpaceProvider: (File) -> Long = { it.usableSpace },
    ): Boolean {
        if (incomingBytes < 0L) return false
        val probe = if (targetDir.exists()) targetDir else (targetDir.parentFile ?: targetDir)
        val usable = usableSpaceProvider(probe)
        return usable - incomingBytes >= minFreeBytes
    }

    internal fun enforceDirectories(
        filesDir: File,
        cacheDir: File?,
        externalFilesDir: File?,
        nowMs: Long = System.currentTimeMillis(),
        minFreeBytes: Long = MIN_FREE_BYTES,
        usableSpaceProvider: (File) -> Long = { it.usableSpace },
    ): GuardReport {
        val quarantineDir = File(filesDir, DownloadQuarantine.DIR_NAME)
        val quarantine = trimBucket(
            dir = quarantineDir,
            maxBytes = QUARANTINE_MAX_BYTES,
            maxFiles = QUARANTINE_MAX_FILES,
            maxAgeMs = QUARANTINE_MAX_AGE_MS,
            emergencyPurgeBytes = QUARANTINE_EMERGENCY_BYTES,
            incomingBytes = 0L,
            nowMs = nowMs,
            minFreeBytes = minFreeBytes,
            purgeTempFiles = true,
            usableSpaceProvider = usableSpaceProvider,
        )
        val cache = if (cacheDir != null && cacheDir.isDirectory) {
            trimBucket(
                dir = cacheDir,
                maxBytes = CACHE_MAX_BYTES,
                maxFiles = CACHE_MAX_FILES,
                maxAgeMs = 0L,
                emergencyPurgeBytes = CACHE_EMERGENCY_BYTES,
                incomingBytes = 0L,
                nowMs = nowMs,
                minFreeBytes = minFreeBytes / 2,
                purgeTempFiles = false,
                usableSpaceProvider = usableSpaceProvider,
            )
        } else {
            TrimReport()
        }
        val evalShotsDir = File(filesDir, "eval-shots")
        val evalShots = if (evalShotsDir.isDirectory) {
            trimBucket(
                dir = evalShotsDir,
                maxBytes = EVAL_SHOTS_MAX_BYTES,
                maxFiles = EVAL_SHOTS_MAX_FILES,
                maxAgeMs = QUARANTINE_MAX_AGE_MS,
                emergencyPurgeBytes = QUARANTINE_EMERGENCY_BYTES,
                incomingBytes = 0L,
                nowMs = nowMs,
                minFreeBytes = minFreeBytes,
                purgeTempFiles = true,
                usableSpaceProvider = usableSpaceProvider,
            )
        } else {
            TrimReport()
        }
        val adultFlagsDir = externalFilesDir?.let { File(it, AdultFlags.DIR_NAME) }
        val adultFlags = if (adultFlagsDir != null && adultFlagsDir.isDirectory) {
            trimBucket(
                dir = adultFlagsDir,
                maxBytes = ADULT_FLAGS_MAX_BYTES,
                maxFiles = ADULT_FLAGS_MAX_FILES,
                maxAgeMs = QUARANTINE_MAX_AGE_MS,
                emergencyPurgeBytes = QUARANTINE_EMERGENCY_BYTES,
                incomingBytes = 0L,
                nowMs = nowMs,
                minFreeBytes = minFreeBytes,
                purgeTempFiles = true,
                usableSpaceProvider = usableSpaceProvider,
            )
        } else {
            TrimReport()
        }
        return GuardReport(
            quarantine = quarantine,
            cache = cache,
            evalShots = evalShots,
            adultFlags = adultFlags,
        )
    }

    /**
     * Enforces hard byte, file-count, age, and free-space ceilings on [dir].
     * When [incomingBytes] > 0, evicts oldest files so `remainingBytes + incomingBytes <= maxBytes`
     * and `remainingFiles + 1 <= maxFiles`.
     */
    internal fun trimBucket(
        dir: File,
        maxBytes: Long,
        maxFiles: Int,
        maxAgeMs: Long = 0L,
        emergencyPurgeBytes: Long = Long.MAX_VALUE,
        incomingBytes: Long = 0L,
        nowMs: Long = System.currentTimeMillis(),
        minFreeBytes: Long = MIN_FREE_BYTES,
        purgeTempFiles: Boolean = true,
        usableSpaceProvider: (File) -> Long = { it.usableSpace },
    ): TrimReport {
        if (!dir.isDirectory) return TrimReport()
        val entries = collectFiles(dir)
        if (entries.isEmpty()) return TrimReport()

        var removedFiles = 0
        var freedBytes = 0L

        val live = ArrayList<FileEntry>(entries.size)
        for (entry in entries) {
            if (purgeTempFiles && entry.file.name.endsWith(".tmp")) {
                if (entry.file.delete()) {
                    removedFiles++
                    freedBytes += entry.size
                    continue
                }
            }
            live += entry
        }

        var totalBytes = live.sumOf { it.size }
        val lowSpace = minFreeBytes > 0L && usableSpaceProvider(dir) < minFreeBytes
        if (totalBytes >= emergencyPurgeBytes || (lowSpace && totalBytes > 0L)) {
            var remainingFiles = 0
            var remainingBytes = 0L
            for (entry in live) {
                if (entry.file.delete()) {
                    removedFiles++
                    freedBytes += entry.size
                } else if (entry.file.exists()) {
                    remainingFiles++
                    remainingBytes += entry.size
                }
            }
            pruneEmptySubdirs(dir, root = dir)
            logWarn(
                "emergency purge of ${dir.name}: freed $freedBytes bytes ($removedFiles files), " +
                    "lowSpace=$lowSpace, beforeBytes=$totalBytes",
                null,
            )
            return TrimReport(
                removedFiles = removedFiles,
                freedBytes = freedBytes,
                remainingFiles = remainingFiles,
                remainingBytes = remainingBytes,
                emergencyPurged = true,
            )
        }

        val kept = ArrayList<FileEntry>(live.size)
        if (maxAgeMs > 0L) {
            val cutoff = nowMs - maxAgeMs
            for (entry in live) {
                if (entry.lastModified in 1L until cutoff && entry.file.delete()) {
                    removedFiles++
                    freedBytes += entry.size
                    totalBytes -= entry.size
                } else {
                    kept += entry
                }
            }
        } else {
            kept.addAll(live)
        }

        val targetBytes = (maxBytes - incomingBytes.coerceAtLeast(0L)).coerceAtLeast(0L)
        val targetFiles = if (incomingBytes > 0L) (maxFiles - 1).coerceAtLeast(0) else maxFiles.coerceAtLeast(0)

        if (totalBytes > targetBytes || kept.size > targetFiles) {
            kept.sortWith(compareBy<FileEntry> { it.lastModified }.thenBy { it.file.name })
            var remainingCount = kept.size
            for (entry in kept) {
                if (totalBytes <= targetBytes && remainingCount <= targetFiles) break
                if (entry.file.delete()) {
                    removedFiles++
                    freedBytes += entry.size
                    totalBytes -= entry.size
                    remainingCount--
                }
            }
        }

        pruneEmptySubdirs(dir, root = dir)
        val finalRemaining = collectFiles(dir)
        return TrimReport(
            removedFiles = removedFiles,
            freedBytes = freedBytes,
            remainingFiles = finalRemaining.size,
            remainingBytes = finalRemaining.sumOf { it.size },
            emergencyPurged = false,
        )
    }

    private data class FileEntry(
        val file: File,
        val size: Long,
        val lastModified: Long,
    )

    private fun collectFiles(root: File): List<FileEntry> {
        val out = ArrayList<FileEntry>()
        val stack = ArrayDeque<File>()
        stack.addLast(root)
        while (stack.isNotEmpty()) {
            val dir = stack.removeLast()
            val children = dir.listFiles() ?: continue
            for (child in children) {
                // Skip symlinks to avoid escaping the bucket.
                if (isSymlink(child)) continue
                if (child.isFile) {
                    out += FileEntry(
                        file = child,
                        size = child.length().coerceAtLeast(0L),
                        lastModified = child.lastModified(),
                    )
                } else if (child.isDirectory) {
                    stack.addLast(child)
                }
            }
        }
        return out
    }

    private fun pruneEmptySubdirs(dir: File, root: File) {
        val children = dir.listFiles() ?: return
        for (child in children) {
            if (isSymlink(child) || !child.isDirectory) continue
            pruneEmptySubdirs(child, root)
            if (child != root && child.listFiles()?.isEmpty() == true) {
                child.delete()
            }
        }
    }

    private fun isSymlink(file: File): Boolean = try {
        java.nio.file.Files.isSymbolicLink(file.toPath())
    } catch (_: Exception) {
        false
    }

    private fun logInfo(message: String) {
        runCatching { Log.i(TAG, message) }
    }

    private fun logWarn(message: String, error: Throwable?) {
        runCatching {
            if (error != null) Log.w(TAG, message, error) else Log.w(TAG, message)
        }
    }
}
