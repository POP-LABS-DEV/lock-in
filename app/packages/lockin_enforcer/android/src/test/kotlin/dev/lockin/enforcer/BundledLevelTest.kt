package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.AndroidProtections
import dev.lockin.proto.commitment.v1.Commitment
import dev.lockin.proto.commitment.v1.CommitmentLevel
import dev.lockin.proto.commitment.v1.NetworkProtections
import dev.lockin.proto.commitment.v1.Protections
import dev.lockin.proto.network.v1.NetworkPolicy
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class BundledLevelTest {
    @Test
    fun noLevelLeavesProtectionsAlone() {
        assertNull(bundledLevel(PolicyBundle.getDefaultInstance().toByteArray()))
    }

    @Test
    fun activeLevelKeepsTheHighValueFlags() {
        val encoded = PolicyBundle.newBuilder()
            .setCommitment(
                Commitment.newBuilder()
                    .setActiveLevelId("device-lock")
                    .addLevels(
                        CommitmentLevel.newBuilder()
                            .setId("device-lock")
                            .setProtections(
                                Protections.newBuilder()
                                    .setAndroid(
                                        AndroidProtections.newBuilder()
                                            .setGuardSettings(true)
                                            .setFreezeInstalls(true)
                                            .setBlockUserControl(true)
                                            .setBlockWorkProfile(true)
                                            .setBlockCloneProfile(true)
                                            .setBlockPrivateSpace(true)
                                            .setBlockAddUser(true),
                                    )
                                    .setNetwork(
                                        NetworkProtections.newBuilder()
                                            .setRequireVpn(true)
                                            .setLockPrivateDns(true),
                                    ),
                            ),
                    ),
            )
            .build()
            .toByteArray()

        val level = bundledLevel(encoded)
        assertEquals("device-lock", level?.id)
        assertEquals(true, level?.guardSettings)
        assertEquals(true, level?.freezeInstalls)
        assertEquals(true, level?.blockUserControl)
        assertEquals(true, level?.blockWorkProfile)
        assertEquals(true, level?.blockCloneProfile)
        assertEquals(true, level?.blockPrivateSpace)
        assertEquals(true, level?.blockAddUser)
        assertEquals(true, level?.requireVpn)
        assertEquals(true, level?.lockPrivateDns)
        assertEquals(false, level?.preventUninstall)
        assertEquals(false, level?.lockAdb)
        assertEquals(false, level?.blockSplitScreen)
        assertEquals(emptySet<String>(), level?.hiddenAppIds)
        assertEquals(emptySet<String>(), level?.permittedInputMethods)
    }

    @Test
    fun activeLevelKeepsTheRestOfTheFlags() {
        val encoded = PolicyBundle.newBuilder()
            .setCommitment(
                Commitment.newBuilder()
                    .setActiveLevelId("device-lock")
                    .addLevels(
                        CommitmentLevel.newBuilder()
                            .setId("device-lock")
                            .setProtections(
                                Protections.newBuilder()
                                    .setAndroid(
                                        AndroidProtections.newBuilder()
                                            .setPreventUninstall(true)
                                            .setLockAdb(true)
                                            .setBlockSafeBoot(true)
                                            .setBlockFactoryReset(true)
                                            .setLockDateTime(true)
                                            .setBlockUsbFileTransfer(true)
                                            .setBlockPermissionRemoval(true)
                                            .setDisableBackupService(true)
                                            .addHiddenAppIds("com.example.hide")
                                            .addUninstallProtectedAppIds("com.example.keep")
                                            .addPermittedInputMethods("com.example.keyboard")
                                            .setBlockSplitScreen(true)
                                            .setDisableTrustAgents(true)
                                            .setBlockUserCredentials(true),
                                    ),
                            ),
                    ),
            )
            .build()
            .toByteArray()

        val level = bundledLevel(encoded)
        assertEquals(true, level?.preventUninstall)
        assertEquals(true, level?.lockAdb)
        assertEquals(true, level?.blockSafeBoot)
        assertEquals(true, level?.blockFactoryReset)
        assertEquals(true, level?.lockDateTime)
        assertEquals(true, level?.blockUsbFileTransfer)
        assertEquals(true, level?.blockPermissionRemoval)
        assertEquals(true, level?.disableBackupService)
        assertEquals(setOf("com.example.hide"), level?.hiddenAppIds)
        assertEquals(setOf("com.example.keep"), level?.uninstallProtectedAppIds)
        assertEquals(setOf("com.example.keyboard"), level?.permittedInputMethods)
        assertEquals(true, level?.blockSplitScreen)
        assertEquals(true, level?.disableTrustAgents)
        assertEquals(true, level?.blockUserCredentials)
        assertFalse(level?.guardSettings == true)
    }

    @Test
    fun fullVpnPolicyExceptsTailSocks() {
        val policy = NetworkPolicy.parseFrom(fullVpnPolicy())
        assertEquals(1, policy.exceptionsCount)
        assertEquals("app", policy.getExceptions(0).kind)
        assertEquals(TAILSOCKS_PACKAGE, policy.getExceptions(0).key)
    }
}
