package dev.lockin.enforcer

import android.content.Context
import uniffi.lockin_ffi.beginUpstreamEdit
import uniffi.lockin_ffi.beginVpnForceSlotOff
import uniffi.lockin_ffi.beginVpnStopEdit

/** Queues one guarded upstream change. Empty when nothing was queued. */
fun queueUpstreamChange(context: Context, upstreamId: String): String {
    val outcome = beginUpstreamEdit(
        deviceFiles(context).absolutePath,
        upstreamId,
        System.currentTimeMillis(),
    )
    if (outcome.challengeId.isEmpty()) return ""
    return "${outcome.challengeId}\n${outcome.kind}\n${outcome.waitMinutes}\n${outcome.entity}\n${outcome.sentence}"
}

/** Queues turning off the Lock-In VPN while protection is active. Empty when unguarded. */
fun queueVpnStop(context: Context): String {
    val outcome = beginVpnStopEdit(
        deviceFiles(context).absolutePath,
        System.currentTimeMillis(),
    )
    if (outcome.challengeId.isEmpty()) return ""
    return "${outcome.challengeId}\n${outcome.kind}\n${outcome.waitMinutes}\n${outcome.entity}\n${outcome.sentence}"
}

/** Queues releasing Lock-In's Always-on VPN slot while protection is active. Empty when unguarded. */
fun queueVpnForceSlotOff(context: Context): String {
    val outcome = beginVpnForceSlotOff(
        deviceFiles(context).absolutePath,
        System.currentTimeMillis(),
    )
    if (outcome.challengeId.isEmpty()) return ""
    return "${outcome.challengeId}\n${outcome.kind}\n${outcome.waitMinutes}\n${outcome.entity}\n${outcome.sentence}"
}
