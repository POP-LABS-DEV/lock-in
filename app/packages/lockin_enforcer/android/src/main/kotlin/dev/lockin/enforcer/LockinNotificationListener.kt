package dev.lockin.enforcer

import android.app.Notification
import android.os.SystemClock
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.commitment.v1.SensorOutage
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.NotificationSnapshot
import dev.lockin.proto.policy.v1.PackageStrike
import dev.lockin.proto.policy.v1.SelectorHit
import dev.lockin.proto.policy.v1.Verdict
import java.io.File
import java.util.TimeZone
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

/** Removes a shade notification when that package evaluates to a block. */
class LockinNotificationListener : NotificationListenerService() {
    override fun onListenerConnected() {
        activeInstance = this
        worker.execute {
            runCatching {
                CallSignalWatch.reconcileActiveNotifications(
                    this,
                    activeNotifications,
                    PolicyBundleFile.read(this),
                )
            }
        }
        sweep()
    }

    override fun onListenerDisconnected() {
        if (activeInstance === this) activeInstance = null
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        val pkg = sbn.packageName
        if (pkg == packageName || pkg == SYSTEM_UI) return
        val key = sbn.key
        val fingerprint = notificationFingerprint(sbn)
        val nowMono = SystemClock.elapsedRealtime()
        val cached = recentAllowed[key]
        if (cached != null && cached.fingerprint == fingerprint && nowMono - cached.atMonoMs < DEDUP_TTL_MS) {
            return
        }
        worker.execute {
            runCatching {
                CallSignalWatch.observeNotificationPosted(this, sbn, PolicyBundleFile.read(this))
            }
            runCatching { posted(sbn, fingerprint, nowMono) }
        }
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        recentAllowed.remove(sbn.key)
        worker.execute {
            runCatching { CallSignalWatch.observeNotificationRemoved(sbn) }
        }
    }

    internal fun sweep() {
        if (!sweepPending.compareAndSet(false, true)) return
        worker.execute {
            sweepPending.set(false)
            recentAllowed.clear()
            runCatching { sweepNow() }
        }
    }

    private fun sweepNow() {
        PowerLedger.measure(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            PowerIds.FEATURE_NOTIFICATIONS,
        ) {
            val bundle = PolicyBundleFile.read(this)
            val dropAll = dropBlockedNotifications(bundle)
            val granular = hasNotificationFlows(bundle)
            val perRule = hasDisableNotificationFlows(bundle)
            if (!dropAll && !granular && !perRule) return@measure
            val notifications = activeNotifications ?: return@measure
            if (notifications.isEmpty()) return@measure
            val env = buildEvalEnv(bundle)
            for (sbn in notifications) {
                val own = sbn.packageName == packageName
                val systemUi = sbn.packageName == SYSTEM_UI
                if (own || systemUi) continue
                if (cancelDecision(ownPackage = false, systemUi = false, dropFlag = true, block = blocked(bundle, sbn, env, dropAll, perRule, granular))) {
                    cancelNotification(sbn.key)
                }
            }
        }
    }

    private fun posted(sbn: StatusBarNotification, fingerprint: String, nowMono: Long) {
        val own = sbn.packageName == packageName
        val systemUi = sbn.packageName == SYSTEM_UI
        if (own || systemUi) return
        PowerLedger.measure(
            ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE,
            PowerIds.FEATURE_NOTIFICATIONS,
        ) {
            val bundle = PolicyBundleFile.read(this)
            val dropAll = dropBlockedNotifications(bundle)
            val granular = hasNotificationFlows(bundle)
            val perRule = hasDisableNotificationFlows(bundle)
            if (!dropAll && !granular && !perRule) return@measure
            val block = blocked(bundle, sbn, buildEvalEnv(bundle), dropAll, perRule, granular)
            if (cancelDecision(own, systemUi, dropFlag = true, block = block)) {
                recentAllowed.remove(sbn.key)
                cancelNotification(sbn.key)
            } else {
                if (recentAllowed.size >= RECENT_CACHE_CAP) recentAllowed.clear()
                recentAllowed[sbn.key] = AllowedCacheEntry(fingerprint, nowMono)
            }
        }
    }

    private data class AllowedCacheEntry(val fingerprint: String, val atMonoMs: Long)

    private fun notificationFingerprint(sbn: StatusBarNotification): String {
        val n = sbn.notification
        val extras = n?.extras
        val title = extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty()
        val text = extras?.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty()
        val conv = extras?.getCharSequence(Notification.EXTRA_CONVERSATION_TITLE)?.toString().orEmpty()
        val sub = extras?.getCharSequence(Notification.EXTRA_SUB_TEXT)?.toString().orEmpty()
        val channel = n?.channelId.orEmpty()
        val category = n?.category.orEmpty()
        return "${sbn.packageName}|$channel|$category|$title|$text|$conv|$sub"
    }

    private class EvalEnv(
        val now: Long,
        val offset: Int,
        val outages: List<SensorOutage>,
        val trusted: Long,
        val grants: List<Grant>,
        val fill: UsageFill,
        val strikes: List<PackageStrike>,
        val lockouts: List<Lockout>,
        val signals: List<SignalValue>,
    )

    private fun buildEvalEnv(bundle: ByteArray): EvalEnv {
        val now = System.currentTimeMillis()
        val offset = TimeZone.getDefault().getOffset(now) / 60_000
        val lockoutFile = File(createDeviceProtectedStorageContext().filesDir, "foreground_lockouts.pb")
        return EvalEnv(
            now = now,
            offset = offset,
            outages = SensorWatch.outages(emptyList()),
            trusted = SensorWatch.trustedUnixMs(),
            grants = evalGrants(this, now),
            fill = runCatching {
                UsageRuntime.host(this).snapshot(bundle, now, offset)
            }.getOrDefault(UsageFill(0, emptyList())),
            strikes = runCatching { StrikeRuntimeBridge.readStrikes(now) }.getOrDefault(emptyList()),
            lockouts = runCatching { ForegroundLockoutStore(lockoutFile).active(now) }.getOrDefault(emptyList()),
            signals = SignalHub.current(),
        )
    }

    private fun blocked(
        bundle: ByteArray,
        sbn: StatusBarNotification,
        env: EvalEnv,
        dropAllBlockedApps: Boolean,
        hasPerRuleDisable: Boolean,
        hasGranular: Boolean,
    ): Boolean {
        val extras = sbn.notification?.extras
        val snapshot = NotificationSnapshot.newBuilder()
            .setPackageName(sbn.packageName.orEmpty())
            .setChannelId(sbn.notification?.channelId.orEmpty())
            .setTitle(extras?.getCharSequence(Notification.EXTRA_TITLE)?.toString().orEmpty())
            .setText(extras?.getCharSequence(Notification.EXTRA_TEXT)?.toString().orEmpty())
            .setConversationTitle(
                extras?.getCharSequence(Notification.EXTRA_CONVERSATION_TITLE)?.toString().orEmpty(),
            )
            .setSubText(extras?.getCharSequence(Notification.EXTRA_SUB_TEXT)?.toString().orEmpty())
            .setCategory(sbn.notification?.category.orEmpty())
            .build()

        val includeApp = dropAllBlockedApps || hasPerRuleDisable
        val encodedEvent = runCatching {
            uniffi.lockin_ffi.notificationEvent(bundle, snapshot.toByteArray(), env.now)
        }.getOrNull()

        val rawEvent = if (encodedEvent != null) {
            if (includeApp) {
                encodedEvent
            } else {
                filterNonAppSelectors(encodedEvent) ?: return false
            }
        } else {
            if (!includeApp) return false
            val hit = SelectorHit.newBuilder()
                .setAppId(sbn.packageName)
                .setSource(HitSource.HIT_SOURCE_NOTIFICATION)
                .addSelectors(
                    SelectorRef.newBuilder()
                        .setExtensionId(APPS)
                        .setKind("app")
                        .setKey(sbn.packageName)
                        .build(),
                )
                .build()
            Event.newBuilder().setAtUnixMs(env.now).setHit(hit).build().toByteArray()
        }

        val evalContext = WindowHit.context(
            nowUnixMs = env.now,
            utcOffsetMinutes = env.offset,
            outages = env.outages,
            grants = env.grants,
            signals = env.signals,
            trustedUnixMs = env.trusted,
            dayStartsMinute = env.fill.dayStartsMinute,
            usage = env.fill.usage,
        ).toBuilder()
            .addAllStrikes(env.strikes)
            .addAllLockouts(env.lockouts)
            .build()
        val verdict = try {
            Verdict.parseFrom(
                uniffi.lockin_ffi.evaluate(
                    bundle,
                    evalContext.toByteArray(),
                    rawEvent,
                ),
            )
        } catch (error: Exception) {
            Log.w(TAG, "notification evaluate failed", error)
            return false
        }
        if (verdict.decision != Decision.DECISION_BLOCK) return false
        if (dropAllBlockedApps) return true
        if (verdictDisablesNotifications(verdict)) return true
        if (!hasGranular || encodedEvent == null) return false
        val granularOnly = filterNonAppSelectors(encodedEvent) ?: return false
        val granularVerdict = runCatching {
            Verdict.parseFrom(
                uniffi.lockin_ffi.evaluate(
                    bundle,
                    evalContext.toByteArray(),
                    granularOnly,
                ),
            )
        }.getOrNull() ?: return false
        return granularVerdict.decision == Decision.DECISION_BLOCK
    }

    private fun filterNonAppSelectors(encoded: ByteArray): ByteArray? {
        val parsed = Event.parseFrom(encoded)
        val filtered = parsed.hit.selectorsList.filter { it.kind != "app" }
        if (filtered.isEmpty()) return null
        return parsed.toBuilder()
            .setHit(parsed.hit.toBuilder().clearSelectors().addAllSelectors(filtered))
            .build()
            .toByteArray()
    }

    companion object {
        private const val TAG = "LockinNotifications"
        private const val SYSTEM_UI = "com.android.systemui"
        private const val APPS = "lockin.builtin.apps"
        private const val DEDUP_TTL_MS = 15_000L
        private const val RECENT_CACHE_CAP = 128
        private val recentAllowed = ConcurrentHashMap<String, AllowedCacheEntry>()
        private val worker = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "lockin-notifications").apply { isDaemon = true }
        }
        private val sweepPending = AtomicBoolean(false)
        @Volatile
        private var activeInstance: LockinNotificationListener? = null

        /** Re-evaluates active shade notifications after a policy or context signal change. */
        fun sweepActive() {
            activeInstance?.sweep()
        }
    }
}

internal fun cancelDecision(
    ownPackage: Boolean,
    systemUi: Boolean,
    dropFlag: Boolean,
    block: Boolean,
): Boolean {
    if (ownPackage || systemUi || !dropFlag) return false
    return block
}

internal fun dropBlockedNotifications(bundle: ByteArray): Boolean {
    val parsed = PolicyBundleFile.parseCached(bundle) ?: return false
    if (!parsed.hasApps()) return false
    return parsed.apps.dropBlockedNotifications
}

internal fun hasNotificationFlows(bundle: ByteArray): Boolean {
    val parsed = PolicyBundleFile.parseCached(bundle) ?: return false
    return parsed.flowsList.any { flow ->
        flow.enabled && flow.selectsList.any { sel ->
            sel.kind == "notif_category" || sel.kind == "notif_sender"
        }
    }
}

internal fun hasDisableNotificationFlows(bundle: ByteArray): Boolean {
    val parsed = PolicyBundleFile.parseCached(bundle) ?: return false
    return parsed.flowsList.any { flow ->
        flow.enabled && (
            flow.respond.stepsList.any { it.hasBlock() && it.block.disableNotifications } ||
                flow.punishmentsList.any { branch ->
                    branch.respond.stepsList.any { it.hasBlock() && it.block.disableNotifications }
                }
            )
    }
}

internal fun verdictDisablesNotifications(verdict: Verdict): Boolean {
    if (verdict.hasStep() && verdict.step.hasBlock() && verdict.step.block.disableNotifications) {
        return true
    }
    return verdict.secondaryStepsList.any { it.hasBlock() && it.block.disableNotifications }
}
