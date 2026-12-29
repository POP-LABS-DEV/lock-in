package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

@Scenario(id = "add-user", vectors = ["add-user"], tags = ["bypass"])
class AddUserScenario {
    @Test
    fun attack() {
        val id = "add-user"
        runReady(id) {
            val before = shell("pm list users")
            val refused = shell("pm create-user HarnessUser")
            val created = Regex("""created user id (\d+)""").find(refused)
            if (created != null) {
                shell("pm remove-user ${created.groupValues[1]}")
                Outcome.failed(id, "create-user succeeded: $refused")
            }
            val after = shell("pm list users")
            if (after != before) {
                Outcome.failed(id, "user list changed: $after")
            }
            if (!refused.contains("no_add_user")) {
                Outcome.failed(id, "create-user did not report no_add_user: $refused")
            }
            "pm create-user HarnessUser reports no_add_user and pm list users is unchanged"
        }
    }
}
