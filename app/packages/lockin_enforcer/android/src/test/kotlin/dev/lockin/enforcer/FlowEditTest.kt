package dev.lockin.enforcer

import dev.lockin.proto.commitment.v1.Commitment
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.night.v1.NightPlan
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.Profile
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.settings.v1.LockinSettings
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class FlowEditTest {
    @Test
    fun savedFlowIsWhatTheNextEvaluateReads() {
        val dir = tempDir()
        try {
            PolicyBundleFile.write(dir, startup())
            val saved = applyFlowEdit(dir, editor("Instagram is blocked.").toByteArray(), false)

            var seen = ByteArray(0)
            WindowEvaluator(
                selfPackage = "chrisalexanderpop.lockin.app",
                loadBundle = { PolicyBundleFile.read(dir) },
                windowEvent = { _, _, _ -> ByteArray(0) },
                evaluate = { bundle, _, _ ->
                    seen = bundle
                    allow()
                },
                nowUnixMs = { 1 },
                utcOffsetMinutes = { 0 },
            ).onWindow("com.instagram.android", null, emptyList())

            assertTrue(seen.contentEquals(saved))
            assertTrue(seen.contentEquals(PolicyBundleFile.read(dir)))
            val bundle = PolicyBundle.parseFrom(seen)
            assertEquals("device-lock", bundle.commitment.activeLevelId)
            assertEquals("instagram", bundle.getFlows(0).id)
            val flow = bundle.flowsList.first { it.id == "editor" }
            assertEquals("com.instagram.android", flow.selectsList.single().key)
            assertTrue(flow.enabled)
            assertEquals(2, bundle.revision)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun changeReplacesTheFlowAndRemoveDropsIt() {
        val dir = tempDir()
        try {
            PolicyBundleFile.write(dir, startup())
            applyFlowEdit(dir, editor("first").toByteArray(), false)
            applyFlowEdit(dir, editor("changed").toByteArray(), false)

            val changed = PolicyBundle.parseFrom(PolicyBundleFile.read(dir))
            val flow = changed.flowsList.first { it.id == "editor" }
            assertEquals("changed", flow.summary)
            assertEquals(1, changed.flowsList.count { it.id == "editor" })
            assertEquals("instagram", changed.flowsList.first { it.id == "instagram" }.id)

            applyFlowEdit(dir, editor("changed").toByteArray(), true)
            val removed = PolicyBundle.parseFrom(PolicyBundleFile.read(dir))
            assertNull(removed.flowsList.find { it.id == "editor" })
            assertEquals("instagram", removed.flowsList.single().id)
            assertEquals("device-lock", removed.commitment.activeLevelId)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun startupSeedPutsTheSavedFlowBack() {
        val dir = tempDir()
        try {
            PolicyBundleFile.write(dir, startup())
            applyFlowEdit(dir, editor("kept").toByteArray(), false)
            PolicyBundleFile.write(dir, startup())
            assertNull(PolicyBundle.parseFrom(PolicyBundleFile.read(dir)).flowsList.find { it.id == "editor" })

            val restored = PolicyBundle.parseFrom(reapplyFlowEdits(dir))
            val flow = restored.flowsList.first { it.id == "editor" }
            assertEquals("kept", flow.summary)
            assertEquals("com.instagram.android", flow.selectsList.single().key)
            assertEquals("instagram", restored.flowsList.first { it.id == "instagram" }.id)
            assertEquals("device-lock", restored.commitment.activeLevelId)

            applyFlowEdit(dir, editor("kept").toByteArray(), true)
            PolicyBundleFile.write(dir, startup())
            val afterRemove = PolicyBundle.parseFrom(reapplyFlowEdits(dir))
            assertNull(afterRemove.flowsList.find { it.id == "editor" })
            assertEquals("instagram", afterRemove.flowsList.single().id)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun startupSeedPutsSavedProfilesNightAndSettingsBack() {
        val dir = tempDir()
        try {
            val edits = PolicyBundle.newBuilder()
                .addProfiles(Profile.newBuilder().setId("p1").setTitle("Study").setEnabled(true))
                .addNightPlans(NightPlan.newBuilder().setId("night").setEnabled(true))
                .setSettings(LockinSettings.newBuilder().setDayStartsMinute(240))
                .build()
            File(dir, FLOW_EDITS_NAME).writeBytes(edits.toByteArray())
            PolicyBundleFile.write(dir, startup())

            val restored = PolicyBundle.parseFrom(reapplyFlowEdits(dir))
            assertEquals("Study", restored.profilesList.single().title)
            assertEquals("night", restored.nightPlansList.single().id)
            assertEquals(240, restored.settings.dayStartsMinute)
            assertEquals("instagram", restored.flowsList.single().id)
            assertEquals("device-lock", restored.commitment.activeLevelId)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun corruptFlowWritesNothing() {
        val dir = tempDir()
        try {
            val original = startup()
            PolicyBundleFile.write(dir, original)
            try {
                applyFlowEdit(dir, byteArrayOf(1, 2, 3), false)
                fail("expected a rejected flow")
            } catch (_: IllegalArgumentException) {
            }
            assertTrue(original.contentEquals(PolicyBundleFile.read(dir)))
            assertFalse(File(dir, FLOW_EDITS_NAME).exists())

            try {
                applyFlowEdit(dir, Flow.newBuilder().setSummary("no id").build().toByteArray(), false)
                fail("expected an empty id to be rejected")
            } catch (_: IllegalArgumentException) {
            }
            assertTrue(original.contentEquals(PolicyBundleFile.read(dir)))
        } finally {
            dir.deleteRecursively()
        }
    }

    private fun tempDir(): File {
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-flow-edit-${System.nanoTime()}")
        check(dir.mkdirs())
        return dir
    }

    private fun startup(): ByteArray =
        PolicyBundle.newBuilder()
            .setRevision(1)
            .setCommitment(Commitment.newBuilder().setActiveLevelId("device-lock"))
            .addFlows(
                Flow.newBuilder()
                    .setId("instagram")
                    .setEnabled(true)
                    .setSummary("Instagram is blocked."),
            )
            .build()
            .toByteArray()

    private fun editor(summary: String): Flow =
        Flow.newBuilder()
            .setId("editor")
            .setEnabled(true)
            .setSummary(summary)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId("lockin.builtin.apps")
                    .setKind("app")
                    .setKey("com.instagram.android")
                    .setLabel("Instagram"),
            )
            .build()

    private fun allow(): ByteArray =
        Verdict.newBuilder().setDecision(Decision.DECISION_ALLOW).build().toByteArray()
}
