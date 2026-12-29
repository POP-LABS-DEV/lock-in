package chrisalexanderpop.lockin.app.vpn

import java.io.File

/**
 * Durable desire beside the tunnel store. No WireGuard keys.
 * A missing or torn body is unspecified and does not ask for capture.
 *
 * Parsed without org.json so the host unit test sees the same codec the
 * device uses. The Android org.json types are stubs in that test runtime.
 */
internal data class NetDesire(
    val networking: String = "unspecified",
    val hold: String = "unspecified",
    val alwaysOn: String = "unspecified",
    val privacyFiltering: String = "unspecified",
    val privacyFilter: List<String> = emptyList(),
    val replacePrivacyFilter: Boolean = false,
    val egress: String = "unspecified",
    val forceSlot: Boolean = false,
)

/** True only when the stored switch is enabled. Unspecified and disabled do not start. */
internal fun captureRequested(desire: NetDesire): Boolean = desire.networking == "enabled"

internal fun decodeNetDesire(text: String?): NetDesire {
    if (text.isNullOrBlank()) return NetDesire()
    return parseDesire(text.trim()) ?: NetDesire()
}

internal fun encodeNetDesire(desire: NetDesire): String = buildString {
    append("{\"networking\":")
    append(quote(filled(desire.networking)))
    append(",\"egress\":")
    append(quote(egressName(desire.egress)))
    append(",\"hold\":")
    append(quote(filled(desire.hold)))
    append(",\"always_on\":")
    append(quote(filled(desire.alwaysOn)))
    append(",\"privacy_filtering\":")
    append(quote(filled(desire.privacyFiltering)))
    append(",\"replace_privacy_filter\":")
    append(if (desire.replacePrivacyFilter) "true" else "false")
    append(",\"force_slot\":")
    append(if (desire.forceSlot) "true" else "false")
    append(",\"privacy_filter\":[")
    var first = true
    for (id in desire.privacyFilter) {
        if (id.isEmpty()) continue
        if (!first) append(',')
        first = false
        append(quote(id))
    }
    append("]}")
}

private fun filled(value: String): String = value.ifEmpty { "unspecified" }

private fun egressName(value: String): String = when (value) {
    "local_direct", "block" -> value
    else -> "unspecified"
}

private fun quote(value: String): String = buildString {
    append('"')
    for (ch in value) {
        when (ch) {
            '"' -> append("\\\"")
            '\\' -> append("\\\\")
            '\n' -> append("\\n")
            '\r' -> append("\\r")
            '\t' -> append("\\t")
            else -> if (ch.code < 0x20) append("\\u%04x".format(ch.code)) else append(ch)
        }
    }
    append('"')
}

private fun parseDesire(text: String): NetDesire? {
    val cur = Cur(text)
    val saved = cur.obj() ?: return null
    cur.skip()
    if (cur.at != text.length) return null
    return saved
}

private class Cur(private val text: String) {
    var at: Int = 0

    fun skip() {
        while (peek()?.isWhitespace() == true) bump()
    }

    fun peek(): Char? = text.getOrNull(at)

    fun bump(): Char? {
        val ch = peek() ?: return null
        at += 1
        return ch
    }

    fun eat(expected: Char): Boolean {
        skip()
        if (peek() != expected) return false
        bump()
        return true
    }

    fun eatWord(word: String): Boolean {
        skip()
        if (!text.startsWith(word, at)) return false
        val after = at + word.length
        val next = text.getOrNull(after)
        if (next != null && next.isLetterOrDigit()) return false
        at = after
        return true
    }

    fun string(): String? {
        if (!eat('"')) return null
        val out = StringBuilder()
        while (true) {
            when (val ch = bump() ?: return null) {
                '"' -> return out.toString()
                '\\' -> when (val esc = bump() ?: return null) {
                    '"' -> out.append('"')
                    '\\' -> out.append('\\')
                    '/' -> out.append('/')
                    'n' -> out.append('\n')
                    'r' -> out.append('\r')
                    't' -> out.append('\t')
                    'u' -> {
                        if (at + 4 > text.length) return null
                        val code = text.substring(at, at + 4).toIntOrNull(16) ?: return null
                        out.append(code.toChar())
                        at += 4
                    }
                    else -> return null
                }
                else -> if (ch.code < 0x20) return null else out.append(ch)
            }
        }
    }

    fun boolean(): Boolean? = when {
        eatWord("true") -> true
        eatWord("false") -> false
        else -> null
    }

    fun stringArray(): List<String>? {
        if (!eat('[')) return null
        if (eat(']')) return emptyList()
        val ids = ArrayList<String>()
        while (true) {
            val id = string()?.trim() ?: return null
            if (id.isNotEmpty()) ids.add(id)
            if (eat(']')) return ids
            if (!eat(',')) return null
        }
    }

    fun obj(): NetDesire? {
        if (!eat('{')) return null
        var networking = "unspecified"
        var hold = "unspecified"
        var alwaysOn = "unspecified"
        var privacyFiltering = "unspecified"
        var privacyFilter = emptyList<String>()
        var replacePrivacyFilter = false
        var egress = "unspecified"
        var forceSlot = false
        if (eat('}')) {
            return NetDesire()
        }
        while (true) {
            val key = string() ?: return null
            if (!eat(':')) return null
            when (key) {
                "networking" -> networking = token(string() ?: return null)
                "egress" -> egress = egressName(string() ?: return null)
                "hold" -> hold = token(string() ?: return null)
                "always_on" -> alwaysOn = token(string() ?: return null)
                "privacy_filtering" -> privacyFiltering = token(string() ?: return null)
                "replace_privacy_filter" -> replacePrivacyFilter = boolean() ?: return null
                "privacy_filter" -> privacyFilter = stringArray() ?: return null
                "force_slot" -> forceSlot = boolean() ?: return null
                else -> if (!skipValue()) return null
            }
            if (eat('}')) {
                return NetDesire(
                    networking,
                    hold,
                    alwaysOn,
                    privacyFiltering,
                    privacyFilter,
                    replacePrivacyFilter,
                    egress,
                    forceSlot,
                )
            }
            if (!eat(',')) return null
        }
    }

    private fun token(value: String): String = value.ifEmpty { "unspecified" }

    private fun skipValue(): Boolean {
        skip()
        return when (peek()) {
            '"' -> string() != null
            '[' -> skipCollection('[', ']')
            '{' -> skipCollection('{', '}')
            't' -> eatWord("true")
            'f' -> eatWord("false")
            'n' -> eatWord("null")
            '-' -> skipNumber()
            in '0'..'9' -> skipNumber()
            else -> false
        }
    }

    private fun skipCollection(open: Char, close: Char): Boolean {
        if (!eat(open)) return false
        if (eat(close)) return true
        while (true) {
            if (!skipValue()) return false
            if (eat(close)) return true
            if (!eat(',')) return false
        }
    }

    private fun skipNumber(): Boolean {
        skip()
        if (peek() == '-') bump()
        if (peek()?.isDigit() != true) return false
        while (peek()?.isDigit() == true) bump()
        if (peek() == '.') {
            bump()
            while (peek()?.isDigit() == true) bump()
        }
        if (peek() == 'e' || peek() == 'E') {
            bump()
            if (peek() == '+' || peek() == '-') bump()
            if (peek()?.isDigit() != true) return false
            while (peek()?.isDigit() == true) bump()
        }
        return true
    }
}

/**
 * One locked read-modify-write of `net_desire.json`.
 * A failed write leaves the previous file. Activation runs only after the write.
 */
internal object DesireStore {
    const val FILE_NAME = "net_desire.json"
    private val gate = Any()

    fun read(dir: File): NetDesire = synchronized(gate) { readUnlocked(dir) }

    fun text(dir: File): String? = synchronized(gate) {
        val file = File(dir, FILE_NAME)
        if (!file.isFile) return null
        runCatching { file.readText() }.getOrNull()
    }

    fun update(dir: File, change: (NetDesire) -> NetDesire): Boolean = synchronized(gate) {
        writeUnlocked(dir, change(readUnlocked(dir)))
    }

    fun <T> commitThen(
        dir: File,
        change: (NetDesire) -> NetDesire,
        activate: () -> T,
        keep: (T) -> Boolean,
    ): SavedCommit<T> {
        val written = synchronized(gate) {
            val previous = readUnlocked(dir)
            val next = change(previous)
            if (writeUnlocked(dir, next)) previous to next else null
        } ?: return SavedCommit(null)
        val (previous, next) = written
        val result = activate()
        if (keep(result)) return SavedCommit(result)
        val restored = synchronized(gate) {
            val current = readUnlocked(dir)
            writeUnlocked(dir, restoreChangedFields(current, previous, next))
        }
        return SavedCommit(result, rollbackFailed = !restored)
    }

    /**
     * Fields this command changed (`previous` vs `next`) go back to `previous`.
     * Every other field stays at whatever is in the file now.
     */
    private fun restoreChangedFields(current: NetDesire, previous: NetDesire, next: NetDesire): NetDesire =
        current.copy(
            networking = if (previous.networking != next.networking) previous.networking else current.networking,
            hold = if (previous.hold != next.hold) previous.hold else current.hold,
            alwaysOn = if (previous.alwaysOn != next.alwaysOn) previous.alwaysOn else current.alwaysOn,
            privacyFiltering = if (previous.privacyFiltering != next.privacyFiltering) previous.privacyFiltering else current.privacyFiltering,
            privacyFilter = if (previous.privacyFilter != next.privacyFilter) previous.privacyFilter else current.privacyFilter,
            replacePrivacyFilter = if (previous.replacePrivacyFilter != next.replacePrivacyFilter) previous.replacePrivacyFilter else current.replacePrivacyFilter,
            egress = if (previous.egress != next.egress) previous.egress else current.egress,
            forceSlot = if (previous.forceSlot != next.forceSlot) previous.forceSlot else current.forceSlot,
        )

    private fun readUnlocked(dir: File): NetDesire = decodeNetDesire(textUnlocked(dir))

    private fun textUnlocked(dir: File): String? {
        val file = File(dir, FILE_NAME)
        if (!file.isFile) return null
        return runCatching { file.readText() }.getOrNull()
    }

    private fun writeUnlocked(dir: File, desire: NetDesire): Boolean {
        val file = File(dir, FILE_NAME)
        val staged = File(dir, "$FILE_NAME.tmp")
        return try {
            if (!dir.isDirectory && !dir.mkdirs()) return false
            staged.writeText(encodeNetDesire(desire))
            staged.renameTo(file)
        } catch (_: Exception) {
            false
        }
    }
}

internal data class SavedCommit<T>(val value: T?, val rollbackFailed: Boolean = false)
