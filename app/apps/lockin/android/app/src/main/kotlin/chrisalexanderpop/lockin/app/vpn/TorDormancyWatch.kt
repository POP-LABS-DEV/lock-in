package chrisalexanderpop.lockin.app.vpn

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import dev.lockin.enforcer.power.LocalPowerPrefsStore

import uniffi.lockin_ffi.netTorSetDormant

internal enum class TorSleep {
    Active,
    ScreenOffIdle,
    Dormant,
}

/**
 * Same grace as [lockin_netcore] `TorDormancyManager`: screen-off with no
 * streams waits, then dormant. A stream or screen-on wakes immediately.
 */
internal class TorSleepBudget(private val graceMsProvider: () -> Long = { 60_000L }) {
    constructor(graceMs: Long) : this({ graceMs })

    val graceMs: Long
        get() = graceMsProvider()

    var phase: TorSleep = TorSleep.Active
        private set

    private var offAtMs: Long = 0L

    fun screenOff(nowMs: Long, activeStreams: Int) {
        if (activeStreams == 0) {
            phase = TorSleep.ScreenOffIdle
            offAtMs = nowMs
        }
    }

    fun tick(nowMs: Long, activeStreams: Int): Boolean {
        if (activeStreams > 0) {
            if (phase == TorSleep.ScreenOffIdle) phase = TorSleep.Active
            return false
        }
        if (phase == TorSleep.ScreenOffIdle && nowMs - offAtMs >= graceMs) {
            phase = TorSleep.Dormant
            return true
        }
        return false
    }

    fun wake() {
        phase = TorSleep.Active
    }
}

/**
 * Screen on/off receiver. After the grace with no streams, tells Arti
 * `net_tor_set_dormant`. Screen-on wakes the same export.
 */
internal object TorDormancyWatch {
    private val budget = TorSleepBudget { LocalPowerPrefsStore.torDormancyGraceMs() }
    private val handler = Handler(Looper.getMainLooper())
    private var registered = false

    private val tick = Runnable {
        if (budget.tick(SystemClock.elapsedRealtime(), 0)) {
            publish(dormant = true)
        }
    }

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val now = SystemClock.elapsedRealtime()
            when (intent.action) {
                Intent.ACTION_SCREEN_OFF -> {
                    budget.screenOff(now, 0)
                    handler.removeCallbacks(tick)
                    handler.postDelayed(tick, budget.graceMs)
                }
                Intent.ACTION_SCREEN_ON -> {
                    handler.removeCallbacks(tick)
                    val wasDormant = budget.phase == TorSleep.Dormant
                    budget.wake()
                    if (wasDormant) publish(dormant = false)
                }
            }
        }
    }

    fun phase(): TorSleep = budget.phase

    private fun publish(dormant: Boolean) {
        try {
            netTorSetDormant(dormant)
        } catch (_: Exception) {
            // Session may be closed. The next screen event retries.
        }
    }

    fun attach(context: Context) {
        if (registered) return
        val app = context.applicationContext
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_SCREEN_ON)
        }
        if (Build.VERSION.SDK_INT >= 33) {
            app.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            app.registerReceiver(receiver, filter)
        }
        registered = true
    }
}
