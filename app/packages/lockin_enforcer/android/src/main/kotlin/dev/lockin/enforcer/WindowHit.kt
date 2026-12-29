package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.commitment.v1.SensorOutage
import dev.lockin.proto.common.v1.Platform
import dev.lockin.proto.extension.v1.SignalValue
import dev.lockin.proto.policy.v1.DelayPause
import dev.lockin.proto.policy.v1.EvalContext
import dev.lockin.proto.policy.v1.FlowAttempts
import dev.lockin.proto.policy.v1.Lockout
import dev.lockin.proto.policy.v1.UsageCounter

/** Clock, offset, night-pass grants, platform, device id, and signals for one evaluation. */
internal object WindowHit {
    @Volatile
    var localDeviceId: String = ""

    fun context(
        nowUnixMs: Long,
        utcOffsetMinutes: Int,
        outages: List<SensorOutage> = emptyList(),
        grants: List<Grant> = emptyList(),
        signals: List<SignalValue> = emptyList(),
        trustedUnixMs: Long = 0,
        dayStartsMinute: Int = 0,
        usage: List<UsageCounter> = emptyList(),
        lockouts: List<Lockout> = emptyList(),
        pauses: List<DelayPause> = emptyList(),
        sessionMinutes: Int = 0,
        attempts: List<FlowAttempts> = emptyList(),
        deviceId: String = localDeviceId,
        platform: Platform = Platform.PLATFORM_ANDROID,
    ): EvalContext {
        val builder = EvalContext.newBuilder()
            .setNowUnixMs(nowUnixMs)
            .setUtcOffsetMinutes(utcOffsetMinutes)
            .setTrustedUnixMs(trustedUnixMs)
            .setDayStartsMinute(dayStartsMinute)
            .setSessionMinutes(sessionMinutes.coerceAtLeast(0))
            .setPlatform(platform)
        if (deviceId.isNotEmpty()) {
            builder.setDeviceId(deviceId)
        }
        for (outage in outages) {
            builder.addSensorOutages(outage)
        }
        for (grant in grants) {
            builder.addGrants(grant)
        }
        for (signal in signals) {
            builder.addSignals(signal)
        }
        for (counter in usage) {
            builder.addUsage(counter)
        }
        for (lockout in lockouts) {
            builder.addLockouts(lockout)
        }
        for (pause in pauses) {
            builder.addPauses(pause)
        }
        for (attempt in attempts) {
            builder.addAttempts(attempt)
        }
        return builder.build()
    }
}
