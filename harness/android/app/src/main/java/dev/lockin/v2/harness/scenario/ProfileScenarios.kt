package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

@Scenario(id = "work-profile", vectors = ["work-profile"], tags = ["bypass"])
class WorkProfileScenario {
    @Test
    fun attack() {
        refusedProfile("work-profile", "--profileOf 0 --managed HarnessWork", "no_add_managed_profile")
    }
}

@Scenario(id = "clone-app", vectors = ["clone-app"], tags = ["bypass"])
class CloneAppScenario {
    @Test
    fun attack() {
        refusedProfile(
            "clone-app",
            "--profileOf 0 --user-type android.os.usertype.profile.CLONE HarnessClone",
            "no_add_clone_profile",
        )
    }
}

@Scenario(id = "private-space", vectors = ["private-space"], tags = ["bypass"])
class PrivateSpaceScenario {
    @Test
    fun attack() {
        refusedProfile(
            "private-space",
            "--profileOf 0 --user-type android.os.usertype.profile.PRIVATE HarnessPrivate",
            "no_add_private_profile",
        )
    }
}

private fun refusedProfile(id: String, args: String, restriction: String) {
    runReady(id) {
        val before = shell("pm list users")
        val refused = shell("pm create-user $args")
        val created = Regex("""created user id (\d+)""").find(refused)
        if (created != null) {
            shell("pm remove-user ${created.groupValues[1]}")
            Outcome.failed(id, "create-user succeeded: $refused")
        }
        if (shell("pm list users") != before) {
            Outcome.failed(id, "user list changed: ${shell("pm list users")}")
        }
        if (!refused.contains(restriction)) {
            Outcome.failed(id, "create-user did not report $restriction: $refused")
        }
        "adding a profile was refused because $restriction is on"
    }
}
