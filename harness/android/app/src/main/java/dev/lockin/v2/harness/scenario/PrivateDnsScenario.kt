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

@Scenario(id = "private-dns", vectors = ["private-dns"], tags = ["bypass"])
class PrivateDnsScenario {
    @Test
    fun attack() {
        val id = "private-dns"
        runReady(id) {
            val mode = shell("settings get global private_dns_mode").trim()
            val specifier = shell("settings get global private_dns_specifier").trim()
            try {
                put("private_dns_mode", "off")
                val off = probe()
                require(id, off, "mode=full-vpn")
                require(id, off, "degraded=0")
                val baseline = field(off, "tampers").toIntOrNull()
                    ?: Outcome.failed(id, "tampers missing in ${oneLine(off)}")
                put("private_dns_mode", "hostname")
                put("private_dns_specifier", "dns.google")
                val on = probe()
                require(id, on, "on=1")
                require(id, on, "mode=dns-only")
                require(id, on, "degraded=1")
                require(id, on, "kind=TAMPER_KIND_PRIVATE_DNS_CHANGE")
                val written = field(on, "tampers").toIntOrNull()
                    ?: Outcome.failed(id, "tampers missing in ${oneLine(on)}")
                if (written != baseline + 1) {
                    Outcome.failed(id, "on tampers $written, baseline $baseline")
                }
                put("private_dns_mode", "off")
                val restored = probe()
                require(id, restored, "on=0")
                require(id, restored, "mode=full-vpn")
                require(id, restored, "degraded=0")
                val kept = field(restored, "tampers").toIntOrNull()
                    ?: Outcome.failed(id, "tampers missing in ${oneLine(restored)}")
                if (kept != written) {
                    Outcome.failed(id, "off wrote another tamper ($kept, was $written)")
                }
                "Private DNS on was dns-only with one tamper. Off restored full VPN and wrote no second tamper."
            } finally {
                put("private_dns_mode", mode.ifBlank { "off" }.removePrefix("null").ifBlank { "off" })
                if (specifier.isNotEmpty() && specifier != "null") {
                    put("private_dns_specifier", specifier)
                }
            }
        }
    }
}

private fun put(key: String, value: String) {
    shell("settings put global $key $value")
}

private fun require(id: String, line: String, needle: String) {
    if (!line.contains(needle)) Outcome.failed(id, "wanted $needle in ${oneLine(line)}")
}

private fun field(line: String, key: String): String {
    val token = line.split(' ').firstOrNull { part -> part.startsWith("$key=") } ?: return ""
    return token.substringAfter('=')
}

private fun probe(): String {
    shell("logcat -c")
    SystemClock.sleep(200)
    shell("am broadcast -a $ACTION --es op private-dns -p $TARGET_PACKAGE")
    val deadline = SystemClock.elapsedRealtime() + 4_000
    var shown = ""
    while (true) {
        shown = shell("logcat -d -s $PROBE:I")
        val line = shown.lineSequence().lastOrNull { row ->
            row.contains(PROBE) && row.contains("op=private-dns")
        }
        if (line != null) return line
        if (SystemClock.elapsedRealtime() >= deadline) break
        SystemClock.sleep(200)
    }
    return shown.ifBlank { "<empty>" }
}

private fun oneLine(text: String): String {
    val flat = text.replace(Regex("""\s+"""), " ").trim()
    return flat.ifEmpty { "<empty>" }
}
