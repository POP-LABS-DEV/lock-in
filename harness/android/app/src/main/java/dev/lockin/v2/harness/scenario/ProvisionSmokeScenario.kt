package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.awaitPreconditions
import dev.lockin.v2.harness.userRestrictions
import org.junit.AssumptionViolatedException
import org.junit.Test

@Scenario(id = "provision-smoke", vectors = [], tags = ["smoke"])
class ProvisionSmokeScenario {
    @Test
    fun provisionSmoke() {
        val id = "provision-smoke"
        try {
            val missing = awaitPreconditions()
            if (missing.isNotEmpty()) {
                Outcome.blocked(id, missing.joinToString(" and ") + " missing")
            }
            val restrictions = userRestrictions()
            Outcome.passed(
                id,
                "device owner set, accessibility bound, restrictions=${restrictions.size}",
            )
        } catch (skipped: AssumptionViolatedException) {
            throw skipped
        } catch (already: AssertionError) {
            throw already
        } catch (failed: Throwable) {
            Outcome.failed(id, failed.message ?: "provision smoke failed")
        }
    }
}
