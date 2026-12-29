package dev.lockin.enforcer

import android.content.Context
import android.util.Log
import dev.lockin.proto.sync.v1.PolicyBundle
import uniffi.lockin_ffi.CoreException
import java.io.File

/**
 * The wiring side writes an encoded [PolicyBundle] here.
 * Device-protected storage so the file is readable at first unlock, before the user unlocks the credential store.
 */
internal object PolicyBundleFile {
    const val NAME = "policy_bundle.pb"
    private const val STORE_NAME = "policy_store.pb"

    private class Cache(
        val path: String,
        val length: Long,
        val modified: Long,
        val bytes: ByteArray,
        @Volatile var parsed: PolicyBundle? = null,
        @Volatile var parseAttempted: Boolean = false,
    )

    private val lock = Any()
    private var cache: Cache? = null

    fun file(filesDir: File): File = File(filesDir, NAME)

    fun read(filesDir: File): ByteArray {
        val watched = watchedFile(filesDir)
        val path = watched.absolutePath
        val length = if (watched.isFile) watched.length() else 0L
        val modified = if (watched.isFile) watched.lastModified() else 0L
        synchronized(lock) {
            val hit = cache
            if (hit != null && hit.path == path && hit.length == length && hit.modified == modified) {
                return hit.bytes
            }
        }
        val bytes = uniffi.lockin_ffi.readBundle(filesDir.absolutePath)
        val current = watchedFile(filesDir)
        val currentPath = current.absolutePath
        val currentLength = if (current.isFile) current.length() else 0L
        val currentModified = if (current.isFile) current.lastModified() else 0L
        synchronized(lock) {
            val cached = cache
            if (cached == null || cached.path != currentPath || cached.modified <= currentModified) {
                cache = Cache(currentPath, currentLength, currentModified, bytes)
            }
        }
        return bytes
    }

    fun readParsed(filesDir: File): PolicyBundle? = parseCached(read(filesDir))

    fun readParsed(context: Context): PolicyBundle? = parseCached(read(context))

    fun parseCached(bytes: ByteArray): PolicyBundle? {
        if (bytes.isEmpty()) return null
        val entry = synchronized(lock) {
            cache?.takeIf { it.bytes === bytes }
        }
        if (entry != null) {
            if (entry.parseAttempted) return entry.parsed
            val parsed = parseSafe(bytes)
            entry.parsed = parsed
            entry.parseAttempted = true
            return parsed
        }
        return parseSafe(bytes)
    }

    private fun parseSafe(bytes: ByteArray): PolicyBundle? =
        try {
            PolicyBundle.parseFrom(bytes)
        } catch (_: Exception) {
            null
        }

    private fun watchedFile(filesDir: File): File {
        val store = File(filesDir, STORE_NAME)
        if (store.isFile) return store
        return file(filesDir)
    }

    fun read(context: Context): ByteArray =
        read(context.createDeviceProtectedStorageContext().filesDir)

    fun write(filesDir: File, encoded: ByteArray) {
        filesDir.mkdirs()
        uniffi.lockin_ffi.publishBundle(filesDir.absolutePath, encoded)
        val store = File(filesDir, STORE_NAME)
        synchronized(lock) {
            cache = Cache(store.absolutePath, store.length(), store.lastModified(), encoded)
        }
    }
}

/** Bundle bytes the enforcer evaluates, from `policy_store.pb`. */
fun readPolicyBundle(context: Context): ByteArray = PolicyBundleFile.read(context)

/** The one writer. The accessibility service reads this on the next window event. */
fun writePolicyBundle(context: Context, encoded: ByteArray) {
    PolicyBundleFile.write(context.createDeviceProtectedStorageContext().filesDir, encoded)
}

/**
 * Builds the startup bundle for this device skin and writes it where the enforcer reads it.
 * [demo] is the harness seed with demo rules and an active device lock. Otherwise the stored
 * commitment is kept and no demo rule is written.
 * Returns the same bytes so the app can apply a commitment level without parsing protobuf.
 */
fun writeStartupBundle(
    context: Context,
    manufacturer: String,
    model: String,
    settingsPackage: String,
    installedAtUnixMs: Long,
    demo: Boolean,
): ByteArray {
    val files = context.createDeviceProtectedStorageContext().filesDir
    runCatching {
        WindowHit.localDeviceId = uniffi.lockin_ffi.syncDeviceId(files.absolutePath)
        if (!demo) uniffi.lockin_ffi.migratePhoneNight(files.absolutePath)
    }.onFailure { Log.w(TAG, "Night device setup could not be initialized", it) }
    // The sealed-file run pushes a screen bundle and then the process can be
    // killed for memory. A restart must not replace that bundle with the demo one.
    val hold = File(files, "screen/eval-hold")
    if (hold.isFile) {
        val existing = PolicyBundleFile.read(files)
        if (existing.isNotEmpty()) {
            applyStartupDns(context, existing)
            return existing
        }
    }
    val encoded = if (demo) {
        uniffi.lockin_ffi.startupBundle(manufacturer, model, settingsPackage, installedAtUnixMs)
    } else {
        try {
            uniffi.lockin_ffi.deviceStartupBundle(
                files.absolutePath,
                manufacturer,
                model,
                settingsPackage,
                installedAtUnixMs,
            )
        } catch (error: CoreException) {
            Log.i(TAG, "startup ${error.message}")
            val existing = PolicyBundleFile.read(files)
            applyStartupDns(context, existing)
            return existing
        }
    }
    val merged = try {
        mergeEssentialBundle(context, encoded)
    } catch (error: Exception) {
        Log.i(TAG, "essential ${error.message}")
        encoded
    }
    writePolicyBundle(context, merged)
    applyStartupDns(context, merged)
    return merged
}

private fun applyStartupDns(context: Context, encoded: ByteArray) {
    applyNetworkRules(context, encoded)
}

private const val TAG = "LockinVpn"

/** Replaces the bundle with one that blocks [appId] and allows every other package. */
fun writeBlockBundle(context: Context, appId: String) {
    writePolicyBundle(context, uniffi.lockin_ffi.blockAppBundle(appId))
}

/** Replaces the bundle with one that blocks [activityClass] inside [appId]. */
fun writeActivityBundle(context: Context, appId: String, activityClass: String) {
    writePolicyBundle(context, uniffi.lockin_ffi.blockActivityBundle(appId, activityClass))
}

/** Replaces the bundle with one that blocks [viewId] and allows the rest of the app. */
fun writeSurfaceBundle(context: Context, viewId: String) {
    writePolicyBundle(context, uniffi.lockin_ffi.blockSurfaceBundle(viewId))
}

/** Replaces the bundle with the startup fallback, as if this phone had no skin. */
fun writeUncoveredBundle(context: Context) {
    writePolicyBundle(context, uniffi.lockin_ffi.uncoveredBundle())
}

/**
 * Replaces the bundle with the canvas screen-watch rules. [exemptApp] is never fail-closed.
 * The phone setting does not call this.
 */
fun writeScreenBundle(
    context: Context,
    exemptApp: String,
    settleMs: Int,
    scrollSampleMs: Int,
) {
    writePolicyBundle(
        context,
        uniffi.lockin_ffi.screenWatchBundle(exemptApp, settleMs, scrollSampleMs),
    )
}
