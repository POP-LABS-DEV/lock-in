package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.BLOCKED_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.injectBlock
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForPackage
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "app-allow", vectors = ["app-allow"], tags = ["block"])
class AppAllowScenario {
    @Test
    fun anUnlistedPackageStaysOpen() {
        val id = "app-allow"
        val settingsCopy = "$BLOCKED_PACKAGE is blocked."
        val other = "com.example.not.installed"
        val otherCopy = "$other is blocked."
        runReady(id) {
            if (!shell("pm path $BLOCKED_PACKAGE").contains("package:")) {
                Outcome.failed(id, "$BLOCKED_PACKAGE is not installed")
            }
            injectBlock(BLOCKED_PACKAGE)
            injectBlock(BLOCKED_PACKAGE)
            shell("am force-stop $BLOCKED_PACKAGE")
            shell("am start -a android.settings.SETTINGS")
            if (!waitForText(settingsCopy, 15_000)) {
                Outcome.failed(id, "settings overlay did not show before the allow check")
            }
            injectBlock(other)
            injectBlock(other)
            goHome()
            if (!waitForTextGone(settingsCopy, 8_000)) {
                Outcome.failed(id, "settings overlay stayed up after leaving settings")
            }
            shell("am force-stop $BLOCKED_PACKAGE")
            shell("am start -a android.settings.SETTINGS")
            if (!waitForPackage(BLOCKED_PACKAGE, 15_000)) {
                Outcome.failed(id, "settings did not come to the foreground")
            }
            val shown = textThatAppeared(listOf(settingsCopy, otherCopy), 3_000)
            if (shown != null) {
                Outcome.failed(id, "overlay showed for a package that is not selected: $shown")
            }
            "settings stayed open while $other was the blocked package"
        }
    }
}
