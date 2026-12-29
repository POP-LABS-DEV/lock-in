package chrisalexanderpop.lockin.app.wiring

import dev.lockin.enforcer.BundledLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CommitmentFlagsTest {
    @Test
    fun guardSettingsRestrictsAccessibility() {
        val protections = BundledLevel(
            id = "device-lock",
            guardSettings = true,
            extraAccessibilityPackages = setOf("com.example.keyboard"),
            blockUserControl = true,
            freezeInstalls = true,
            blockWorkProfile = true,
            blockCloneProfile = true,
            blockPrivateSpace = true,
            blockAddUser = true,
            requireVpn = true,
            lockPrivateDns = true,
        ).toHighValueProtections()

        assertTrue(protections.restrictAccessibility)
        assertEquals(setOf("com.example.keyboard"), protections.extraAccessibilityPackages)
        assertTrue(protections.blockUserControl)
        assertTrue(protections.freezeInstalls)
        assertTrue(protections.blockWorkProfile)
        assertTrue(protections.blockCloneProfile)
        assertTrue(protections.blockPrivateSpace)
        assertTrue(protections.blockAddUser)
        assertTrue(protections.requireVpn)
        assertTrue(protections.lockPrivateDns)
        assertFalse(protections.preventUninstall)
        assertFalse(protections.lockAdb)
        assertFalse(protections.blockSafeBoot)
        assertFalse(protections.blockFactoryReset)
        assertFalse(protections.lockDateTime)
        assertFalse(protections.blockUsbFileTransfer)
        assertFalse(protections.blockPermissionRemoval)
        assertFalse(protections.disableBackupService)
        assertTrue(protections.hiddenAppIds.isEmpty())
        assertTrue(protections.uninstallProtectedAppIds.isEmpty())
        assertTrue(protections.permittedInputMethods.isEmpty())
        assertFalse(protections.blockSplitScreen)
        assertFalse(protections.disableTrustAgents)
        assertFalse(protections.blockUserCredentials)
    }

    @Test
    fun theRestOfTheFlagsArriveWhenTheBundleSetsThem() {
        val protections = BundledLevel(
            id = "device-lock",
            guardSettings = false,
            extraAccessibilityPackages = emptySet(),
            blockUserControl = false,
            freezeInstalls = false,
            blockWorkProfile = false,
            blockCloneProfile = false,
            blockPrivateSpace = false,
            blockAddUser = false,
            requireVpn = false,
            preventUninstall = true,
            lockAdb = true,
            blockSafeBoot = true,
            blockFactoryReset = true,
            lockDateTime = true,
            blockUsbFileTransfer = true,
            blockPermissionRemoval = true,
            disableBackupService = true,
            hiddenAppIds = setOf("com.example.hide"),
            uninstallProtectedAppIds = setOf("com.example.keep"),
            permittedInputMethods = setOf("com.example.keyboard"),
            blockSplitScreen = true,
            disableTrustAgents = true,
            blockUserCredentials = true,
        ).toHighValueProtections()

        assertTrue(protections.preventUninstall)
        assertTrue(protections.lockAdb)
        assertTrue(protections.blockSafeBoot)
        assertTrue(protections.blockFactoryReset)
        assertTrue(protections.lockDateTime)
        assertTrue(protections.blockUsbFileTransfer)
        assertTrue(protections.blockPermissionRemoval)
        assertTrue(protections.disableBackupService)
        assertEquals(setOf("com.example.hide"), protections.hiddenAppIds)
        assertEquals(setOf("com.example.keep"), protections.uninstallProtectedAppIds)
        assertEquals(setOf("com.example.keyboard"), protections.permittedInputMethods)
        assertTrue(protections.blockSplitScreen)
        assertTrue(protections.disableTrustAgents)
        assertTrue(protections.blockUserCredentials)
    }
}
