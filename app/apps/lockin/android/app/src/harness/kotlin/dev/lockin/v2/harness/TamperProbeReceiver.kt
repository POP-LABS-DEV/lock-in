package dev.lockin.v2.harness

import android.app.admin.DevicePolicyManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import chrisalexanderpop.lockin.app.protections.DevicePolicyManagerPort
import chrisalexanderpop.lockin.app.protections.LevelEditGrant
import chrisalexanderpop.lockin.app.protections.SafeBootGuard
import chrisalexanderpop.lockin.app.protections.TamperHold
import chrisalexanderpop.lockin.app.protections.applyTamperHold
import chrisalexanderpop.lockin.app.protections.tamperHoldNamed
import chrisalexanderpop.lockin.app.protections.tamperProbeLine
import chrisalexanderpop.lockin.app.protections.tamperRestriction

/**
 * Shell broadcasts hold, release, or check one tamper restriction.
 * Release mints a live grant for the device-lock level. This receiver is in
 * the harness flavor only.
 */
class TamperProbeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION) return
        val name = intent.getStringExtra(EXTRA_HOLD) ?: return
        val op = intent.getStringExtra(EXTRA_OP) ?: return
        val hold = tamperHoldNamed(name) ?: return
        if (op != OP_HOLD && op != OP_RELEASE && op != OP_CHECK && op != OP_ATTACK) return

        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return
        val admin = ComponentName(context, HarnessDeviceAdminReceiver::class.java)
        val port = DevicePolicyManagerPort(manager, admin)
        val owner = manager.isDeviceOwnerApp(context.packageName)
        if (op == OP_CHECK || op == OP_ATTACK) {
            if (op == OP_ATTACK && hold == TamperHold.SAFE_BOOT && owner) {
                try {
                    Settings.Global.putInt(context.contentResolver, SAFE_BOOT_DISALLOWED, 0)
                } catch (denied: SecurityException) {
                    Log.w(TAG, "attack could not clear safe_boot_disallowed", denied)
                }
            }
            if (hold == TamperHold.SAFE_BOOT) SafeBootGuard.blockNow(context, port)
            val held = owner && port.hasUserRestriction(tamperRestriction(hold))
            Log.i(TAG, "op=$op hold=$name restriction=${tamperRestriction(hold)} held=$held")
            return
        }

        val enabled = op == OP_HOLD
        val now = System.currentTimeMillis()
        val grant = if (enabled) {
            null
        } else {
            LevelEditGrant(LEVEL_ID, now - WINDOW_MS, now + WINDOW_MS)
        }
        // no_debugging_features stops adbd inside the restriction call. The host
        // only keeps lines that already reached logcat, so the outcome goes out first.
        val dropsAdb = enabled && hold == TamperHold.DEBUGGING && owner
        if (dropsAdb) {
            Log.i(TAG, "LOCKIN_OUTCOME id=adb-debugging outcome=passed reason=no_debugging_features held")
            SystemClock.sleep(400)
        }
        val result = applyTamperHold(
            port = port,
            hold = hold,
            enabled = enabled,
            grant = grant,
            levelId = LEVEL_ID,
            nowUnixMs = now,
            isDeviceOwner = owner,
        )
        if (enabled && hold == TamperHold.SAFE_BOOT && result.held) {
            SafeBootGuard.start(context, admin)
        }
        if (dropsAdb && !result.held) {
            Log.i(
                TAG,
                "LOCKIN_OUTCOME id=adb-debugging outcome=failed reason=no_debugging_features was not held",
            )
        }
        Log.i(TAG, tamperProbeLine(op, name, result))
    }

    companion object {
        const val ACTION = "dev.lockin.v2.harness.PROBE_TAMPER"
        const val EXTRA_HOLD = "hold"
        const val EXTRA_OP = "op"
        private const val TAG = "LockinTamperProbe"
        private const val OP_HOLD = "hold"
        private const val OP_RELEASE = "release"
        private const val OP_CHECK = "check"
        private const val OP_ATTACK = "attack"
        private const val LEVEL_ID = "device-lock"
        private const val WINDOW_MS = 60_000L
        private const val SAFE_BOOT_DISALLOWED = "safe_boot_disallowed"
    }
}
