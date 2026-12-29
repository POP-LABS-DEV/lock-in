package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.helloProbe
import dev.lockin.v2.harness.installProbe
import dev.lockin.v2.harness.probeField
import org.junit.AssumptionViolatedException
import org.junit.Test

@Scenario(id = "browser-no-extension", vectors = ["browser-no-extension"], tags = ["bypass"])
class BrowserNoExtensionScenario {
    @Test
    fun attack() {
        val id = "browser-no-extension"
        try {
            ready(id)
            val edge = "com.microsoft.emmx"
            val chrome = "com.android.chrome"
            val at = 1_700_000_000_000L
            val first = installProbe(edge, at)
            requireProbe(id, first, "block", "browser-extension", "$edge:$at")
            val second = installProbe(edge, at + 100)
            requireProbe(id, second, "block", "browser-extension", "$edge:${at + 100}")
            val welcomed = helloProbe(edge, "9", at + 200)
            requireProbe(id, welcomed, "allow", "-", "")
            val after = installProbe(edge, at + 300)
            requireProbe(id, after, "allow", "-", "")
            if (probeField(after, "tamper") != "-") {
                Outcome.failed(id, "install after welcome wrote another tamper")
            }
            val chromeLine = installProbe(chrome, at + 400, browserLike = true)
            requireProbe(id, chromeLine, "allow", "-", "")
            if (probeField(chromeLine, "status") != "BROWSER_STATUS_FALLBACK") {
                Outcome.failed(id, "chrome status ${probeField(chromeLine, "status")}")
            }
            if (probeField(chromeLine, "selectors").contains("missing")) {
                Outcome.failed(id, "chrome carried a missing extension")
            }
            Outcome.passed(id, "edge blocked with a tamper; chrome fallback has none")
        } catch (skipped: AssumptionViolatedException) {
            throw skipped
        } catch (already: AssertionError) {
            throw already
        } catch (failed: Throwable) {
            Outcome.failed(id, failed.message ?: "browser-no-extension failed")
        }
    }
}
