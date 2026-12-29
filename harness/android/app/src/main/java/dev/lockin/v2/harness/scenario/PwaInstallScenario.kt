package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.installProbe
import dev.lockin.v2.harness.probeField
import org.junit.AssumptionViolatedException
import org.junit.Test

@Scenario(id = "pwa-install", vectors = ["pwa-install"], tags = ["bypass"])
class PwaInstallScenario {
    @Test
    fun attack() {
        val id = "pwa-install"
        try {
            ready(id)
            val webapk = "org.chromium.webapk.a"
            val at = 1_700_000_000_000L
            val reddit = installProbe(
                webapk,
                at,
                host = "HTTPS://user:pass@Old.Reddit.com:443/r/pics?x=1",
            )
            requireProbe(id, reddit, "block", "reddit", "")
            if (!probeField(reddit, "selectors").contains("lockin.builtin.web/host/old.reddit.com")) {
                Outcome.failed(id, "site install dropped the host")
            }
            val other = installProbe(webapk, at + 50, host = "https://notreddit.com/r/pics")
            requireProbe(id, other, "allow", "-", "")
            Outcome.passed(id, "site install hit the host block and a different host stayed open")
        } catch (skipped: AssumptionViolatedException) {
            throw skipped
        } catch (already: AssertionError) {
            throw already
        } catch (failed: Throwable) {
            Outcome.failed(id, failed.message ?: "pwa-install failed")
        }
    }
}
