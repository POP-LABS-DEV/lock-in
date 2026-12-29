package dev.lockin.wear

import android.content.Context
import java.io.DataInputStream
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec

/**
 * Pins the bonded Wear peer MAC and authenticates frames with HMAC-SHA256.
 * [WearLink.write] / [WearLink.read] stay unauthenticated so existing unit tests
 * keep round-tripping frames; the host and client wrap them after pairing.
 */
internal object WearLinkAuth {
    private const val PREFS = "lockin_wear_link"
    private const val KEY_MAC = "peer_mac"
    private const val KEY_SECRET = "hmac_secret"
    private const val SECRET_LEN = 32
    private const val MAC_LEN = 32

    fun normalizeMac(raw: String?): String = raw?.trim()?.uppercase().orEmpty()

    fun pinnedMac(context: Context): String =
        prefs(context).getString(KEY_MAC, "").orEmpty()

    fun isPeerAllowed(context: Context, mac: String): Boolean {
        val peer = normalizeMac(mac)
        if (peer.isEmpty()) return false
        val pinned = pinnedMac(context)
        return pinned.isEmpty() || pinned == peer
    }

    fun pinPeer(context: Context, mac: String) {
        val peer = normalizeMac(mac)
        if (peer.isEmpty()) return
        prefs(context).edit().putString(KEY_MAC, peer).apply()
    }

    fun clearPinnedPeer(context: Context) {
        prefs(context).edit().remove(KEY_MAC).remove(KEY_SECRET).apply()
    }

    fun acceptPeer(context: Context, mac: String): Boolean {
        val peer = normalizeMac(mac)
        if (peer.isEmpty()) return false
        val pinned = pinnedMac(context)
        if (pinned.isEmpty()) {
            prefs(context).edit().putString(KEY_MAC, peer).apply()
            return true
        }
        return pinned == peer
    }

    fun secret(context: Context): ByteArray {
        val stored = prefs(context).getString(KEY_SECRET, "").orEmpty()
        decodeHex(stored)?.let { if (it.size == SECRET_LEN) return it }
        val fresh = ByteArray(SECRET_LEN).also { SecureRandom().nextBytes(it) }
        prefs(context).edit().putString(KEY_SECRET, hex(fresh)).apply()
        return fresh
    }

    fun storedSecret(context: Context): ByteArray? {
        val stored = prefs(context).getString(KEY_SECRET, "").orEmpty()
        return decodeHex(stored)?.takeIf { it.size == SECRET_LEN }
    }

    fun saveSecret(context: Context, secret: ByteArray) {
        if (secret.size != SECRET_LEN) return
        prefs(context).edit().putString(KEY_SECRET, hex(secret)).apply()
    }

    fun write(out: OutputStream, kind: Int, payload: ByteArray, secret: ByteArray) {
        WearLink.write(out, kind, payload)
        out.write(hmac(secret, kind, payload))
        out.flush()
    }

    fun read(input: InputStream, secret: ByteArray): Pair<Int, ByteArray>? {
        val message = WearLink.read(input) ?: return null
        val mac = ByteArray(MAC_LEN)
        DataInputStream(input).readFully(mac)
        val expected = hmac(secret, message.first, message.second)
        if (!MessageDigest.isEqual(mac, expected)) return null
        return message
    }

    fun hmac(secret: ByteArray, kind: Int, payload: ByteArray): ByteArray {
        val mac = Mac.getInstance("HmacSHA256")
        mac.init(SecretKeySpec(secret, "HmacSHA256"))
        mac.update(kind.toByte())
        mac.update(payload)
        return mac.doFinal()
    }

    private fun prefs(context: Context) =
        context.applicationContext.createDeviceProtectedStorageContext()
            .getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private fun hex(bytes: ByteArray): String =
        bytes.joinToString("") { byte -> "%02x".format(byte) }

    private fun decodeHex(raw: String): ByteArray? {
        if (raw.length != SECRET_LEN * 2) return null
        val out = ByteArray(SECRET_LEN)
        for (i in 0 until SECRET_LEN) {
            val byte = raw.substring(i * 2, i * 2 + 2).toIntOrNull(16) ?: return null
            out[i] = byte.toByte()
        }
        return out
    }
}
