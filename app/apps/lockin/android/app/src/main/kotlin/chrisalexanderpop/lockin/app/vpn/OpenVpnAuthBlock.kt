package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import java.io.File
import java.util.Base64

/**
 * Splits `<lockin-auth>` out of profile text before it is written to the tunnel list.
 * The password is kept in a separate no-backup file so a process restart can put it back.
 * The password is not logged.
 */
internal object OpenVpnAuthBlock {
    private const val START = "<lockin-auth>"
    private const val END = "</lockin-auth>"
    const val FILE_NAME = "openvpn-auth.txt"

    fun withoutSecrets(raw: String): String {
        val start = raw.indexOf(START)
        if (start < 0) return raw
        val end = raw.indexOf(END, start + START.length)
        if (end < 0) return raw
        return (raw.substring(0, start) + raw.substring(end + END.length)).trim()
    }

    fun split(raw: String): Pair<String, String>? {
        val start = raw.indexOf(START)
        if (start < 0) return null
        val end = raw.indexOf(END, start + START.length)
        if (end < 0) return null
        val lines = raw.substring(start + START.length, end).trim().lines()
        val user = lines.firstOrNull()?.trim().orEmpty()
        val pass = lines.drop(1).firstOrNull()?.trim().orEmpty()
        if (user.isEmpty() || pass.isEmpty()) return null
        return user to pass
    }

    fun requiresUserPass(profile: String): Boolean {
        return profile.lineSequence().any { raw ->
            val line = raw.substringBefore('#').substringBefore(';').trim()
            line.substringBefore(' ').equals("auth-user-pass", ignoreCase = true)
        }
    }

    /** Profile for netcore. Null when `auth-user-pass` is set and the secret is missing. */
    fun textForRestore(profile: String, stored: Pair<String, String>?): String? {
        if (!requiresUserPass(profile)) return profile
        val (user, pass) = stored ?: return null
        if (user.isEmpty() || pass.isEmpty()) return null
        return profile.trimEnd() + "\n$START\n$user\n$pass\n$END\n"
    }

    private var cachedPath: String? = null
    private var cachedMtime: Long = -1L
    private var cachedLen: Long = -1L
    private var cachedEncrypt: Boolean = false
    private var cachedRecords: Map<String, Pair<String, String>>? = null

    @Synchronized
    fun save(file: File, id: String, user: String, pass: String) {
        save(file, id, user, pass, encrypt = false)
    }

    @Synchronized
    fun save(context: Context, file: File, id: String, user: String, pass: String) {
        save(file, id, user, pass, encrypt = true)
    }

    @Synchronized
    fun load(file: File, id: String): Pair<String, String>? = loadAll(file, encrypt = false)[id]

    @Synchronized
    fun load(context: Context, file: File, id: String): Pair<String, String>? =
        loadAll(file, encrypt = true)[id]

    private fun save(file: File, id: String, user: String, pass: String, encrypt: Boolean) {
        val records = loadAll(file, encrypt)
        records[id] = user to pass
        file.parentFile?.mkdirs()
        val text = records.entries.joinToString("\n") { (key, value) ->
            val userBytes = Base64.getEncoder().encodeToString(value.first.toByteArray(Charsets.UTF_8))
            val passBytes = Base64.getEncoder().encodeToString(value.second.toByteArray(Charsets.UTF_8))
            "$key $userBytes $passBytes"
        }
        val payload = if (encrypt) {
            KeystoreAead.seal(text.toByteArray(Charsets.UTF_8))
        } else {
            text.toByteArray(Charsets.UTF_8)
        }
        writeAtomic(file, payload)
        cachedPath = file.absolutePath
        cachedMtime = file.lastModified()
        cachedLen = file.length()
        cachedEncrypt = encrypt
        cachedRecords = LinkedHashMap(records)
    }

    private fun loadAll(file: File, encrypt: Boolean): MutableMap<String, Pair<String, String>> {
        val records = LinkedHashMap<String, Pair<String, String>>()
        if (!file.isFile) return records
        val path = file.absolutePath
        val mtime = file.lastModified()
        val len = file.length()
        val hit = cachedRecords
        if (hit != null && cachedPath == path && cachedMtime == mtime && cachedLen == len && cachedEncrypt == encrypt) {
            return LinkedHashMap(hit)
        }
        val text = try {
            if (encrypt) {
                val raw = file.readBytes()
                if (KeystoreAead.isSealed(raw)) {
                    String(KeystoreAead.open(raw), Charsets.UTF_8)
                } else {
                    val plain = String(raw, Charsets.UTF_8)
                    runCatching { writeAtomic(file, KeystoreAead.seal(plain.toByteArray(Charsets.UTF_8))) }
                    plain
                }
            } else {
                file.readText()
            }
        } catch (_: Exception) {
            return cachedRecords?.takeIf { cachedPath == path }?.let { LinkedHashMap(it) } ?: records
        }
        for (line in text.lineSequence()) {
            val parts = line.trim().split(' ')
            if (parts.size != 3) continue
            val user = runCatching {
                String(Base64.getDecoder().decode(parts[1]), Charsets.UTF_8)
            }.getOrNull() ?: continue
            val pass = runCatching {
                String(Base64.getDecoder().decode(parts[2]), Charsets.UTF_8)
            }.getOrNull() ?: continue
            records[parts[0]] = user to pass
        }
        cachedPath = path
        cachedMtime = file.lastModified()
        cachedLen = file.length()
        cachedEncrypt = encrypt
        cachedRecords = LinkedHashMap(records)
        return records
    }

    private fun writeAtomic(target: File, bytes: ByteArray) {
        val staged = File(target.parentFile, "${target.name}.tmp")
        staged.writeBytes(bytes)
        if (!staged.renameTo(target)) {
            target.writeBytes(bytes)
            staged.delete()
        }
    }
}
