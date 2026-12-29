package chrisalexanderpop.lockin.app.protections

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TamperHoldTest {
    private val level = "device-lock"
    private val now = 1_700_000_000_000L

    @Test
    fun holdingDoesNotNeedAGrant() {
        val port = RestrictionPort()
        val result = apply(port, TamperHold.SAFE_BOOT, enabled = true, grant = null)

        assertNull(result.refused)
        assertTrue(result.held)
        assertTrue(result.changed)
        assertEquals(UserRestrictionKeys.SAFE_BOOT, result.restriction)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.SAFE_BOOT))
    }

    @Test
    fun holdingAgainDoesNotWrite() {
        val port = RestrictionPort().apply { restrictions += UserRestrictionKeys.USB_FILE_TRANSFER }
        val result = apply(port, TamperHold.USB_FILE_TRANSFER, enabled = true, grant = null)

        assertFalse(result.changed)
        assertTrue(result.held)
        assertTrue(port.calls.isEmpty())
    }

    @Test
    fun releasingWithoutAGrantLeavesTheRestriction() {
        val port = RestrictionPort().apply { restrictions += UserRestrictionKeys.MODIFY_ACCOUNTS }
        val result = apply(port, TamperHold.MODIFY_ACCOUNTS, enabled = false, grant = null)

        assertEquals(RefuseReason.MISSING_GRANT, result.refused)
        assertTrue(result.held)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.MODIFY_ACCOUNTS))
    }

    @Test
    fun aLiveGrantReleasesDebugging() {
        val port = RestrictionPort().apply { restrictions += UserRestrictionKeys.DEBUGGING_FEATURES }
        val result = apply(port, TamperHold.DEBUGGING, enabled = false, grant = liveGrant())

        assertNull(result.refused)
        assertFalse(result.held)
        assertTrue(result.changed)
        assertFalse(port.restrictions.contains(UserRestrictionKeys.DEBUGGING_FEATURES))
    }

    @Test
    fun aGrantForAnotherLevelDoesNotRelease() {
        val port = RestrictionPort().apply { restrictions += UserRestrictionKeys.SAFE_BOOT }
        val result = apply(
            port,
            TamperHold.SAFE_BOOT,
            enabled = false,
            grant = liveGrant(levelId = "other"),
        )

        assertEquals(RefuseReason.GRANT_LEVEL, result.refused)
        assertTrue(port.restrictions.contains(UserRestrictionKeys.SAFE_BOOT))
    }

    @Test
    fun notDeviceOwnerWritesNothing() {
        val port = RestrictionPort()
        val result = applyTamperHold(
            port = port,
            hold = TamperHold.DEBUGGING,
            enabled = true,
            grant = liveGrant(),
            levelId = level,
            nowUnixMs = now,
            isDeviceOwner = false,
        )

        assertFalse(result.deviceOwner)
        assertEquals(RefuseReason.NOT_DEVICE_OWNER, result.refused)
        assertTrue(port.calls.isEmpty())
    }

    @Test
    fun namesMatchThePlatformKeys() {
        assertEquals(TamperHold.SAFE_BOOT, tamperHoldNamed("safe-boot"))
        assertEquals(TamperHold.USB_FILE_TRANSFER, tamperHoldNamed("usb-file-transfer"))
        assertEquals(TamperHold.MODIFY_ACCOUNTS, tamperHoldNamed("modify-accounts"))
        assertEquals(TamperHold.DEBUGGING, tamperHoldNamed("debugging"))
        assertEquals("no_safe_boot", tamperRestriction(TamperHold.SAFE_BOOT))
        assertEquals("no_usb_file_transfer", tamperRestriction(TamperHold.USB_FILE_TRANSFER))
        assertEquals("no_modify_accounts", tamperRestriction(TamperHold.MODIFY_ACCOUNTS))
        assertEquals("no_debugging_features", tamperRestriction(TamperHold.DEBUGGING))
    }

    private fun apply(
        port: RestrictionPort,
        hold: TamperHold,
        enabled: Boolean,
        grant: LevelEditGrant?,
    ) = applyTamperHold(
        port = port,
        hold = hold,
        enabled = enabled,
        grant = grant,
        levelId = level,
        nowUnixMs = now,
    )

    private fun liveGrant(levelId: String = level) = LevelEditGrant(
        levelId = levelId,
        startsAtUnixMs = now - 1_000,
        endsAtUnixMs = now + 60_000,
    )
}

private class RestrictionPort : DevicePolicyPort {
    val restrictions = mutableSetOf<String>()
    val calls = mutableListOf<String>()

    override fun permittedAccessibilityPackages(): Set<String>? = null

    override fun setPermittedAccessibilityPackages(packages: Set<String>?) = Unit

    override fun userControlDisabledPackages(): Set<String> = emptySet()

    override fun setUserControlDisabledPackages(packages: Set<String>) = Unit

    override fun hasUserRestriction(restriction: String): Boolean = restriction in restrictions

    override fun addUserRestriction(restriction: String) {
        calls += "add:$restriction"
        restrictions += restriction
    }

    override fun clearUserRestriction(restriction: String) {
        calls += "clear:$restriction"
        restrictions -= restriction
    }

    override fun alwaysOnVpnPackage(): String? = null

    override fun alwaysOnVpnLockdown(): Boolean = false

    override fun alwaysOnVpnLockdownAllowlist(): Set<String> = emptySet()

    override fun setAlwaysOnVpnPackage(
        packageName: String?,
        lockdown: Boolean,
        lockdownAllowlist: Set<String>,
    ) = Unit

    override fun isUninstallBlocked(packageName: String): Boolean = false

    override fun setUninstallBlocked(packageName: String, blocked: Boolean) {
        calls += "setUninstallBlocked:$packageName:$blocked"
    }

    override fun isApplicationHidden(packageName: String): Boolean = false

    override fun setApplicationHidden(packageName: String, hidden: Boolean): Boolean {
        calls += "setApplicationHidden:$packageName:$hidden"
        return true
    }

    override fun permittedInputMethods(): Set<String>? = null

    override fun setPermittedInputMethods(packageNames: Set<String>?): Boolean {
        calls += "setPermittedInputMethods"
        return true
    }

    override fun isBackupServiceEnabled(): Boolean = true

    override fun setBackupServiceEnabled(enabled: Boolean) {
        calls += "setBackupServiceEnabled:$enabled"
    }

    override fun keyguardDisabledFeatures(): Int = 0

    override fun setKeyguardDisabledFeatures(features: Int) {
        calls += "setKeyguardDisabledFeatures:$features"
    }

    override fun permissionGrantState(packageName: String, permission: String): Int = 0

    override fun setPermissionGrantState(
        packageName: String,
        permission: String,
        grantState: Int,
    ): Boolean {
        calls += "setPermissionGrantState:$grantState"
        return true
    }
}
