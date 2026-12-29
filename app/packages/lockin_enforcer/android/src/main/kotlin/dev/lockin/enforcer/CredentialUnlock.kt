package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.UserManager
import android.util.Log

/** USER_UNLOCKED only reaches runtime receivers. BOOT_COMPLETED covers process death. */
internal object CredentialUnlock : BroadcastReceiver() {
    private var listening = false
    private var recovered = false
    @Volatile private var waitingForFacts = false

    fun strikesReady(context: Context): Boolean = ready(context) && !waitingForFacts

    @Synchronized
    fun ready(context: Context): Boolean {
        val app = context.applicationContext
        val user = app.getSystemService(UserManager::class.java) ?: return false
        if (user.isUserUnlocked) {
            if (listening) recover(app)
            return true
        }
        if (!listening) {
            try {
                app.registerReceiver(this, IntentFilter(Intent.ACTION_USER_UNLOCKED), Context.RECEIVER_NOT_EXPORTED)
                listening = true
            } catch (error: Exception) {
                Log.w("LockinEnforcer", "using boot-completed fallback for unlock", error)
            }
            // Don't miss an unlock racing registration.
            if (user.isUserUnlocked) recover(app)
        }
        return false
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_USER_UNLOCKED) recover(context.applicationContext)
    }

    @Synchronized
    fun recover(app: Context) {
        if (recovered || app.getSystemService(UserManager::class.java)?.isUserUnlocked != true) return
        recovered = true
        waitingForFacts = true
        if (listening) {
            runCatching { app.unregisterReceiver(this) }
            listening = false
        }
        StrikeRuntimeBridge.init(app)
        dev.lockin.enforcer.namida.NamidaWatch.refresh(app)
        DownloadProtectionWatch.refresh(app) {
            waitingForFacts = false
            StrikeRuntimeBridge.reconcileNowAsync()
        }
    }
}
