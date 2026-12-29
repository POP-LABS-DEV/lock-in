package dev.lockin.enforcer

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.location.Location
import android.location.LocationListener
import android.location.LocationManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.SignalValue
import java.util.concurrent.atomic.AtomicReference

/**
 * LocationManager GPS speed watch for [DRIVING_EXTENSION_ID].
 *
 * Observe-only: no location FGS notification. Detection still runs via
 * [requestLocationUpdates]; OS may throttle when backgrounded. Rich logs go to
 * [DrivingObserveLog] for post-drive review.
 *
 * TODO(play-services): optional Fused Location + Activity Recognition behind a settings stub.
 * Distracted signals stay at 0 / false until that product is built.
 */
object DrivingWatch {
    private const val TAG = "LockinDrivingWatch"
    private const val FAST_MS = 1_000L
    private const val SLOW_MS = 15_000L
    private const val STATIONARY_NETWORK_MS = 60_000L
    private const val STATIONARY_GPS_FALLBACK_MS = 120_000L
    private const val STATIONARY_MIN_DISTANCE_M = 50f
    private const val STATIONARY_FIXES_THRESHOLD = 4
    private const val STATIONARY_SPEED_KMH = 3.0
    private const val WAKE_SPEED_KMH = 8.0
    private const val WAKE_DISPLACEMENT_M = 50f

    private val latest = AtomicReference<List<SignalValue>>(emptyList())
    private val stateRef = AtomicReference(DrivingHoldState())
    private val main by lazy { Handler(Looper.getMainLooper()) }
    @Volatile private var appContext: Context? = null
    @Volatile private var active = false
    @Volatile private var settings = DrivingSettings()
    @Volatile private var lastTickElapsed = 0L
    @Volatile private var lastWarnAtMs = 0L
    @Volatile private var lastProvider: String? = null
    @Volatile private var stationaryFixes = 0
    @Volatile private var stationaryMode = false
    @Volatile private var stationaryAnchorLat = Double.NaN
    @Volatile private var stationaryAnchorLon = Double.NaN
    private var limits: DrivingLimits? = null
    private var liveLookup: ((Double, Double, Float?) -> Unit)? = null

    private val listener = object : LocationListener {
        override fun onLocationChanged(location: Location) {
            onFix(location)
        }

        override fun onProviderEnabled(provider: String) {
            DrivingObserveLog.line("lifecycle provider_enabled=$provider")
        }

        override fun onProviderDisabled(provider: String) {
            DrivingObserveLog.line("lifecycle provider_disabled=$provider → fail_open")
            emitFailOpen()
        }

        @Deprecated("Required on older API levels")
        override fun onStatusChanged(provider: String?, status: Int, extras: Bundle?) {}
    }

    fun current(): List<SignalValue> = latest.get()

    fun coolS(): Int = settings.coolS

    fun lastWarnAtMs(): Long = lastWarnAtMs

    fun markWarned(nowMs: Long) {
        lastWarnAtMs = nowMs
    }

    fun setLiveLookup(lookup: ((Double, Double, Float?) -> Unit)?) {
        liveLookup = lookup
    }

    fun refresh(context: Context) {
        val app = context.applicationContext
        appContext = app
        DrivingObserveLog.bind(app)
        if (limits == null) limits = DrivingLimits(app)
        val bundle = runCatching { PolicyBundleFile.readParsed(app) }.getOrNull()
        if (bundle == null || !drivingInstalled(bundle)) {
            DrivingObserveLog.line("lifecycle refresh → stop (extension off or no bundle)")
            stop()
            return
        }
        settings = drivingSettings(bundle)
        limits?.ensurePack(settings.packId)
        DrivingObserveLog.line(
            "lifecycle refresh pack=${settings.packId.ifEmpty { "-" }} " +
                "cap=${settings.capKmh} grace=${settings.graceKmh} " +
                "trip_on=${settings.tripOnKmh} trip_off=${settings.tripOffKmh}/" +
                "${settings.tripOffMinutes}m manual=${settings.manualTrip} " +
                "passenger=${settings.passengerMode} live_limits=${settings.liveLimits} " +
                "warn_hold=${settings.warnHoldS} cool=${settings.coolS}",
        )
        if (!active) start(app) else resubscribe(app)
    }

    fun stop() {
        if (!active) {
            latest.set(emptyList())
            stateRef.set(DrivingHoldState())
            return
        }
        DrivingObserveLog.line("lifecycle stop")
        active = false
        val ctx = appContext
        if (ctx != null) {
            main.post {
                runCatching {
                    ctx.getSystemService(LocationManager::class.java)
                        ?.removeUpdates(listener)
                }
            }
        }
        latest.set(emptyList())
        stateRef.set(DrivingHoldState())
        lastProvider = null
        stationaryFixes = 0
        stationaryMode = false
        stationaryAnchorLat = Double.NaN
        stationaryAnchorLon = Double.NaN
    }

    @SuppressLint("MissingPermission")
    private fun start(context: Context) {
        active = true
        stationaryFixes = 0
        stationaryMode = false
        stationaryAnchorLat = Double.NaN
        stationaryAnchorLon = Double.NaN
        lastTickElapsed = SystemClock.elapsedRealtime()
        DrivingObserveLog.line("lifecycle start (no FGS — observe-only)")
        main.post { resubscribe(context) }
    }

    @SuppressLint("MissingPermission")
    private fun resubscribe(context: Context) {
        if (!active) return
        val mgr = context.getSystemService(LocationManager::class.java) ?: run {
            DrivingObserveLog.line("lifecycle subscribe failed reason=no_location_manager")
            return
        }
        runCatching { mgr.removeUpdates(listener) }
        if (!hasLocationPermission(context)) {
            DrivingObserveLog.line("lifecycle subscribe failed reason=no_permission → fail_open")
            emitFailOpen()
            return
        }
        val gpsEnabled = runCatching { mgr.isProviderEnabled(LocationManager.GPS_PROVIDER) }.getOrDefault(false)
        val netEnabled = runCatching { mgr.isProviderEnabled(LocationManager.NETWORK_PROVIDER) }.getOrDefault(false)
        val passiveEnabled = runCatching { mgr.isProviderEnabled(LocationManager.PASSIVE_PROVIDER) }.getOrDefault(false)
        val trip = stateRef.get().tripActive
        val manualTripActive = settings.manualTrip > 0
        val useStationaryDuty = !trip && !manualTripActive && stationaryMode
        val provider = when {
            useStationaryDuty && netEnabled -> LocationManager.NETWORK_PROVIDER
            gpsEnabled -> LocationManager.GPS_PROVIDER
            netEnabled -> LocationManager.NETWORK_PROVIDER
            else -> null
        }
        if (provider == null) {
            DrivingObserveLog.line("lifecycle subscribe failed reason=no_provider → fail_open")
            emitFailOpen()
            return
        }
        val interval = when {
            trip -> FAST_MS
            useStationaryDuty && provider == LocationManager.NETWORK_PROVIDER -> STATIONARY_NETWORK_MS
            useStationaryDuty -> STATIONARY_GPS_FALLBACK_MS
            else -> SLOW_MS
        }
        val minDist = if (useStationaryDuty) STATIONARY_MIN_DISTANCE_M else 0f
        lastProvider = provider
        runCatching {
            mgr.requestLocationUpdates(provider, interval, minDist, listener, Looper.getMainLooper())
            if (useStationaryDuty && passiveEnabled && provider != LocationManager.PASSIVE_PROVIDER) {
                runCatching {
                    mgr.requestLocationUpdates(
                        LocationManager.PASSIVE_PROVIDER,
                        SLOW_MS,
                        0f,
                        listener,
                        Looper.getMainLooper(),
                    )
                }
            }
            DrivingObserveLog.line(
                "lifecycle subscribe provider=$provider interval_ms=$interval min_dist_m=$minDist " +
                    "stationary=$useStationaryDuty trip=$trip",
            )
            if (!useStationaryDuty) {
                mgr.getLastKnownLocation(provider)?.let { onFix(it) }
            }
        }.onFailure { err ->
            Log.w(TAG, "subscribe failed", err)
            DrivingObserveLog.line("lifecycle subscribe failed reason=${err.javaClass.simpleName}")
            emitFailOpen()
        }
    }

    private fun onFix(location: Location) {
        val cpuStart = PowerLedger.safeThreadCpuNanos()
        val nowElapsed = SystemClock.elapsedRealtime()
        val dtS = if (lastTickElapsed == 0L) {
            1
        } else {
            ((nowElapsed - lastTickElapsed) / 1000L).toInt().coerceAtLeast(0)
        }
        lastTickElapsed = nowElapsed
        val wasStationaryMode = stationaryMode
        try {
            val ageMs = if (Build.VERSION.SDK_INT >= 33) {
                SystemClock.elapsedRealtime() - location.elapsedRealtimeMillis
            } else {
                System.currentTimeMillis() - location.time
            }.coerceAtLeast(0L)
            val speedAcc = if (Build.VERSION.SDK_INT >= 26 && location.hasSpeedAccuracy()) {
                location.speedAccuracyMetersPerSecond
            } else {
                null
            }
            val speedKmh = if (location.hasSpeed()) location.speed * 3.6 else 0.0
            val bearing = if (location.hasBearing()) location.bearing else null
            val fix = DrivingFix(
                speedKmh = speedKmh,
                accuracyM = if (location.hasAccuracy()) location.accuracy else 999f,
                speedAccuracyMps = speedAcc,
                ageMs = ageMs,
                hasSpeed = location.hasSpeed(),
                latitude = location.latitude,
                longitude = location.longitude,
                bearingDeg = bearing,
            )
            val trusted = fixTrusted(fix)
            val lat = location.latitude
            val lon = location.longitude
            val displacementM = if (!stationaryAnchorLat.isNaN() && !stationaryAnchorLon.isNaN()) {
                val results = FloatArray(1)
                Location.distanceBetween(stationaryAnchorLat, stationaryAnchorLon, lat, lon, results)
                results[0]
            } else {
                0f
            }
            if (stationaryMode) {
                if (speedKmh >= WAKE_SPEED_KMH || displacementM >= WAKE_DISPLACEMENT_M || settings.manualTrip > 0) {
                    stationaryMode = false
                    stationaryFixes = 0
                    stationaryAnchorLat = Double.NaN
                    stationaryAnchorLon = Double.NaN
                    appContext?.let { resubscribe(it) }
                }
            } else if (!stateRef.get().tripActive && settings.manualTrip == 0) {
                if (speedKmh < STATIONARY_SPEED_KMH && displacementM < WAKE_DISPLACEMENT_M) {
                    if (stationaryFixes == 0) {
                        stationaryAnchorLat = lat
                        stationaryAnchorLon = lon
                    }
                    stationaryFixes += 1
                    if (stationaryFixes >= STATIONARY_FIXES_THRESHOLD) {
                        stationaryMode = true
                        appContext?.let { resubscribe(it) }
                    }
                } else {
                    stationaryFixes = 0
                    stationaryAnchorLat = lat
                    stationaryAnchorLon = lon
                }
            } else {
                stationaryFixes = 0
            }

            var limitSource = "miss"
            var limit: Int? = limits?.offlineLimit(lat, lon, bearing)
            if (limit != null) {
                limitSource = "offline"
            } else {
                limit = limits?.liveCached(lat, lon)
                if (limit != null) {
                    limitSource = "live_cache"
                } else if (settings.liveLimits && !stationaryMode) {
                    liveLookup?.invoke(lat, lon, bearing)
                    limitSource = "live_lookup_requested"
                }
            }
            DrivingObserveLog.line(
                "fix provider=${location.provider ?: lastProvider ?: "?"} lat=${fmtCoord(lat)} lon=${fmtCoord(lon)} " +
                    "age_ms=$ageMs accuracy_m=${fmt1(fix.accuracyM)} " +
                    "speed_acc_mps=${speedAcc?.let { fmt1(it) } ?: "-"} " +
                    "raw_kmh=${fmt1(speedKmh.toFloat())} has_speed=${fix.hasSpeed} " +
                    "trusted=$trusted bearing=${bearing?.let { fmt1(it) } ?: "-"} " +
                    "limit_src=$limitSource limit_kmh=${limit ?: "-"} dt_s=$dtS stationary=$stationaryMode",
            )
            applyTick(fix, limit, dtS, limitSource)
            val ctx = appContext
            DrivingWarn.onSignalsMaybe(ctx, settings)
        } finally {
            PowerLedger.record(
                ResourceScopeKind.RESOURCE_SCOPE_KIND_EXTENSION,
                PowerIds.EXT_DRIVING,
                (PowerLedger.safeThreadCpuNanos() - cpuStart).coerceAtLeast(50_000L),
                if (wasStationaryMode) 0L else dtS.toLong().coerceIn(1L, 30L) * 1000L,
                1L,
            )
        }
    }

    private fun emitFailOpen() {
        DrivingObserveLog.line("tick fail_open (no trusted fix)")
        applyTick(null, null, 1, "fail_open")
    }

    private fun applyTick(fix: DrivingFix?, limit: Int?, dtS: Int, limitSource: String) {
        val (next, tick) = drivingTick(settings, stateRef.get(), fix, limit, dtS)
        val wasTrip = stateRef.get().tripActive
        stateRef.set(next)
        val at = System.currentTimeMillis()
        val signals = buildSignals(tick, at)
        val changed = !signalsEqual(latest.get(), signals)
        latest.set(signals)
        val edge = when {
            !wasTrip && next.tripActive -> "enter"
            wasTrip && !next.tripActive -> "leave"
            else -> "hold"
        }
        DrivingObserveLog.line(
            "tick edge=$edge trip=${tick.tripActive} gps_ok=${tick.gpsOk} " +
                "speed_kmh=${tick.speedKmh} smoothed=${fmt1(next.smoothedSpeedKmh.toFloat())} " +
                "limit_kmh=${tick.limitKmh} limit_known=${tick.limitKnown} limit_src=$limitSource " +
                "over_cap_for_s=${tick.overCapForS} over_limit_for_s=${tick.overLimitForS} " +
                "over_limit_by_kmh=${tick.overLimitByKmh} below_trip_off_s=${tick.belowTripOffForS} " +
                "manual=${settings.manualTrip} passenger=${settings.passengerMode} dt_s=$dtS " +
                "signals_changed=$changed",
        )
        if (changed) {
            ForegroundEnforcer.reconsider()
            DrivingWarn.onSignalsMaybe(appContext, settings)
        }
        if (wasTrip != next.tripActive) {
            appContext?.let { resubscribe(it) }
        }
    }

    fun rememberLiveLimit(lat: Double, lon: Double, limitKmh: Int) {
        limits?.rememberLive(lat, lon, limitKmh)
        DrivingObserveLog.line(
            "limit live_remember lat=${fmtCoord(lat)} lon=${fmtCoord(lon)} limit_kmh=$limitKmh",
        )
    }

    private fun buildSignals(tick: DrivingTick, at: Long): List<SignalValue> = listOf(
        boolSig("gps_ok", tick.gpsOk, at),
        intSig("speed_kmh", tick.speedKmh.toLong(), at),
        boolSig("trip_active", tick.tripActive, at),
        intSig("limit_kmh", tick.limitKmh.toLong(), at),
        boolSig("limit_known", tick.limitKnown, at),
        intSig("over_cap_for_s", tick.overCapForS.toLong(), at),
        intSig("over_limit_by_kmh", tick.overLimitByKmh.toLong(), at),
        intSig("over_limit_for_s", tick.overLimitForS.toLong(), at),
        // Stub distracted product.
        intSig("distracted_for_s", 0L, at),
        boolSig("phone_interaction_while_moving", false, at),
    )

    private fun intSig(id: String, value: Long, at: Long): SignalValue =
        SignalValue.newBuilder()
            .setExtensionId(DRIVING_EXTENSION_ID)
            .setSignalId(id)
            .setObservedAtUnixMs(at)
            .setValue(Value.newBuilder().setIntValue(value).build())
            .build()

    private fun boolSig(id: String, value: Boolean, at: Long): SignalValue =
        SignalValue.newBuilder()
            .setExtensionId(DRIVING_EXTENSION_ID)
            .setSignalId(id)
            .setObservedAtUnixMs(at)
            .setValue(Value.newBuilder().setBoolValue(value).build())
            .build()

    fun hasLocationPermission(context: Context): Boolean {
        val fine = context.checkSelfPermission(Manifest.permission.ACCESS_FINE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED
        val coarse = context.checkSelfPermission(Manifest.permission.ACCESS_COARSE_LOCATION) ==
            PackageManager.PERMISSION_GRANTED
        return fine || coarse
    }

    private fun fmtCoord(v: Double): String = String.format("%.4f", v)

    private fun fmt1(v: Float): String = String.format("%.1f", v)
}
