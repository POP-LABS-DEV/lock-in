package dev.lockin.enforcer.install

import android.content.Context
import android.content.pm.PackageManager
import android.util.Log
import dev.lockin.enforcer.deviceFiles
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.holdNewInstall
import uniffi.lockin_ffi.withAppCategories

/**
 * A package add while hold-installs is on. The core records the block. The
 * package stays installed so it can be classified or passed through.
 */
internal object HoldInstall {
    var onHeld: ((String, String) -> Unit)? = null

    fun onPackageAdded(context: Context, appId: String) {
        if (appId.isEmpty() || appId == context.packageName) return
        val held = try {
            holdNewInstall(
                deviceFiles(context).absolutePath,
                appId,
                System.currentTimeMillis(),
            )
        } catch (error: CoreException) {
            Log.i(TAG, "hold ${error.message}")
            return
        }
        if (!held) return
        val label = appLabel(context, appId)
        Log.i(TAG, "install $appId held")
        onHeld?.invoke(appId, label)
    }

    fun withCategories(context: Context, event: ByteArray): ByteArray {
        return try {
            withAppCategories(deviceFiles(context).absolutePath, event)
        } catch (_: CoreException) {
            event
        }
    }

    private fun appLabel(context: Context, appId: String): String {
        return try {
            val info = context.packageManager.getApplicationInfo(appId, PackageManager.ApplicationInfoFlags.of(0))
            context.packageManager.getApplicationLabel(info).toString().ifBlank { appId }
        } catch (_: PackageManager.NameNotFoundException) {
            appId
        }
    }

    private const val TAG = "LockinInstall"
}
