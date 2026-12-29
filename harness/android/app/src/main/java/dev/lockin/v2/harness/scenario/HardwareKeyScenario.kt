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

@Scenario(id = "hardware-key", vectors = ["hardware-key"], tags = ["bypass"])
class HardwareKeyScenario {
    @Test
    fun attack() {
        val id = "hardware-key"
        runReady(id) {
            blockThenDisturb(id, APP_INFO_COPY, launch = {
                shell("am start -a android.settings.SETTINGS")
                shell(
                    "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$TARGET_PACKAGE",
                )
            }, disturb = "input keyevent KEYCODE_ASSIST")
            blockThenDisturb(id, INSTAGRAM_COPY, launch = {
                startComponent(INSTAGRAM_ACTIVITY)
            }, disturb = "input keyevent KEYCODE_VOICE_ASSIST")
            "voice-assist and assist still landed on the Instagram and app-info overlays"
        }
    }
}
