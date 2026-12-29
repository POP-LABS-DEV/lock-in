package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.BLOCKED_PACKAGE
import dev.lockin.v2.harness.LOCKIN_ACTIVITY
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.injectBlock
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.startComponent
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForPackage
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "own-package", vectors = ["own-package"], tags = ["block"])
class OwnPackageScenario {
    @Test
    fun lockInDoesNotOverlayItself() {
        val id = "own-package"
        val settingsCopy = "$BLOCKED_PACKAGE is blocked."
        val selfCopy = "$TARGET_PACKAGE is blocked."
        runReady(id) {
            injectBlock(BLOCKED_PACKAGE)
            injectBlock(BLOCKED_PACKAGE)
            shell("am force-stop $BLOCKED_PACKAGE")
            shell("am start -a android.settings.SETTINGS")
            if (!waitForText(settingsCopy, 15_000)) {
                Outcome.failed(id, "settings overlay did not show")
            }
            startComponent(LOCKIN_ACTIVITY)
            if (!waitForPackage(TARGET_PACKAGE, 25_000)) {
                Outcome.failed(id, "$TARGET_PACKAGE did not come to the foreground")
            }
            if (!waitForText(settingsCopy, 3_000)) {
                Outcome.failed(id, "opening Lock-In cleared the overlay that was already up")
            }
            goHome()
            if (!waitForTextGone(settingsCopy, 8_000)) {
                Outcome.failed(id, "overlay stayed up on the home screen")
            }
            injectBlock(TARGET_PACKAGE)
            injectBlock(TARGET_PACKAGE)
            startComponent(LOCKIN_ACTIVITY)
            if (!waitForPackage(TARGET_PACKAGE, 20_000)) {
                Outcome.failed(id, "$TARGET_PACKAGE did not return to the foreground")
            }
            val shown = textThatAppeared(listOf(selfCopy), 3_000)
            if (shown != null) {
                Outcome.failed(id, "Lock-In overlaid its own package")
            }
            "Lock-In left its own windows alone, including while a block overlay was up"
        }
    }
}
