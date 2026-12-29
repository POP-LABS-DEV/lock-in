package dev.lockin.enforcer.shizuku

import android.app.admin.DevicePolicyManager
import android.content.Context
import android.content.pm.PackageManager
import android.os.ParcelFileDescriptor
import android.util.Log
import dev.lockin.enforcer.AppSuspender
import java.io.ByteArrayOutputStream

internal data class ShellResult(val code: Int, val stdout: String, val stderr: String)

internal data class PathStat(
    val path: String,
    val name: String,
    val sizeBytes: Long,
    val modifiedUnixMs: Long = 0L,
)

/**
 * Thin Shizuku shell shared by companions that need elevated file IO.
 * Device Owner grants API_V23 so the user is not tapping Allow.
 * Shizuku itself must already be running (boot start is Shizuku's job).
 */
internal object ShizukuShell {
    private const val TAG = "ShizukuShell"
    internal const val API_PERMISSION = "moe.shizuku.manager.permission.API_V23"

    fun alive(): Boolean = try {
        rikka.shizuku.Shizuku.pingBinder()
    } catch (_: Exception) {
        false
    }

    fun grantApiPermission(context: Context) {
        if (!AppSuspender.isDeviceOwner(context)) return
        val dpm = context.getSystemService(DevicePolicyManager::class.java) ?: return
        try {
            dpm.setPermissionGrantState(
                AppSuspender.adminComponent(context),
                context.packageName,
                API_PERMISSION,
                DevicePolicyManager.PERMISSION_GRANT_STATE_GRANTED,
            )
        } catch (error: Exception) {
            Log.w(TAG, "could not grant Shizuku API permission", error)
        }
    }

    fun permitted(): Boolean = try {
        rikka.shizuku.Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED
    } catch (_: Exception) {
        false
    }

    fun exec(command: String): ShellResult {
        if (!alive()) return ShellResult(-1, "", "shizuku down")
        if (!permitted()) return ShellResult(-1, "", "shizuku permission denied")
        return try {
            val binder = rikka.shizuku.Shizuku.getBinder()
                ?: return ShellResult(-1, "", "no binder")
            val service = moe.shizuku.server.IShizukuService.Stub.asInterface(binder)
            @Suppress("DEPRECATION")
            val process = service.newProcess(arrayOf("sh", "-c", command), null, null)
                ?: return ShellResult(-1, "", "no process")
            val stdout = readDescriptor(process.inputStream)
            val stderr = readDescriptor(process.errorStream)
            val code = process.waitFor()
            try {
                process.destroy()
            } catch (_: Exception) {
            }
            ShellResult(code, stdout, stderr)
        } catch (error: Exception) {
            Log.w(TAG, "shell failed", error)
            ShellResult(-1, "", error.message ?: "shell failed")
        }
    }

    fun readFile(path: String): ShellResult =
        exec("cat -- ${shellQuote(path)} 2>/dev/null || true")

    fun writeFileInPlace(path: String, contents: String): ShellResult {
        val quoted = shellQuote(path)
        val b64 = android.util.Base64.encodeToString(
            contents.toByteArray(Charsets.UTF_8),
            android.util.Base64.NO_WRAP,
        )
        return exec(
            "tmp=\$(mktemp -p /data/local/tmp lockin.XXXXXX 2>/dev/null || mktemp 2>/dev/null) || exit 1; " +
                "printf '%s' '$b64' | base64 -d > \"\$tmp\" && " +
                "cat -- \"\$tmp\" > $quoted; rc=\$?; rm -f -- \"\$tmp\"; exit \$rc",
        )
    }

    fun forceStop(packageName: String): ShellResult =
        exec("am force-stop ${shellQuote(packageName)}")

    fun pidOf(packageName: String): Boolean {
        val result = exec("pidof ${shellQuote(packageName)}")
        return result.code == 0 && result.stdout.trim().isNotEmpty()
    }

    /** Child paths under [path], NUL-delimited. Empty when the directory is missing. */
    fun listDir(path: String): List<String> {
        val safeRoot = safeFindPath(path) ?: return emptyList()
        val result = exec(
            "find ${shellQuote(safeRoot)} -mindepth 1 -maxdepth 1 -print0 2>/dev/null || true",
        )
        if (result.code != 0 && result.stdout.isEmpty()) return emptyList()
        return splitNul(result.stdout)
    }

    /**
     * Files under [root], max [maxFiles], newest first when `find -printf` works.
     * Falls back to a plain `find -print0` when the shell lacks -printf.
     */
    fun findFiles(root: String, maxFiles: Int): List<String> {
        if (maxFiles <= 0) return emptyList()
        val safeRoot = safeFindPath(root) ?: return emptyList()
        val quoted = shellQuote(safeRoot)
        val capped = maxFiles.coerceAtMost(10_000)
        val modern = exec(
            "find $quoted -type f -printf '%T@\\t%p\\0' 2>/dev/null",
        )
        if (modern.stdout.isNotEmpty()) {
            return splitNul(modern.stdout)
                .mapNotNull { row ->
                    val tab = row.indexOf('\t')
                    if (tab <= 0) return@mapNotNull null
                    val stamp = row.substring(0, tab).toDoubleOrNull() ?: 0.0
                    stamp to row.substring(tab + 1)
                }
                .sortedByDescending { it.first }
                .map { it.second }
                .filter { it.isNotEmpty() }
                .take(capped)
        }
        return splitNul(exec("find $quoted -type f -print0 2>/dev/null").stdout)
            .take(capped)
    }

    fun statMimeish(path: String): PathStat? {
        val quoted = shellQuote(path)
        val result = exec(
            "stat -c '%s %Y' -- $quoted 2>/dev/null || " +
                "wc -c < $quoted 2>/dev/null || echo 0",
        )
        val firstLine = result.stdout.trim().lineSequence().firstOrNull().orEmpty().trim()
        val parts = firstLine.split(Regex("\\s+")).filter { it.isNotEmpty() }
        val size = parts.getOrNull(0)?.toLongOrNull() ?: 0L
        val mtimeSec = parts.getOrNull(1)?.toLongOrNull() ?: 0L
        val name = path.substringAfterLast('/').ifEmpty { path }
        if (result.code != 0 && size == 0L && !pathExists(path)) return null
        return PathStat(
            path = path,
            name = name,
            sizeBytes = size,
            modifiedUnixMs = if (mtimeSec > 0L) mtimeSec * 1000L else 0L,
        )
    }

    fun moveTo(path: String, dest: String): ShellResult {
        val src = shellQuote(path)
        val dst = shellQuote(dest)
        val parent = shellQuote(dest.substringBeforeLast('/', dest))
        return exec("mkdir -p -- $parent && mv -f -- $src $dst")
    }

    fun deleteFile(path: String): ShellResult =
        exec("rm -f -- ${shellQuote(path)}")

    private fun pathExists(path: String): Boolean {
        val result = exec("test -e ${shellQuote(path)} && echo yes || echo no")
        return result.stdout.trim() == "yes"
    }

    private fun safeFindPath(path: String): String? {
        if (path.isEmpty() || path.contains('\u0000')) return null
        return if (path.startsWith("/") || path.startsWith("./")) path else "./$path"
    }

    private fun shellQuote(value: String): String =
        "'" + value.replace("'", "'\\''") + "'"

    private fun splitNul(raw: String): List<String> {
        // If stdout hit MAX_SHELL_BYTES and didn't end on NUL, drop the truncated tail entry.
        val complete = if (raw.length >= MAX_SHELL_BYTES && !raw.endsWith('\u0000')) {
            val lastNul = raw.lastIndexOf('\u0000')
            if (lastNul >= 0) raw.substring(0, lastNul) else ""
        } else {
            raw
        }
        return complete.split('\u0000').map { it.trim('\n', '\r') }.filter { it.isNotEmpty() }
    }

    private fun readDescriptor(fd: ParcelFileDescriptor?): String {
        if (fd == null) return ""
        return ParcelFileDescriptor.AutoCloseInputStream(fd).use { stream ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(8 * 1024)
            var total = 0
            while (total < MAX_SHELL_BYTES) {
                val read = stream.read(buf, 0, minOf(buf.size, MAX_SHELL_BYTES - total))
                if (read <= 0) break
                out.write(buf, 0, read)
                total += read
            }
            out.toString(Charsets.UTF_8.name())
        }
    }

    private const val MAX_SHELL_BYTES = 4 * 1024 * 1024
}
