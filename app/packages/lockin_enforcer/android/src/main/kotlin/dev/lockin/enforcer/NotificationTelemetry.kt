package dev.lockin.enforcer

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.SystemClock
import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.enforcer.power.LocalPowerPrefsStore
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ActivityLog
import dev.lockin.proto.activity.v1.BlockRecord
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.commitment.v1.Sensor
import dev.lockin.proto.network.v1.UidByteCounts
import dev.lockin.proto.night.v1.NightStatus
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.ProfileKind
import dev.lockin.proto.sync.v1.PolicyBundle
import java.util.TimeZone
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import uniffi.lockin_ffi.netActiveId
import uniffi.lockin_ffi.netLastDns
import uniffi.lockin_ffi.netUidCounts
import uniffi.lockin_ffi.nightStatus

/** Snapshot the dense notification HUD renders. Stock-only; no extension fields. */
internal data class NotificationTelemetry(
    val levelTitle: String = "Lock-In",
    val networkStatus: String = "Unknown",
    val upstreamLabel: String = "",
    val blocksToday: Int = 0,
    val appBlocksToday: Int = 0,
    val webBlocksToday: Int = 0,
    val screenMsToday: Long = 0L,
    val screenMsAvg7d: Long = 0L,
    val allowedBytes: Long = 0L,
    val droppedBytes: Long = 0L,
    val rulesEnabled: Int = 0,
    val tampersToday: Int = 0,
    val healthyGuards: Int = GUARD_TOTAL,
    val vpnDown: Boolean = false,
    val a11yDown: Boolean = false,
    val visDown: Boolean = false,
    val extDown: Boolean = false,
    val notifDown: Boolean = false,
    val clockDown: Boolean = false,
    val passEndsAtUnixMs: Long = 0L,
    val loweringEligibleAtUnixMs: Long = 0L,
    val sessionStartedElapsedMs: Long = 0L,
    val bedtimeMinute: Int = -1,
    val bedtimeInMs: Long = 0L,
    val profileLabel: String = "",
    val lastEvent: String = "",
    val lastEventAtUnixMs: Long = 0L,
    val tone: Tone = Tone.Ok,
) {
    enum class Tone { Ok, Accent, Danger }

    companion object {
        const val GUARD_TOTAL = 6
    }
}

/** Builds and refreshes [NotificationTelemetry] for the shared notification slot. */
internal object NotificationTelemetryStore {
    private val scheduleLock = Any()
    private val worker by lazy {
        Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "lockin-notif-hud").apply { isDaemon = true }
        }
    }
    private var pendingRefresh: ScheduledFuture<*>? = null
    private val screenWatching = AtomicBoolean(false)
    @Volatile
    private var cached = NotificationTelemetry()
    @Volatile
    private var networkStatusOverride = ""
    @Volatile
    private var sessionStartedElapsedMs = 0L
    @Volatile private var appContext: Context? = null

    fun current(): NotificationTelemetry {
        // A slow collection must never revert a newer VPN transition or session.
        val snapshot = cached
        val status = networkStatusOverride.ifBlank { snapshot.networkStatus }
        val started = sessionStartedElapsedMs
        if (snapshot.networkStatus == status && snapshot.sessionStartedElapsedMs == started) return snapshot
        return snapshot.copy(networkStatus = status, sessionStartedElapsedMs = started)
    }

    fun noteNetworkStatus(status: String) {
        networkStatusOverride = status
    }

    fun noteSessionStart() {
        sessionStartedElapsedMs = SystemClock.elapsedRealtime()
    }

    fun ensureScreenWatch(context: Context) {
        if (!screenWatching.compareAndSet(false, true)) return
        val app = context.applicationContext
        appContext = app
        app.registerReceiver(ScreenOnReceiver, IntentFilter(Intent.ACTION_SCREEN_ON))
    }

    fun requestRefresh(context: Context? = appContext) {
        val app = context?.applicationContext ?: return
        appContext = app
        ensureScreenWatch(app)
        synchronized(scheduleLock) {
            // Keep the first deadline: bursts must not fill the delayed queue or
            // postpone telemetry indefinitely. Allow one follow-up during a read.
            if (pendingRefresh != null) return
            pendingRefresh = worker.schedule(
                {
                    synchronized(scheduleLock) { pendingRefresh = null }
                    PowerLedger.measure(
                        ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
                        PowerIds.FEATURE_NOTIFICATIONS,
                    ) {
                        runCatching {
                            prime(app)
                            LockinNotificationHub.repaint(app)
                        }
                    }
                },
                LocalPowerPrefsStore.hudDebounceMs(),
                TimeUnit.MILLISECONDS,
            )
        }
    }

    /** Refresh the cache without posting. Safe to call off the main thread. */
    fun prime(context: Context) {
        val app = context.applicationContext
        appContext = app
        ensureScreenWatch(app)
        cached = collect(app)
    }

    fun refreshNow(context: Context? = appContext) {
        val app = context?.applicationContext ?: return
        prime(app)
        LockinNotificationHub.repaint(app)
    }

    internal fun collect(
        context: Context,
        nowUnixMs: Long = System.currentTimeMillis(),
    ): NotificationTelemetry {
        val files = deviceFiles(context)
        val bundle = readBundle(context)
        val log = ActivityLogFile.read(files)
        val offset = TimeZone.getDefault().getOffset(nowUnixMs) / 60_000
        val dayStarts = bundle?.settings?.dayStartsMinute ?: 0
        val today = UsageClock.epoch(nowUnixMs, offset, dayStarts)
        val blocks = log.blocksList.filter {
            UsageClock.epoch(it.atUnixMs, offset, dayStarts) == today
        }
        val webBlocks = blocks.count { it.isWebBlock() }
        val appBlocks = blocks.size - webBlocks
        val outages = SensorWatch.outages(emptyList()).map { it.sensor }.toSet()
        val vpnDown = Sensor.SENSOR_VPN in outages
        val a11yDown = Sensor.SENSOR_ACCESSIBILITY in outages
        val visDown = Sensor.SENSOR_SCREEN_WATCH in outages || Sensor.SENSOR_DETECTION_MODEL in outages
        val extDown = Sensor.SENSOR_BROWSER_EXTENSION in outages
        val notifDown = Sensor.SENSOR_NOTIFICATION_LISTENER in outages
        val clockDown = Sensor.SENSOR_CLOCK in outages
        val downs = listOf(vpnDown, a11yDown, visDown, extDown, notifDown, clockDown)
        val healthy = downs.count { !it }
        val passEnd = NightGrants.nextEnd(context, nowUnixMs) ?: 0L
        val loweringAt = if (bundle?.hasCommitment() == true && bundle.commitment.hasPending()) {
            bundle.commitment.pending.eligibleAtUnixMs
        } else {
            0L
        }
        val bedtime = nextBedtime(files.absolutePath, nowUnixMs, offset)
        val (allowed, dropped) = byteCounts()
        val status = networkStatusOverride.ifBlank {
            if (vpnDown) "Networking inactive" else "Unknown"
        }
        val (event, eventAt) = lastEvent(log, nowUnixMs)
        val tampers = if (log.hasInsights()) {
            log.insights.daysList.firstOrNull { it.epochDay == today }?.tamper ?: 0
        } else {
            0
        }
        val tone = when {
            vpnDown || a11yDown || tampers > 0 || healthy < NotificationTelemetry.GUARD_TOTAL ->
                NotificationTelemetry.Tone.Danger
            passEnd > nowUnixMs || loweringAt > nowUnixMs -> NotificationTelemetry.Tone.Accent
            else -> NotificationTelemetry.Tone.Ok
        }
        return NotificationTelemetry(
            levelTitle = levelTitle(bundle),
            networkStatus = status,
            upstreamLabel = activeUpstream(bundle),
            blocksToday = blocks.size,
            appBlocksToday = appBlocks.coerceAtLeast(0),
            webBlocksToday = webBlocks,
            screenMsToday = screenMsForDay(log, today, nowUnixMs, offset, dayStarts),
            screenMsAvg7d = averageScreenMs(log, today, offset, dayStarts),
            allowedBytes = allowed,
            droppedBytes = dropped,
            rulesEnabled = bundle?.flowsList?.count { it.enabled } ?: 0,
            tampersToday = tampers,
            healthyGuards = healthy,
            vpnDown = vpnDown,
            a11yDown = a11yDown,
            visDown = visDown,
            extDown = extDown,
            notifDown = notifDown,
            clockDown = clockDown,
            passEndsAtUnixMs = passEnd,
            loweringEligibleAtUnixMs = loweringAt,
            sessionStartedElapsedMs = sessionStartedElapsedMs,
            bedtimeMinute = bedtime?.first ?: -1,
            bedtimeInMs = bedtime?.second ?: 0L,
            profileLabel = activeProfileLabel(bundle),
            lastEvent = event,
            lastEventAtUnixMs = eventAt,
            tone = tone,
        )
    }

    private fun BlockRecord.isWebBlock(): Boolean =
        source == HitSource.HIT_SOURCE_NETWORK || source == HitSource.HIT_SOURCE_BROWSER

    private fun readBundle(context: Context): PolicyBundle? =
        PolicyBundleFile.readParsed(context)

    private fun levelTitle(bundle: PolicyBundle?): String {
        val commitment = bundle?.commitment ?: return "Lock-In"
        val id = commitment.activeLevelId
        if (id.isEmpty()) return "Lock-In"
        return commitment.levelsList.firstOrNull { it.id == id }?.title?.ifBlank { id } ?: id
    }

    private fun activeProfileLabel(bundle: PolicyBundle?): String {
        val profiles = bundle?.profilesList.orEmpty()
            .filter { it.enabled && it.kind != ProfileKind.PROFILE_KIND_NIGHT }
        return profiles.firstOrNull { it.title.isNotBlank() }?.title.orEmpty()
    }

    private fun activeUpstream(bundle: PolicyBundle?): String {
        val activeId = try {
            netActiveId()
        } catch (_: Exception) {
            ""
        }
        if (activeId.isBlank()) return ""
        val named = bundle?.upstreamsList?.firstOrNull { it.id == activeId }?.displayName
        return named?.ifBlank { activeId } ?: activeId
    }

    private fun byteCounts(): Pair<Long, Long> =
        try {
            val counts = UidByteCounts.parseFrom(netUidCounts())
            var allowed = 0L
            var dropped = 0L
            for (row in counts.countsList) {
                allowed += row.allowedBytes
                dropped += row.droppedBytes
            }
            allowed to dropped
        } catch (_: Exception) {
            0L to 0L
        }

    private fun lastEvent(log: ActivityLog, nowUnixMs: Long): Pair<String, Long> {
        try {
            val dns = netLastDns()
            if (dns.name.isNotBlank()) return "dns: ${dns.name}" to nowUnixMs
        } catch (_: Exception) {
            // net session may be closed
        }
        val last = log.blocksList.maxByOrNull { it.atUnixMs } ?: return "" to 0L
        val label = last.appId.ifBlank { last.flowId }.ifBlank { "block" }
        return label to last.atUnixMs
    }

    private fun screenMsForDay(
        log: ActivityLog,
        day: Long,
        nowUnixMs: Long,
        offset: Int,
        dayStarts: Int,
    ): Long {
        var total = log.samplesList
            .filter { UsageClock.epoch(it.startUnixMs, offset, dayStarts) == day }
            .sumOf { it.foregroundMs }
        if (log.openPackage.isNotEmpty() && log.openSinceUnixMs > 0L) {
            val openDay = UsageClock.epoch(log.openSinceUnixMs, offset, dayStarts)
            if (openDay == day) total += (nowUnixMs - log.openSinceUnixMs).coerceAtLeast(0L)
        }
        return total
    }

    private fun averageScreenMs(
        log: ActivityLog,
        today: Long,
        offset: Int,
        dayStarts: Int,
    ): Long {
        val byDay = LongArray(7)
        for (sample in log.samplesList) {
            val day = UsageClock.epoch(sample.startUnixMs, offset, dayStarts)
            val index = (today - day).toInt()
            if (index in 0 until 7) byDay[index] += sample.foregroundMs
        }
        val prior = byDay.drop(1).filter { it > 0L }
        if (prior.isEmpty()) return 0L
        return prior.sum() / prior.size
    }

    private fun nextBedtime(
        filesDir: String,
        nowUnixMs: Long,
        offset: Int,
    ): Pair<Int, Long>? {
        val status = runCatching {
            NightStatus.parseFrom(nightStatus(filesDir, nowUnixMs, offset))
        }.getOrNull() ?: return null
        if (!status.hasOccurrence() || status.occurrence.startsAtUnixMs < nowUnixMs) return null
        val plan = if (status.devicePlan.deviceSetup.overrideSchedule) status.devicePlan else status.schedule
        return plan.lightsOutMinute to (status.occurrence.startsAtUnixMs - nowUnixMs)
    }

    private object ScreenOnReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent?) {
            if (intent?.action != Intent.ACTION_SCREEN_ON) return
            requestRefresh(context)
        }
    }
}
