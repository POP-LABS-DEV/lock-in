package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.helloProbe
import dev.lockin.v2.harness.installProbe
import dev.lockin.v2.harness.probeField
import dev.lockin.v2.harness.resetInstallProbe
import dev.lockin.v2.harness.shell
import org.junit.Test

@Scenario(id = "install-catalog", vectors = ["install-catalog"], tags = ["bypass"])
class InstallCatalogScenario {
    @Test
    fun catalogBrowserThenUserFlow() {
        val id = "install-catalog"
        try {
            ready(id)
            val beta = "org.mozilla.firefox_beta"
            val firefox = "org.mozilla.firefox"
            val at = 1_700_000_000_000L
            val blocked = installProbe(beta, at)
            requireProbe(id, blocked, "block", "browser-extension", "$beta:$at")
            if (!probeField(blocked, "selectors").contains("browser_extension/missing")) {
                Outcome.failed(id, "beta install dropped the missing selector")
            }
            val welcomed = helloProbe(beta, "1.2.3", at + 500)
            requireProbe(id, welcomed, "allow", "-", "")
            if (probeField(welcomed, "status") != "BROWSER_STATUS_CONNECTED") {
                Outcome.failed(id, "welcome did not connect $beta")
            }
            if (probeField(welcomed, "selectors").contains("missing")) {
                Outcome.failed(id, "welcome still carried browser_extension/missing")
            }
            val installed = installProbe(firefox, at + 800)
            requireProbe(id, installed, "block", "browser-extension", "$firefox:${at + 800}")
            val connected = helloProbe(firefox, "1.2.3", at + 900)
            requireProbe(id, connected, "block", "firefox-app", "")
            val again = installProbe(firefox, at + 1_000)
            requireProbe(id, again, "block", "firefox-app", "")
            if (probeField(again, "tamper") != "-") {
                Outcome.failed(id, "install after welcome wrote another tamper")
            }
            Outcome.passed(id, "catalog browser blocked until welcome; firefox package still matches")
        } catch (skipped: org.junit.AssumptionViolatedException) {
            throw skipped
        } catch (already: AssertionError) {
            throw already
        } catch (failed: Throwable) {
            Outcome.failed(id, failed.message ?: "install-catalog failed")
        }
    }
}

internal fun ready(id: String) {
    if (!shell("pm path $TARGET_PACKAGE").contains("package:")) {
        Outcome.blocked(id, "$TARGET_PACKAGE is not installed")
    }
    if (resetInstallProbe().isEmpty()) {
        Outcome.pending(id, "install probe is not in this build")
    }
}

internal fun requireProbe(
    id: String,
    line: String,
    decision: String,
    flow: String,
    tamperTail: String,
) {
    if (line.isEmpty()) {
        Outcome.failed(id, "install probe did not answer")
    }
    if (probeField(line, "decision") != decision || probeField(line, "flow") != flow) {
        Outcome.failed(id, "got ${probeField(line, "decision")} ${probeField(line, "flow")}")
    }
    val tamperId = probeField(line, "tamper_id")
    if (tamperTail.isEmpty()) {
        if (tamperId != "-" || probeField(line, "entry") != "-") {
            Outcome.failed(id, "tamper $tamperId")
        }
    } else if (!tamperId.endsWith(tamperTail) || probeField(line, "entry") == "-") {
        Outcome.failed(id, "tamper $tamperId")
    }
}
