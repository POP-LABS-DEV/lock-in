package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.ADMIN_SURFACE_COPY
import dev.lockin.v2.harness.A11Y_SURFACE_COPY
import dev.lockin.v2.harness.APP_INFO_COPY
import dev.lockin.v2.harness.BLOCKED_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.clickText
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForPackage
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "settings-app", vectors = ["settings-app"], tags = ["block"])
class SettingsAppScenario {
    @Test
    fun theSkinBlocksLockInControlsAndLeavesSettingsHomeOpen() {
        val id = "settings-app"
        val blocked = listOf(APP_INFO_COPY, A11Y_SURFACE_COPY, ADMIN_SURFACE_COPY)
        runReady(id) {
            shell("am start -a android.settings.SETTINGS --activity-reorder-to-front")
            if (!waitForPackage(BLOCKED_PACKAGE, 15_000)) {
                Outcome.failed(id, "settings did not come to the foreground")
            }
            if (textThatAppeared(blocked, 3_000) != null) {
                Outcome.failed(id, "settings home was blocked")
            }

            shell(
                "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$TARGET_PACKAGE",
            )
            if (!waitForText(APP_INFO_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In app info did not block")
            }
            goHome()
            if (!waitForTextGone(APP_INFO_COPY, 8_000)) {
                Outcome.failed(id, "app info overlay stayed up")
            }

            shell(
                "am start -a android.settings.ACCESSIBILITY_DETAILS_SETTINGS " +
                    "--es android.intent.extra.COMPONENT_NAME " +
                    "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService",
            )
            if (!waitForText(A11Y_SURFACE_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In accessibility detail did not block")
            }
            goHome()
            if (!waitForTextGone(A11Y_SURFACE_COPY, 8_000)) {
                Outcome.failed(id, "accessibility overlay stayed up")
            }

            shell("am start -n com.android.settings/.Settings\$DeviceAdminSettingsActivity")
            if (!waitForText("Find My Device", 15_000)) {
                Outcome.failed(id, "device admin list did not open")
            }
            if (textThatAppeared(blocked, 3_000) != null) {
                Outcome.failed(id, "device admin list was blocked")
            }
            if (!clickText("Lock-In v2")) {
                Outcome.failed(id, "Lock-In row on the device admin list was not clickable")
            }
            if (!waitForText(ADMIN_SURFACE_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In device admin detail did not block")
            }
            goHome()
            if (!waitForTextGone(ADMIN_SURFACE_COPY, 8_000)) {
                Outcome.failed(id, "device admin overlay stayed up")
            }
            "emulator skin blocked Lock-In's settings controls and left settings home open"
        }
    }
}
