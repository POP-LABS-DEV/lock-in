package chrisalexanderpop.lockin.app

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import dev.lockin.enforcer.AppStorageGuard
import dev.lockin.enforcer.DecommissionArm
import dev.lockin.enforcer.DecommissionHooks
import dev.lockin.enforcer.SensorHooks
import dev.lockin.enforcer.SensorWatch
import dev.lockin.enforcer.ShieldApply
import dev.lockin.enforcer.ShieldHooks
import dev.lockin.enforcer.syncProtectionArm
import chrisalexanderpop.lockin.app.protections.DecommissionWatch
import chrisalexanderpop.lockin.app.vpn.DeviceSigningKey
import chrisalexanderpop.lockin.app.vpn.VpnStatus
import chrisalexanderpop.lockin.app.wiring.VerticalWiring

class LockinApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        Thread(
            { runCatching { DeviceSigningKey.seed(this) } },
            "lockin-seed-warm",
        ).apply { isDaemon = true }.start()
        AppStorageGuard.enforceOnStartup(this)
        createNoticeChannels()
        ShieldHooks.apply = ShieldApply { context -> VerticalWiring.applyShields(context) }
        DecommissionHooks.arm = DecommissionArm { context -> DecommissionWatch.arm(context) }
        syncProtectionArm(this)
        SensorHooks.vpnRunning = { VpnStatus.running }
        SensorWatch.start(this)
        VerticalWiring.start(this)
        warmLockinEngine(this)
    }

    private fun createNoticeChannels() {
        val manager = getSystemService(NotificationManager::class.java) ?: return
        manager.createNotificationChannel(
            NotificationChannel("limits", "Limits", NotificationManager.IMPORTANCE_DEFAULT),
        )
        manager.createNotificationChannel(
            NotificationChannel("review", "Review", NotificationManager.IMPORTANCE_DEFAULT),
        )
        manager.createNotificationChannel(
            NotificationChannel("vpn", "Lock-In VPN", NotificationManager.IMPORTANCE_LOW),
        )
    }
}
