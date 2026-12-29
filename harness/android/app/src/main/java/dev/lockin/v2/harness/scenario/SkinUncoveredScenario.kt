package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.BLOCKED_PACKAGE
import dev.lockin.v2.harness.CHROME_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.SETTINGS_GUARD_COPY
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.clickText
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.injectUncovered
import dev.lockin.v2.harness.homePackage
import dev.lockin.v2.harness.openLauncherDrawer
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForPackage
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "skin-uncovered", vectors = ["skin-uncovered"], tags = ["block"])
class SkinUncoveredScenario {
    @Test
    fun theLabelBlocksSettingsAndTheLauncherIconStaysOpen() {
        val id = "skin-uncovered"
        runReady(id) {
            injectUncovered()
            val launcher = homePackage()
            if (launcher.isEmpty()) {
                Outcome.failed(id, "home package did not resolve")
            }
            openLauncherDrawer()
            if (!waitForPackage(launcher, 8_000) || !waitForText("Lock-In", 8_000)) {
                Outcome.failed(id, "launcher drawer did not show the Lock-In icon")
            }
            if (textThatAppeared(listOf(SETTINGS_GUARD_COPY), 3_000) != null) {
                Outcome.failed(id, "launcher icon named Lock-In got the settings overlay")
            }

            shell("am start -a android.settings.SETTINGS --activity-reorder-to-front")
            if (!waitForPackage(BLOCKED_PACKAGE, 15_000)) {
                Outcome.failed(id, "settings did not come to the foreground")
            }
            if (textThatAppeared(listOf(SETTINGS_GUARD_COPY), 3_000) != null) {
                Outcome.failed(id, "settings home was blocked without the Lock-In label")
            }

            shell(
                "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$TARGET_PACKAGE",
            )
            if (!waitForText(SETTINGS_GUARD_COPY, 15_000)) {
                Outcome.failed(id, "app info did not block on the Lock-In label")
            }

            goHome()
            if (!waitForTextGone(SETTINGS_GUARD_COPY, 8_000)) {
                Outcome.failed(id, "settings overlay stayed up after leaving settings")
            }
            openLauncherDrawer()
            if (!waitForText("Lock-In", 8_000)) {
                Outcome.failed(id, "launcher drawer lost the Lock-In icon")
            }
            if (textThatAppeared(listOf(SETTINGS_GUARD_COPY), 3_000) != null) {
                Outcome.failed(id, "returning to the launcher icon raised the settings overlay")
            }

            shell(
                "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$CHROME_PACKAGE",
            )
            if (!waitForText("Chrome", 15_000)) {
                Outcome.failed(id, "Chrome app info did not open")
            }
            if (textThatAppeared(listOf(SETTINGS_GUARD_COPY), 3_000) != null) {
                Outcome.failed(id, "Chrome app info was blocked")
            }

            shell("am start -a android.settings.ACCESSIBILITY_SETTINGS --activity-reorder-to-front")
            if (!waitForText("TalkBack", 15_000)) {
                Outcome.failed(id, "accessibility list did not open")
            }
            if (textThatAppeared(listOf(SETTINGS_GUARD_COPY), 3_000) != null) {
                Outcome.failed(id, "accessibility list was blocked because it names Lock-In")
            }

            shell(
                "am start -a android.settings.ACCESSIBILITY_DETAILS_SETTINGS " +
                    "--es android.intent.extra.COMPONENT_NAME " +
                    "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService",
            )
            if (!waitForText(SETTINGS_GUARD_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In accessibility detail did not block")
            }
            goHome()
            if (!waitForTextGone(SETTINGS_GUARD_COPY, 8_000)) {
                Outcome.failed(id, "overlay stayed up after the accessibility detail")
            }

            shell("am start -n com.android.settings/.Settings\$DeviceAdminSettingsActivity")
            if (!waitForText("Find My Device", 15_000)) {
                Outcome.failed(id, "device admin list did not open")
            }
            if (textThatAppeared(listOf(SETTINGS_GUARD_COPY), 3_000) != null) {
                Outcome.failed(id, "device admin list was blocked because it names Lock-In")
            }
            if (!clickText("Lock-In v2")) {
                Outcome.failed(id, "Lock-In row on the device admin list was not clickable")
            }
            if (!waitForText(SETTINGS_GUARD_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In device admin detail did not block")
            }

            goHome()
            if (!waitForTextGone(SETTINGS_GUARD_COPY, 8_000)) {
                Outcome.failed(id, "overlay stayed up after the device admin detail")
            }
            "uncovered skin blocked Lock-In's own settings controls and left other apps open"
        }
    }
}
