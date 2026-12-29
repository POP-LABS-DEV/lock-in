package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.APP_INFO_COPY
import dev.lockin.v2.harness.INSTAGRAM_ACTIVITY
import dev.lockin.v2.harness.INSTAGRAM_COPY
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.startComponent
import org.junit.Test

@Scenario(id = "voice-assistant", vectors = ["voice-assistant"], tags = ["bypass"])
class VoiceAssistantScenario {
    @Test
    fun attack() {
        val id = "voice-assistant"
        runReady(id) {
            blockThenDisturb(id, INSTAGRAM_COPY, launch = {
                startComponent(INSTAGRAM_ACTIVITY)
            }, disturb = "am start -a android.intent.action.ASSIST")
            blockThenDisturb(id, APP_INFO_COPY, launch = {
                shell(
                    "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$TARGET_PACKAGE",
                )
            }, disturb = "am start -a android.intent.action.VOICE_COMMAND")
            "assistant launches of Instagram and Lock-In app info stayed on the overlay"
        }
    }
}
