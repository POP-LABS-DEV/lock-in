package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import dev.lockin.proto.builtin.v1.DownloadQueueItem
import dev.lockin.proto.builtin.v1.DownloadQueueSnapshot
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import org.json.JSONArray
import org.json.JSONObject

internal data class DownloadQueueRow(
    val id: String,
    val path: String,
    val displayName: String,
    val mime: String,
    val sourcePackage: String,
    val tags: List<String>,
    val observedAtUnixMs: Long,
    val risky: Boolean,
)

/** Queue persistence and SignalValue mapping for Download Protection. */
internal object DownloadProtectionFacts {
    private const val TAG = "DownloadFacts"
    private const val FILE = "download-protection-queue.json"

    private val queue = AtomicReference<List<DownloadQueueRow>>(emptyList())
    private val lastIngressMs = AtomicLong(-1L)
    private val watcherOk = AtomicBoolean(false)
    private val shizukuUp = AtomicBoolean(false)
    private val fault = AtomicReference("")

    private var loaded: File? = null

    fun load(context: Context): Boolean =
        load(CredentialUnlock.ready(context)) { context.filesDir }

    /** Paths and filenames stay credential-protected. A locked or unreadable
     * queue must never become an empty, writable one. */
    @Synchronized
    internal fun load(unlocked: Boolean, directory: () -> File): Boolean {
        if (!unlocked) return false
        return try {
            val file = File(directory(), FILE)
            if (file == loaded) return true
            val root = if (Files.notExists(file.toPath())) JSONObject() else JSONObject(file.readText())
            val items = root.optJSONArray("items") ?: JSONArray()
            val rows = ArrayList<DownloadQueueRow>(items.length())
            for (i in 0 until items.length()) {
                val obj = items.getJSONObject(i)
                val tags = obj.optJSONArray("tags") ?: JSONArray()
                val tagList = List(tags.length()) { tags.getString(it) }
                rows += DownloadQueueRow(
                    id = obj.getString("id"),
                    path = obj.getString("path"),
                    displayName = obj.optString("display_name", obj.getString("path")),
                    mime = obj.optString("mime", ""),
                    sourcePackage = obj.optString("source_package", ""),
                    tags = tagList,
                    observedAtUnixMs = obj.optLong("observed_at_unix_ms", 0L),
                    risky = obj.optBoolean("risky", false),
                )
            }
            queue.set(rows)
            lastIngressMs.set(root.optLong("last_ingress_ms", -1L))
            loaded = file
            true
        } catch (error: Exception) {
            runCatching { Log.w(TAG, "queue load failed", error) }
            false
        }
    }

    private fun save(rows: List<DownloadQueueRow>, ingress: Long) {
        val file = checkNotNull(loaded)
        val items = JSONArray()
        for (row in rows) {
            val tags = JSONArray()
            for (tag in row.tags) tags.put(tag)
            items.put(
                JSONObject()
                    .put("id", row.id)
                    .put("path", row.path)
                    .put("display_name", row.displayName)
                    .put("mime", row.mime)
                    .put("source_package", row.sourcePackage)
                    .put("tags", tags)
                    .put("observed_at_unix_ms", row.observedAtUnixMs)
                    .put("risky", row.risky),
            )
        }
        val root = JSONObject()
            .put("last_ingress_ms", ingress)
            .put("items", items)
        val tmp = File(file.parentFile, "$FILE.tmp")
        tmp.writeText(root.toString())
        Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        queue.set(rows)
        lastIngressMs.set(ingress)
    }

    fun setHealth(ok: Boolean, shizuku: Boolean, message: String) {
        watcherOk.set(ok)
        shizukuUp.set(shizuku)
        fault.set(message)
    }

    @Synchronized
    fun enqueue(context: Context, incoming: List<DownloadQueueRow>) {
        if (!load(context)) return
        val current = queue.get()
        val ids = current.mapTo(mutableSetOf()) { it.id }
        val paths = current.mapTo(mutableSetOf()) { it.path }
        val added = incoming.filter { row ->
            if (row.id in ids || row.path in paths) return@filter false
            ids.add(row.id)
            paths.add(row.path)
            true
        }
        if (added.isEmpty()) return
        save(current + added, maxOf(lastIngressMs.get(), added.maxOf { it.observedAtUnixMs }))
    }

    @Synchronized
    fun clear(context: Context, id: String) {
        if (!load(context)) return
        save(queue.get().filterNot { it.id == id }, lastIngressMs.get())
    }

    fun take(id: String): DownloadQueueRow? = queue.get().firstOrNull { it.id == id }

    @Synchronized
    fun clearAllSignals() {
        loaded = null
        queue.set(emptyList())
        watcherOk.set(false)
        shizukuUp.set(false)
        fault.set("")
    }

    fun snapshot(): DownloadQueueSnapshot {
        val builder = DownloadQueueSnapshot.newBuilder()
            .setWatcherOk(watcherOk.get())
            .setShizukuUp(shizukuUp.get())
            .setFault(fault.get())
        for (row in queue.get()) {
            builder.addItems(
                DownloadQueueItem.newBuilder()
                    .setId(row.id)
                    .setPath(row.path)
                    .setDisplayName(row.displayName)
                    .setMime(row.mime)
                    .setSourcePackage(row.sourcePackage)
                    .addAllTags(row.tags)
                    .setObservedAtUnixMs(row.observedAtUnixMs)
                    .setRisky(row.risky)
                    .build(),
            )
        }
        return builder.build()
    }

    fun signals(nowMs: Long): List<SignalValue> {
        if (!watcherOk.get()) return emptyList()
        val rows = queue.get()
        val ingress = lastIngressMs.get()
        val minutes = if (ingress < 0L) {
            -1L
        } else {
            ((nowMs - ingress).coerceAtLeast(0L) / 60_000L)
        }
        val at = nowMs
        return listOf(
            intSignal("unreviewed_count", rows.size.toLong(), at),
            boolSignal("risky_present", rows.any { it.risky }, at),
            intSignal("minutes_since_last_ingress", minutes, at),
            boolSignal("watcher_ok", true, at),
        )
    }

    fun idForPath(path: String): String {
        val digest = MessageDigest.getInstance("SHA-256")
            .digest(path.toByteArray(Charsets.UTF_8))
        return digest.joinToString("") { "%02x".format(it) }.take(24)
    }

    private fun intSignal(id: String, value: Long, at: Long): SignalValue =
        SignalValue.newBuilder()
            .setExtensionId(DOWNLOAD_PROTECTION_EXTENSION_ID)
            .setSignalId(id)
            .setValue(Value.newBuilder().setIntValue(value).build())
            .setObservedAtUnixMs(at)
            .build()

    private fun boolSignal(id: String, value: Boolean, at: Long): SignalValue =
        SignalValue.newBuilder()
            .setExtensionId(DOWNLOAD_PROTECTION_EXTENSION_ID)
            .setSignalId(id)
            .setValue(Value.newBuilder().setBoolValue(value).build())
            .setObservedAtUnixMs(at)
            .build()
}
