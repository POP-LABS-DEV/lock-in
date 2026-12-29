package dev.lockin.enforcer

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.builtin.v1.Place
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import java.io.File
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicReference

/**
 * Demand-driven Android [LocationManager] watcher for [SIGNAL_INSIDE_PLACE] and
 * [SIGNAL_PLACE_DWELL_MINUTES_TODAY]. Uses platform providers directly (no Play Services).
 */
internal class LocationWatch(
    private val context: Context,
    private val onSignalsChanged: () -> Unit,
) {
    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private val lastFix = AtomicReference<Location?>(null)
    @Volatile
    private var places: List<Place> = emptyList()
    @Volatile
    private var dayStartsMinute: Int = 0
    @Volatile
    private var active: Boolean = false
    @Volatile
    private var dwell: PlaceDwellState = PlaceDwellState()

    private val listener = object : LocationListener {
        override fun onLocationChanged(location: Location) {
            onFix(location)
        }

        override fun onProviderEnabled(provider: String) {
            recompute()
        }

        override fun onProviderDisabled(provider: String) {
            lastFix.set(null)
            recompute()
        }

        @Deprecated("Required on older API levels")
        override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) {}
    }

    private val dwellTicker = object : Runnable {
        override fun run() {
            if (!active) return
            recompute()
            main.postDelayed(this, DWELL_TICK_MS)
        }
    }

    fun current(): List<SignalValue> = latest.get()

    fun update(needed: Boolean, configuredPlaces: List<Place>, dayStartMin: Int) {
        places = configuredPlaces
        dayStartsMinute = dayStartMin
        if (!needed || configuredPlaces.isEmpty()) {
            stop()
            return
        }
        if (!active) {
            dwell = loadDwell()
            start()
        } else {
            recompute()
        }
    }

    fun stop() {
        if (!active) {
            latest.set(emptyList())
            return
        }
        active = false
        main.removeCallbacks(dwellTicker)
        main.post {
            runCatching {
                val mgr = context.getSystemService(LocationManager::class.java)
                mgr?.removeUpdates(listener)
            }
        }
        latest.set(emptyList())
    }

    @SuppressLint("MissingPermission")
    private fun start() {
        active = true
        main.post {
            if (!active) return@post
            if (!hasLocationPermission(context)) {
                Log.i(TAG, "location permission missing; emitting dwell-only signals")
                recompute()
                main.postDelayed(dwellTicker, DWELL_TICK_MS)
                return@post
            }
            val mgr = context.getSystemService(LocationManager::class.java)
            if (mgr == null) {
                recompute()
                return@post
            }
            val provider = pickProvider(mgr)
            if (provider != null) {
                runCatching {
                    mgr.getLastKnownLocation(provider)?.let { lastFix.set(it) }
                    mgr.requestLocationUpdates(
                        provider,
                        MIN_TIME_MS,
                        MIN_DISTANCE_METERS,
                        listener,
                        Looper.getMainLooper(),
                    )
                }.onFailure { err ->
                    Log.w(TAG, "failed to subscribe to $provider", err)
                }
            }
            recompute()
            main.postDelayed(dwellTicker, DWELL_TICK_MS)
        }
    }

    private fun onFix(location: Location) {
        PowerLedger.measure(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
            PowerIds.EXT_CONTEXT,
        ) {
            lastFix.set(location)
            recompute()
        }
    }

    private fun recompute() {
        val now = System.currentTimeMillis()
        val offsetMin = TimeZone.getDefault().getOffset(now) / 60_000
        val currentPlaces = places
        val fix = if (hasLocationPermission(context)) lastFix.get() else null
        val insideIds = LinkedHashSet<String>()
        val signals = ArrayList<SignalValue>(currentPlaces.size * 2)

        for (place in currentPlaces) {
            if (fix != null) {
                val inside = isInsidePlace(place, fix.latitude, fix.longitude, fix.accuracy)
                if (inside) insideIds.add(place.id)
                signals.add(
                    SignalValue.newBuilder()
                        .setExtensionId(CONTEXT_EXTENSION_ID)
                        .setSignalId(SIGNAL_INSIDE_PLACE)
                        .setKey(place.id)
                        .setObservedAtUnixMs(now)
                        .setValue(Value.newBuilder().setBoolValue(inside).build())
                        .build(),
                )
            }
        }

        val updatedDwell = dwell.recordTick(insideIds, now, offsetMin, dayStartsMinute)
        if (updatedDwell != dwell) {
            dwell = updatedDwell
            saveDwell(updatedDwell)
        }

        for (place in currentPlaces) {
            val minutes = dwell.minutesFor(place.id)
            signals.add(
                SignalValue.newBuilder()
                    .setExtensionId(CONTEXT_EXTENSION_ID)
                    .setSignalId(SIGNAL_PLACE_DWELL_MINUTES_TODAY)
                    .setKey(place.id)
                    .setObservedAtUnixMs(now)
                    .setValue(Value.newBuilder().setIntValue(minutes).build())
                    .build(),
            )
        }

        val changed = !signalsEqual(latest.get(), signals)
        latest.set(signals)
        if (changed) onSignalsChanged()
    }

    private fun dwellFile(): File = File(deviceFiles(context), DWELL_FILE)

    private fun loadDwell(): PlaceDwellState {
        val file = dwellFile()
        if (!file.exists()) return PlaceDwellState()
        return runCatching { PlaceDwellState.decode(file.readText()) }.getOrDefault(PlaceDwellState())
    }

    private fun saveDwell(state: PlaceDwellState) {
        runCatching { dwellFile().writeText(state.encode()) }
    }

    companion object {
        private const val TAG = "LockinLocationWatch"
        private const val DWELL_FILE = "place-dwell.txt"
        private const val MIN_TIME_MS = 30_000L
        private const val MIN_DISTANCE_METERS = 25f
        private const val DWELL_TICK_MS = 60_000L

        fun hasLocationPermission(context: Context): Boolean {
            val fine = context.checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) ==
                PackageManager.PERMISSION_GRANTED
            val coarse = context.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) ==
                PackageManager.PERMISSION_GRANTED
            return fine || coarse
        }

        private fun pickProvider(mgr: LocationManager): String? = when {
            runCatching { mgr.isProviderEnabled(LocationManager.GPS_PROVIDER) }.getOrDefault(false) ->
                LocationManager.GPS_PROVIDER
            runCatching { mgr.isProviderEnabled(LocationManager.NETWORK_PROVIDER) }.getOrDefault(false) ->
                LocationManager.NETWORK_PROVIDER
            else -> null
        }

        @SuppressLint("MissingPermission")
        fun bestLastKnownLocation(context: Context): Location? {
            if (!hasLocationPermission(context)) return null
            val mgr = context.getSystemService(LocationManager::class.java) ?: return null
            val candidates = listOf(
                LocationManager.GPS_PROVIDER,
                LocationManager.NETWORK_PROVIDER,
                LocationManager.PASSIVE_PROVIDER,
            ).mapNotNull { provider ->
                runCatching { mgr.getLastKnownLocation(provider) }.getOrNull()
            }
            return candidates.maxByOrNull { it.time }
        }
    }
}

internal fun signalsEqual(a: List<SignalValue>, b: List<SignalValue>): Boolean {
    if (a.size != b.size) return false
    for (i in a.indices) {
        val x = a[i]
        val y = b[i]
        if (x.extensionId != y.extensionId || x.signalId != y.signalId || x.key != y.key || x.value != y.value) {
            return false
        }
    }
    return true
}
