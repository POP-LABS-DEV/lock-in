package dev.lockin.enforcer.power

import android.content.Context
import dev.lockin.enforcer.CalendarWatch
import dev.lockin.enforcer.ContextWatch
import dev.lockin.enforcer.HealthConnectWatch
import dev.lockin.enforcer.WearableWatch
import dev.lockin.enforcer.PolicyBundleFile
import dev.lockin.enforcer.ExternalCompanionWatch
import dev.lockin.proto.activity.v1.LocalPowerPrefs
import dev.lockin.proto.activity.v1.PowerSnapshot
import dev.lockin.proto.sync.v1.PolicyBundle

/** Entry point called by [LockinEnforcerPlugin] for power telemetry and local preferences. */
internal object PowerService {
    fun init(context: Context) {
        val app = context.applicationContext
        LocalPowerPrefsStore.read(app)
        PowerLedger.init(app)
        PowerLedger.ingestSystemSample(SystemPowerSampler.sample(app))
    }

    fun snapshot(context: Context, windowHours: Int): PowerSnapshot {
        val app = context.applicationContext
        val now = System.currentTimeMillis()
        PowerLedger.init(app)
        val sample = SystemPowerSampler.sample(app, now)
        PowerLedger.ingestSystemSample(sample)
        PowerLedger.flush(app)
        val ledger = PowerLedger.exportLedgerFile()
        val bundle = readBundle(app)
        val prefs = LocalPowerPrefsStore.read(app)
        return PowerAttribution.buildSnapshot(
            ledger = ledger,
            sample = sample,
            bundle = bundle,
            prefs = prefs,
            windowHours = windowHours,
            nowUnixMs = now,
        )
    }

    fun applyPrefs(context: Context, prefsBytes: ByteArray): PowerSnapshot {
        val app = context.applicationContext
        val prefs = if (prefsBytes.isEmpty()) {
            LocalPowerPrefsStore.defaultPrefs()
        } else {
            LocalPowerPrefs.parseFrom(prefsBytes)
        }
        PowerLedger.init(app)
        val previous = LocalPowerPrefsStore.read(app)
        LocalPowerPrefsStore.write(app, prefs)
        noteToggles(previous, prefs)
        // Re-evaluate watchers affected by pause_idle_watchers immediately.
        runCatching { HealthConnectWatch.refresh(app) }
        runCatching { WearableWatch.refresh(app) }
        runCatching { CalendarWatch.refresh(app) }
        runCatching { ExternalCompanionWatch.refresh(app) }
        runCatching { ContextWatch.refresh(app) }
        return snapshot(app, 24)
    }

    private fun noteToggles(previous: LocalPowerPrefs, next: LocalPowerPrefs) {
        val now = System.currentTimeMillis()
        fun one(key: String, was: Boolean, nowOn: Boolean) {
            if (was != nowOn) PowerLedger.notePrefToggle(key, nowOn, now)
        }
        one(OptimizationAnalyzer.PREF_PAUSE_IDLE_WATCHERS, previous.pauseIdleWatchers, next.pauseIdleWatchers)
        one(OptimizationAnalyzer.PREF_COALESCE_HUD_UPDATES, previous.coalesceHudUpdates, next.coalesceHudUpdates)
        one(OptimizationAnalyzer.PREF_FASTER_TOR_DORMANCY, previous.fasterTorDormancy, next.fasterTorDormancy)
        one(OptimizationAnalyzer.PREF_SKIP_UNCHANGED_FRAMES, previous.skipUnchangedFrames, next.skipUnchangedFrames)
    }

    fun reset(context: Context) {
        PowerLedger.reset(context.applicationContext)
    }

    private fun readBundle(context: Context): PolicyBundle = runCatching {
        PolicyBundleFile.readParsed(context)
    }.getOrNull() ?: PolicyBundle.getDefaultInstance()
}
