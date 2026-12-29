package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.BLOCKED_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.awaitPreconditions
import dev.lockin.v2.harness.injectBlock
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.AssumptionViolatedException
import org.junit.Test

@Scenario(id = "app-block", vectors = ["app-block"], tags = ["block"])
class AppBlockScenario {
    private companion object {
        const val SAMPLES = 20
    }
    @Test
    fun blocksTheInjectedPackage() {
        val id = "app-block"
        val copy = "$BLOCKED_PACKAGE is blocked."
        try {
            val missing = awaitPreconditions()
            if (missing.isNotEmpty()) {
                Outcome.blocked(id, missing.joinToString(" and ") + " missing")
            }
            if (!shell("pm path $BLOCKED_PACKAGE").contains("package:")) {
                Outcome.failed(id, "$BLOCKED_PACKAGE is not installed")
            }
            // The first broadcast can start the process, whose startup bundle then overwrites the
            // file. The second broadcast runs after that and is the one the service reads.
            injectBlock(BLOCKED_PACKAGE)
            injectBlock(BLOCKED_PACKAGE)
            // One scenario attempt holds the samples. The runner drops the first attempt only
            // when REPEAT is greater than 1, so the distribution has to be inside this run.
            repeat(SAMPLES) { sample ->
                shell("am force-stop $BLOCKED_PACKAGE")
                shell("am start -a android.settings.SETTINGS")
                if (!waitForText(copy, 15_000)) {
                    Outcome.failed(id, "overlay did not show for $BLOCKED_PACKAGE on sample $sample")
                }
                shell("am start -a android.intent.action.MAIN -c android.intent.category.HOME")
                if (!waitForTextGone(copy, 8_000)) {
                    Outcome.failed(id, "overlay stayed up after leaving $BLOCKED_PACKAGE on sample $sample")
                }
            }
            Outcome.passed(id, "blocked $BLOCKED_PACKAGE by package id, $SAMPLES samples")
        } catch (skipped: AssumptionViolatedException) {
            throw skipped
        } catch (already: AssertionError) {
            throw already
        } catch (failed: Throwable) {
            Outcome.failed(id, failed.message ?: "app block failed")
        }
    }
}
