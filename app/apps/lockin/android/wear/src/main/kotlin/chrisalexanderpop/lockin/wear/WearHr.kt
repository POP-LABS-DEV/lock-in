package chrisalexanderpop.lockin.wear

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.health.services.client.HealthServices
import androidx.health.services.client.MeasureCallback
import androidx.health.services.client.data.Availability
import androidx.health.services.client.data.DataPointContainer
import androidx.health.services.client.data.DataType
import androidx.health.services.client.data.DataTypeAvailability
import androidx.health.services.client.data.DeltaDataType
import dev.lockin.wear.HrFrame
import dev.lockin.wear.WearLinkClient
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.guava.await
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Live heart-rate source for one Lock-In rule.
 * Samples stay on the watch and the phone. Nothing else is synced.
 */
internal object WearHr {
    private const val TAG = "LockinWearHr"
    private const val SEND_GAP_MS = 5_000L
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val measuring = AtomicBoolean(false)
    private var callback: MeasureCallback? = null
    private var lastSentAt = 0L
    private var lastSentBpm = 0

    var bpm by mutableStateOf<Int?>(null)
        private set
    var status by mutableStateOf("Off")
        private set

    fun permitted(context: Context): Boolean {
        return runtimePermissions(context).all { name ->
            ContextCompat.checkSelfPermission(context, name) == PackageManager.PERMISSION_GRANTED
        }
    }

    fun runtimePermissions(context: Context): Array<String> {
        val names = mutableListOf(Manifest.permission.BODY_SENSORS)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            names += Manifest.permission.BODY_SENSORS_BACKGROUND
            names += Manifest.permission.POST_NOTIFICATIONS
        }
        if (Build.VERSION.SDK_INT >= 36) {
            names += "android.permission.health.READ_HEART_RATE"
        }
        return names.filter { name ->
            try {
                context.packageManager.getPermissionInfo(name, 0)
                true
            } catch (_: PackageManager.NameNotFoundException) {
                false
            }
        }.toTypedArray()
    }

    fun start(context: Context) {
        val app = context.applicationContext
        if (!permitted(app)) {
            status = "Allow heart rate"
            Log.i(TAG, "heart rate permission is missing")
            return
        }
        WearLinkClient.onStart = { start(app) }
        WearLinkClient.onStop = { stop(app) }
        WearLinkClient.start(app)
        try {
            ContextCompat.startForegroundService(app, Intent(app, HrLiveService::class.java))
        } catch (error: Exception) {
            Log.w(TAG, "heart-rate service did not start", error)
            attach(app)
        }
    }

    fun stop(context: Context) {
        val app = context.applicationContext
        app.stopService(Intent(app, HrLiveService::class.java))
        detach(app)
        status = "Off"
    }

    fun attach(context: Context) {
        val app = context.applicationContext
        if (!measuring.compareAndSet(false, true)) return
        val registered = object : MeasureCallback {
            override fun onRegistered() {
                Log.i(TAG, "live heart rate listening")
                status = "Reading"
            }

            override fun onRegistrationFailed(throwable: Throwable) {
                measuring.set(false)
                callback = null
                status = "Sensor unavailable"
                Log.w(TAG, "live heart rate did not register", throwable)
            }

            override fun onAvailabilityChanged(
                dataType: DeltaDataType<*, *>,
                availability: Availability,
            ) {
                status = when (availability) {
                    DataTypeAvailability.AVAILABLE -> "Live"
                    DataTypeAvailability.ACQUIRING -> "Reading"
                    DataTypeAvailability.UNAVAILABLE_DEVICE_OFF_BODY -> "Wear the watch"
                    else -> "Sensor off"
                }
                Log.i(TAG, "heart rate $status")
            }

            override fun onDataReceived(data: DataPointContainer) {
                val point = data.getData(DataType.HEART_RATE_BPM).lastOrNull() ?: return
                val value = point.value.roundToInt()
                if (value !in 1..250) return
                bpm = value
                status = "Live"
                Log.i(TAG, "live bpm=$value")
                send(app, value)
            }
        }
        callback = registered
        scope.launch {
            try {
                val client = HealthServices.getClient(app)
                client.passiveMonitoringClient.clearPassiveListenerServiceAsync().await()
                val capabilities = client.measureClient.getCapabilitiesAsync().await()
                if (DataType.HEART_RATE_BPM !in capabilities.supportedDataTypesMeasure) {
                    measuring.set(false)
                    callback = null
                    status = "No heart-rate sensor"
                    Log.w(TAG, "live heart rate is not supported on this watch")
                    return@launch
                }
                withContext(Dispatchers.Main) {
                    client.measureClient.registerMeasureCallback(DataType.HEART_RATE_BPM, registered)
                }
            } catch (error: Exception) {
                measuring.set(false)
                callback = null
                status = "Sensor unavailable"
                Log.w(TAG, "live heart rate did not start", error)
            }
        }
    }

    fun detach(context: Context) {
        val app = context.applicationContext
        val registered = callback ?: return
        callback = null
        measuring.set(false)
        scope.launch {
            try {
                HealthServices.getClient(app)
                    .measureClient
                    .unregisterMeasureCallbackAsync(DataType.HEART_RATE_BPM, registered)
                    .await()
                Log.i(TAG, "live heart rate stopped")
            } catch (error: Exception) {
                Log.w(TAG, "live heart rate did not stop", error)
            }
        }
    }

    fun onPassive(context: Context, data: DataPointContainer) {
        val point = data.getData(DataType.HEART_RATE_BPM).lastOrNull() ?: return
        val value = point.value.roundToInt()
        if (value !in 1..250) return
        bpm = value
        status = "Live"
        Log.i(TAG, "passive bpm=$value")
        send(context.applicationContext, value)
    }

    private fun send(context: Context, value: Int) {
        val now = System.currentTimeMillis()
        val rose = value >= lastSentBpm + 8
        if (!rose && now - lastSentAt < SEND_GAP_MS) return
        lastSentAt = now
        lastSentBpm = value
        WearLinkClient.start(context)
        WearLinkClient.sendHr(HrFrame.encode(value, HrFrame.STATUS_OK, now))
        Log.i(TAG, "sent bpm=$value")
    }
}
