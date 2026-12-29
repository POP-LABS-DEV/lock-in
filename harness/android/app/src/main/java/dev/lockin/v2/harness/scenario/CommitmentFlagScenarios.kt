package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.FAKE_A11Y_COMPONENT
import dev.lockin.v2.harness.FAKE_A11Y_LABEL
import dev.lockin.v2.harness.FIXTURE_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.isA11yBound
import dev.lockin.v2.harness.permittedAccessibilityPackages
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userControlDisabledPackages
import org.junit.Test

private const val LOCKIN_A11Y = "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService"

@Scenario(id = "flag-freeze-installs", vectors = ["flag-freeze-installs"], tags = ["bypass"])
class FlagFreezeInstallsScenario {
    @Test
    fun attack() {
        val id = "flag-freeze-installs"
        runReady(id) {
            val path = shell("pm path $FIXTURE_PACKAGE")
                .lineSequence()
                .map { it.trim().removePrefix("package:") }
                .firstOrNull { it.endsWith(".apk") }
            if (path == null) {
                Outcome.failed(id, "$FIXTURE_PACKAGE has no apk path")
            }
            val refused = shell("pm install -r -t -g $path")
            if (!refused.contains("User restriction prevents installing")) {
                Outcome.failed(id, "install was not refused: $refused")
            }
            if (!shell("pm path $FIXTURE_PACKAGE").contains("package:")) {
                Outcome.failed(id, "the refused install removed $FIXTURE_PACKAGE")
            }
            "install of an already-present apk was refused"
        }
    }
}

@Scenario(id = "flag-accessibility", vectors = ["flag-accessibility"], tags = ["bypass"])
class FlagAccessibilityScenario {
    @Test
    fun attack() {
        val id = "flag-accessibility"
        runReady(id) {
            val original = shell("settings get secure enabled_accessibility_services").trim()
            try {
                val permitted = permittedAccessibilityPackages(shell("dumpsys device_policy"))
                if (permitted != setOf(TARGET_PACKAGE)) {
                    Outcome.failed(id, "permitted accessibility list was $permitted")
                }
                shell("settings put secure enabled_accessibility_services $original:$FAKE_A11Y_COMPONENT")
                SystemClock.sleep(1_000)
                val after = permittedAccessibilityPackages(shell("dumpsys device_policy"))
                if (after != setOf(TARGET_PACKAGE)) {
                    Outcome.failed(id, "enabling a second service changed the allow-list to $after")
                }
                val bound = shell("dumpsys accessibility")
                if (bound.contains(FAKE_A11Y_LABEL) || bound.contains(FAKE_A11Y_COMPONENT)) {
                    Outcome.failed(id, "the allow-list did not drop $FAKE_A11Y_COMPONENT")
                }
            } finally {
                shell("settings put secure enabled_accessibility_services $LOCKIN_A11Y")
            }
            if (original.isNotEmpty() && !isA11yBound()) {
                Outcome.failed(id, "restoring $LOCKIN_A11Y left the enforcer unbound")
            }
            "permitted accessibility list stayed $TARGET_PACKAGE and the other service did not bind"
        }
    }
}

@Scenario(id = "flag-user-control", vectors = ["flag-user-control"], tags = ["bypass"])
class FlagUserControlScenario {
    @Test
    fun attack() {
        val id = "flag-user-control"
        runReady(id) {
            val held = userControlDisabledPackages(shell("dumpsys device_policy"))
            if (held?.contains(TARGET_PACKAGE) != true) {
                Outcome.failed(id, "user-control set was $held")
            }
            val before = shell("pidof $TARGET_PACKAGE").trim()
            if (before.isEmpty()) {
                Outcome.failed(id, "$TARGET_PACKAGE was not running")
            }
            shell("am force-stop $TARGET_PACKAGE")
            val after = shell("pidof $TARGET_PACKAGE").trim()
            if (after != before) {
                Outcome.failed(id, "force-stop changed pid from $before to $after")
            }
            val disabled = shell("pm disable-user --user 0 $TARGET_PACKAGE")
            if (!disabled.contains("Cannot disable a protected package: $TARGET_PACKAGE")) {
                Outcome.failed(id, "disable was not refused: $disabled")
            }
            "force-stop left $TARGET_PACKAGE running and disable was refused"
        }
    }
}
