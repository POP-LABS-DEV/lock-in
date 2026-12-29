package chrisalexanderpop.lockin.app.vpn

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** AES-256-GCM envelope using an Android Keystore key. Direct Boot compatible. */
internal object KeystoreAead {
    private const val ALIAS = "dev.lockin.secrets.aes"
    private const val GCM_IV_LEN = 12
    private const val GCM_TAG_BITS = 128
    private const val MIN_ENVELOPE_LEN = 4 + 1 + GCM_IV_LEN + 16
    private val MAGIC = byteArrayOf(0x4c, 0x4b, 0x53, 0x31) // LKS1
    private val cryptoLock = Any()
    @Volatile private var cachedKey: SecretKey? = null

    fun isSealed(bytes: ByteArray): Boolean =
        bytes.size >= MIN_ENVELOPE_LEN &&
            bytes[0] == MAGIC[0] &&
            bytes[1] == MAGIC[1] &&
            bytes[2] == MAGIC[2] &&
            bytes[3] == MAGIC[3]

    fun seal(plain: ByteArray): ByteArray = synchronized(cryptoLock) {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, masterKey())
        val iv = cipher.iv ?: error("keystore iv missing")
        val encrypted = cipher.doFinal(plain)
        val out = ByteArray(MAGIC.size + 1 + iv.size + encrypted.size)
        System.arraycopy(MAGIC, 0, out, 0, MAGIC.size)
        out[MAGIC.size] = iv.size.toByte()
        System.arraycopy(iv, 0, out, MAGIC.size + 1, iv.size)
        System.arraycopy(encrypted, 0, out, MAGIC.size + 1 + iv.size, encrypted.size)
        out
    }

    fun open(blob: ByteArray): ByteArray = synchronized(cryptoLock) {
        if (!isSealed(blob)) error("not a keystore envelope")
        val ivLen = blob[MAGIC.size].toInt() and 0xFF
        if (ivLen != GCM_IV_LEN || blob.size < MAGIC.size + 1 + ivLen + 16) {
            error("keystore envelope truncated")
        }
        val iv = blob.copyOfRange(MAGIC.size + 1, MAGIC.size + 1 + ivLen)
        val encrypted = blob.copyOfRange(MAGIC.size + 1 + ivLen, blob.size)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, masterKey(), GCMParameterSpec(GCM_TAG_BITS, iv))
        cipher.doFinal(encrypted)
    }

    @Synchronized
    private fun masterKey(): SecretKey {
        cachedKey?.let { return it }
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val existing = ks.getEntry(ALIAS, null) as? KeyStore.SecretKeyEntry
        val key = existing?.secretKey ?: generateKey()
        cachedKey = key
        return key
    }

    private fun generateKey(): SecretKey {
        val kgen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val spec = KeyGenParameterSpec.Builder(
            ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setKeySize(256)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setUnlockedDeviceRequired(false)
            .build()
        kgen.init(spec)
        return kgen.generateKey()
    }
}
