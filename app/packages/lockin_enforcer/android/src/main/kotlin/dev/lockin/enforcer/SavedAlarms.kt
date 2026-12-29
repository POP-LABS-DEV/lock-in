package dev.lockin.enforcer

import dev.lockin.proto.alarm.v1.AlarmPlans
import dev.lockin.proto.policy.v1.Gate
import java.io.File

/**
 * A quota require schedules no clock, so a usage refresh is what wakes it.
 * Whether the quota passes stays in sync_alarms.
 */
internal object SavedAlarms {
    fun requireIsQuota(filesDir: File): Boolean {
        val file = File(filesDir, ALARMS_NAME)
        if (!file.isFile) return false
        val plans = try {
            AlarmPlans.parseFrom(file.readBytes())
        } catch (_: Exception) {
            return false
        }
        return plans.plansList.any { plan -> plan.hasRequire() && gateHasQuota(plan.require) }
    }

    private fun gateHasQuota(gate: Gate): Boolean {
        return when (gate.kindCase) {
            Gate.KindCase.QUOTA -> true
            Gate.KindCase.ALL -> gate.all.gatesList.any(::gateHasQuota)
            Gate.KindCase.ANY -> gate.any.gatesList.any(::gateHasQuota)
            Gate.KindCase.NEGATE -> gateHasQuota(gate.negate)
            else -> false
        }
    }

    private const val ALARMS_NAME = "policy_alarms.pb"
}
