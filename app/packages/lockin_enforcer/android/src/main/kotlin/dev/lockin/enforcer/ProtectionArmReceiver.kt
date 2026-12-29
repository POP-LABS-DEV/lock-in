package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/** Fires the stored turn-on, and re-arms it after boot or a clock change. */
class ProtectionArmReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        val app = context.applicationContext
        Thread({
            try {
                if (intent.action == Intent.ACTION_BOOT_COMPLETED || intent.action == Intent.ACTION_USER_UNLOCKED) {
                    CredentialUnlock.recover(app)
                }
                ProtectionArm.onReceive(app, intent.action)
            } catch (error: Exception) {
                Log.w(TAG, "protection arm failed", error)
            } finally {
                pending.finish()
            }
        }, "protection-arm").start()
    }

    private companion object {
        const val TAG = "LockinProtectionArm"
    }
}
