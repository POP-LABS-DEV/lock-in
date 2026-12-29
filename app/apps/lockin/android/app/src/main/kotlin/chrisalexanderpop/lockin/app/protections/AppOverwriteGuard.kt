package chrisalexanderpop.lockin.app.protections

import android.content.Context
import android.util.Log
import dev.lockin.proto.activity.v1.TamperKind
import dev.lockin.proto.activity.v1.TamperRecord
import dev.lockin.proto.sync.v1.PolicyBundle
import dev.lockin.proto.sync.v1.PolicyStore
import java.io.File
import java.security.MessageDigest
import uniffi.lockin_ffi.appendTamper

/**
 * Enforces Android-side checks for `Protections.protect_app_overwrite`:
 * 1. Gates [OwnPackageUpdateReceiver] so `ALLOW_OWN_UPDATE` is refused while active.
 * 2. Audits the installed APK fingerprint on startup and `MY_PACKAGE_REPLACED` and logs
 *    `TAMPER_KIND_APP_OVERWRITE` to the buddy-synced tamper log if the package was
 *    overwritten while protection was active.
 */
object AppOverwriteGuard {
    private const val TAG = "LockinAppOverwrite"
    private const val FINGERPRINT_FILE = "app-install-fingerprint.txt"
    private const val BUNDLE_NAME = "policy_bundle.pb"
    private const val STORE_NAME = "policy_store.pb"

    /** Pure check on a decoded [PolicyBundle]. */
    fun isProtected(bundle: PolicyBundle): Boolean {
        if (!bundle.hasCommitment()) return false
        val commitment = bundle.commitment
        val activeId = commitment.activeLevelId.trim()
        val level = commitment.levelsList.firstOrNull { it.id == activeId && it.id.isNotEmpty() }
            ?: commitment.levelsList.firstOrNull { it.id.isNotEmpty() }
            ?: return false
        return level.hasProtections() && level.protections.protectAppOverwrite
    }

    /** Reads the active stored bundle from device-protected storage without throwing. */
    fun isProtected(context: Context): Boolean = storedProtection(storageDir(context))

    internal fun storedProtection(dir: File): Boolean = try {
        val store = File(dir, STORE_NAME)
        val legacy = File(dir, BUNDLE_NAME)
        // The active store wraps the bundle. Never fall back to a stale legacy
        // copy or grant an update if the current store cannot be decoded.
        when {
            store.exists() -> {
                val wire = PolicyStore.parseFrom(store.readBytes()).bundleWire
                wire.isEmpty || isProtected(PolicyBundle.parseFrom(wire))
            }
            legacy.exists() -> legacy.length() == 0L || isProtected(PolicyBundle.parseFrom(legacy.readBytes()))
            else -> false
        }
    } catch (_: Exception) {
        true
    }

    /** Pure decision helper for unit tests. */
    fun shouldRecordOverwriteTamper(
        protectActive: Boolean,
        previousFingerprint: String?,
        currentFingerprint: String,
        fromPackageReplaced: Boolean,
    ): Boolean {
        if (!protectActive) return false
        if (fromPackageReplaced) return true
        return !previousFingerprint.isNullOrBlank() && previousFingerprint != currentFingerprint
    }

    /**
     * Checks whether the installed APK changed while `protect_app_overwrite` was active,
     * records a `TAMPER_KIND_APP_OVERWRITE` entry if so, and updates the saved fingerprint.
     */
    fun auditInstall(context: Context, fromPackageReplaced: Boolean) {
        val app = context.applicationContext
        val dir = storageDir(app)
        val current = apkFingerprint(app) ?: return
        val file = File(dir, FINGERPRINT_FILE)
        val previous = if (file.isFile) file.readText().trim().ifEmpty { null } else null
        val protectedNow = isProtected(app)
        if (shouldRecordOverwriteTamper(protectedNow, previous, current, fromPackageReplaced)) {
            val now = System.currentTimeMillis()
            val detail = if (previous == null) {
                "Lock-In package replaced while App Overwrite Protection was ON ($current)"
            } else {
                "Lock-In APK overwritten while App Overwrite Protection was ON ($previous -> $current)"
            }
            val record = TamperRecord.newBuilder()
                .setId("app-overwrite:$now")
                .setAtUnixMs(now)
                .setKind(TamperKind.TAMPER_KIND_APP_OVERWRITE)
                .setDetail(detail)
                .build()
            try {
                appendTamper(dir.absolutePath, record.toByteArray())
                Log.w(TAG, detail)
            } catch (error: Exception) {
                Log.w(TAG, "failed to record overwrite tamper: ${error.message}")
            }
        }
        try {
            dir.mkdirs()
            file.writeText(current)
        } catch (error: Exception) {
            Log.w(TAG, "failed to save install fingerprint: ${error.message}")
        }
    }

    private fun storageDir(context: Context): File =
        context.createDeviceProtectedStorageContext().filesDir

    private fun apkFingerprint(context: Context): String? {
        return try {
            val info = context.packageManager.getPackageInfo(context.packageName, 0)
            val versionCode = info.longVersionCode
            val sourceDir = info.applicationInfo?.sourceDir ?: return "v$versionCode"
            val apk = File(sourceDir)
            if (!apk.isFile) return "v$versionCode"
            val digest = MessageDigest.getInstance("SHA-256")
            apk.inputStream().use { input ->
                val buf = ByteArray(16 * 1024)
                while (true) {
                    val read = input.read(buf)
                    if (read <= 0) break
                    digest.update(buf, 0, read)
                }
            }
            val hex = digest.digest().joinToString("") { "%02x".format(it) }.take(16)
            "v$versionCode:$hex"
        } catch (_: Exception) {
            null
        }
    }
}
