package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import dev.lockin.enforcer.shizuku.PathStat
import dev.lockin.enforcer.shizuku.ShizukuShell
import java.io.File

internal object DownloadQuarantine {
    private const val TAG = "DownloadQuarantine"
    internal const val DIR_NAME = "download-quarantine"

    fun quarantineDir(context: Context): File {
        val dir = File(context.filesDir, DIR_NAME)
        if (!dir.isDirectory) dir.mkdirs()
        return dir
    }

    /** Enforces hard size, count, age, and free-space limits on the quarantine folder. */
    fun enforceBudget(context: Context): AppStorageGuard.TrimReport {
        val dir = File(context.filesDir, DIR_NAME)
        return AppStorageGuard.trimBucket(
            dir = dir,
            maxBytes = AppStorageGuard.QUARANTINE_MAX_BYTES,
            maxFiles = AppStorageGuard.QUARANTINE_MAX_FILES,
            maxAgeMs = AppStorageGuard.QUARANTINE_MAX_AGE_MS,
            emergencyPurgeBytes = AppStorageGuard.QUARANTINE_EMERGENCY_BYTES,
            minFreeBytes = AppStorageGuard.MIN_FREE_BYTES,
            purgeTempFiles = true,
        )
    }

    /**
     * Moves [path] into app-private quarantine under strict storage ceilings.
     *
     * Guarantees:
     * 1. Never leaves a copy behind when the source file cannot be deleted.
     * 2. Never copies a file that exceeds [AppStorageGuard.QUARANTINE_MAX_FILE_BYTES] or
     *    would violate the device free-space floor ([AppStorageGuard.MIN_FREE_BYTES]).
     * 3. Always evicts oldest entries to stay under [AppStorageGuard.QUARANTINE_MAX_BYTES]
     *    and [AppStorageGuard.QUARANTINE_MAX_FILES].
     */
    fun quarantine(context: Context, path: String, useShizuku: Boolean): String? {
        if (useShizuku && !isAllowedQuarantineSource(path)) {
            logWarn("refusing elevated quarantine outside allowed download roots: $path", null)
            return null
        }
        return quarantineFile(
            dir = quarantineDir(context),
            source = File(path),
            useShizuku = useShizuku,
            shizukuReady = { ShizukuShell.alive() && ShizukuShell.permitted() },
            shizukuDelete = { target -> ShizukuShell.deleteFile(target).code == 0 },
            shizukuStat = { target -> ShizukuShell.statMimeish(target) },
            shizukuMove = { from, to -> ShizukuShell.moveTo(from, to).code == 0 },
        )
    }

    /** True when [path] canonicalizes inside a public download/media root. */
    internal fun isAllowedQuarantineSource(path: String): Boolean {
        if (path.contains('\u0000') || path.split('/').any { it == ".." }) return false
        val canonical = try {
            File(path).canonicalPath
        } catch (_: Exception) {
            return false
        }
        if (!canonical.startsWith("$QUARANTINE_STORAGE_ROOT/")) return false
        return QUARANTINE_ALLOWLIST.any { root ->
            canonical == root || canonical.startsWith("$root/")
        }
    }

    internal fun quarantineFile(
        dir: File,
        source: File,
        useShizuku: Boolean,
        shizukuReady: () -> Boolean,
        shizukuDelete: (String) -> Boolean,
        shizukuStat: (String) -> PathStat?,
        shizukuMove: (String, String) -> Boolean,
        nowMs: Long = System.currentTimeMillis(),
        maxTotalBytes: Long = AppStorageGuard.QUARANTINE_MAX_BYTES,
        maxFileBytes: Long = AppStorageGuard.QUARANTINE_MAX_FILE_BYTES,
        maxFiles: Int = AppStorageGuard.QUARANTINE_MAX_FILES,
        maxAgeMs: Long = AppStorageGuard.QUARANTINE_MAX_AGE_MS,
        emergencyPurgeBytes: Long = AppStorageGuard.QUARANTINE_EMERGENCY_BYTES,
        minFreeBytes: Long = AppStorageGuard.MIN_FREE_BYTES,
        usableSpaceProvider: (File) -> Long = { it.usableSpace },
        allowDirectRename: Boolean = true,
        deleteSource: (File) -> Boolean = { it.delete() },
    ): String? {
        if (!dir.isDirectory && !dir.mkdirs()) return null
        val name = source.name.ifEmpty { "file" }
        val dest = File(dir, "$nowMs-$name")

        // Always trim stale/bloated quarantine files before considering a new entry.
        AppStorageGuard.trimBucket(
            dir = dir,
            maxBytes = maxTotalBytes,
            maxFiles = maxFiles,
            maxAgeMs = maxAgeMs,
            emergencyPurgeBytes = emergencyPurgeBytes,
            incomingBytes = 0L,
            nowMs = nowMs,
            minFreeBytes = minFreeBytes,
            purgeTempFiles = true,
            usableSpaceProvider = usableSpaceProvider,
        )

        if (source.isFile) {
            val size = source.length()
            if (size < 0L || size > maxFileBytes) {
                logWarn(
                    "refusing quarantine of oversized file size=$size limit=$maxFileBytes path=${source.path}",
                    null,
                )
                return null
            }
            val trim = AppStorageGuard.trimBucket(
                dir = dir,
                maxBytes = maxTotalBytes,
                maxFiles = maxFiles,
                maxAgeMs = maxAgeMs,
                emergencyPurgeBytes = emergencyPurgeBytes,
                incomingBytes = size,
                nowMs = nowMs,
                minFreeBytes = minFreeBytes,
                purgeTempFiles = true,
                usableSpaceProvider = usableSpaceProvider,
            )
            if (trim.remainingBytes + size > maxTotalBytes || trim.remainingFiles + 1 > maxFiles) {
                logWarn(
                    "quarantine budget full (remaining=${trim.remainingBytes}, incoming=$size, cap=$maxTotalBytes)",
                    null,
                )
                return null
            }

            // Fast path: atomic same-filesystem rename consumes zero extra space.
            if (allowDirectRename && source.renameTo(dest)) {
                if (!source.exists() && dest.isFile) {
                    return dest.absolutePath
                }
                dest.delete()
            }

            // Cross-mount copy path: verify free-space headroom BEFORE writing a byte.
            if (!AppStorageGuard.hasFreeSpaceHeadroom(dir, size, minFreeBytes, usableSpaceProvider)) {
                logWarn(
                    "refusing quarantine copy: insufficient free space headroom (size=$size, minFree=$minFreeBytes)",
                    null,
                )
                return null
            }

            val tmp = File(dir, ".quarantine-$nowMs-${System.nanoTime()}.tmp")
            return try {
                if (!copyCapped(source, tmp, maxFileBytes) || tmp.length() != size) {
                    tmp.delete()
                    logWarn("quarantine copy size mismatch; cleaned up temp file", null)
                    return null
                }
                // Remove source and VERIFY it is actually gone before committing the copy.
                deleteSource(source)
                if (source.exists() && useShizuku && shizukuReady()) {
                    shizukuDelete(source.absolutePath)
                }
                if (source.exists()) {
                    tmp.delete()
                    logWarn(
                        "source could not be removed; deleted quarantine copy to prevent storage bloat: ${source.path}",
                        null,
                    )
                    return null
                }
                if (tmp.renameTo(dest)) {
                    dest.absolutePath
                } else {
                    tmp.delete()
                    null
                }
            } catch (error: Exception) {
                tmp.delete()
                logWarn("local quarantine failed", error)
                null
            }
        }

        if (!useShizuku || !shizukuReady()) return null
        val elevatedPath = source.absolutePath
        if (elevatedPath.startsWith("/storage/") && !isAllowedQuarantineSource(elevatedPath)) {
            logWarn("refusing elevated quarantine outside allowed roots: $elevatedPath", null)
            return null
        }
        val stat = shizukuStat(source.absolutePath)
        val size = stat?.sizeBytes ?: -1L
        if (size < 0L || size > maxFileBytes) {
            logWarn(
                "refusing elevated quarantine: size=$size limit=$maxFileBytes path=${source.path}",
                null,
            )
            return null
        }
        val trim = AppStorageGuard.trimBucket(
            dir = dir,
            maxBytes = maxTotalBytes,
            maxFiles = maxFiles,
            maxAgeMs = maxAgeMs,
            emergencyPurgeBytes = emergencyPurgeBytes,
            incomingBytes = size,
            nowMs = nowMs,
            minFreeBytes = minFreeBytes,
            purgeTempFiles = true,
            usableSpaceProvider = usableSpaceProvider,
        )
        if (trim.remainingBytes + size > maxTotalBytes || trim.remainingFiles + 1 > maxFiles) {
            return null
        }
        if (!AppStorageGuard.hasFreeSpaceHeadroom(dir, size, minFreeBytes, usableSpaceProvider)) {
            logWarn("refusing elevated quarantine: insufficient free space headroom", null)
            return null
        }
        val moved = shizukuMove(source.absolutePath, dest.absolutePath)
        if (!moved || !dest.isFile) {
            dest.delete()
            return null
        }
        return dest.absolutePath
    }

    private fun copyCapped(source: File, dest: File, maxBytes: Long): Boolean {
        dest.parentFile?.mkdirs()
        return try {
            source.inputStream().use { input ->
                dest.outputStream().use { output ->
                    val buf = ByteArray(64 * 1024)
                    var copied = 0L
                    while (true) {
                        val read = input.read(buf)
                        if (read <= 0) break
                        copied += read
                        if (copied > maxBytes) {
                            dest.delete()
                            return false
                        }
                        output.write(buf, 0, read)
                    }
                }
            }
            dest.isFile && dest.length() <= maxBytes
        } catch (_: Exception) {
            dest.delete()
            false
        }
    }

    private fun logWarn(message: String, error: Throwable?) {
        runCatching {
            if (error != null) Log.w(TAG, message, error) else Log.w(TAG, message)
        }
    }

    private const val QUARANTINE_STORAGE_ROOT = "/storage/emulated/0"
    private val QUARANTINE_ALLOWLIST = listOf(
        "$QUARANTINE_STORAGE_ROOT/Download",
        "$QUARANTINE_STORAGE_ROOT/Downloads",
        "$QUARANTINE_STORAGE_ROOT/Namida",
        "$QUARANTINE_STORAGE_ROOT/Movies",
        "$QUARANTINE_STORAGE_ROOT/Pictures",
        "$QUARANTINE_STORAGE_ROOT/Music",
        "$QUARANTINE_STORAGE_ROOT/Documents",
    )
}
