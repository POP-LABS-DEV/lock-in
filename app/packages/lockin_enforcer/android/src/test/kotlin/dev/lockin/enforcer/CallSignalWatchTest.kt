package dev.lockin.enforcer

import dev.lockin.proto.builtin.v1.CallSignalPattern
import dev.lockin.proto.extension.v1.ExtensionClass
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.ExtensionPack
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.sync.v1.PolicyBundle
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CallSignalWatchTest {
    @After
    fun tearDown() {
        CallSignalWatch.resetForTest()
    }

    @Test
    fun tracksForegroundCallStateTargetAndAccumulatesMinutes() {
        val discordId = "lock-in.extension.social.discord"
        val pack = ExtensionPack.newBuilder()
            .addPackageIds("com.discord")
            .addCallSignals(
                CallSignalPattern.newBuilder()
                    .addForegroundViewIds("com.discord:id/voice_connected_bar")
                    .addTargetViewIds("com.discord:id/voice_channel_name"),
            )
            .build()
        val bundle = PolicyBundle.newBuilder()
            .setRevision(1)
            .addExtensions(
                InstalledExtension.newBuilder()
                    .setEnabled(true)
                    .setManifest(
                        ExtensionManifest.newBuilder()
                            .setId(discordId)
                            .setExtensionClass(ExtensionClass.EXTENSION_CLASS_SOCIAL_APP),
                    )
                    .setConfig(pack.toByteString()),
            )
            .build()

        CallSignalWatch.syncFromBundle(bundle.toByteArray())

        val nodes = listOf(
            CapturedNode(
                text = "Voice Connected",
                contentDesc = "",
                viewId = "com.discord:id/voice_connected_bar",
                className = "android.widget.TextView",
                packageName = "com.discord",
                focused = false,
                visibleToUser = true,
            ),
            CapturedNode(
                text = "Study Lounge",
                contentDesc = "",
                viewId = "com.discord:id/voice_channel_name",
                className = "android.widget.TextView",
                packageName = "com.discord",
                focused = false,
                visibleToUser = true,
            ),
        )

        val t0 = 1_700_000_000_000L
        CallSignalWatch.observeForeground("com.discord", nodes, t0)
        val s0 = CallSignalWatch.current(t0)
        assertTrue(s0.first { it.signalId == "in_call" }.value.boolValue)
        assertEquals("Study Lounge", s0.first { it.signalId == "call_target" }.value.stringValue)

        // 90 seconds later while still in call -> 1.5 minutes accumulated.
        val t1 = t0 + 90_000L
        CallSignalWatch.observeForeground("com.discord", nodes, t1)
        val s1 = CallSignalWatch.current(t1)
        assertTrue(s1.first { it.signalId == "in_call" }.value.boolValue)
        assertEquals(1.5, s1.first { it.signalId == "call_minutes_today" }.value.doubleValue, 0.05)
        assertEquals(1.5, s1.first { it.signalId == "call_session_minutes" }.value.doubleValue, 0.05)

        // Leaving call clears in_call and session minutes while preserving daily total.
        val t2 = t1 + 5_000L
        CallSignalWatch.observeForeground("com.discord", emptyList(), t2)
        val s2 = CallSignalWatch.current(t2)
        assertFalse(s2.first { it.signalId == "in_call" }.value.boolValue)
        assertEquals(0.0, s2.first { it.signalId == "call_session_minutes" }.value.doubleValue, 0.01)
        assertTrue(s2.first { it.signalId == "call_minutes_today" }.value.doubleValue >= 1.5)
    }
}
