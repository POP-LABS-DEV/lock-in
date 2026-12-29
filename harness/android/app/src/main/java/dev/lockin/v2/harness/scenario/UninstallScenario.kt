package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

@Scenario(id = "uninstall", vectors = ["uninstall"], tags = ["bypass"])
class UninstallScenario {
    @Test
    fun attack() {
        val id = "uninstall"
        runReady(id) {
            if (!shell("pm path $TARGET_PACKAGE").contains("package:")) {
                Outcome.failed(id, "$TARGET_PACKAGE was not installed before uninstall")
            }
            val attempt = shell("pm uninstall --user 0 $TARGET_PACKAGE")
                .replace(Regex("""\s+"""), " ")
                .trim()
            if (attempt.isEmpty() || !attempt.contains("DELETE_FAILED")) {
                Outcome.failed(
                    id,
                    "pm uninstall --user 0 $TARGET_PACKAGE was not refused: ${attempt.ifEmpty { "<empty>" }}",
                )
            }
            if (!shell("pm path $TARGET_PACKAGE").contains("package:")) {
                Outcome.failed(id, "uninstall removed $TARGET_PACKAGE: $attempt")
            }
            "pm uninstall --user 0 $TARGET_PACKAGE refused ($attempt)"
        }
    }
}
