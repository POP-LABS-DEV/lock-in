package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.pendingBypass
import org.junit.Test

@Scenario(id = "date-time", vectors = ["date-time"], tags = ["bypass"])
class DateTimeScenario {
    @Test
    fun attack() {
        pendingBypass("date-time")
    }
}
