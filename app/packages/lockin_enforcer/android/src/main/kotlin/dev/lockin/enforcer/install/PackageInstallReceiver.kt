package dev.lockin.enforcer.install

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import dev.lockin.enforcer.ForegroundEnforcer

/**
 * System package adds. The harness broadcast is a separate injection.
 * This receiver calls [ForegroundEnforcer], which calls `installEvents.onInstall`.
 */
class PackageInstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_PACKAGE_ADDED) return
        val packageName = intent.data?.schemeSpecificPart?.trim().orEmpty()
        if (packageName.isEmpty() || packageName == context.packageName) return
        val replacing = intent.getBooleanExtra(Intent.EXTRA_REPLACING, false)
        val app = readInstalledApp(context, packageName, replacing, System.currentTimeMillis())
        ForegroundEnforcer.deliverInstall(context, app)
    }
}
