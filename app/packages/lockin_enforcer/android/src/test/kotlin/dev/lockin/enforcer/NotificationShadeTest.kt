package dev.lockin.enforcer

import dev.lockin.proto.policy.v1.BlockAction
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.PunishmentBranch
import dev.lockin.proto.policy.v1.ResponseLadder
import dev.lockin.proto.policy.v1.ResponseStep
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NotificationShadeTest {
    @Test
    fun aBlockedVerdictCancels() {
        assertTrue(cancelDecision(ownPackage = false, systemUi = false, dropFlag = true, block = true))
    }

    @Test
    fun anAllowVerdictStays() {
        assertFalse(cancelDecision(ownPackage = false, systemUi = false, dropFlag = true, block = false))
    }

    @Test
    fun ourPackageStaysEvenWhenTheVerdictWouldBlock() {
        assertFalse(cancelDecision(ownPackage = true, systemUi = false, dropFlag = true, block = true))
    }

    @Test
    fun theFlagOffStays() {
        assertFalse(cancelDecision(ownPackage = false, systemUi = false, dropFlag = false, block = true))
        assertFalse(cancelDecision(ownPackage = false, systemUi = true, dropFlag = true, block = true))
    }

    @Test
    fun detectsPerRuleDisableNotificationsOnPrimaryAndBranch() {
        val plainBundle = PolicyBundle.newBuilder()
            .addFlows(
                Flow.newBuilder()
                    .setId("plain")
                    .setEnabled(true)
                    .setRespond(
                        ResponseLadder.newBuilder()
                            .addSteps(ResponseStep.newBuilder().setBlock(BlockAction.getDefaultInstance())),
                    ),
            )
            .build()
            .toByteArray()
        assertFalse(hasDisableNotificationFlows(plainBundle))

        val disabledFlowBundle = PolicyBundle.newBuilder()
            .addFlows(
                Flow.newBuilder()
                    .setId("off")
                    .setEnabled(false)
                    .setRespond(
                        ResponseLadder.newBuilder()
                            .addSteps(
                                ResponseStep.newBuilder()
                                    .setBlock(BlockAction.newBuilder().setDisableNotifications(true)),
                            ),
                    ),
            )
            .build()
            .toByteArray()
        assertFalse(hasDisableNotificationFlows(disabledFlowBundle))

        val primaryBundle = PolicyBundle.newBuilder()
            .addFlows(
                Flow.newBuilder()
                    .setId("quiet")
                    .setEnabled(true)
                    .setRespond(
                        ResponseLadder.newBuilder()
                            .addSteps(
                                ResponseStep.newBuilder()
                                    .setBlock(BlockAction.newBuilder().setDisableNotifications(true)),
                            ),
                    ),
            )
            .build()
            .toByteArray()
        assertTrue(hasDisableNotificationFlows(primaryBundle))

        val branchBundle = PolicyBundle.newBuilder()
            .addFlows(
                Flow.newBuilder()
                    .setId("branch-quiet")
                    .setEnabled(true)
                    .addPunishments(
                        PunishmentBranch.newBuilder()
                            .setId("p1")
                            .setRespond(
                                ResponseLadder.newBuilder()
                                    .addSteps(
                                        ResponseStep.newBuilder()
                                            .setBlock(BlockAction.newBuilder().setDisableNotifications(true)),
                                    ),
                            ),
                    ),
            )
            .build()
            .toByteArray()
        assertTrue(hasDisableNotificationFlows(branchBundle))
    }

    @Test
    fun verdictDisablesNotificationsChecksPrimaryAndSecondarySteps() {
        val plain = Verdict.newBuilder()
            .setStep(ResponseStep.newBuilder().setBlock(BlockAction.getDefaultInstance()))
            .build()
        assertFalse(verdictDisablesNotifications(plain))

        val primary = Verdict.newBuilder()
            .setStep(ResponseStep.newBuilder().setBlock(BlockAction.newBuilder().setDisableNotifications(true)))
            .build()
        assertTrue(verdictDisablesNotifications(primary))

        val secondary = Verdict.newBuilder()
            .setStep(ResponseStep.newBuilder().setBlock(BlockAction.getDefaultInstance()))
            .addSecondarySteps(
                ResponseStep.newBuilder().setBlock(BlockAction.newBuilder().setDisableNotifications(true)),
            )
            .build()
        assertTrue(verdictDisablesNotifications(secondary))
    }
}
