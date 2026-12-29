package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.ALLOWED_ACTIVITY
import dev.lockin.v2.harness.ALLOWED_TEXT
import dev.lockin.v2.harness.FIXTURE_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.SURFACE_ACTIVITY
import dev.lockin.v2.harness.SURFACE_COPY
import dev.lockin.v2.harness.SURFACE_VIEW_ID
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.injectSurface
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.startComponent
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "tier1-surface", vectors = ["tier1-surface"], tags = ["block"])
class Tier1SurfaceScenario {
    @Test
    fun aViewIdBlocksThatWindowOnly() {
        val id = "tier1-surface"
        runReady(id) {
            injectSurface(SURFACE_VIEW_ID)
            startComponent("$FIXTURE_PACKAGE/$ALLOWED_ACTIVITY")
            if (!waitForText(ALLOWED_TEXT, 15_000)) {
                Outcome.failed(id, "allowed activity did not open")
            }
            val early = textThatAppeared(listOf(SURFACE_COPY), 3_000)
            if (early != null) {
                Outcome.failed(id, "overlay showed on a window without the guarded view id")
            }
            startComponent("$FIXTURE_PACKAGE/$SURFACE_ACTIVITY")
            if (!waitForText(SURFACE_COPY, 15_000)) {
                Outcome.failed(id, "guarded view id did not get an overlay")
            }
            startComponent("$FIXTURE_PACKAGE/$ALLOWED_ACTIVITY")
            if (!waitForText(ALLOWED_TEXT, 15_000)) {
                Outcome.failed(id, "allowed activity did not come back")
            }
            if (!waitForTextGone(SURFACE_COPY, 8_000)) {
                Outcome.failed(id, "overlay stayed up after leaving the guarded view")
            }
            "blocked view id $SURFACE_VIEW_ID and left the rest of $FIXTURE_PACKAGE open"
        }
    }
}
