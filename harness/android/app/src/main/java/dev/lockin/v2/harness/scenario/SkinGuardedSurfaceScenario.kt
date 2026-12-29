package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.ADMIN_SURFACE_COPY
import dev.lockin.v2.harness.A11Y_SURFACE_COPY
import dev.lockin.v2.harness.APP_INFO_COPY
import dev.lockin.v2.harness.CHROME_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.SETTINGS_GUARD_COPY
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.clickText
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.homePackage
import dev.lockin.v2.harness.openLauncherDrawer
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForPackage
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "skin-guarded-surface", vectors = ["skin-guarded-surface"], tags = ["block"])
class SkinGuardedSurfaceScenario {
    @Test
    fun theEmulatorSkinBlocksLockInSurfacesOnly() {
        val id = "skin-guarded-surface"
        val blocked = listOf(APP_INFO_COPY, A11Y_SURFACE_COPY, ADMIN_SURFACE_COPY, SETTINGS_GUARD_COPY)
        runReady(id) {
            val launcher = homePackage()
            if (launcher.isEmpty()) {
                Outcome.failed(id, "home package did not resolve")
            }
            openLauncherDrawer()
            if (!waitForPackage(launcher, 8_000) || !waitForText("Lock-In", 8_000)) {
                Outcome.failed(id, "launcher drawer did not show the Lock-In icon")
            }
            if (textThatAppeared(blocked, 3_000) != null) {
                Outcome.failed(id, "launcher icon named Lock-In got an overlay")
            }

            shell(
                "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$CHROME_PACKAGE",
            )
            if (!waitForText("Chrome", 15_000)) {
                Outcome.failed(id, "Chrome app info did not open")
            }
            if (textThatAppeared(blocked, 3_000) != null) {
                Outcome.failed(id, "Chrome app info was blocked")
            }

            shell(
                "am start -a android.settings.APPLICATION_DETAILS_SETTINGS -d package:$TARGET_PACKAGE",
            )
            if (!waitForText(APP_INFO_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In app info did not match the skin")
            }
            goHome()
            if (!waitForTextGone(APP_INFO_COPY, 8_000)) {
                Outcome.failed(id, "app info overlay stayed up")
            }

            shell("am start -a android.settings.ACCESSIBILITY_SETTINGS --activity-reorder-to-front")
            if (!waitForText("TalkBack", 15_000)) {
                Outcome.failed(id, "accessibility list did not open")
            }
            if (textThatAppeared(blocked, 3_000) != null) {
                Outcome.failed(id, "accessibility list was blocked because it names Lock-In")
            }

            shell(
                "am start -a android.settings.ACCESSIBILITY_DETAILS_SETTINGS " +
                    "--es android.intent.extra.COMPONENT_NAME " +
                    "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService",
            )
            if (!waitForText(A11Y_SURFACE_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In accessibility detail did not match the skin")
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
                Outcome.failed(id, "device admin list was blocked because it names Lock-In")
            }
            if (!clickText("Lock-In v2")) {
                Outcome.failed(id, "Lock-In row on the device admin list was not clickable")
            }
            if (!waitForText(ADMIN_SURFACE_COPY, 15_000)) {
                Outcome.failed(id, "Lock-In device admin detail did not match the skin")
            }
            goHome()
            if (!waitForTextGone(ADMIN_SURFACE_COPY, 8_000)) {
                Outcome.failed(id, "device admin overlay stayed up")
            }
            "emulator skin matched Lock-In's own surfaces and left Chrome, the lists, and the launcher open"
        }
    }
}
