package chrisalexanderpop.lockin.app.protections

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VpnSlotGuardTest {
    @Test
    fun aDifferentPackageOrLockdownOffIsDrift() {
        assertTrue(VpnSlotGuard.settingDrifted("com.android.shell", 1, "chrisalexanderpop.lockin.app"))
        assertTrue(VpnSlotGuard.settingDrifted("chrisalexanderpop.lockin.app", 0, "chrisalexanderpop.lockin.app"))
        assertTrue(VpnSlotGuard.settingDrifted(null, 1, "chrisalexanderpop.lockin.app"))
        assertFalse(VpnSlotGuard.settingDrifted("chrisalexanderpop.lockin.app", 1, "chrisalexanderpop.lockin.app"))
    }

    @Test
    fun forceOnTakesTheSlotEvenWhenTheLevelIsOff() {
        val port = SlotPort(alwaysOn = "com.android.shell", lockdown = false)
        val restored = VpnSlotGuard.restoreDriftedSlot(
            port,
            "chrisalexanderpop.lockin.app",
            "off",
            forceSlot = true,
        )

        assertTrue(restored)
        assertEquals("chrisalexanderpop.lockin.app", port.alwaysOn)
        assertTrue(port.lockdown)
        assertEquals(lockInVpnLockdownAllowlist(), port.allowlist)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
    }

    @Test
    fun levelOffLeavesSlotAloneWhenForceSlotIsOff() {
        val port = SlotPort(alwaysOn = "com.android.shell", lockdown = false)
        val restored = VpnSlotGuard.restoreDriftedSlot(
            port,
            "chrisalexanderpop.lockin.app",
            "off",
            networkingEnabled = true,
            forceSlot = false,
        )

        assertFalse(restored)
        assertEquals("com.android.shell", port.alwaysOn)
        assertFalse(port.lockdown)
        assertFalse(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
    }

    @Test
    fun forceOffLeavesAnotherVpnInTheSlot() {
        val port = SlotPort(alwaysOn = "com.other.vpn", lockdown = true)
        val restored = VpnSlotGuard.restoreDriftedSlot(
            port,
            "chrisalexanderpop.lockin.app",
            "device-lock",
            forceSlot = false,
        )

        assertFalse(restored)
        assertEquals("com.other.vpn", port.alwaysOn)
        assertTrue(port.lockdown)
    }

    @Test
    fun forceOnTakesTheSlotBack() {
        val port = SlotPort(alwaysOn = "com.other.vpn", lockdown = false)
        val restored = VpnSlotGuard.restoreDriftedSlot(
            port,
            "chrisalexanderpop.lockin.app",
            "device-lock",
            forceSlot = true,
        )

        assertTrue(restored)
        assertEquals("chrisalexanderpop.lockin.app", port.alwaysOn)
        assertTrue(port.lockdown)
        assertEquals(lockInVpnLockdownAllowlist(), port.allowlist)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.CONFIG_VPN))
    }

    @Test
    fun missingTailSocksAllowlistIsRestored() {
        val port = SlotPort(
            alwaysOn = "chrisalexanderpop.lockin.app",
            lockdown = true,
            allowlist = emptySet(),
        )
        port.restrictions += UserRestrictionKeys.CONFIG_VPN
        val restored = VpnSlotGuard.restoreDriftedSlot(
            port,
            "chrisalexanderpop.lockin.app",
            "device-lock",
            forceSlot = true,
        )

        assertTrue(restored)
        assertEquals(lockInVpnLockdownAllowlist(), port.allowlist)
    }
}

private class SlotPort(
    var alwaysOn: String?,
    var lockdown: Boolean,
    var allowlist: Set<String> = emptySet(),
) : DevicePolicyPort {
    val restrictions = mutableSetOf<String>()

    override fun permittedAccessibilityPackages(): Set<String>? = null

    override fun setPermittedAccessibilityPackages(packages: Set<String>?) = Unit

    override fun userControlDisabledPackages(): Set<String> = emptySet()

    override fun setUserControlDisabledPackages(packages: Set<String>) = Unit

    override fun hasUserRestriction(restriction: String): Boolean = restriction in restrictions

    override fun addUserRestriction(restriction: String) {
        restrictions += restriction
    }

    override fun clearUserRestriction(restriction: String) {
        restrictions -= restriction
    }

    override fun alwaysOnVpnPackage(): String? = alwaysOn

    override fun alwaysOnVpnLockdown(): Boolean = lockdown

    override fun alwaysOnVpnLockdownAllowlist(): Set<String> = allowlist

    override fun setAlwaysOnVpnPackage(
        packageName: String?,
        lockdown: Boolean,
        lockdownAllowlist: Set<String>,
    ) {
        alwaysOn = packageName
        this.lockdown = lockdown
        allowlist = if (packageName == null) emptySet() else lockdownAllowlist
    }

    override fun isUninstallBlocked(packageName: String): Boolean = false

    override fun setUninstallBlocked(packageName: String, blocked: Boolean) = Unit

    override fun isApplicationHidden(packageName: String): Boolean = false

    override fun setApplicationHidden(packageName: String, hidden: Boolean): Boolean = true

    override fun permittedInputMethods(): Set<String>? = null

    override fun setPermittedInputMethods(packageNames: Set<String>?): Boolean = true

    override fun isBackupServiceEnabled(): Boolean = true

    override fun setBackupServiceEnabled(enabled: Boolean) = Unit

    override fun keyguardDisabledFeatures(): Int = 0

    override fun setKeyguardDisabledFeatures(features: Int) = Unit

    override fun permissionGrantState(packageName: String, permission: String): Int = 0

    override fun setPermissionGrantState(
        packageName: String,
        permission: String,
        grantState: Int,
    ): Boolean = true
}
