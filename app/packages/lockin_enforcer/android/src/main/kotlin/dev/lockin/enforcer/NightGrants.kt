package dev.lockin.enforcer

import android.content.Context
import dev.lockin.proto.commitment.v1.Grant
import java.util.TimeZone
import uniffi.lockin_ffi.nightEffectGrants

/** Night-pass grants whose interval contains [nowUnixMs]. Other scopes stay out. */
internal fun coveringNightGrants(grants: List<Grant>, nowUnixMs: Long): List<Grant> =
    grants.filter { grant ->
        grant.scope.hasNightPass() &&
            grant.startsAtUnixMs <= nowUnixMs &&
            nowUnixMs < grant.endsAtUnixMs
    }

internal object NightGrants {
    fun covering(context: Context, nowUnixMs: Long): List<Grant> {
        return try {
            nightEffectGrants(
                deviceFiles(context).absolutePath,
                nowUnixMs,
                TimeZone.getDefault().getOffset(nowUnixMs) / 60_000,
            ).map { Grant.parseFrom(it) }
        } catch (_: Exception) {
            emptyList()
        }
    }

    fun nextEnd(context: Context, nowUnixMs: Long): Long? =
        coveringNightGrants(covering(context, nowUnixMs), nowUnixMs).minOfOrNull { it.endsAtUnixMs }
}
