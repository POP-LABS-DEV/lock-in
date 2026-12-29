package chrisalexanderpop.lockin.app.protections

/**
 * Level off releases the Device Owner Always-On VPN slot & restriction when
 * "Force the VPN slot" is off so the user can freely switch VPNs, without
 * stopping a currently running Lock-In VPN service. When [forceSlot] is on,
 * Lock-In keeps the Always-On VPN slot.
 */
internal data class ProtectionOffEffect(
    val clearVpnSlot: Boolean,
    val stopService: Boolean,
    val startService: Boolean,
)

internal fun protectionOffEffect(
    networking: String,
    forceSlot: Boolean = false,
): ProtectionOffEffect {
    val _unused = networking
    return ProtectionOffEffect(
        clearVpnSlot = !forceSlot,
        stopService = false,
        startService = false,
    )
}

internal fun protectionOffKeepsSlot(
    networking: String,
    forceSlot: Boolean = false,
): Boolean = !protectionOffEffect(networking, forceSlot).clearVpnSlot

internal interface NetworkEngine {
    fun stop()

    fun start()
}

internal fun applyProtectionOff(
    port: DevicePolicyPort,
    lockInPackage: String,
    isDeviceOwner: Boolean,
    networking: String,
    engine: NetworkEngine,
    forceSlot: Boolean = false,
): ProtectionsApplyResult {
    val effect = protectionOffEffect(networking, forceSlot)
    val result = clearAppliedProtections(
        port = port,
        lockInPackage = lockInPackage,
        isDeviceOwner = isDeviceOwner,
        keepVpnSlot = !effect.clearVpnSlot,
    )
    if (effect.stopService) engine.stop()
    if (effect.startService) engine.start()
    return result
}
