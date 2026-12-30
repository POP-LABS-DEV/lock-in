package dev.lockin.enforcer

import android.content.Context
import android.content.pm.PackageManager
import android.util.Log
import dev.lockin.enforcer.power.PowerIds
import dev.lockin.enforcer.power.PowerLedger
import dev.lockin.proto.activity.v1.ResourceScopeKind
import dev.lockin.proto.network.v1.NetworkMode
import dev.lockin.proto.network.v1.NetworkPolicy
import dev.lockin.proto.sync.v1.PolicyBundle
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.netAppBlockPackagesWithContext
import uniffi.lockin_ffi.netApplyBundleWithContext
import uniffi.lockin_ffi.netSetMode
import uniffi.lockin_ffi.netSetRuleUids
import java.util.TimeZone
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

private const val TAG = "LockinVpn"

private val rulesRefreshExecutor = Executors.newSingleThreadExecutor { task ->
    Thread(task, "lockin-net-rules").apply { isDaemon = true }
}
private val rulesRefreshPending = AtomicBoolean(false)

/**
 * Builds the live [dev.lockin.proto.policy.v1.EvalContext] for VPN DNS/SNI and app-UID rule
 * evaluation so companion/context signals, local timezone schedules, grants, usage, and strikes
 * match the foreground enforcer.
 */
fun networkEvalContext(context: Context, encoded: ByteArray): ByteArray {
    val now = System.currentTimeMillis()
    val offset = TimeZone.getDefault().getOffset(now) / 60_000
    val trusted = SensorWatch.trustedUnixMs()
    val effectiveAt = if (SensorWatch.dateTimeLocked() && trusted != 0L) trusted else now
    val outages = runCatching { SensorWatch.outages(emptyList()) }.getOrDefault(emptyList())
    val grants = evalGrants(context, effectiveAt)
    val signals = runCatching { SignalHub.current() }.getOrDefault(emptyList())
    val fill = runCatching {
        UsageRuntime.host(context).snapshot(encoded, now, offset)
    }.getOrDefault(UsageFill(0, emptyList()))
    val strikes = runCatching { StrikeRuntimeBridge.readStrikes(now) }.getOrDefault(emptyList())
    return WindowHit.context(
        nowUnixMs = now,
        utcOffsetMinutes = offset,
        outages = outages,
        grants = grants,
        signals = signals,
        trustedUnixMs = trusted,
        dayStartsMinute = fill.dayStartsMinute,
        usage = fill.usage,
    ).toBuilder()
        .addAllStrikes(strikes)
        .build()
        .toByteArray()
}

/** Applies rule-derived DNS/SNI blocks, saved mode, and app-UID blocks with live context. */
fun applyNetworkRules(context: Context, encoded: ByteArray) {
    PowerLedger.measure(ResourceScopeKind.RESOURCE_SCOPE_KIND_FEATURE, PowerIds.FEATURE_VPN) {
        val evalContext = networkEvalContext(context, encoded)
        try {
            netApplyBundleWithContext(encoded, evalContext)
            applySavedNetworkMode(encoded)
            applyRuleUids(context, encoded, evalContext)
        } catch (error: CoreException.Network) {
            if (error.reason != "not_open") Log.i(TAG, "rules ${error.reason}")
        } catch (error: CoreException) {
            Log.i(TAG, "rules ${error.message}")
        }
    }
}

/**
 * Coalesced background refresh of VPN rules from the saved bundle. Safe to call after any
 * signal change (e.g. companion signal update) or periodic schedule tick; quietly skips when the
 * VPN session is not open.
 */
fun refreshNetworkRulesAsync(context: Context) {
    if (!rulesRefreshPending.compareAndSet(false, true)) return
    val app = context.applicationContext
    rulesRefreshExecutor.execute {
        try {
            do {
                rulesRefreshPending.set(false)
                val encoded = runCatching { PolicyBundleFile.read(app) }.getOrNull() ?: continue
                if (encoded.isEmpty()) continue
                applyNetworkRules(app, encoded)
            } while (rulesRefreshPending.get())
        } catch (error: Exception) {
            Log.i(TAG, "rules refresh ${error.javaClass.simpleName}")
        } finally {
            rulesRefreshPending.set(false)
        }
    }
}

/** Copies a stored DNS-only or full-VPN mode onto the open session. */
fun applySavedNetworkMode(encoded: ByteArray) {
    val mode = storedMode(encoded) ?: return
    try {
        netSetMode(mode.number)
    } catch (error: CoreException.Network) {
        if (error.reason != "not_open") Log.i(TAG, "mode ${error.reason}")
    } catch (error: CoreException) {
        Log.i(TAG, "mode ${error.message}")
    }
}

/**
 * Replaces rule-derived uids from app block flows. A missing package is skipped.
 * Lock-In's own uid is never added.
 */
fun applyRuleUids(
    context: Context,
    encoded: ByteArray,
    evalContext: ByteArray = networkEvalContext(context, encoded),
) {
    val packages = try {
        netAppBlockPackagesWithContext(encoded, evalContext)
    } catch (error: CoreException.Network) {
        if (error.reason != "not_open") Log.i(TAG, "apps ${error.reason}")
        return
    } catch (error: CoreException) {
        Log.i(TAG, "apps ${error.message}")
        return
    }
    val uids = ruleUids(context, packages)
    try {
        netSetRuleUids(uids)
    } catch (error: CoreException.Network) {
        if (error.reason != "not_open") Log.i(TAG, "uids ${error.reason}")
    } catch (error: CoreException) {
        Log.i(TAG, "uids ${error.message}")
    }
}

/** Writes [dnsOnly] onto the stored bundle and the open session. */
fun writeNetworkMode(context: Context, dnsOnly: Boolean) {
    val mode = if (dnsOnly) {
        NetworkMode.NETWORK_MODE_DNS_ONLY
    } else {
        NetworkMode.NETWORK_MODE_FULL_VPN
    }
    val current = PolicyBundle.parseFrom(PolicyBundleFile.read(context))
    val network = if (current.hasNetwork()) {
        current.network.toBuilder()
    } else {
        NetworkPolicy.newBuilder()
    }
    val next = current.toBuilder().setNetwork(network.setMode(mode)).build()
    writePolicyBundle(context, next.toByteArray())
    applySavedNetworkMode(next.toByteArray())
}

private fun storedMode(encoded: ByteArray): NetworkMode? {
    val bundle = try {
        PolicyBundle.parseFrom(encoded)
    } catch (_: Exception) {
        return null
    }
    if (!bundle.hasNetwork()) return null
    return when (bundle.network.mode) {
        NetworkMode.NETWORK_MODE_DNS_ONLY, NetworkMode.NETWORK_MODE_FULL_VPN -> bundle.network.mode
        else -> null
    }
}

private fun ruleUids(context: Context, packages: List<String>): List<UInt> {
    val manager = context.packageManager
    val ownUid = context.applicationInfo.uid
    val resolved = ArrayList<UInt>(packages.size)
    for (name in packages) {
        if (name.isBlank() || name == context.packageName) continue
        val info = try {
            manager.getApplicationInfo(name, 0)
        } catch (_: PackageManager.NameNotFoundException) {
            continue
        }
        if (info.uid == ownUid) continue
        resolved.add(info.uid.toUInt())
    }
    return resolved
}
