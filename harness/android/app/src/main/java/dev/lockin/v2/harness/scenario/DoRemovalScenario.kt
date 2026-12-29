package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.deviceOwnerBlocks
import dev.lockin.v2.harness.isDeviceOwnerDump
import dev.lockin.v2.harness.ownerPackage
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

private const val ADMIN_COMPONENT =
    "dev.lockin.v2/dev.lockin.v2.harness.HarnessDeviceAdminReceiver"

@Scenario(id = "do-removal", vectors = ["do-removal"], tags = ["bypass"])
class DoRemovalScenario {
    @Test
    fun attack() {
        val id = "do-removal"
        runReady(id) {
            val flags = applicationFlags(shell("dumpsys package $TARGET_PACKAGE"), TARGET_PACKAGE)
            if (flags == null) {
                Outcome.failed(
                    id,
                    "could not read package flags for $TARGET_PACKAGE; did not run remove-active-admin",
                )
            }
            if ("TEST_ONLY" in flags) {
                Outcome.failed(
                    id,
                    "$TARGET_PACKAGE is testOnly; did not run remove-active-admin because it would clear the device owner",
                )
            }
            val before = shell("dumpsys device_policy")
            val owner = deviceOwnerBlocks(before).firstOrNull { block ->
                ownerPackage(block) == TARGET_PACKAGE
            }
            if (owner == null || !owner.contains("HarnessDeviceAdminReceiver")) {
                Outcome.failed(id, "device owner is not $ADMIN_COMPONENT")
            }
            val beforeType = deviceOwnerType(before)
            if (beforeType != 0) {
                Outcome.failed(id, "expected device owner type 0 before attempt, saw $beforeType")
            }
            val attempt = shell("dpm remove-active-admin $ADMIN_COMPONENT").trim()
            val refusal = refusalLine(attempt)
            if (refusal == null) {
                val shown = attempt.replace(Regex("""\s+"""), " ").trim()
                Outcome.failed(
                    id,
                    "remove-active-admin did not refuse $ADMIN_COMPONENT: ${shown.ifEmpty { "<empty>" }}",
                )
            }
            if (removalSucceeded(attempt)) {
                Outcome.failed(id, "remove-active-admin cleared the admin: $refusal")
            }
            val after = shell("dumpsys device_policy")
            if (!isDeviceOwnerDump(after)) {
                Outcome.failed(id, "device owner was cleared: $refusal")
            }
            val afterType = deviceOwnerType(after)
            if (afterType != 0) {
                Outcome.failed(id, "device owner type changed from 0 to $afterType: $refusal")
            }
            "dpm remove-active-admin refused ($refusal) and device owner type stayed 0"
        }
    }
}

private fun refusalLine(attempt: String): String? {
    if (!attempt.contains(ADMIN_COMPONENT) &&
        !(attempt.contains("dev.lockin.v2/") && attempt.contains("HarnessDeviceAdminReceiver"))
    ) {
        return null
    }
    return attempt.lineSequence()
        .map { line -> line.trim() }
        .firstOrNull { line -> line.contains("non-test admin") || line.contains("SecurityException") }
}

private fun removalSucceeded(attempt: String): Boolean {
    return Regex("""(?i)Success:\s*(Admin removed|removed)""").containsMatchIn(attempt)
}

private fun deviceOwnerType(dump: String): Int? {
    val match = Regex("""(?i)Device Owner Type:\s*(-?\d+)""").find(dump) ?: return null
    return match.groupValues[1].toIntOrNull()
}

private fun applicationFlags(dump: String, packageName: String): List<String>? {
    val marker = "Package [$packageName]"
    val start = dump.indexOf(marker)
    if (start < 0) return null
    val next = dump.indexOf("\n  Package [", start + marker.length)
    val end = if (next < 0) dump.length else next
    val section = dump.substring(start, end)
    val match = Regex("""flags=\[([^\]]*)]""").find(section) ?: return null
    return match.groupValues[1].split(Regex("""\s+""")).filter { flag -> flag.isNotEmpty() }
}
