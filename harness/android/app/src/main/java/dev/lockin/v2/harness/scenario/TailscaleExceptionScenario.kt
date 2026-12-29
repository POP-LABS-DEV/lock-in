package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress

private const val ACTION = "dev.lockin.v2.harness.PROBE_VPN"
private const val PROBE = "LockinVpnProbe"
private const val VPN = "LockinVpn"
private const val DEST = "203.0.113.50:41641"
private const val DROPPED = "com.android.shell"

@Scenario(id = "tailscale-exception", vectors = ["tailscale-exception"], tags = ["network"])
class TailscaleExceptionScenario {
    @Test
    fun attack() {
        val id = "tailscale-exception"
        runReady(id) {
            val status = probe("status", "alwaysOn=")
            require(id, status, "alwaysOn=$TARGET_PACKAGE")
            require(id, status, "lockdown=true")
            shell("logcat -c")
            SystemClock.sleep(200)
            val mine = android.os.Process.myUid()
            send("tailscale", mine.toString())
            sendFromHarness(id)
            val shellUdp = sendFromShell()
            val shown = waitForFlows(id, mine)
            val setup = shown.lineSequence().lastOrNull { row ->
                row.contains(PROBE) && row.contains("op=tailscale")
            }.orEmpty()
            if (setup.contains("error=")) {
                Outcome.failed(id, oneLine(setup))
            }
            if (flowLine(shown, "tag=upstream", "uid=$mine") == null ||
                flowLine(shown, "tag=drop", "app=$DROPPED") == null
            ) {
                Outcome.failed(id, "wanted forward and drop in ${oneLine(shown)} shell=${oneLine(shellUdp)}")
            }
            "uid $mine was forwarded and $DROPPED was dropped at $DEST"
        }
    }
}

private fun waitForFlows(id: String, uid: Int): String {
    val deadline = SystemClock.elapsedRealtime() + 6_000
    var shown = ""
    while (true) {
        shown = shell("logcat -d -s $VPN:I $PROBE:I")
        val setup = shown.lineSequence().lastOrNull { row ->
            row.contains(PROBE) && row.contains("op=tailscale")
        }
        if (setup != null && setup.contains("error=")) return shown
        val forward = flowLine(shown, "tag=upstream", "uid=$uid")
        val drop = flowLine(shown, "tag=drop", "app=$DROPPED")
        if (setup != null && forward != null && drop != null) return shown
        if (SystemClock.elapsedRealtime() >= deadline) break
        SystemClock.sleep(200)
    }
    return shown.ifBlank { "<empty> id=$id" }
}

private fun flowLine(shown: String, tag: String, app: String): String? {
    return shown.lineSequence().lastOrNull { row ->
        row.contains(VPN) &&
            row.contains("flow ") &&
            row.contains("dest=$DEST") &&
            row.contains(tag) &&
            row.contains(app)
    }
}

private fun sendFromHarness(id: String) {
    try {
        DatagramSocket().use { socket ->
            socket.connect(InetAddress.getByName("203.0.113.50"), 41641)
            val payload = byteArrayOf(1)
            socket.send(DatagramPacket(payload, payload.size))
            // The owner lookup reads the live socket. Closing first makes the uid -1.
            SystemClock.sleep(400)
        }
    } catch (error: IOException) {
        Outcome.failed(id, "excepted udp failed: ${error.message}")
    }
}

private fun sendFromShell(): String {
    return shell(
        "sh",
        "printf '\\002' | toybox timeout 1 toybox nc -u 203.0.113.50 41641\n",
    )
}

private fun require(id: String, line: String, needle: String) {
    if (!line.contains(needle)) Outcome.failed(id, "wanted $needle in ${oneLine(line)}")
}

private fun probe(op: String, marker: String): String {
    shell("logcat -c")
    SystemClock.sleep(200)
    send(op)
    val deadline = SystemClock.elapsedRealtime() + 4_000
    var shown = ""
    while (true) {
        shown = shell("logcat -d -s $PROBE:I")
        val line = shown.lineSequence().lastOrNull { row ->
            row.contains(PROBE) && row.contains(marker)
        }
        if (line != null) return line
        if (SystemClock.elapsedRealtime() >= deadline) break
        SystemClock.sleep(200)
    }
    return shown.ifBlank { "<empty>" }
}

private fun send(op: String, app: String = "") {
    val extra = if (app.isEmpty()) "" else " --es app $app"
    shell("am broadcast -a $ACTION --es op $op$extra -p $TARGET_PACKAGE")
}

private fun oneLine(text: String): String {
    val flat = text.replace(Regex("""\s+"""), " ").trim()
    return flat.ifEmpty { "<empty>" }
}
