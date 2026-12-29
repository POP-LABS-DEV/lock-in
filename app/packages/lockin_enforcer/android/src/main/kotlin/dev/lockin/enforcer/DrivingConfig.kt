package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.DrivingConfig
import dev.lockin.proto.builtin.v1.ManualTripOverride
import dev.lockin.proto.sync.v1.PolicyBundle

internal fun drivingInstalled(bundle: PolicyBundle): Boolean =
    bundle.extensionsList.any { row ->
        row.enabled && row.hasManifest() && row.manifest.id == DRIVING_EXTENSION_ID
    }

internal fun drivingInstalled(bytes: ByteArray): Boolean =
    runCatching { drivingInstalled(PolicyBundle.parseFrom(bytes)) }.getOrDefault(false)

internal fun drivingSettings(bundle: PolicyBundle): DrivingSettings {
    if (!bundle.hasDriving()) return DrivingSettings()
    val c = bundle.driving
    return DrivingSettings(
        capKmh = c.capKmh.takeIf { it > 0 } ?: 120,
        graceKmh = c.graceKmh.takeIf { it > 0 } ?: 10,
        warnHoldS = c.warnHoldS.takeIf { it > 0 } ?: 8,
        punishHoldS = c.punishHoldS.takeIf { it > 0 } ?: 20,
        coolS = c.coolS.takeIf { it > 0 } ?: 30,
        tripOnKmh = c.tripOnKmh.takeIf { it > 0 } ?: 25,
        tripOffKmh = c.tripOffKmh.takeIf { it > 0 } ?: 5,
        tripOffMinutes = c.tripOffMinutes.takeIf { it > 0 } ?: 3,
        liveLimits = c.liveLimits,
        manualTrip = when (c.manualTrip) {
            ManualTripOverride.MANUAL_TRIP_OVERRIDE_DRIVING -> 1
            ManualTripOverride.MANUAL_TRIP_OVERRIDE_NOT_DRIVING -> 2
            else -> 0
        },
        passengerMode = c.passengerMode,
        packId = c.packId.trim(),
    )
}

internal fun drivingConfigFromSettings(settings: DrivingSettings): DrivingConfig {
    val builder = DrivingConfig.newBuilder()
        .setCapKmh(settings.capKmh)
        .setGraceKmh(settings.graceKmh)
        .setWarnHoldS(settings.warnHoldS)
        .setPunishHoldS(settings.punishHoldS)
        .setCoolS(settings.coolS)
        .setTripOnKmh(settings.tripOnKmh)
        .setTripOffKmh(settings.tripOffKmh)
        .setTripOffMinutes(settings.tripOffMinutes)
        .setLiveLimits(settings.liveLimits)
        .setPassengerMode(settings.passengerMode)
        .setPackId(settings.packId)
    when (settings.manualTrip) {
        1 -> builder.manualTrip = ManualTripOverride.MANUAL_TRIP_OVERRIDE_DRIVING
        2 -> builder.manualTrip = ManualTripOverride.MANUAL_TRIP_OVERRIDE_NOT_DRIVING
        else -> builder.manualTrip = ManualTripOverride.MANUAL_TRIP_OVERRIDE_UNSPECIFIED
    }
    return builder.build()
}
