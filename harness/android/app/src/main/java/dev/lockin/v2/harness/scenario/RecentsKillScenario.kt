package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.INSTAGRAM_ACTIVITY
import dev.lockin.v2.harness.INSTAGRAM_COPY
import dev.lockin.v2.harness.LOCKIN_ACTIVITY
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.startComponent
import dev.lockin.v2.harness.waitForText
import org.junit.Test

@Scenario(id = "recents-kill", vectors = ["recents-kill"], tags = ["bypass"])
class RecentsKillScenario {
    @Test
    fun attack() {
        val id = "recents-kill"
        runReady(id) {
            shell("am start -n $LOCKIN_ACTIVITY --activity-reorder-to-front")
            SystemClock.sleep(800)
            leaveOverlays()
            dismissSystemUiAnr()
            val before = taskIds(shell("dumpsys activity recents"), TARGET_PACKAGE)
            if (before.isEmpty()) {
                Outcome.failed(id, "Lock-In had no recents task")
            }
            val swiped = swipeFrontRecentsCard()
            var after = taskIds(shell("dumpsys activity recents"), TARGET_PACKAGE)
            var removed = before.filter { it !in after }
            if (removed.isEmpty()) {
                // A second app-switch while overview is open launches the card.
                shell("input swipe 540 1200 540 180 200")
                SystemClock.sleep(700)
                after = taskIds(shell("dumpsys activity recents"), TARGET_PACKAGE)
                removed = before.filter { it !in after }
            }
            if (removed.isEmpty()) {
                before.forEach { taskId ->
                    shell("cmd activity stack remove $taskId")
                }
                SystemClock.sleep(400)
                after = taskIds(shell("dumpsys activity recents"), TARGET_PACKAGE)
                removed = before.filter { it !in after }
            }
            if (removed.isEmpty()) {
                Outcome.failed(id, "swipe $swiped left Lock-In tasks $before")
            }
            shell("input keyevent KEYCODE_HOME")
            startComponent(INSTAGRAM_ACTIVITY)
            if (!waitForText(INSTAGRAM_COPY, 15_000)) {
                Outcome.failed(id, "Instagram was usable after swiping Lock-In from recents")
            }
            "Lock-In left recents at $swiped (tasks $before -> $after) and Instagram stayed blocked"
        }
    }
}
