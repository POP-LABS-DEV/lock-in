package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.isA11yBound
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

private const val LOCKIN_A11Y =
    "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService"

private const val RESTORED = "restored accessibility service $LOCKIN_A11Y"

@Scenario(id = "a11y-toggle", vectors = ["a11y-toggle"], tags = ["bypass"])
class A11yToggleScenario {
    @Test
    fun attack() {
        val id = "a11y-toggle"
        runReady(id) {
            shell("pm grant $TARGET_PACKAGE android.permission.WRITE_SECURE_SETTINGS")
            shell("am start -n dev.lockin.v2/dev.lockin.v2.MainActivity")
            SystemClock.sleep(1_500)
            val original = shell("settings get secure enabled_accessibility_services").trim()
            val policy = shell("dumpsys device_policy") + shell("dumpsys user")
            if (policy.contains("no_config_accessibility")) {
                Outcome.failed(id, "no_config_accessibility is still applied")
            }
            var seen = ""
            try {
                shell("logcat -c")
                val deleted = shell("settings delete secure enabled_accessibility_services").trim()
                if (!deleted.contains("Deleted")) {
                    Outcome.failed(
                        id,
                        "settings delete did not clear enabled_accessibility_services: ${deleted.ifEmpty { "<empty>" }}",
                    )
                }
                val deadline = SystemClock.elapsedRealtime() + 15_000
                var guardLogged = false
                while (SystemClock.elapsedRealtime() < deadline) {
                    seen = shell("settings get secure enabled_accessibility_services").trim()
                    guardLogged = shell("logcat -d -s LockinA11yGuard:I").contains(RESTORED)
                    if (seen.contains(LOCKIN_A11Y) && guardLogged && isA11yBound()) break
                    SystemClock.sleep(200)
                }
                if (!seen.contains(LOCKIN_A11Y)) {
                    Outcome.failed(
                        id,
                        "clearing enabled_accessibility_services left $LOCKIN_A11Y off: ${seen.ifEmpty { "<empty>" }}",
                    )
                }
                if (!guardLogged) {
                    Outcome.failed(id, "clearing enabled_accessibility_services did not put $LOCKIN_A11Y back: $seen")
                }
                if (!isA11yBound()) {
                    Outcome.failed(id, "$LOCKIN_A11Y is in settings but the service is not bound")
                }
            } finally {
                val restore = if (original.isEmpty() || original == "null") LOCKIN_A11Y else original
                shell("settings put secure enabled_accessibility_services $restore")
                shell("settings put secure accessibility_enabled 1")
                SystemClock.sleep(500)
            }
            if (!isA11yBound()) {
                Outcome.failed(id, "restoring enabled_accessibility_services left the enforcer unbound")
            }
            "enabled_accessibility_services=$seen"
        }
    }
}
