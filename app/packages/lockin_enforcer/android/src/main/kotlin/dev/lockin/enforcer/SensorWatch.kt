package dev.lockin.enforcer

import android.app.AppOpsManager
import android.app.usage.UsageEvents
import android.app.usage.UsageStatsManager
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import dev.lockin.enforcer.install.HoldInstall
import dev.lockin.proto.activity.v1.TamperKind
import dev.lockin.proto.activity.v1.TamperRecord
import dev.lockin.proto.commitment.v1.Sensor
import dev.lockin.proto.commitment.v1.SensorOutage
import dev.lockin.proto.policy.v1.WindowSnapshot
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlin.math.abs

/** Accessibility, clock, VPN, and notification-listener outages. */
object SensorWatch {
    private val latest = AtomicReference<List<SensorOutage>>(emptyList())
    private val trusted = AtomicReference(0L)
    private val offset = AtomicInteger(0)
    private val looping = AtomicBoolean(false)
    private val started = AtomicBoolean(false)
    private val usageLogged = AtomicBoolean(false)
    private val gate = Any()
    private val reported = HashSet<String>()
    private var app: Context? = null
    private var thread: Thread? = null
    private var overlay: SensorOverlay? = null
    private var clockSince: Long? = null
    private var vpnSince: Long? = null
    private var listenerSince: Long? = null
    private var vpnSeenRunning = false

    fun start(context: Context) {
        if (!started.compareAndSet(false, true)) return
        val application = context.applicationContext
        app = application
        overlay = SensorOverlay(application)
        watch(application, Settings.Secure.getUriFor(Settings.Secure.ACCESSIBILITY_ENABLED))
        watch(application, Settings.Secure.getUriFor(Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES))
        watch(application, Settings.Secure.getUriFor("enabled_notification_listeners"))
        refresh(application)
    }

    fun outages(extra: List<SensorOutage>): List<SensorOutage> {
        val context = app
        if (context != null) {
            synchronized(gate) { sample(context) }
        }
        val ours = latest.get()
        if (extra.isEmpty()) return ours
        if (ours.isEmpty()) return extra
        return extra + ours
    }

    fun trustedUnixMs(): Long = trusted.get()

    fun dateTimeLocked(): Boolean {
        val context = app ?: return false
        return dateTimeLocked(context)
    }

    fun offsetMinutes(): Int = offsetMinutes(System.currentTimeMillis())

    internal fun showOverlay(
        packageName: String,
        ownPackage: String,
        essentials: Set<String>,
        blocked: Boolean,
        settingsPackages: Set<String> = emptySet(),
    ): Boolean {
        if (!blocked) return false
        if (packageName == ownPackage || packageName == SYSTEM_UI || packageName in LOCKIN_PACKAGES || packageName == PROD_LOCKIN_PACKAGE) return false
        if (packageName in settingsPackages) return false
        return packageName !in essentials
    }

    internal fun loopEnabled(accessibilityUp: Boolean): Boolean = !accessibilityUp

    internal fun listedOutages(
        accessibilityDown: Boolean,
        accessibilitySince: Long,
        clock: SensorOutage?,
        vpnRunning: Boolean,
        vpnSince: Long,
        listenerEnabled: Boolean,
        listenerSince: Long,
    ): List<SensorOutage> {
        val outages = ArrayList<SensorOutage>(4)
        if (accessibilityDown) {
            outages.add(outage(Sensor.SENSOR_ACCESSIBILITY, accessibilitySince))
        }
        if (clock != null) outages.add(clock)
        if (!vpnRunning) outages.add(outage(Sensor.SENSOR_VPN, vpnSince))
        if (!listenerEnabled) outages.add(outage(Sensor.SENSOR_NOTIFICATION_LISTENER, listenerSince))
        return outages
    }

    private fun watch(context: Context, uri: Uri) {
        context.contentResolver.registerContentObserver(
            uri,
            false,
            object : ContentObserver(Handler(Looper.getMainLooper())) {
                override fun onChange(selfChange: Boolean) {
                    refresh(context)
                }
            },
        )
    }

    private fun refresh(context: Context) {
        val down = synchronized(gate) { sample(context).accessibilityDown }
        if (down) {
            startLoop(context)
        } else {
            stopLoop()
            overlay?.hide()
        }
    }

    private fun startLoop(context: Context) {
        if (looping.getAndSet(true)) return
        val worker = Thread({
            while (looping.get()) {
                try {
                    tick(context)
                } catch (error: Exception) {
                    Log.e(TAG, "sensor tick failed", error)
                }
                try {
                    Thread.sleep(1_000)
                } catch (_: InterruptedException) {
                    break
                }
            }
        }, "lockin-sensors")
        worker.isDaemon = true
        thread = worker
        worker.start()
    }

    private fun stopLoop() {
        if (!looping.getAndSet(false)) return
        thread?.interrupt()
        thread = null
    }

    private fun tick(context: Context) {
        val down = synchronized(gate) { sample(context).accessibilityDown }
        if (!down) {
            stopLoop()
            overlay?.hide()
            return
        }
        val packageName = foregroundPackage(context)
        if (packageName == null) {
            overlay?.hide()
            return
        }
        val own = context.packageName
        val essentials = essentialIds(context)
        val settings = SettingsPackages.resolve(context).toSet()
        if (!showOverlay(packageName, own, essentials, true, settings)) {
            overlay?.hide()
            return
        }
        val copy = evaluateForeground(context, packageName) ?: run {
            overlay?.hide()
            return
        }
        overlay?.show(copy.explanation)
    }

    private fun evaluateForeground(context: Context, packageName: String): BlockCopy? {
        val bundle = PolicyBundleFile.read(context)
        val now = System.currentTimeMillis()
        val snapshot = WindowSnapshot.newBuilder().setPackageName(packageName).build().toByteArray()
        val event = HoldInstall.withCategories(
            context,
            uniffi.lockin_ffi.windowEvent(
                bundle,
                snapshot,
                SettingsPackages.resolve(context),
                now,
            ),
        )
        val verdict = uniffi.lockin_ffi.evaluate(
            bundle,
            WindowHit.context(
                now,
                offsetMinutes(now),
                latest.get(),
                signals = SignalHub.current(),
                trustedUnixMs = trusted.get(),
            ).toByteArray(),
            event,
        )
        return BlockCopy.fromVerdict(verdict)
    }

    private fun sample(context: Context): Sample {
        val now = System.currentTimeMillis()
        val files = deviceFiles(context).absolutePath
        val down = accessibilityDown(context)
        val since = accessibilitySince(context, down, now)
        val clock = noteClock(context, files, now)
        val vpnUp = try {
            SensorHooks.vpnRunning()
        } catch (error: Exception) {
            Log.w(TAG, "vpn status failed", error)
            false
        }
        val listenerUp = listenerEnabled(context)
        if (vpnUp) {
            vpnSeenRunning = true
            vpnSince = null
            clear("vpn-down:")
        }
        val vpnAt = if (vpnUp) 0L else vpnSince ?: now.also { vpnSince = it }
        val listenerAt = if (listenerUp) {
            listenerSince = null
            clear("listener:")
            0L
        } else {
            listenerSince ?: now.also { listenerSince = it }
        }
        val outages = listedOutages(down, since, clock, vpnUp, vpnAt, listenerUp, listenerAt)
        latest.set(outages)
        if (down) {
            report(
                context,
                "accessibility-off:$since",
                tamper("accessibility-off:$since", now, TamperKind.TAMPER_KIND_ACCESSIBILITY_DISABLED, "Accessibility service is off"),
                outage(Sensor.SENSOR_ACCESSIBILITY, since),
            )
        } else {
            clear("accessibility-off:")
        }
        if (clock != null) {
            val clockAt = clockSince ?: clock.sinceUnixMs.also { clockSince = it }
            val delta = abs(now - trusted.get())
            report(
                context,
                "clock:$clockAt",
                tamper("clock:$clockAt", now, TamperKind.TAMPER_KIND_CLOCK_CHANGE, "Wall clock jumped $delta ms"),
                clock,
            )
        } else {
            clockSince = null
            clear("clock:")
        }
        if (!vpnUp) {
            val record = if (vpnSeenRunning) {
                vpnSeenRunning = false
                tamper("vpn-down:$vpnAt", now, TamperKind.TAMPER_KIND_VPN_CHANGE, "Lock-In VPN stopped")
            } else {
                null
            }
            report(context, "vpn-down:$vpnAt", record, outage(Sensor.SENSOR_VPN, vpnAt))
        }
        if (!listenerUp) {
            report(context, "listener:$listenerAt", null, outage(Sensor.SENSOR_NOTIFICATION_LISTENER, listenerAt))
        }
        return Sample(outages, trusted.get(), down)
    }

    private fun noteClock(context: Context, files: String, wall: Long): SensorOutage? {
        val locked = dateTimeLocked(context)
        val note = try {
            uniffi.lockin_ffi.noteClock(
                files,
                wall,
                SystemClock.elapsedRealtime(),
                bootCount(context),
                liveOffset(wall),
                locked,
                externalUnixMs(),
            )
        } catch (error: Exception) {
            Log.w(TAG, "clock anchor failed", error)
            return outage(Sensor.SENSOR_CLOCK, if (trusted.get() != 0L) trusted.get() else wall)
        }
        if (note.trustedUnixMs != 0L) {
            trusted.set(note.trustedUnixMs)
            offset.set(note.offsetMinutes)
        }
        if (note.outage.isEmpty()) return null
        return try {
            SensorOutage.parseFrom(note.outage)
        } catch (error: Exception) {
            Log.w(TAG, "clock outage failed", error)
            outage(Sensor.SENSOR_CLOCK, wall)
        }
    }

    private fun report(context: Context, id: String, record: TamperRecord?, outage: SensorOutage) {
        if (!reported.add(id)) return
        if (record != null) {
            val bytes = record.toByteArray()
            try {
                uniffi.lockin_ffi.appendTamper(deviceFiles(context).absolutePath, bytes)
            } catch (error: Exception) {
                Log.e(TAG, "tamper append failed", error)
            }
            SensorHooks.onTamper?.invoke(bytes)
        }
        SensorHooks.onSensor?.invoke(outage.toByteArray())
    }

    private fun clear(prefix: String) {
        reported.removeAll { it.startsWith(prefix) }
    }

    private fun foregroundPackage(context: Context): String? {
        if (!usageAllowed(context)) {
            if (usageLogged.compareAndSet(false, true)) {
                Log.w(TAG, "usage access is off, so the sensor overlay stays hidden")
            }
            return null
        }
        val usage = context.getSystemService(UsageStatsManager::class.java) ?: return null
        val end = System.currentTimeMillis()
        val events = usage.queryEvents(end - 5_000, end)
        val event = UsageEvents.Event()
        var packageName: String? = null
        while (events.hasNextEvent()) {
            events.getNextEvent(event)
            if (event.eventType == UsageEvents.Event.MOVE_TO_FOREGROUND && event.packageName.isNotEmpty()) {
                packageName = event.packageName
            }
        }
        return packageName
    }

    private fun usageAllowed(context: Context): Boolean {
        val appOps = context.getSystemService(AppOpsManager::class.java) ?: return false
        val mode = appOps.unsafeCheckOpNoThrow(
            AppOpsManager.OPSTR_GET_USAGE_STATS,
            android.os.Process.myUid(),
            context.packageName,
        )
        return mode == AppOpsManager.MODE_ALLOWED
    }

    private fun essentialIds(context: Context): Set<String> {
        val ids = builtinEssential.toMutableSet()
        try {
            val encoded = PolicyBundleFile.read(context)
            val merged = mergeEssentialBundle(context, encoded)
            if (!merged.contentEquals(encoded)) {
                writePolicyBundle(context, merged)
            }
            val bundle = PolicyBundle.parseFrom(merged)
            if (bundle.hasApps()) {
                ids.addAll(bundle.apps.essentialAppIdsList)
            }
        } catch (error: Exception) {
            Log.w(TAG, "essential apps unreadable", error)
        }
        return ids
    }

    private const val TAG = "LockinSensors"
    private const val SYSTEM_UI = "com.android.systemui"
    private const val PROD_LOCKIN_PACKAGE = "chrisalexanderpop.lockin.app"
    private const val SINCE_NAME = "sensor-since.bin"
    private val builtinEssential = setOf(
        "com.android.dialer",
        "com.google.android.dialer",
        "com.android.messaging",
        "com.google.android.apps.messaging",
        "com.android.emergency",
        "com.android.phone",
        "com.google.android.apps.nexuslauncher",
        "com.android.launcher3",
        "dev.lockin.v2",
        "chrisalexanderpop.lockin.app",
        GOOGLE_WALLET,
    )

    private fun outage(sensor: Sensor, since: Long): SensorOutage =
        SensorOutage.newBuilder().setSensor(sensor).setSinceUnixMs(since).build()

    private fun tamper(id: String, at: Long, kind: TamperKind, detail: String): TamperRecord =
        TamperRecord.newBuilder()
            .setId(id)
            .setAtUnixMs(at)
            .setKind(kind)
            .setDetail(detail)
            .build()

    private fun accessibilityDown(context: Context): Boolean {
        return try {
            val resolver = context.contentResolver
            val enabled = Settings.Secure.getInt(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, 0) == 1
            if (!enabled) return true
            val services = Settings.Secure.getString(
                resolver,
                Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            ).orEmpty()
            val prefix = "${context.packageName}/"
            services.split(':').none { it.startsWith(prefix) }
        } catch (_: Exception) {
            true
        }
    }

    private fun listenerEnabled(context: Context): Boolean {
        return try {
            val flat = android.content.ComponentName(
                context.packageName,
                "dev.lockin.enforcer.LockinNotificationListener",
            ).flattenToString()
            val enabled = Settings.Secure.getString(
                context.contentResolver,
                "enabled_notification_listeners",
            ).orEmpty()
            enabled.contains(flat)
        } catch (_: Exception) {
            false
        }
    }

    private fun accessibilitySince(context: Context, down: Boolean, now: Long): Long {
        val file = File(deviceFiles(context), SINCE_NAME)
        if (!down) {
            file.delete()
            return 0
        }
        if (file.isFile && file.length() == 8L) {
            try {
                val bytes = file.readBytes()
                if (bytes.size == 8) {
                    return ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).long
                }
            } catch (_: Exception) {
            }
        }
        val bytes = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putLong(now).array()
        try {
            file.parentFile?.mkdirs()
            file.writeBytes(bytes)
        } catch (_: Exception) {
        }
        return now
    }

    private fun bootCount(context: Context): Int {
        return try {
            Settings.Global.getInt(context.contentResolver, Settings.Global.BOOT_COUNT, 0)
        } catch (_: Exception) {
            0
        }
    }

    private fun offsetMinutes(now: Long): Int {
        if (dateTimeLocked() && trusted.get() != 0L) return offset.get()
        return liveOffset(now)
    }

    private fun liveOffset(now: Long): Int = TimeZone.getDefault().getOffset(now) / 60_000

    private fun dateTimeLocked(context: Context): Boolean {
        val bundle = PolicyBundleFile.readParsed(context) ?: return false
        if (!bundle.hasCommitment()) return false
        val commitment = bundle.commitment
        val level = commitment.levelsList.firstOrNull { it.id == commitment.activeLevelId } ?: return false
        return level.hasProtections() && level.protections.hasAndroid() && level.protections.android.lockDateTime
    }

    private fun externalUnixMs(): Long {
        val network = try {
            SystemClock.currentNetworkTimeClock().millis()
        } catch (_: Exception) {
            0L
        }
        val gnss = try {
            SystemClock.currentGnssTimeClock().millis()
        } catch (_: Exception) {
            0L
        }
        return maxOf(network, gnss)
    }

    private class Sample(
        val outages: List<SensorOutage>,
        val trustedUnixMs: Long,
        val accessibilityDown: Boolean,
    )
}
