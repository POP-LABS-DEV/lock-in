package dev.lockin.enforcer

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.passStoreGetSeq
import uniffi.lockin_ffi.passStoreSeal
import uniffi.lockin_ffi.passStoreUnseal
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * Hardware-backed pass storage vault provider.
 *
 * Encrypts and authenticates pass storage using Android Keystore hardware-backed master keys
 * (StrongBox with graceful TEE fallback), manages envelope-wrapped vault keys, bridges to native
 * [passStoreSeal] and [passStoreUnseal], and tracks monotonic sequences against rollback attacks.
 */
class PassStoreVault(
    val filesDir: File,
    val context: Context? = null,
    val keyAlias: String = DEFAULT_KEY_ALIAS,
) {
    companion object {
        const val DEFAULT_KEY_ALIAS = "dev.lockin.pass_store_master_key"
        const val PREFS_NAME = "lockin_pass_store_vault"
        const val KEY_MONOTONIC_SEQ = "monotonic_seq"
        const val KEY_FILE_NAME = "pass_store_key.enc"
        const val GCM_IV_LEN = 12
        const val GCM_TAG_LEN_BITS = 128
    }

    constructor(context: Context) : this(deviceFiles(context), context)

    private val lock = Any()
    private var cachedVaultKey: ByteArray? = null

    /**
     * Retrieves or generates the hardware AES-256 master key in Android Keystore.
     * Attempts StrongBox backed key generation first, falling back to standard TEE.
     * When running outside Android (host unit tests with no [context]), uses an
     * in-process software key. Runtime with a [Context] fails closed if Keystore
     * is unavailable.
     */
    fun getOrCreateMasterKey(): SecretKey = synchronized(lock) {
        val ks = getAndroidKeyStore()
        if (ks != null) {
            if (ks.containsAlias(keyAlias)) {
                val entry = ks.getEntry(keyAlias, null) as? KeyStore.SecretKeyEntry
                if (entry != null) return entry.secretKey
            }
            return generateAndroidKeyStoreKey(keyAlias)
        }
        if (context == null) return getOrCreateTestSoftwareKey()
        throw IllegalStateException("AndroidKeyStore is unavailable")
    }

    private fun getAndroidKeyStore(): KeyStore? = try {
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    } catch (_: Exception) {
        null
    }

    private fun generateAndroidKeyStoreKey(alias: String): SecretKey {
        try {
            val kgen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            val spec = KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setKeySize(256)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setIsStrongBoxBacked(true)
                .build()
            kgen.init(spec)
            return kgen.generateKey()
        } catch (_: Exception) {
            val kgen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            val spec = KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            )
                .setKeySize(256)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build()
            kgen.init(spec)
            return kgen.generateKey()
        }
    }

    private var softwareFallbackKey: SecretKey? = null

    /** Test-only software key persisted beside the vault so instances share it. */
    private fun getOrCreateTestSoftwareKey(): SecretKey {
        softwareFallbackKey?.let { return it }
        val keyFile = File(filesDir, ".master_key_fallback")
        if (keyFile.exists() && keyFile.length() == 32L) {
            val key = SecretKeySpec(keyFile.readBytes(), "AES")
            softwareFallbackKey = key
            return key
        }
        val raw = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val key = SecretKeySpec(raw, "AES")
        try {
            keyFile.parentFile?.mkdirs()
            keyFile.writeBytes(raw)
        } catch (_: Exception) {
        }
        softwareFallbackKey = key
        return key
    }

    /**
     * Retrieves or generates the 32-byte vault key, encrypted on disk by the hardware master key.
     */
    fun getOrCreateVaultKey(): ByteArray = synchronized(lock) {
        cachedVaultKey?.let { return it.clone() }

        val keyFile = File(filesDir, KEY_FILE_NAME)
        val masterKey = getOrCreateMasterKey()

        if (keyFile.exists() && keyFile.length() > GCM_IV_LEN + 16) {
            val fileBytes = keyFile.readBytes()
            val ivLen = fileBytes[0].toInt() and 0xFF
            if (ivLen == GCM_IV_LEN && fileBytes.size > 1 + ivLen + 16) {
                val iv = ByteArray(ivLen)
                System.arraycopy(fileBytes, 1, iv, 0, ivLen)
                val encrypted = ByteArray(fileBytes.size - 1 - ivLen)
                System.arraycopy(fileBytes, 1 + ivLen, encrypted, 0, encrypted.size)

                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                cipher.init(Cipher.DECRYPT_MODE, masterKey, GCMParameterSpec(GCM_TAG_LEN_BITS, iv))
                val decrypted = cipher.doFinal(encrypted)
                cachedVaultKey = decrypted
                return decrypted.clone()
            }
        }

        val rawKey = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, masterKey)
        val iv = cipher.iv ?: ByteArray(GCM_IV_LEN).also { SecureRandom().nextBytes(it) }
        val encrypted = cipher.doFinal(rawKey)

        val out = ByteArray(1 + iv.size + encrypted.size)
        out[0] = iv.size.toByte()
        System.arraycopy(iv, 0, out, 1, iv.size)
        System.arraycopy(encrypted, 0, out, 1 + iv.size, encrypted.size)

        filesDir.mkdirs()
        keyFile.writeBytes(out)

        cachedVaultKey = rawKey
        rawKey.clone()
    }

    /**
     * Seals [rawBytes] into an authenticated envelope using the hardware-protected vault key.
     * Records the bumped monotonic sequence counter.
     */
    fun seal(rawBytes: ByteArray): ByteArray {
        val key = getOrCreateVaultKey()
        val sealed = passStoreSeal(filesDir.absolutePath, rawBytes, key)
        val newSeq = passStoreGetSeq(filesDir.absolutePath).toLong()
        recordMonotonicSeq(newSeq)
        return sealed
    }

    /**
     * Unseals [sealedBytes] using the hardware-protected vault key.
     * Enforces monotonic sequence verification and fail-closed tampering checks.
     */
    fun unseal(sealedBytes: ByteArray): ByteArray {
        val storedSeq = getMonotonicSeq()
        val key = getOrCreateVaultKey()
        val unsealed = passStoreUnseal(filesDir.absolutePath, sealedBytes, key)
        val currentSeq = passStoreGetSeq(filesDir.absolutePath).toLong()
        if (currentSeq < storedSeq) {
            throw CoreException.Transition(reason = "rollback_detected")
        }
        recordMonotonicSeq(currentSeq)
        return unsealed
    }

    /**
     * Reads current monotonic sequence counter.
     */
    fun getMonotonicSeq(): Long {
        var prefsSeq = 0L
        context?.let { ctx ->
            try {
                val prefs = ctx.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                prefsSeq = prefs.getLong(KEY_MONOTONIC_SEQ, 0L)
            } catch (_: Exception) {
            }
        }

        var seqFileSeq = 0L
        val seqFile = File(filesDir, "pass_store_hw.seq")
        if (seqFile.exists() && seqFile.length() == 8L) {
            val bytes = seqFile.readBytes()
            var v = 0L
            for (i in 0..7) {
                v = (v shl 8) or (bytes[i].toLong() and 0xFFL)
            }
            seqFileSeq = v
        }

        val stored = maxOf(prefsSeq, seqFileSeq)
        if (stored > 0L) return stored

        return try {
            passStoreGetSeq(filesDir.absolutePath).toLong()
        } catch (_: Exception) {
            0L
        }
    }

    /**
     * Records advanced monotonic sequence counter in hardware-backed/device storage.
     */
    fun recordMonotonicSeq(seq: Long) {
        val current = getMonotonicSeq()
        if (seq <= current) return

        context?.let { ctx ->
            try {
                val prefs = ctx.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                prefs.edit().putLong(KEY_MONOTONIC_SEQ, seq).commit()
            } catch (_: Exception) {
            }
        }

        try {
            filesDir.mkdirs()
            val seqFile = File(filesDir, "pass_store_hw.seq")
            val tmp = File(filesDir, "pass_store_hw.seq.tmp")
            val bytes = ByteArray(8)
            for (i in 7 downTo 0) {
                bytes[i] = (seq shr ((7 - i) * 8)).toByte()
            }
            tmp.writeBytes(bytes)
            tmp.renameTo(seqFile)
        } catch (_: Exception) {
        }
    }

    /**
     * Seals and writes [rawBytes] directly to [targetFile].
     */
    fun sealFile(targetFile: File, rawBytes: ByteArray) {
        val sealed = seal(rawBytes)
        targetFile.parentFile?.mkdirs()
        val tmp = File(targetFile.parentFile, "${targetFile.name}.tmp")
        tmp.writeBytes(sealed)
        tmp.renameTo(targetFile)
    }

    /**
     * Reads and unseals [sourceFile].
     */
    fun unsealFile(sourceFile: File): ByteArray {
        val bytes = sourceFile.readBytes()
        return unseal(bytes)
    }
}
