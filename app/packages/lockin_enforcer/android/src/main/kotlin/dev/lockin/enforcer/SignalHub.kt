package dev.lockin.enforcer

import dev.lockin.proto.extension.v1.SignalValue

/** Aggregates all live on-device signals passed into [WindowHit.context]. */
object SignalHub {
    fun current(): List<SignalValue> {
        val parts = listOf(
            ExternalCompanionWatch.current(),
            ContextWatch.current(),
            HealthConnectWatch.current(),
            WearableWatch.current(),
            CalendarWatch.current(),
            DownloadProtectionWatch.current(),
            DrivingWatch.current(),
            CallSignalWatch.current(),
        ).filter { it.isNotEmpty() }
        if (parts.isEmpty()) return emptyList()
        if (parts.size == 1) return parts.single()
        return ArrayList<SignalValue>(parts.sumOf { it.size }).apply {
            for (part in parts) addAll(part)
        }
    }
}
