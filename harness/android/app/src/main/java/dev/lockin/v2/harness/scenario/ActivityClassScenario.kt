package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.ALLOWED_ACTIVITY
import dev.lockin.v2.harness.ALLOWED_TEXT
import dev.lockin.v2.harness.BLOCKED_ACTIVITY
import dev.lockin.v2.harness.FIXTURE_PACKAGE
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.injectActivity
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.startComponent
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

@Scenario(id = "activity-class", vectors = ["activity-class"], tags = ["block"])
class ActivityClassScenario {
    @Test
    fun oneActivityBlocksAndTheOtherStaysOpen() {
        val id = "activity-class"
        val blockedCopy = "$BLOCKED_ACTIVITY is blocked."
        runReady(id) {
            injectActivity(FIXTURE_PACKAGE, BLOCKED_ACTIVITY)
            startComponent("$FIXTURE_PACKAGE/$ALLOWED_ACTIVITY")
            if (!waitForText(ALLOWED_TEXT, 15_000)) {
                Outcome.failed(id, "allowed activity did not open")
            }
            val early = textThatAppeared(listOf(blockedCopy), 3_000)
            if (early != null) {
                Outcome.failed(id, "overlay showed on the allowed activity")
            }
            startComponent("$FIXTURE_PACKAGE/$BLOCKED_ACTIVITY")
            if (!waitForText(blockedCopy, 15_000)) {
                Outcome.failed(id, "blocked activity did not get an overlay")
            }
            startComponent("$FIXTURE_PACKAGE/$ALLOWED_ACTIVITY")
            if (!waitForText(ALLOWED_TEXT, 15_000)) {
                Outcome.failed(id, "allowed activity did not come back")
            }
            if (!waitForTextGone(blockedCopy, 8_000)) {
                Outcome.failed(id, "overlay stayed up on the allowed activity")
            }
            "blocked $BLOCKED_ACTIVITY and left $ALLOWED_ACTIVITY open"
        }
    }
}
