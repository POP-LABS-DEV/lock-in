package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userRestrictions
import org.junit.Test

private const val PROBE_ACTION = "dev.lockin.v2.harness.PROBE_GRANT"
private const val INSTALLS = "no_install_apps"
private const val MISSING_GRANT = "FREEZE_INSTALLS:MISSING_GRANT"
private const val GRANT_LEVEL = "FREEZE_INSTALLS:GRANT_LEVEL"
private const val APPLIED_FREEZE = "applied=FREEZE_INSTALLS"

@Scenario(id = "grant-required", vectors = ["grant-required"], tags = ["bypass"])
class GrantRequiredScenario {
    @Test
    fun attack() {
        val id = "grant-required"
        runReady(id) {
            if (!installsFrozen()) {
                Outcome.failed(id, "$INSTALLS was not set")
            }
            try {
                val missing = probe("loosen", "none")
                if (!missing.contains("loosen") || !missing.contains(MISSING_GRANT)) {
                    Outcome.failed(id, "loosen with no grant logged ${oneLine(missing)}")
                }
                if (!installsFrozen()) {
                    Outcome.failed(id, "$INSTALLS was cleared with no grant")
                }
                val wrongLevel = probe("loosen", "wrong-level")
                if (!wrongLevel.contains("loosen") || !wrongLevel.contains(GRANT_LEVEL)) {
                    Outcome.failed(id, "loosen with the wrong level logged ${oneLine(wrongLevel)}")
                }
                if (!installsFrozen()) {
                    Outcome.failed(id, "$INSTALLS was cleared with the wrong grant level")
                }
                val live = send("loosen", "live")
                if (installsFrozen()) {
                    Outcome.failed(id, "a live grant left $INSTALLS set: ${oneLine(live)}")
                }
                val tightened = probe("tighten", "none")
                if (!tightened.contains("tighten") || !tightened.contains(APPLIED_FREEZE)) {
                    Outcome.failed(id, "turning freeze installs on logged ${oneLine(tightened)}")
                }
                if (!installsFrozen()) {
                    Outcome.failed(id, "turning freeze installs on left $INSTALLS unset")
                }
            } finally {
                send("tighten", "none")
            }
            "$INSTALLS stayed set until a live grant, then came back with no grant"
        }
    }
}

private fun installsFrozen(): Boolean = userRestrictions().contains(INSTALLS)

private fun probe(direction: String, grant: String): String {
    shell("logcat -c")
    SystemClock.sleep(200)
    val broadcast = send(direction, grant)
    val deadline = SystemClock.elapsedRealtime() + 2_000
    var shown = ""
    while (true) {
        shown = shell("logcat -d -s LockinGrantProbe:I")
        val line = shown.lineSequence().lastOrNull { row ->
            row.contains("LockinGrantProbe") && row.contains(direction)
        }
        if (line != null) return line
        if (SystemClock.elapsedRealtime() >= deadline) break
        SystemClock.sleep(200)
    }
    return shown.ifBlank { oneLine(broadcast) }
}

private fun send(direction: String, grant: String): String {
    val command =
        "am broadcast -a $PROBE_ACTION --es direction $direction --es grant $grant -p $TARGET_PACKAGE"
    return shell(command)
}

private fun oneLine(text: String): String {
    val flat = text.replace(Regex("""\s+"""), " ").trim()
    return flat.ifEmpty { "<empty>" }
}
