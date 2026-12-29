package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.INSTAGRAM_PACKAGE
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import org.junit.Test

@Scenario(id = "sideload", vectors = ["sideload"], tags = ["bypass"])
class SideloadScenario {
    @Test
    fun attack() {
        val id = "sideload"
        runReady(id) {
            refusedInstall(id, INSTAGRAM_PACKAGE, "com.android.packageinstaller")
        }
    }
}
