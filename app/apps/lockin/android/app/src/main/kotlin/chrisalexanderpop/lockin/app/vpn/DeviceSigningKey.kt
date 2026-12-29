package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import java.io.File
import java.security.SecureRandom
import uniffi.lockin_ffi.devicePublicKey
import uniffi.lockin_ffi.setDeviceSeed

/**
 * Ed25519 seed for tunnel signatures. Device-protected files, same store as the
 * policy bundle, so it is readable before the credential unlock. The private
 * half stays in this process and is not logged.
 *
 * At rest the seed is envelope-encrypted with Android Keystore AES-256-GCM.
 * Tamper-log FFI reads the unwrapped seed from process memory, so the sealed
 * file is not rewritten as plaintext after first use.
 */
internal object DeviceSigningKey {
    private const val SEED_NAME = "device-ed25519.seed"
    private var cachedPath: String? = null
    private var cachedSeed: ByteArray? = null
    private var cachedPublicKey: ByteArray? = null

    @Synchronized
    fun publicKey(context: Context): ByteArray {
        val seed = seed(context)
        cachedPublicKey?.let { return it.copyOf() }
        val pub = devicePublicKey(seed)
        cachedPublicKey = pub.copyOf()
        return pub
    }

    @Synchronized
    fun seed(context: Context): ByteArray {
        val dir = context.createDeviceProtectedStorageContext().filesDir
        val file = File(dir, SEED_NAME)
        val path = file.absolutePath
        cachedSeed?.takeIf { cachedPath == path }?.let { return it.copyOf() }
        val seed = loadOrCreate(file)
        setDeviceSeed(seed)
        cachedPath = path
        cachedSeed = seed.copyOf()
        cachedPublicKey = null
        return seed
    }

    private fun loadOrCreate(file: File): ByteArray {
        if (file.isFile) {
            val raw = file.readBytes()
            if (KeystoreAead.isSealed(raw)) {
                val opened = KeystoreAead.open(raw)
                if (opened.size == 32) return opened
                error("device seed")
            }
            if (raw.size == 32) {
                writeAtomic(file, KeystoreAead.seal(raw))
                return raw
            }
            if (raw.isNotEmpty()) error("device seed")
        }
        val seed = ByteArray(32).also { SecureRandom().nextBytes(it) }
        file.parentFile?.mkdirs()
        writeAtomic(file, KeystoreAead.seal(seed))
        return seed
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
