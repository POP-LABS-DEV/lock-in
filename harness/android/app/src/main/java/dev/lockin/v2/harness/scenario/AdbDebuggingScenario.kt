package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userRestrictions
import org.junit.Test

@Scenario(
    id = "adb-debugging",
    vectors = ["adb-debugging"],
    tags = ["bypass", "adb-disconnect-pass"],
    last = true,
)
class AdbDebuggingScenario {
    @Test
    fun attack() {
        val id = "adb-debugging"
        runReady(id) {
            // DISALLOW_DEBUGGING_FEATURES drops adb. If this process dies here, the
            // host treats that disconnect as the pass. When the shell survives, release
            // the restriction before returning so adb is not left off.
            if (userRestrictions().contains("no_debugging_features")) {
                Outcome.failed(id, "no_debugging_features was already held")
            }
            val enabled = shell("settings get global adb_enabled").trim()
            if (enabled != "1") {
                Outcome.failed(id, "adb_enabled was ${enabled.ifEmpty { "<empty>" }}")
            }
            var held = false
            try {
                val line = try {
                    holdTamper("debugging")
                } catch (dropped: Throwable) {
                    if (!transportDropped(dropped)) throw dropped
                    return@runReady "no_debugging_features held"
                }
                if (!line.contains("held=true") || !line.contains("no_debugging_features")) {
                    Outcome.failed(id, "no_debugging_features was not held: ${flatText(line)}")
                }
                held = true
                val put = shell("settings put global adb_enabled 1")
                val after = shell("settings get global adb_enabled").trim()
                if (!userRestrictions().contains("no_debugging_features")) {
                    Outcome.failed(id, "dumpsys lost no_debugging_features")
                }
                if (after == "1") {
                    Outcome.failed(id, "adb_enabled stayed 1: ${flatText(put)}")
                }
                "no_debugging_features held and adb_enabled=${after.ifEmpty { "<empty>" }}"
            } finally {
                if (held) {
                    releaseTamper("debugging")
                    shell("settings put global adb_enabled 1")
                }
            }
        }
    }
}

private fun transportDropped(error: Throwable): Boolean {
    val message = error.message.orEmpty()
    return message.contains("pipe", ignoreCase = true) ||
        message.contains("closed", ignoreCase = true) ||
        message.contains("offline", ignoreCase = true) ||
        message.contains("reset", ignoreCase = true) ||
        message.contains("EBADF", ignoreCase = true)
}
