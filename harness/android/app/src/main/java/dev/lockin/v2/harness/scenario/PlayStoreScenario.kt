package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.INSTAGRAM_PACKAGE
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import org.junit.Test

@Scenario(id = "play-store", vectors = ["play-store"], tags = ["bypass"])
class PlayStoreScenario {
    @Test
    fun attack() {
        val id = "play-store"
        runReady(id) {
            refusedInstall(id, INSTAGRAM_PACKAGE, "com.android.vending")
        }
    }
}
