package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller

/** PackageInstaller reports the Shizuku session here. The intent is explicit. */
class ShizukuInstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val status = intent.getIntExtra(
            PackageInstaller.EXTRA_STATUS,
            PackageInstaller.STATUS_FAILURE,
        )
        val confirm = intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
        ShizukuInstall.onSessionResult(context, status, confirm)
    }
}
