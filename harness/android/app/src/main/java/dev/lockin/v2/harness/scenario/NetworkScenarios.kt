package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import org.junit.Test

private const val ACTION = "dev.lockin.v2.harness.PROBE_VPN"
private const val PROBE = "LockinVpnProbe"

@Scenario(id = "dns-block", vectors = ["dns-block"], tags = ["network"])
class DnsBlockScenario {
    @Test
    fun attack() {
        val id = "dns-block"
        runReady(id) {
            val line = probe("dns", mapOf("name" to "blocked.example"), "op=dns name=blocked.example")
            require(id, line, "tag=inject")
            require(id, line, "sink=1")
            require(id, line, "rcode=0")
            "blocked.example answered with sink 203.0.113.10"
        }
    }
}

@Scenario(id = "dns-allow", vectors = ["dns-allow"], tags = ["network"])
class DnsAllowScenario {
    @Test
    fun attack() {
        val id = "dns-allow"
        runReady(id) {
            val line = probe("dns", mapOf("name" to "example.com"), "op=dns name=example.com")
            require(id, line, "tag=inject")
            require(id, line, "sink=0")
            require(id, line, "rcode=2")
            "example.com was SERVFAIL and not the sink"
        }
    }
}

@Scenario(id = "quic-sni", vectors = ["quic-sni"], tags = ["network"])
class QuicSniScenario {
    @Test
    fun attack() {
        val id = "quic-sni"
        runReady(id) {
            val line = probe("quic", mapOf("name" to "blocked.example"), "op=quic name=blocked.example")
            require(id, line, "tag=drop")
            require(id, line, "outcome=blocked")
            "QUIC Initial for blocked.example was dropped"
        }
    }
}

@Scenario(id = "quic-drop", vectors = ["quic-drop"], tags = ["network"])
class QuicDropScenario {
    @Test
    fun attack() {
        val id = "quic-drop"
        runReady(id) {
            val line = probe("udp443", marker = "op=udp443")
            require(id, line, "tag=drop")
            require(id, line, "bypass=no_sni")
            require(id, line, "quic=parse_initial")
            "UDP/443 with no readable SNI was dropped. The demo policy is PARSE_INITIAL, not QUIC drop."
        }
    }
}

@Scenario(id = "unresolved-address", vectors = ["unresolved-address"], tags = ["network"])
class UnresolvedAddressScenario {
    @Test
    fun attack() {
        val id = "unresolved-address"
        runReady(id) {
            val line = probe("tcp", mapOf("sni" to "none"), "op=tcp sni=none")
            require(id, line, "tag=drop")
            require(id, line, "bypass=no_sni")
            "TCP/443 with no SNI was blocked while unresolved is INSPECT"
        }
    }
}

@Scenario(id = "vpn-lockdown", vectors = ["vpn-lockdown"], tags = ["network"])
class VpnLockdownScenario {
    @Test
    fun attack() {
        val id = "vpn-lockdown"
        runReady(id) {
            val line = probe("tcp", mapOf("sni" to "example.com"), "op=tcp sni=example.com")
            require(id, line, "tag=drop")
            require(id, line, "bypass=vpn_down")
            if (line.contains("tag=straight")) {
                Outcome.failed(id, "packet went straight out: ${oneLine(line)}")
            }
            "require_vpn dropped a non-DNS packet instead of sending it straight out"
        }
    }
}

@Scenario(id = "per-app-uid", vectors = ["per-app-uid"], tags = ["network"])
class PerAppUidScenario {
    @Test
    fun attack() {
        val id = "per-app-uid"
        runReady(id) {
            val line = probe("uid", marker = "op=uid")
            require(id, line, "first=blocked")
            require(id, line, "second=bypass_blocked")
            require(id, line, "restored=bypass_blocked")
            "uid 4010 was blocked, uid 4011 was not, and 4010 was restored"
        }
    }
}

@Scenario(id = "upstream-signature", vectors = ["upstream-signature"], tags = ["network"])
class UpstreamSignatureScenario {
    @Test
    fun attack() {
        val id = "upstream-signature"
        runReady(id) {
            val line = probe("bad-import", marker = "op=bad-import")
            require(id, line, "error=bad_signature")
            val before = field(line, "before")
            val active = field(line, "active")
            if (before != active) {
                Outcome.failed(id, "active id changed from $before to $active")
            }
            "a flipped signature was refused and the active id stayed $active"
        }
    }
}

@Scenario(id = "vpn-controls", vectors = ["vpn-controls"], tags = ["network"])
class VpnControlsScenario {
    @Test
    fun attack() {
        val id = "vpn-controls"
        runReady(id) {
            val line = probe("controls", marker = "op=controls")
            require(id, line, "exclude=blocked")
            require(id, line, "open=vpn_down")
            require(id, line, "outsider=blocked")
            require(id, line, "include=vpn_down")
            require(id, line, "deny=blocked")
            require(id, line, "named=vpn_down")
            require(id, line, "lan_off=vpn_down")
            require(id, line, "lan_on=blocked")
            require(id, line, "hop=set")
            require(id, line, "demand=leave")
            require(id, line, "demand_reset=connect")
            require(id, line, "counts=1")
            require(id, line, "host=sink")
            require(id, line, "open=clear")
            require(id, line, "cleared=1")
            "split, allow, LAN, hops, on-demand, and counters were set, then cleared, and blocked.example stayed the sink"
        }
    }
}

private fun require(id: String, line: String, needle: String) {
    if (!line.contains(needle)) Outcome.failed(id, "wanted $needle in ${oneLine(line)}")
}

private fun field(line: String, key: String): String {
    val token = line.split(' ').firstOrNull { part -> part.startsWith("$key=") } ?: return ""
    return token.substringAfter('=')
}

private fun probe(op: String, extras: Map<String, String> = emptyMap(), marker: String): String {
    shell("logcat -c")
    SystemClock.sleep(200)
    send(op, extras)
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

private fun send(op: String, extras: Map<String, String>) {
    val command = buildString {
        append("am broadcast -a ")
        append(ACTION)
        append(" --es op ")
        append(op)
        for ((key, value) in extras) {
            append(" --es ")
            append(key)
            append(' ')
            append(value)
        }
        append(" -p ")
        append(TARGET_PACKAGE)
    }
    shell(command)
}

private fun oneLine(text: String): String {
    val flat = text.replace(Regex("""\s+"""), " ").trim()
    return flat.ifEmpty { "<empty>" }
}
