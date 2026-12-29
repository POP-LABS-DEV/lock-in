package dev.lockin.enforcer

import android.app.Notification
import android.content.Context
import android.media.AudioManager
import android.service.notification.StatusBarNotification
import dev.lockin.proto.builtin.v1.CallSignalPattern
import dev.lockin.proto.common.v1.Value
import dev.lockin.proto.extension.v1.ExtensionClass
import dev.lockin.proto.extension.v1.ExtensionPack
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.sync.v1.PolicyBundle
import java.util.TimeZone
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit

/**
 * Generic, pack-driven background and active voice/video call detector (e.g. Discord calls).
 *
 * Strictly emits [SignalValue] facts into [SignalHub] (`in_call`, `call_minutes_today`,
 * `call_session_minutes`, `call_target`) — enforcement actions remain 100% up to user flows.
 */
object CallSignalWatch {
    private const val PREFS_NAME = "lockin_call_signals"
    private const val TICK_SECONDS = 15L
    private const val WEB_EXPIRY_MS = 30_000L

    private data class PackProbe(
        val extensionId: String,
        val packageIds: Set<String>,
        val pattern: CallSignalPattern,
    )

    private data class CallState(
        var active: Boolean = false,
        var target: String = "",
        var dayIndex: Long = Long.MIN_VALUE,
        var minutesToday: Double = 0.0,
        var sessionMinutes: Double = 0.0,
        var lastTickMs: Long = 0L,
        var activeNotifKeys: MutableSet<String> = mutableSetOf(),
        var foregroundActiveUntilMs: Long = 0L,
        var webActiveUntilMs: Long = 0L,
    )

    @Volatile
    private var appContext: Context? = null

    @Volatile
    private var cachedRevision: Long = Long.MIN_VALUE

    @Volatile
    private var cachedDayStartsMinute: Int = 0

    @Volatile
    private var probes: List<PackProbe> = emptyList()

    private val states = ConcurrentHashMap<String, CallState>()
    private val scheduler = Executors.newSingleThreadScheduledExecutor { r ->
        Thread(r, "lockin-call-watch").apply { isDaemon = true }
    }

    @Volatile
    private var tickFuture: ScheduledFuture<*>? = null

    @Volatile
    var onSignalUpdated: (() -> Unit)? = null

    fun init(context: Context) {
        appContext = context.applicationContext
    }

    /** Refreshes pack call-signal definitions whenever the PolicyBundle revision changes. */
    fun syncFromBundle(bundleBytes: ByteArray) {
        if (bundleBytes.isEmpty()) return
        val bundle = runCatching { PolicyBundle.parseFrom(bundleBytes) }.getOrNull() ?: return
        if (bundle.revision == cachedRevision && probes.isNotEmpty()) return
        cachedRevision = bundle.revision
        cachedDayStartsMinute = bundle.settings.dayStartsMinute
        val next = mutableListOf<PackProbe>()
        for (installed in bundle.extensionsList) {
            if (!installed.enabled || !installed.hasManifest()) continue
            val manifest = installed.manifest
            if (manifest.extensionClass != ExtensionClass.EXTENSION_CLASS_SOCIAL_APP) continue
            val pack = runCatching { ExtensionPack.parseFrom(installed.config) }.getOrNull() ?: continue
            for (pattern in pack.callSignalsList) {
                next.add(
                    PackProbe(
                        extensionId = manifest.id,
                        packageIds = pack.packageIdsList.filter { it.isNotBlank() }.toSet(),
                        pattern = pattern,
                    ),
                )
            }
        }
        probes = next
    }

    /** Observes a posted status-bar notification (works in background & with screen off). */
    fun observeNotificationPosted(context: Context, sbn: StatusBarNotification, bundleBytes: ByteArray) {
        init(context)
        syncFromBundle(bundleBytes)
        val pkg = sbn.packageName.orEmpty()
        val now = System.currentTimeMillis()
        for (probe in probes) {
            if (pkg !in probe.packageIds) continue
            val matched = notificationMatches(sbn, probe.pattern)
            val key = stateKey(probe.extensionId, probe.pattern.signalPrefix)
            synchronized(this) {
                val state = stateFor(key, now)
                if (matched) {
                    state.activeNotifKeys.add(sbn.key)
                    val title = extractNotifTarget(sbn)
                    if (title.isNotBlank()) state.target = title
                } else {
                    state.activeNotifKeys.remove(sbn.key)
                }
                recomputeActiveLocked(key, state, now)
            }
        }
    }

    /** Observes a removed status-bar notification. */
    fun observeNotificationRemoved(sbn: StatusBarNotification) {
        val pkg = sbn.packageName.orEmpty()
        val now = System.currentTimeMillis()
        for (probe in probes) {
            if (pkg !in probe.packageIds) continue
            val key = stateKey(probe.extensionId, probe.pattern.signalPrefix)
            synchronized(this) {
                val state = stateFor(key, now)
                if (state.activeNotifKeys.remove(sbn.key)) {
                    recomputeActiveLocked(key, state, now)
                }
            }
        }
    }

    /** Reconciles active ongoing notifications when NotificationListener connects. */
    fun reconcileActiveNotifications(context: Context, active: Array<StatusBarNotification>?, bundleBytes: ByteArray) {
        init(context)
        syncFromBundle(bundleBytes)
        val now = System.currentTimeMillis()
        synchronized(this) {
            for (probe in probes) {
                val key = stateKey(probe.extensionId, probe.pattern.signalPrefix)
                val state = stateFor(key, now)
                state.activeNotifKeys.clear()
                active?.forEach { sbn ->
                    if (sbn.packageName in probe.packageIds && notificationMatches(sbn, probe.pattern)) {
                        state.activeNotifKeys.add(sbn.key)
                        val target = extractNotifTarget(sbn)
                        if (target.isNotBlank()) state.target = target
                    }
                }
                recomputeActiveLocked(key, state, now)
            }
        }
    }

    /** Observes foreground window nodes for active in-app call screens/bars. */
    internal fun observeForeground(packageName: String, nodes: List<CapturedNode>, nowMs: Long) {
        val matching = probes.filter { packageName in it.packageIds }
        if (matching.isEmpty()) return
        for (probe in matching) {
            val activeNow = foregroundMatches(nodes, probe.pattern)
            val target = extractForegroundTarget(nodes, probe.pattern)
            val key = stateKey(probe.extensionId, probe.pattern.signalPrefix)
            synchronized(this) {
                val state = stateFor(key, nowMs)
                if (activeNow) {
                    state.foregroundActiveUntilMs = nowMs + 20_000L
                    if (target.isNotBlank()) state.target = target
                } else {
                    state.foregroundActiveUntilMs = 0L
                }
                recomputeActiveLocked(key, state, nowMs)
            }
        }
    }

    /** Observes a browser extension AppSignalReport (e.g. Discord Web voice call). */
    fun observeWebSignal(
        context: Context,
        extensionId: String,
        signalPrefix: String,
        active: Boolean,
        target: String,
        elapsedMs: Long,
        atUnixMs: Long,
    ) {
        init(context)
        if (extensionId.isBlank()) return
        val now = maxOf(atUnixMs, System.currentTimeMillis())
        val key = stateKey(extensionId, signalPrefix)
        synchronized(this) {
            val state = stateFor(key, now)
            if (active) {
                state.webActiveUntilMs = now + WEB_EXPIRY_MS
                if (target.isNotBlank()) state.target = target
                if (elapsedMs > 0 && !state.active) {
                    val deltaMin = elapsedMs.coerceAtMost(60_000L) / 60_000.0
                    state.minutesToday += deltaMin
                    state.sessionMinutes += deltaMin
                    persistMinutesLocked(key, state)
                }
            } else {
                state.webActiveUntilMs = 0L
            }
            recomputeActiveLocked(key, state, now)
        }
    }

    /** Current live signals exposed to [SignalHub]. */
    fun current(nowMs: Long = System.currentTimeMillis()): List<SignalValue> {
        val out = mutableListOf<SignalValue>()
        synchronized(this) {
            for ((key, state) in states) {
                val parts = key.split('|', limit = 2)
                val extId = parts[0]
                val prefix = parts.getOrElse(1) { "" }
                advanceLocked(key, state, nowMs)
                val isActive = isEffectivelyActive(state, nowMs)
                out.add(
                    SignalValue.newBuilder()
                        .setExtensionId(extId)
                        .setSignalId("${prefix}in_call")
                        .setValue(Value.newBuilder().setBoolValue(isActive))
                        .setObservedAtUnixMs(nowMs)
                        .build(),
                )
                out.add(
                    SignalValue.newBuilder()
                        .setExtensionId(extId)
                        .setSignalId("${prefix}call_minutes_today")
                        .setValue(Value.newBuilder().setDoubleValue(state.minutesToday))
                        .setObservedAtUnixMs(nowMs)
                        .build(),
                )
                out.add(
                    SignalValue.newBuilder()
                        .setExtensionId(extId)
                        .setSignalId("${prefix}call_session_minutes")
                        .setValue(Value.newBuilder().setDoubleValue(if (isActive) state.sessionMinutes else 0.0))
                        .setObservedAtUnixMs(nowMs)
                        .build(),
                )
                if (isActive && state.target.isNotBlank()) {
                    out.add(
                        SignalValue.newBuilder()
                            .setExtensionId(extId)
                            .setSignalId("${prefix}call_target")
                            .setValue(Value.newBuilder().setStringValue(state.target))
                            .setObservedAtUnixMs(nowMs)
                            .build(),
                    )
                }
            }
        }
        return out
    }

    internal fun resetForTest() {
        synchronized(this) {
            states.clear()
            probes = emptyList()
            cachedRevision = Long.MIN_VALUE
            tickFuture?.cancel(false)
            tickFuture = null
        }
    }

    private fun notificationMatches(sbn: StatusBarNotification, pattern: CallSignalPattern): Boolean {
        val notif = sbn.notification ?: return false
        if (pattern.ongoingOnly && !sbn.isOngoing && (notif.flags and Notification.FLAG_ONGOING_EVENT) == 0) {
            return false
        }
        val channelId = notif.channelId.orEmpty()
        if (channelId.isNotEmpty() &&
            pattern.notificationChannelIdsList.any { it.equals(channelId, ignoreCase = true) }
        ) {
            return true
        }
        val extras = notif.extras
        val combined = buildString {
            append(extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty())
            append(' ')
            append(extras?.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty())
            append(' ')
            append(extras?.getCharSequence(Notification.EXTRA_SUB_TEXT)?.toString().orEmpty())
        }
        if (pattern.notificationTextContainsList.any { phrase ->
                phrase.isNotBlank() && combined.contains(phrase, ignoreCase = true)
            }
        ) {
            return true
        }
        // Fallback: ongoing call-category notification while device audio is in communication mode.
        if (notif.category == Notification.CATEGORY_CALL && sbn.isOngoing && isInCommunicationAudio()) {
            return true
        }
        return false
    }

    private fun isInCommunicationAudio(): Boolean {
        val ctx = appContext ?: return false
        val am = ctx.getSystemService(AudioManager::class.java) ?: return false
        return am.mode == AudioManager.MODE_IN_COMMUNICATION || am.mode == AudioManager.MODE_IN_CALL
    }

    private fun extractNotifTarget(sbn: StatusBarNotification): String {
        val extras = sbn.notification?.extras ?: return ""
        return extras.getCharSequence(Notification.EXTRA_CONVERSATION_TITLE)?.toString()?.trim()
            ?.takeIf { it.isNotEmpty() }
            ?: extras.getCharSequence(Notification.EXTRA_TITLE)?.toString()?.trim().orEmpty()
    }

    private fun foregroundMatches(nodes: List<CapturedNode>, pattern: CallSignalPattern): Boolean {
        val hasId = pattern.foregroundViewIdsList.any { it.isNotBlank() }
        val hasText = pattern.foregroundTextContainsList.any { it.isNotBlank() }
        if (!hasId && !hasText) return false
        return nodes.any { node ->
            if (!node.visibleToUser) return false
            (hasId && pattern.foregroundViewIdsList.any { it.isNotBlank() && node.viewId == it }) ||
                (hasText && pattern.foregroundTextContainsList.any { phrase ->
                    phrase.isNotBlank() &&
                        (node.text.contains(phrase, ignoreCase = true) ||
                            node.contentDesc.contains(phrase, ignoreCase = true))
                })
        }
    }

    private fun extractForegroundTarget(nodes: List<CapturedNode>, pattern: CallSignalPattern): String {
        if (pattern.targetViewIdsList.isEmpty()) return ""
        for (node in nodes) {
            if (!node.visibleToUser) continue
            if (pattern.targetViewIdsList.any { it.isNotBlank() && node.viewId == it }) {
                val candidate = node.text.trim().ifEmpty { node.contentDesc.trim() }
                if (candidate.isNotEmpty()) return candidate
            }
        }
        return ""
    }

    private fun stateKey(extId: String, prefix: String): String = "$extId|$prefix"

    private fun stateFor(key: String, nowMs: Long): CallState =
        states.computeIfAbsent(key) {
            val today = dayIndex(nowMs)
            val saved = loadPersistedMinutes(key, today)
            CallState(dayIndex = today, minutesToday = saved, lastTickMs = nowMs)
        }

    private fun isEffectivelyActive(state: CallState, nowMs: Long): Boolean =
        state.activeNotifKeys.isNotEmpty() ||
            state.foregroundActiveUntilMs > nowMs ||
            state.webActiveUntilMs > nowMs

    private fun recomputeActiveLocked(key: String, state: CallState, nowMs: Long) {
        advanceLocked(key, state, nowMs)
        val nextActive = isEffectivelyActive(state, nowMs)
        val changed = nextActive != state.active
        state.active = nextActive
        if (!nextActive) {
            state.sessionMinutes = 0.0
            state.target = ""
        }
        state.lastTickMs = nowMs
        ensureTickerLocked()
        if (changed) {
            onSignalUpdated?.invoke()
        }
    }

    private fun advanceLocked(key: String, state: CallState, nowMs: Long) {
        val today = dayIndex(nowMs)
        if (state.dayIndex != today) {
            state.dayIndex = today
            state.minutesToday = loadPersistedMinutes(key, today)
        }
        val wasActive = state.active
        val nowActive = isEffectivelyActive(state, nowMs)
        if (wasActive && state.lastTickMs > 0L && nowMs > state.lastTickMs) {
            val deltaMs = (nowMs - state.lastTickMs).coerceAtMost(120_000L)
            val deltaMin = deltaMs / 60_000.0
            state.minutesToday += deltaMin
            state.sessionMinutes += deltaMin
            persistMinutesLocked(key, state)
        }
        state.active = nowActive
        if (!nowActive) {
            state.sessionMinutes = 0.0
        }
        state.lastTickMs = nowMs
    }

    private fun ensureTickerLocked() {
        val anyActive = states.values.any { it.active }
        if (anyActive && tickFuture == null) {
            tickFuture = scheduler.scheduleAtFixedRate(
                {
                    val now = System.currentTimeMillis()
                    var stillAny = false
                    synchronized(this@CallSignalWatch) {
                        for ((key, state) in states) {
                            advanceLocked(key, state, now)
                            if (state.active) stillAny = true
                        }
                        if (!stillAny) {
                            tickFuture?.cancel(false)
                            tickFuture = null
                        }
                    }
                    onSignalUpdated?.invoke()
                },
                TICK_SECONDS,
                TICK_SECONDS,
                TimeUnit.SECONDS,
            )
        } else if (!anyActive && tickFuture != null) {
            tickFuture?.cancel(false)
            tickFuture = null
        }
    }

    private fun dayIndex(tsMs: Long): Long {
        val offsetMin = TimeZone.getDefault().getOffset(tsMs) / 60_000L
        val localMin = (tsMs / 60_000L) + offsetMin - cachedDayStartsMinute
        return Math.floorDiv(localMin, 1_440L)
    }

    private fun loadPersistedMinutes(key: String, dayIndex: Long): Double {
        val ctx = appContext ?: return 0.0
        return runCatching {
            val prefs = ctx.createDeviceProtectedStorageContext()
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            if (prefs.getLong("$key.day", Long.MIN_VALUE) == dayIndex) {
                java.lang.Double.longBitsToDouble(prefs.getLong("$key.min", 0L))
            } else {
                0.0
            }
        }.getOrDefault(0.0)
    }

    private fun persistMinutesLocked(key: String, state: CallState) {
        val ctx = appContext ?: return
        runCatching {
            val prefs = ctx.createDeviceProtectedStorageContext()
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            prefs.edit()
                .putLong("$key.day", state.dayIndex)
                .putLong("$key.min", java.lang.Double.doubleToRawLongBits(state.minutesToday))
                .apply()
        }
    }
}
