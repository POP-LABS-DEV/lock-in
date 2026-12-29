package dev.lockin.enforcer.power

import android.app.ActivityManager
import android.app.admin.DevicePolicyManager
import android.app.usage.UsageStatsManager
import android.content.Context
import android.os.BatteryManager
import android.os.Build
import android.os.PowerManager
import android.os.Process
import android.os.health.HealthStats
import android.os.health.SystemHealthManager
import android.os.health.UidHealthStats

/** Raw Android UID health and battery sample taken at a single instant. */
internal data class SystemPowerSample(
    val sampledAtUnixMs: Long,
    val uidCpuMs: Long = 0L,
    val uidWakelockMs: Long = 0L,
    val uidGpsMs: Long = 0L,
    val uidNetworkBytes: Long = 0L,
    val chargeCounterUah: Long = 0L,
    val deviceBatteryPct: Int = -1,
    val charging: Boolean = false,
    val batteryUnrestricted: Boolean = true,
    val uidCpuPowerMams: Long = 0L,
    val uidWifiPowerMams: Long = 0L,
    val uidMobilePowerMams: Long = 0L,
    val uidBluetoothPowerMams: Long = 0L,
    /** Signed microamps. Negative means the battery is discharging. 0 when the phone does not report it. */
    val currentNowUa: Long = 0L,
    val screenInteractive: Boolean = true,
)

/**
 * Samples Android's [SystemHealthManager] for Lock-In's own UID plus [BatteryManager]
 * discharge counters and [PowerManager] exemption state. Requires no special permissions.
 */
internal object SystemPowerSampler {
    @Suppress("DEPRECATION") // CPU_POWER_MAMS is the only UID CPU energy counter an app can read.
    fun sample(context: Context, nowUnixMs: Long = System.currentTimeMillis()): SystemPowerSample {
        val app = context.applicationContext
        var cpuMs = runCatching { Process.getElapsedCpuTime() }.getOrDefault(0L)
        var wakelockMs = 0L
        var gpsMs = 0L
        var networkBytes = 0L
        var cpuPowerMams = 0L
        var wifiPowerMams = 0L
        var mobilePowerMams = 0L
        var btPowerMams = 0L

        runCatching {
            val shm = app.getSystemService(SystemHealthManager::class.java)
            val stats = shm?.takeMyUidSnapshot()
            if (stats != null) {
                val userMs = readMeasurement(stats, UidHealthStats.MEASUREMENT_USER_CPU_TIME_MS)
                val sysMs = readMeasurement(stats, UidHealthStats.MEASUREMENT_SYSTEM_CPU_TIME_MS)
                val uidTotal = userMs + sysMs
                if (uidTotal > cpuMs) cpuMs = uidTotal
                wakelockMs = sumTimersMs(stats, UidHealthStats.TIMERS_WAKELOCKS_PARTIAL)
                gpsMs = readTimerMs(stats, UidHealthStats.TIMER_GPS_SENSOR)
                networkBytes =
                    readMeasurement(stats, UidHealthStats.MEASUREMENT_WIFI_RX_BYTES) +
                        readMeasurement(stats, UidHealthStats.MEASUREMENT_WIFI_TX_BYTES) +
                        readMeasurement(stats, UidHealthStats.MEASUREMENT_MOBILE_RX_BYTES) +
                        readMeasurement(stats, UidHealthStats.MEASUREMENT_MOBILE_TX_BYTES)
                cpuPowerMams = readMeasurement(stats, UidHealthStats.MEASUREMENT_CPU_POWER_MAMS)
                wifiPowerMams = readMeasurement(stats, UidHealthStats.MEASUREMENT_WIFI_POWER_MAMS)
                mobilePowerMams = readMeasurement(stats, UidHealthStats.MEASUREMENT_MOBILE_POWER_MAMS)
                btPowerMams = readMeasurement(stats, UidHealthStats.MEASUREMENT_BLUETOOTH_POWER_MAMS)
            }
        }

        var chargeCounterUah = 0L
        var batteryPct = -1
        var charging = false
        var currentNowUa = 0L
        runCatching {
            val bm = app.getSystemService(BatteryManager::class.java)
            if (bm != null) {
                val uah = bm.getLongProperty(BatteryManager.BATTERY_PROPERTY_CHARGE_COUNTER)
                if (uah > 0L && uah != Long.MIN_VALUE) chargeCounterUah = uah
                val cap = bm.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY)
                if (cap in 0..100) batteryPct = cap
                charging = bm.isCharging
                val ua = bm.getLongProperty(BatteryManager.BATTERY_PROPERTY_CURRENT_NOW)
                if (ua != Long.MIN_VALUE && ua != Long.MAX_VALUE) currentNowUa = ua
            }
        }
        val screenInteractive = runCatching {
            app.getSystemService(PowerManager::class.java)?.isInteractive ?: true
        }.getOrDefault(true)

        val unrestricted = isBatteryUnrestricted(app)

        return SystemPowerSample(
            sampledAtUnixMs = nowUnixMs,
            uidCpuMs = cpuMs.coerceAtLeast(0L),
            uidWakelockMs = wakelockMs.coerceAtLeast(0L),
            uidGpsMs = gpsMs.coerceAtLeast(0L),
            uidNetworkBytes = networkBytes.coerceAtLeast(0L),
            chargeCounterUah = chargeCounterUah,
            deviceBatteryPct = batteryPct,
            charging = charging,
            batteryUnrestricted = unrestricted,
            uidCpuPowerMams = cpuPowerMams.coerceAtLeast(0L),
            uidWifiPowerMams = wifiPowerMams.coerceAtLeast(0L),
            uidMobilePowerMams = mobilePowerMams.coerceAtLeast(0L),
            uidBluetoothPowerMams = btPowerMams.coerceAtLeast(0L),
            currentNowUa = currentNowUa,
            screenInteractive = screenInteractive,
        )
    }

    private fun readMeasurement(stats: HealthStats, key: Int): Long =
        if (stats.hasMeasurement(key)) stats.getMeasurement(key).coerceAtLeast(0L) else 0L

    private fun readTimerMs(stats: HealthStats, key: Int): Long =
        if (stats.hasTimer(key)) stats.getTimerTime(key).coerceAtLeast(0L) else 0L

    private fun sumTimersMs(stats: HealthStats, key: Int): Long {
        if (!stats.hasTimers(key)) return 0L
        var sum = 0L
        val map = stats.getTimers(key) ?: return 0L
        for (timer in map.values) {
            sum += timer.time.coerceAtLeast(0L)
        }
        return sum
    }

    /**
     * Checks whether Android allows Lock-In unrestricted background execution.
     *
     * On modern Android (14–16), a Device Owner app is automatically placed in
     * `STANDBY_BUCKET_EXEMPTED` (bucket <= 5) and cannot be restricted in Settings,
     * even though `PowerManager.isIgnoringBatteryOptimizations` only inspects the
     * manual Doze user whitelist. Respect both explicit exemption and Device Owner /
     * exempted standby status as long as background execution is not restricted.
     */
    internal fun isBatteryUnrestricted(app: Context): Boolean = runCatching {
        val am = app.getSystemService(ActivityManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && am?.isBackgroundRestricted == true) {
            return@runCatching false
        }
        val pm = app.getSystemService(PowerManager::class.java)
        if (pm?.isIgnoringBatteryOptimizations(app.packageName) == true) {
            return@runCatching true
        }
        val dpm = app.getSystemService(DevicePolicyManager::class.java)
        if (dpm?.isDeviceOwnerApp(app.packageName) == true) {
            return@runCatching true
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val usm = app.getSystemService(UsageStatsManager::class.java)
            val bucket = runCatching { usm?.appStandbyBucket ?: Int.MAX_VALUE }.getOrDefault(Int.MAX_VALUE)
            // UsageStatsManager.STANDBY_BUCKET_EXEMPTED = 5 (system/DO exempt).
            if (bucket in 1..5) {
                return@runCatching true
            }
        }
        false
    }.getOrDefault(true)
}
