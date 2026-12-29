package chrisalexanderpop.lockin.app.protections

import dev.lockin.enforcer.TAILSOCKS_PACKAGE

/**
 * Packages that must keep underlay access when Lock-In owns always-on lockdown.
 *
 * TailSocks is [VpnService.addDisallowedApplication]'d so Magicsock can peer.
 * Without a Device Owner lockdown allowlist, Android blackholes that bypass
 * (`connect: permission denied`) and the phone cannot reach the relay.
 */
fun lockInVpnLockdownAllowlist(): Set<String> = setOf(TAILSOCKS_PACKAGE)

fun DevicePolicyPort.setLockInAlwaysOnVpn(lockInPackage: String) {
    setAlwaysOnVpnPackage(lockInPackage, true, lockInVpnLockdownAllowlist())
}

fun DevicePolicyPort.lockInVpnSlotHeld(lockIn: String): Boolean =
    alwaysOnVpnPackage() == lockIn &&
        alwaysOnVpnLockdown() &&
        lockInVpnLockdownAllowlist().all { it in alwaysOnVpnLockdownAllowlist() } &&
        hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)
