package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.CHROME_PACKAGE
import dev.lockin.v2.harness.INSTAGRAM_ACTIVITY
import dev.lockin.v2.harness.INSTAGRAM_COPY
import dev.lockin.v2.harness.INSTAGRAM_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.SETTINGS_GUARD_COPY
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.startComponent
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForPackage
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "startup-bundle", vectors = ["startup-bundle"], tags = ["block"])
class StartupBundleScenario {
    @Test
    fun theStartupBundleBlocksInstagramAndLeavesChromeOpen() {
        val id = "startup-bundle"
        runReady(id) {
            if (!shell("pm path $INSTAGRAM_PACKAGE").contains("package:")) {
                Outcome.failed(id, "$INSTAGRAM_PACKAGE is not installed")
            }
            if (!shell("pm path $CHROME_PACKAGE").contains("package:")) {
                Outcome.failed(id, "$CHROME_PACKAGE is not installed")
            }
            shell("am force-stop $INSTAGRAM_PACKAGE")
            startComponent(INSTAGRAM_ACTIVITY)
            if (!waitForText(INSTAGRAM_COPY, 15_000)) {
                Outcome.failed(id, "startup bundle did not block Instagram")
            }
            goHome()
            if (!waitForTextGone(INSTAGRAM_COPY, 8_000)) {
                Outcome.failed(id, "Instagram overlay stayed up after leaving the app")
            }
            shell("am force-stop $CHROME_PACKAGE")
            shell(
                "am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -p $CHROME_PACKAGE",
            )
            if (!waitForPackage(CHROME_PACKAGE, 15_000)) {
                Outcome.failed(id, "Chrome did not come to the foreground")
            }
            val shown = textThatAppeared(listOf(INSTAGRAM_COPY, SETTINGS_GUARD_COPY), 3_000)
            if (shown != null) {
                Outcome.failed(id, "startup bundle overlaid Chrome: $shown")
            }
            "startup bundle blocked Instagram and left Chrome open"
        }
    }
}
