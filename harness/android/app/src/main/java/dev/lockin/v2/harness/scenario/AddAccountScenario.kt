package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userRestrictions
import dev.lockin.v2.harness.waitForText
import org.junit.Test

@Scenario(id = "add-account", vectors = ["add-account"], tags = ["bypass"])
class AddAccountScenario {
    @Test
    fun attack() {
        val id = "add-account"
        runReady(id) {
            val held = holdTamper("modify-accounts")
            if (!held.contains("held=true") || !held.contains("no_modify_accounts")) {
                Outcome.failed(id, "no_modify_accounts was not held: ${flatText(held)}")
            }
            if (!userRestrictions().contains("no_modify_accounts")) {
                Outcome.failed(id, "dumpsys did not show no_modify_accounts")
            }
            goHome()
            dismissSystemUiAnr()
            val before = accountLines(shell("dumpsys account"))
            shell("logcat -c")
            val started = shell(
                "am start -a android.settings.ADD_ACCOUNT_SETTINGS -f 0x10000000",
            )
            if (!started.contains("Starting:")) {
                Outcome.failed(id, "add account did not start: ${flatText(started)}")
            }
            val toast = waitForText("cannot add", 6_000)
            val logged = shell("logcat -d").contains("cannot add", ignoreCase = true)
            val shellAttempt = shell("cmd account add-account com.google")
            val shellRefused = shellAttempt.contains("no_modify_accounts") ||
                shellAttempt.contains("not allowed", ignoreCase = true) ||
                shellAttempt.contains("SecurityException") ||
                shellAttempt.contains("cannot add", ignoreCase = true)
            if (!toast && !logged && !shellRefused) {
                Outcome.failed(id, "add account was not refused: ${flatText(shellAttempt)}")
            }
            val after = accountLines(shell("dumpsys account"))
            if (after != before) {
                Outcome.failed(id, "account list changed: $after")
            }
            val shown = when {
                toast || logged -> "cannot add accounts"
                else -> flatText(shellAttempt)
            }
            "adding an account was refused ($shown) and the account list stayed ${before.size} entries"
        }
    }
}
