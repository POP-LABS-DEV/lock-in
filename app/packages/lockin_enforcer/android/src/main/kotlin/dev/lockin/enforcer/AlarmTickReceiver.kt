package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/**
 * One pending intent per plan, plus the clock and boot broadcasts.
 * Every action syncs the whole set. A ring plays only when a plan is due.
 * Boot, a clock change, and a package update reschedule without playing.
 * A wind-down tick posts that night's warning.
 */
class AlarmTickReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val pending = goAsync()
        Thread({
            try {
                if (intent.getBooleanExtra(AppSuspender.EXTRA_SUSPEND_CHECK, false)) {
                    AppSuspender.onExpiryCheck(context)
                    val nightPlanId = intent.getStringExtra(WindDownWarning.EXTRA_NIGHT_PLAN).orEmpty()
                    val planId = intent.getStringExtra(AlarmClocks.EXTRA_PLAN_ID).orEmpty()
                    if (nightPlanId.isEmpty() && planId.isEmpty()) return@Thread
                }
                val nightPlanId = intent.getStringExtra(WindDownWarning.EXTRA_NIGHT_PLAN).orEmpty()
                if (nightPlanId.isNotEmpty()) WindDownWarning.onTick(context, nightPlanId)
                val planId = intent.getStringExtra(AlarmClocks.EXTRA_PLAN_ID).orEmpty()
                val at = intent.getLongExtra(AlarmClocks.EXTRA_AT, 0L)
                val defer = AlarmClocks.defersRing(intent.action, at, System.currentTimeMillis())
                Log.i("LockinEnforcer", "alarm tick plan=$planId defer=$defer")
                AlarmRegistrar.sync(context, planId, deferRing = defer)
            } catch (error: Exception) {
                Log.w("LockinEnforcer", "alarm tick failed", error)
            } finally {
                pending.finish()
            }
        }, "alarm-sync").start()
    }
}
