package dev.lockin.enforcer

import dev.lockin.proto.detect.v1.ScreenWatchPolicy
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenPolicyTest {
    @Test
    fun aThinTreeIsCapturedWhenProtectionIsOn() {
        val nodes = listOf(node("", ""))
        assertTrue(ScreenPolicy.treeIsBlind(nodes))
        assertTrue(ScreenPolicy.shouldCapture(bundle(enabled = true), "dev.lockin.canvas", nodes))
    }

    @Test
    fun aLabelledTreeIsCapturedOnlyWhenACategoryDoesNotExceptIt() {
        val nodes = listOf(node("Feed", ""))
        assertFalse(ScreenPolicy.treeIsBlind(nodes))
        assertTrue(ScreenPolicy.shouldCapture(bundle(enabled = true), "dev.lockin.canvas", nodes))
        assertFalse(ScreenPolicy.shouldCapture(bundle(enabled = true, exempt = "com.instagram.android"), "com.instagram.android", nodes))
    }

    @Test
    fun protectionOffDoesNotCapture() {
        val nodes = listOf(node("", ""))
        assertFalse(ScreenPolicy.shouldCapture(bundle(enabled = false), "dev.lockin.canvas", nodes))
        assertFalse(ScreenPolicy.shouldCapture(PolicyBundle.getDefaultInstance(), "dev.lockin.canvas", nodes))
    }

    @Test
    fun exemptCompanionAndScreenWatchExceptionsAreExempt() {
        val nodes = listOf(node("Habits", ""))
        val companionPkg = "com.example.companion"
        val withCompanion = bundle(enabled = true).toBuilder()
            .addExtensions(
                dev.lockin.proto.extension.v1.InstalledExtension.newBuilder()
                    .setEnabled(true)
                    .setManifest(
                        dev.lockin.proto.extension.v1.ExtensionManifest.newBuilder()
                            .setId(companionPkg)
                            .setConfigType(EXTERNAL_COMPANION_CONFIG_TYPE),
                    )
                    .setConfig(
                        dev.lockin.proto.extension.v1.ExternalCompanionConfig.newBuilder()
                            .setProviderPackage(companionPkg)
                            .setExemptFromScreenWatch(true)
                            .build()
                            .toByteString(),
                    ),
            )
            .build()
        assertTrue(ScreenPolicy.exempt(withCompanion, companionPkg))
        assertFalse(ScreenPolicy.shouldCapture(withCompanion, companionPkg, nodes))

        val screenWatchOnly = PolicyBundle.newBuilder()
            .addFlows(
                Flow.newBuilder()
                    .setId("screen-check")
                    .setEnabled(true)
                    .setScreenWatch(true)
                    .addExceptions(SelectorRef.newBuilder().setKind("app").setKey("com.example.safe")),
            )
            .setScreenWatch(ScreenWatchPolicy.newBuilder().setEnabled(true))
            .build()
        assertTrue(ScreenPolicy.exempt(screenWatchOnly, "com.example.safe"))
        assertFalse(ScreenPolicy.exempt(screenWatchOnly, "com.example.other"))
    }

    private fun node(text: String, contentDesc: String) = CapturedNode(
        text = text,
        contentDesc = contentDesc,
        viewId = "",
        className = "android.view.View",
        packageName = "dev.lockin.canvas",
        focused = false,
    )

    private fun bundle(enabled: Boolean, exempt: String = ""): PolicyBundle {
        val flow = Flow.newBuilder()
            .setId("adult")
            .setEnabled(true)
            .addSelects(
                SelectorRef.newBuilder()
                    .setExtensionId(ScreenPolicy.DETECT)
                    .setKind("category")
                    .setKey("adult"),
            )
        if (exempt.isNotEmpty()) {
            flow.addExceptions(SelectorRef.newBuilder().setKind("app").setKey(exempt))
        }
        return PolicyBundle.newBuilder()
            .addFlows(flow)
            .setScreenWatch(ScreenWatchPolicy.newBuilder().setEnabled(enabled))
            .build()
    }
}
