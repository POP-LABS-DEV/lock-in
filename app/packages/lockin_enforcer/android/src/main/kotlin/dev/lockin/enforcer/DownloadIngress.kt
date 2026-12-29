package dev.lockin.enforcer

import android.app.DownloadManager
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.util.Log
import dev.lockin.enforcer.shizuku.ShizukuShell
import java.io.File

internal object DownloadIngress {
    private const val TAG = "DownloadIngress"

    val elevatedRoots = listOf(
        "/storage/emulated/0/Download",
        "/storage/emulated/0/Downloads",
        "/storage/emulated/0/Namida/Downloads",
    )

    private var mediaObserver: ContentObserver? = null

    fun start(context: Context, onChange: () -> Unit) {
        stop(context)
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                onChange()
            }
        }
        try {
            context.contentResolver.registerContentObserver(
                MediaStore.Files.getContentUri("external"),
                true,
                observer,
            )
            mediaObserver = observer
        } catch (error: Exception) {
            Log.w(TAG, "MediaStore observer failed", error)
        }
    }

    fun stop(context: Context) {
        val observer = mediaObserver ?: return
        try {
            context.contentResolver.unregisterContentObserver(observer)
        } catch (_: Exception) {
        }
        mediaObserver = null
    }

    fun scanDownloadManager(
        context: Context,
        settings: DownloadProtectionSettings,
        sinceMs: Long,
    ): List<DownloadQueueRow> {
        val manager = context.getSystemService(DownloadManager::class.java) ?: return emptyList()
        val query = DownloadManager.Query()
            .setFilterByStatus(DownloadManager.STATUS_SUCCESSFUL)
        val rows = ArrayList<DownloadQueueRow>()
        try {
            manager.query(query)?.use { cursor ->
                val idCol = cursor.getColumnIndex(DownloadManager.COLUMN_ID)
                val uriCol = cursor.getColumnIndex(DownloadManager.COLUMN_LOCAL_URI)
                val titleCol = cursor.getColumnIndex(DownloadManager.COLUMN_TITLE)
                val mimeCol = cursor.getColumnIndex(DownloadManager.COLUMN_MEDIA_TYPE)
                val timeCol = cursor.getColumnIndex(DownloadManager.COLUMN_LAST_MODIFIED_TIMESTAMP)
                // COLUMN_NOTIFICATION_PACKAGE exists API 29+ as string; use if present.
                val pkgCol = cursor.getColumnIndex("notificationpackage")
                while (cursor.moveToNext()) {
                    val at = if (timeCol >= 0) cursor.getLong(timeCol) else 0L
                    if (sinceMs > 0L && at > 0L && at < sinceMs) continue
                    val uri = if (uriCol >= 0) cursor.getString(uriCol).orEmpty() else ""
                    val path = uriToPath(uri) ?: continue
                    val mime = if (mimeCol >= 0) cursor.getString(mimeCol).orEmpty() else ""
                    val title = if (titleCol >= 0) {
                        cursor.getString(titleCol).orEmpty()
                    } else {
                        path.substringAfterLast('/')
                    }
                    val pkg = if (pkgCol >= 0) cursor.getString(pkgCol).orEmpty() else ""
                    val effectivePkg = pkg.ifEmpty { packageForRoot(path) }
                    val tags = DownloadScan.tags(path, mime, effectivePkg, settings)
                    if (tags.isEmpty() && settings.mimeWatch.isNotEmpty()) {
                        // Still enqueue watched mimes even without extra tags.
                        if (!mimeMatches(mime, path, settings.mimeWatch)) continue
                    }
                    val allTags = tags.ifEmpty {
                        listOfNotNull(mime.substringBefore('/').takeIf { it.isNotEmpty() })
                    }
                    rows += DownloadQueueRow(
                        id = DownloadProtectionFacts.idForPath(path),
                        path = path,
                        displayName = title.ifEmpty { path.substringAfterLast('/') },
                        mime = mime,
                        sourcePackage = effectivePkg,
                        tags = allTags,
                        observedAtUnixMs = if (at > 0L) at else 0L,
                        risky = DownloadScan.isRisky(allTags),
                    )
                    if (idCol >= 0) {
                        // keep id unused; path hash is stable across rescans
                    }
                }
            }
        } catch (error: SecurityException) {
            Log.w(TAG, "DownloadManager query denied", error)
        } catch (error: Exception) {
            Log.w(TAG, "DownloadManager query failed", error)
        }
        return rows
    }

    fun scanMediaStore(
        context: Context,
        settings: DownloadProtectionSettings,
        sinceMs: Long,
        limit: Int,
    ): List<DownloadQueueRow> {
        val rows = ArrayList<DownloadQueueRow>()
        val projection = arrayOf(
            MediaStore.MediaColumns._ID,
            MediaStore.MediaColumns.DATA,
            MediaStore.MediaColumns.DISPLAY_NAME,
            MediaStore.MediaColumns.MIME_TYPE,
            MediaStore.MediaColumns.DATE_ADDED,
        )
        val selection = if (sinceMs > 0L) {
            "${MediaStore.MediaColumns.DATE_ADDED}>=?"
        } else {
            null
        }
        val args = if (sinceMs > 0L) {
            arrayOf((sinceMs / 1000L).toString())
        } else {
            null
        }
        try {
            context.contentResolver.query(
                MediaStore.Files.getContentUri("external"),
                projection,
                selection,
                args,
                "${MediaStore.MediaColumns.DATE_ADDED} DESC",
            )?.use { cursor ->
                val dataCol = cursor.getColumnIndex(MediaStore.MediaColumns.DATA)
                val nameCol = cursor.getColumnIndex(MediaStore.MediaColumns.DISPLAY_NAME)
                val mimeCol = cursor.getColumnIndex(MediaStore.MediaColumns.MIME_TYPE)
                val addedCol = cursor.getColumnIndex(MediaStore.MediaColumns.DATE_ADDED)
                var count = 0
                while (cursor.moveToNext() && count < limit) {
                    val path = if (dataCol >= 0) cursor.getString(dataCol).orEmpty() else ""
                    if (path.isEmpty()) continue
                    val mime = if (mimeCol >= 0) cursor.getString(mimeCol).orEmpty() else ""
                    if (!mimeMatches(mime, path, settings.mimeWatch)) continue
                    val name = if (nameCol >= 0) {
                        cursor.getString(nameCol).orEmpty()
                    } else {
                        path.substringAfterLast('/')
                    }
                    val addedSec = if (addedCol >= 0) cursor.getLong(addedCol) else 0L
                    val at = if (addedSec > 0L) addedSec * 1000L else 0L
                    val sourcePkg = packageForRoot(path)
                    val tags = DownloadScan.tags(path, mime, sourcePkg, settings)
                    val allTags = tags.ifEmpty { listOf("media") }
                    rows += DownloadQueueRow(
                        id = DownloadProtectionFacts.idForPath(path),
                        path = path,
                        displayName = name.ifEmpty { path.substringAfterLast('/') },
                        mime = mime,
                        sourcePackage = sourcePkg,
                        tags = allTags,
                        observedAtUnixMs = at,
                        risky = DownloadScan.isRisky(allTags),
                    )
                    count++
                }
            }
        } catch (error: SecurityException) {
            Log.w(TAG, "MediaStore denied", error)
        } catch (error: Exception) {
            Log.w(TAG, "MediaStore failed", error)
        }
        return rows
    }

    fun scanElevated(
        settings: DownloadProtectionSettings,
        limit: Int,
        namidaGuard: dev.lockin.enforcer.namida.DownloadGuard = dev.lockin.enforcer.namida.DownloadGuard.Off,
    ): List<DownloadQueueRow> {
        if (!ShizukuShell.alive() || !ShizukuShell.permitted()) return emptyList()
        val rows = ArrayList<DownloadQueueRow>()
        var remaining = limit
        for (root in elevatedRoots) {
            if (remaining <= 0) break
            val sourcePkg = packageForRoot(root)
            val found = ShizukuShell.findFiles(root, remaining)
            for (path in found) {
                val mime = guessMime(path)
                val forceNamida = sourcePkg == dev.lockin.enforcer.namida.NAMIDA_PACKAGE &&
                    namidaGuard != dev.lockin.enforcer.namida.DownloadGuard.Off
                if (!forceNamida && !mimeMatches(mime, path, settings.mimeWatch) &&
                    !path.contains("/.tempv_")
                ) {
                    continue
                }
                val stat = ShizukuShell.statMimeish(path)
                val tags = DownloadScan.tags(path, mime, sourcePkg, settings)
                val allTags = if (tags.isNotEmpty()) {
                    tags
                } else if (sourcePkg == dev.lockin.enforcer.namida.NAMIDA_PACKAGE) {
                    listOf("elevated", "source_namida")
                } else {
                    listOf("elevated")
                }
                rows += DownloadQueueRow(
                    id = DownloadProtectionFacts.idForPath(path),
                    path = path,
                    displayName = stat?.name ?: path.substringAfterLast('/'),
                    mime = mime,
                    sourcePackage = sourcePkg,
                    tags = allTags,
                    observedAtUnixMs = stat?.modifiedUnixMs ?: 0L,
                    risky = DownloadScan.isRisky(allTags),
                )
                remaining--
                if (remaining <= 0) break
            }
        }
        return rows
    }

    fun appReadableDownloads(): List<String> {
        val out = ArrayList<String>()
        for (root in listOf(
            File("/storage/emulated/0/Download"),
            File("/storage/emulated/0/Downloads"),
            File("/storage/emulated/0/Namida/Downloads"),
        )) {
            if (!root.isDirectory) continue
            collectFiles(root, out, maxDepth = 3)
        }
        return out
    }

    private fun collectFiles(dir: File, out: MutableList<String>, maxDepth: Int) {
        if (maxDepth < 0) return
        val children = dir.listFiles() ?: return
        for (child in children) {
            if (child.isFile) {
                out += child.absolutePath
            } else if (child.isDirectory && maxDepth > 0) {
                collectFiles(child, out, maxDepth - 1)
            }
        }
    }

    internal fun packageForRoot(path: String): String =
        if (path.contains("/Namida/", ignoreCase = true)) dev.lockin.enforcer.namida.NAMIDA_PACKAGE else ""

    private fun uriToPath(uri: String): String? {
        if (uri.isEmpty()) return null
        return when {
            uri.startsWith("file://") -> Uri.parse(uri).path
            uri.startsWith("/") -> uri
            else -> null
        }
    }

    private fun mimeMatches(mime: String, path: String, watch: List<String>): Boolean {
        if (watch.isEmpty()) return true
        val effective = mime.ifBlank { guessMime(path) }.lowercase()
        val lowerPath = path.lowercase()
        for (pattern in watch) {
            val p = pattern.lowercase()
            when {
                p.endsWith("/*") -> {
                    val prefix = p.removeSuffix("*")
                    if (effective.startsWith(prefix)) return true
                    if (prefix == "image/" && lowerPath.matches(Regex(".*\\.(jpe?g|png|webp|gif|heic|bmp)$"))) {
                        return true
                    }
                    if (prefix == "video/" &&
                        lowerPath.matches(Regex(".*\\.(mp4|mkv|webm|avi|mov|m4v|m3u8|mpd)$"))
                    ) {
                        return true
                    }
                    if (prefix == "audio/" &&
                        lowerPath.matches(Regex(".*\\.(m4a|mp3|aac|opus|ogg|flac|wav)$"))
                    ) {
                        return true
                    }
                }
                effective == p -> return true
            }
        }
        return false
    }

    private fun guessMime(path: String): String {
        val lower = path.lowercase()
        return when {
            lower.endsWith(".mp4") || lower.endsWith(".mkv") || lower.endsWith(".webm") ->
                "video/mp4"
            lower.endsWith(".m4a") || lower.endsWith(".mp3") || lower.endsWith(".opus") ->
                "audio/mpeg"
            lower.endsWith(".jpg") || lower.endsWith(".jpeg") || lower.endsWith(".png") ||
                lower.endsWith(".webp") -> "image/jpeg"
            lower.endsWith(".zip") -> "application/zip"
            lower.endsWith(".m3u8") -> "application/x-mpegURL"
            else -> "application/octet-stream"
        }
    }
}
