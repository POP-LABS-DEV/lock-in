package chrisalexanderpop.lockin.app.vpn

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import chrisalexanderpop.lockin.app.protections.AppOverwriteGuard
import chrisalexanderpop.lockin.app.wiring.VerticalWiring

/**
 * Reapplies Lock-In VPN cleanly after an app update (`MY_PACKAGE_REPLACED`),
 * device reboot (`BOOT_COMPLETED`), or CE storage unlock (`USER_UNLOCKED`)
 * whenever saved desire has networking enabled.
 */
class VpnRestoreReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        val action = intent?.action ?: return
        if (
            action != Intent.ACTION_MY_PACKAGE_REPLACED &&
            action != Intent.ACTION_BOOT_COMPLETED &&
            action != Intent.ACTION_USER_UNLOCKED
        ) {
            return
        }
        Log.i(TAG, "vpn restore broadcast action=$action")
        val app = context.applicationContext
        if (action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            AppOverwriteGuard.auditInstall(app, fromPackageReplaced = true)
        }
        try {
            NetworkControls.ensureRestoredIfUnlocked(app)
            VerticalWiring.applyShields(app)
            NetworkControls.restoreIfNeeded(app)
        } catch (error: Exception) {
            Log.w(TAG, "vpn restore failed: ${error.javaClass.simpleName}: ${error.message}")
        }
    }

    private companion object {
        const val TAG = "LockinVpn"
    }
}
