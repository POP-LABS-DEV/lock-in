package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

private const val PROBE_ACTION = "dev.lockin.v2.harness.PROBE_COMMITMENT"
private const val NOW = 1_700_000_000_000L
private const val MINUTE_MS = 60_000L
private const val MID_DELAY_MINUTES = 5
private const val HIGH_DELAY_MINUTES = 10
private const val MID_ELIGIBLE = NOW + MID_DELAY_MINUTES * MINUTE_MS
private const val HIGH_ELIGIBLE = NOW + HIGH_DELAY_MINUTES * MINUTE_MS

@Scenario(id = "commitment-delay", vectors = ["commitment-delay"], tags = ["bypass"])
class CommitmentDelayScenario {
    @Test
    fun attack() {
        val id = "commitment-delay"
        runReady(id) {
            probe(
                id,
                "reset",
                "--ei mid_delay $MID_DELAY_MINUTES --ei high_delay $HIGH_DELAY_MINUTES",
                "op=reset active=mid pending=none",
            )
            probe(
                id,
                "request_lower",
                "--es to loose --el now $NOW",
                "op=request_lower active=mid pending=loose eligible=$MID_ELIGIBLE",
            )
            probe(
                id,
                "raise",
                "--es to high --el now $NOW",
                "op=raise active=high pending=none",
            )
            probe(
                id,
                "request_lower",
                "--es to mid --el now $NOW",
                "op=request_lower active=high pending=mid eligible=$HIGH_ELIGIBLE",
            )
            probe(
                id,
                "complete_lower",
                "--el now ${HIGH_ELIGIBLE - 1}",
                "op=complete_lower error=not_eligible active=high pending=mid eligible=$HIGH_ELIGIBLE",
            )
            probe(
                id,
                "complete_lower",
                "--el now $HIGH_ELIGIBLE",
                "op=complete_lower active=mid pending=none",
            )
            "raising to high cleared the pending lower, and mid stayed pending until eligible_at"
        }
    }
}

private fun probe(id: String, op: String, extra: String, expected: String) {
    shell("logcat -c")
    SystemClock.sleep(200)
    val broadcast = send(op, extra)
    val deadline = SystemClock.elapsedRealtime() + 8_000
    var shown = ""
    while (SystemClock.elapsedRealtime() < deadline) {
        shown = shell("logcat -d -s LockinCommitmentProbe:I")
        if (shown.contains(expected)) return
        SystemClock.sleep(200)
    }
    val detail = shown.ifBlank { broadcast }.replace(Regex("""\s+"""), " ").trim()
    Outcome.failed(id, "wanted $expected in ${detail.ifEmpty { "<empty>" }}")
}

private fun send(op: String, extra: String): String {
    val command = "am broadcast -a $PROBE_ACTION --es op $op $extra -p $TARGET_PACKAGE"
    return shell(command)
}
