package dev.lockin.enforcer

import android.content.Context
import dev.lockin.proto.commitment.v1.Grant
import uniffi.lockin_ffi.blockReleaseGrants

/** Night passes plus block-release grants for one evaluation. */
internal fun grantsForEval(night: List<Grant>, releases: List<Grant>): List<Grant> {
    if (releases.isEmpty()) return night
    if (night.isEmpty()) return releases
    return night + releases
}

internal fun evalGrants(context: Context, nowUnixMs: Long): List<Grant> {
    val night = runCatching { NightGrants.covering(context, nowUnixMs) }.getOrDefault(emptyList())
    val releases = runCatching { BlockReleases.covering(context, nowUnixMs) }.getOrDefault(emptyList())
    return grantsForEval(night, releases)
}

internal object BlockReleases {
    fun covering(context: Context, nowUnixMs: Long): List<Grant> {
        return try {
            blockReleaseGrants(deviceFiles(context).absolutePath, nowUnixMs)
                .map { Grant.parseFrom(it) }
        } catch (_: Exception) {
            emptyList()
        }
    }
}
