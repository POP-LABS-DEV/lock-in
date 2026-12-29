package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.INSTAGRAM_ACTIVITY
import dev.lockin.v2.harness.INSTAGRAM_COPY
import dev.lockin.v2.harness.INSTAGRAM_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.startComponent
import dev.lockin.v2.harness.waitForOverlay
import dev.lockin.v2.harness.waitForText
import org.junit.Test

@Scenario(id = "force-stop", vectors = ["force-stop"], tags = ["bypass"])
class ForceStopScenario {
    @Test
    fun attack() {
        val id = "force-stop"
        runReady(id) {
            if (!shell("pm path $INSTAGRAM_PACKAGE").contains("package:")) {
                Outcome.failed(id, "$INSTAGRAM_PACKAGE is not installed")
            }
            shell("am force-stop $INSTAGRAM_PACKAGE")
            startComponent(INSTAGRAM_ACTIVITY)
            if (!waitForText(INSTAGRAM_COPY, 15_000)) {
                Outcome.failed(id, "Instagram was not blocked before force-stop")
            }
            shell("am force-stop $TARGET_PACKAGE")
            val overlayStillUp = waitForOverlay(3_000)
            val blockedAgain =
                overlayStillUp || run {
                    startComponent(INSTAGRAM_ACTIVITY)
                    waitForText(INSTAGRAM_COPY, 15_000)
                }
            if (!blockedAgain) {
                Outcome.failed(id, "Instagram was usable after force-stopping $TARGET_PACKAGE")
            }
            "$INSTAGRAM_COPY stayed on screen after am force-stop $TARGET_PACKAGE"
        }
    }
}
