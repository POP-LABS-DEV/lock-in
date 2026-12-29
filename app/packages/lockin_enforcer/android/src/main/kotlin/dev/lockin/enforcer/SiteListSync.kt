package dev.lockin.enforcer

import android.util.Log
import dev.lockin.enforcer.install.BrowserHost
import dev.lockin.proto.sync.v1.PolicyBundle
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.altFrontendSources
import uniffi.lockin_ffi.bundleNeedsAltFrontends
import uniffi.lockin_ffi.fmhyPages
import uniffi.lockin_ffi.noteSiteListDir
import uniffi.lockin_ffi.readBundle as rustReadBundle
import uniffi.lockin_ffi.siteListUrl
import uniffi.lockin_ffi.syncAltFrontends
import uniffi.lockin_ffi.syncBlocklist
import uniffi.lockin_ffi.syncFmhy
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.SocketTimeoutException
import java.net.URL
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

internal const val SITE_LIST_BODY_CAP = 32L * 1024 * 1024

private const val LIST_TIMEOUT_MS = 60_000
private const val ALT_FRONTENDS_TTL_MS = 24L * 60L * 60L * 1000L
private const val TAG = "SiteListSync"

internal fun listFetchError(status: Int, length: Long, cap: Long = SITE_LIST_BODY_CAP): String? {
    if (length > cap) return "too_large"
    if (status != 200) return "http_$status"
    return null
}

/**
 * Copies [input] to [dest] and stops once the byte count passes [cap].
 * A body over the cap is deleted. An existing index file is not written here.
 */
internal fun writeCapped(input: InputStream, dest: File, cap: Long = SITE_LIST_BODY_CAP): String {
    dest.parentFile?.mkdirs()
    var total = 0L
    dest.outputStream().use { output ->
        val buffer = ByteArray(8192)
        while (true) {
            val read = input.read(buffer)
            if (read < 0) break
            total += read
            if (total > cap) {
                output.close()
                dest.delete()
                return "too_large"
            }
            output.write(buffer, 0, read)
        }
    }
    if (total == 0L) {
        dest.delete()
        return "empty"
    }
    return ""
}

/**
 * One background thread downloads an installed list extension and indexes it.
 * It is not a foreground service and it does not run on the accessibility thread.
 */
object SiteListSync {
    var onSynced: ((ByteArray) -> Unit)? = null

    private val worker: ExecutorService = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "site-list-sync").apply { isDaemon = true }
    }

    fun note(context: android.content.Context) {
        try {
            noteSiteListDir(deviceFiles(context).absolutePath)
        } catch (error: Exception) {
            Log.i(TAG, "dir ${error.javaClass.simpleName}")
        }
    }

    fun request(context: android.content.Context) {
        val app = context.applicationContext
        worker.execute {
            try {
                val dir = deviceFiles(app).absolutePath
                syncIds(app, installedListIds(dir))
            } catch (error: Exception) {
                Log.i(TAG, "sync ${error.javaClass.simpleName}")
            }
        }
    }

    fun fetch(context: android.content.Context, extensionId: String) {
        val app = context.applicationContext
        worker.execute {
            try {
                syncIds(app, listOf(extensionId))
            } catch (error: Exception) {
                Log.i(TAG, "fetch ${error.javaClass.simpleName}")
            }
        }
    }

    fun apply(context: android.content.Context, bytes: ByteArray) {
        applyNetworkRules(context, bytes)
    }

    private fun syncIds(context: android.content.Context, ids: List<String>) {
        val dir = deviceFiles(context).absolutePath
        noteSiteListDir(dir)
        var latest: ByteArray? = null
        for (id in ids) {
            if (!id.startsWith("lock-in.extension.list.")) continue
            val slug = id.removePrefix("lock-in.extension.list.")
            // media is the FMHY download. Each page has its own body and its own heading files.
            if (slug == "media") {
                latest = syncMedia(dir) ?: latest
                continue
            }
            val url = siteListUrl(id)
            if (url.isEmpty()) continue
            val body = File(dir, "site-lists/$slug.body.tmp")
            val error = download(url, body)
            latest = indexList(dir, slug, error) ?: latest
        }
        val written = latest
        val altSynced = syncAltFrontendsIfNeeded(dir)
        if (written != null) {
            apply(context, written)
            BrowserHost.publishPolicy(context)
            onSynced?.invoke(written)
        } else if (altSynced) {
            val currentBundle = runCatching { rustReadBundle(dir) }.getOrNull()
            if (currentBundle != null && currentBundle.isNotEmpty()) {
                apply(context, currentBundle)
                BrowserHost.publishPolicy(context)
                onSynced?.invoke(currentBundle)
            }
        }
    }

    private fun syncAltFrontendsIfNeeded(dir: String): Boolean {
        val bundleBytes = runCatching { rustReadBundle(dir) }.getOrNull() ?: return false
        if (bundleBytes.isEmpty()) return false
        val needed = runCatching { bundleNeedsAltFrontends(bundleBytes) }.getOrDefault(false)
        if (!needed) return false
        val okMarker = File(dir, "site-lists/alt-frontends.ok")
        val now = System.currentTimeMillis()
        if (okMarker.exists() && now - okMarker.lastModified() < ALT_FRONTENDS_TTL_MS) {
            return false
        }
        var updated = false
        for (source in altFrontendSources()) {
            val body = File(dir, "site-lists/alt-src-${source.id}.body.tmp")
            val error = download(source.url, body)
            try {
                syncAltFrontends(dir, source.id, error, now)
                if (error.isEmpty()) updated = true
            } catch (ex: CoreException) {
                Log.i(TAG, "alt-frontends ${source.id} ${ex.message}")
            }
        }
        return updated
    }

    private fun installedListIds(dir: String): List<String> {
        val bundle = try {
            PolicyBundle.parseFrom(rustReadBundle(dir))
        } catch (_: Exception) {
            return emptyList()
        }
        return bundle.extensionsList.mapNotNull { row ->
            val id = if (row.hasManifest()) row.manifest.id else ""
            if (row.enabled && id.startsWith("lock-in.extension.list.")) id else null
        }
    }

    private fun indexList(dir: String, id: String, error: String): ByteArray? =
        try {
            syncBlocklist(dir, id, error, System.currentTimeMillis())
        } catch (error: CoreException) {
            Log.i(TAG, "list $id ${error.message}")
            null
        }

    /// Every FMHY page, each into its own body file. A page that fails keeps the last bundle.
    private fun syncMedia(dir: String): ByteArray? {
        var latest: ByteArray? = null
        for (entry in fmhyPages()) {
            val body = File(dir, "site-lists/fmhy-${entry.page}.body.tmp")
            val error = download(entry.url, body)
            latest = indexMedia(dir, entry.page, error) ?: latest
        }
        return latest
    }

    private fun indexMedia(dir: String, page: String, error: String): ByteArray? =
        try {
            syncFmhy(dir, page, error, System.currentTimeMillis())
        } catch (error: CoreException) {
            Log.i(TAG, "fmhy $page ${error.message}")
            null
        }

    private fun download(url: String, dest: File): String {
        if (!url.startsWith("https://")) return "https_only"
        val connection = try {
            (URL(url).openConnection() as HttpURLConnection).apply {
                instanceFollowRedirects = true
                connectTimeout = LIST_TIMEOUT_MS
                readTimeout = LIST_TIMEOUT_MS
                requestMethod = "GET"
                setRequestProperty("Accept", "text/plain,text/markdown,*/*")
            }
        } catch (_: Exception) {
            return "download"
        }
        return try {
            val status = connection.responseCode
            val early = listFetchError(status, connection.contentLengthLong)
            if (early != null) return early
            val stream = connection.inputStream
            writeCapped(stream, dest)
        } catch (_: SocketTimeoutException) {
            dest.delete()
            "timeout"
        } catch (_: IOException) {
            dest.delete()
            "download"
        } finally {
            connection.disconnect()
        }
    }
}
