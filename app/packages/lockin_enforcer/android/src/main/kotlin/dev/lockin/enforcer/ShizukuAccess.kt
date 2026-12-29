package dev.lockin.enforcer

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.util.Log
import dev.lockin.enforcer.shizuku.ShizukuShell
import rikka.shizuku.Shizuku

/**
 * Public Shizuku helpers for Setup and companions.
 * Device Owner grants API_V23; the user still needs the Shizuku app running.
 */
object ShizukuAccess {
    private const val TAG = "ShizukuAccess"
    /** Official applicationId (Kotlin namespace is moe.shizuku.manager). */
    const val MANAGER_PACKAGE = "moe.shizuku.privileged.api"

    fun ready(): Boolean = ShizukuShell.alive() && ShizukuShell.permitted()

    fun prepare(context: Context) {
        ShizukuShell.grantApiPermission(context)
    }

    fun setupDetail(context: Context): String {
        prepare(context)
        return shizukuSetupDetail(
            ready = ready(),
            installed = managerInstalled(context),
            deviceOwner = AppSuspender.isDeviceOwner(context),
            setup = ShizukuInstall.current(),
        )
    }

    /**
     * Grants when Device Owner, requests the Shizuku Allow prompt when needed,
     * opens the Shizuku app when it is installed, otherwise downloads the
     * official release and starts the installer. The Play Store listing is gone.
     */
    fun openSetup(context: Context) {
        prepare(context)
        if (ready()) return
        if (ShizukuShell.alive() && !ShizukuShell.permitted()) {
            try {
                Shizuku.requestPermission(0)
                return
            } catch (error: Exception) {
                Log.w(TAG, "Shizuku permission request failed", error)
            }
        }
        if (managerInstalled(context)) {
            launchManager(context)
            return
        }
        ShizukuInstall.start(context)
    }

    internal fun launchIfInstalled(context: Context) {
        launchManager(context)
    }

    private fun launchManager(context: Context): Boolean {
        val launch = context.packageManager.getLaunchIntentForPackage(MANAGER_PACKAGE)
            ?: return false
        return try {
            context.startActivity(launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (_: ActivityNotFoundException) {
            false
        } catch (_: Exception) {
            false
        }
    }

    fun managerInstalled(context: Context): Boolean {
        return try {
            context.packageManager.getPackageInfo(MANAGER_PACKAGE, 0)
            true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }
    }
}
