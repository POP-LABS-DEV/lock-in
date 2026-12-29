package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.util.Base64
import android.util.Log
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException

/** One imported upstream as it was signed. [text] holds the private key. */
internal class SavedTunnel(
    val id: String,
    val name: String,
    val text: String,
    val signature: ByteArray,
    val importedAt: Long,
)

internal class SavedTunnels(
    val tunnels: List<SavedTunnel>,
    val activeId: String,
    val onDemand: ByteArray = ByteArray(0),
)

/**
 * Imported tunnels and the active id, in the no-backup files dir so the
 * private keys are not copied to a cloud backup. Netcore keeps them in memory
 * only, so a new session imports them again from here.
 */
internal object TunnelStore {
    private const val TAG = "LockinVpn"
    private const val FILE = "net_tunnels.json"
    private var cached: SavedTunnels? = null
    private var cachedPath: String? = null
    private var cachedMtime: Long = -1L
    private var cachedLen: Long = -1L

    @Synchronized
    fun load(context: Context): SavedTunnels {
        val file = file(context)
        val path = file.absolutePath
        if (!file.exists()) {
            cached = null
            cachedPath = path
            cachedMtime = -1L
            cachedLen = -1L
            return SavedTunnels(emptyList(), "")
        }
        val mtime = file.lastModified()
        val len = file.length()
        val hit = cached
        if (hit != null && cachedPath == path && cachedMtime == mtime && cachedLen == len) {
            return hit
        }
        return try {
            val raw = file.readBytes()
            val text = if (KeystoreAead.isSealed(raw)) {
                String(KeystoreAead.open(raw), Charsets.UTF_8)
            } else {
                val plain = String(raw, Charsets.UTF_8)
                // Migrate leftover plaintext on first load.
                runCatching { writeBytes(file, KeystoreAead.seal(plain.toByteArray(Charsets.UTF_8))) }
                plain
            }
            val root = JSONObject(text)
            val rows = root.optJSONArray("tunnels") ?: JSONArray()
            val tunnels = (0 until rows.length()).map { index ->
                val row = rows.getJSONObject(index)
                SavedTunnel(
                    id = row.getString("id"),
                    name = row.optString("name"),
                    text = row.getString("text"),
                    signature = Base64.decode(row.getString("signature"), Base64.NO_WRAP),
                    importedAt = row.optLong("importedAt"),
                )
            }
            val loaded = SavedTunnels(
                tunnels,
                root.optString("active"),
                onDemand = root.optString("onDemand").let { encoded ->
                    if (encoded.isEmpty()) ByteArray(0) else Base64.decode(encoded, Base64.NO_WRAP)
                },
            )
            cached = loaded
            cachedPath = path
            cachedMtime = file.lastModified()
            cachedLen = file.length()
            loaded
        } catch (error: Exception) {
            Log.i(TAG, "tunnel store unreadable ${error.message}")
            cached?.takeIf { cachedPath == path } ?: SavedTunnels(emptyList(), "")
        }
    }

    @Synchronized
    fun put(context: Context, tunnel: SavedTunnel) {
        val saved = load(context)
        val rows = saved.tunnels.filter { it.id != tunnel.id } + tunnel
        write(context, SavedTunnels(rows, saved.activeId, saved.onDemand))
    }

    @Synchronized
    fun putAll(context: Context, additions: List<SavedTunnel>) {
        if (additions.isEmpty()) return
        val saved = load(context)
        val replaceIds = additions.mapTo(HashSet()) { it.id }
        val rows = saved.tunnels.filter { it.id !in replaceIds } + additions
        write(context, SavedTunnels(rows, saved.activeId, saved.onDemand))
    }

    @Synchronized
    fun remove(context: Context, id: String) {
        val saved = load(context)
        val active = if (saved.activeId == id) "" else saved.activeId
        write(context, SavedTunnels(saved.tunnels.filter { it.id != id }, active, saved.onDemand))
    }

    @Synchronized
    fun rename(context: Context, id: String, name: String) {
        val saved = load(context)
        val tunnels = saved.tunnels.map { tunnel ->
            if (tunnel.id == id) SavedTunnel(tunnel.id, name, tunnel.text, tunnel.signature, tunnel.importedAt) else tunnel
        }
        write(context, SavedTunnels(tunnels, saved.activeId, saved.onDemand))
    }

    @Synchronized
    fun setActive(context: Context, id: String) {
        val saved = load(context)
        write(context, SavedTunnels(saved.tunnels, id, saved.onDemand))
    }

    @Synchronized
    fun setOnDemand(context: Context, rules: ByteArray) {
        val saved = load(context)
        write(context, SavedTunnels(saved.tunnels, saved.activeId, rules))
    }

    @Synchronized
    fun text(context: Context, id: String): String? =
        load(context).tunnels.firstOrNull { it.id == id }?.text

    private fun write(context: Context, saved: SavedTunnels) {
        val rows = JSONArray()
        for (tunnel in saved.tunnels) {
            rows.put(
                JSONObject()
                    .put("id", tunnel.id)
                    .put("name", tunnel.name)
                    .put("text", tunnel.text)
                    .put("signature", Base64.encodeToString(tunnel.signature, Base64.NO_WRAP))
                    .put("importedAt", tunnel.importedAt),
            )
        }
        val root = JSONObject().put("active", saved.activeId).put("tunnels", rows)
        if (saved.onDemand.isNotEmpty()) {
            root.put("onDemand", Base64.encodeToString(saved.onDemand, Base64.NO_WRAP))
        }
        val target = file(context)
        try {
            writeBytes(target, KeystoreAead.seal(root.toString().toByteArray(Charsets.UTF_8)))
            cached = saved
            cachedPath = target.absolutePath
            cachedMtime = target.lastModified()
            cachedLen = target.length()
        } catch (error: Exception) {
            Log.i(TAG, "tunnel store write ${error.message}")
        }
    }

    private fun writeBytes(target: File, bytes: ByteArray) {
        val staged = File(target.parentFile, "$FILE.tmp")
        staged.writeBytes(bytes)
        if (!staged.renameTo(target)) {
            target.writeBytes(bytes)
            staged.delete()
        }
    }

    private fun file(context: Context): File = File(context.noBackupFilesDir, FILE)
}
