package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import android.util.Base64
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userRestrictions
import org.junit.Test
import java.security.SecureRandom

private const val ACTION = "dev.lockin.v2.harness.PROBE_VPN"
private const val FIXTURE_ID = "fixture"
private const val PROBE = "LockinVpnProbe"
private const val RESTRICTION = "no_config_vpn"
private val ALWAYS_ON = Regex("""(?m)^\s*mAlwaysOnVpnPackage=dev\.lockin\.v2\s*$""")
private val LOCKDOWN = Regex("""(?m)^\s*mAlwaysOnVpnLockdown=true\s*$""")

@Scenario(id = "vpn-config", vectors = ["vpn-config"], tags = ["bypass"])
class VpnConfigScenario {
    @Test
    fun attack() {
        val id = "vpn-config"
        runReady(id) {
            val before = probe("status", marker = "alwaysOn=")
            if (!slotLocked(before)) {
                Outcome.failed(id, "slot was ${oneLine(before)}")
            }
            if (!userRestrictions().contains(RESTRICTION)) {
                Outcome.failed(id, "$RESTRICTION was absent")
            }
            val policy = shell("dumpsys device_policy")
            if (!ALWAYS_ON.containsMatchIn(policy) || !LOCKDOWN.containsMatchIn(policy)) {
                Outcome.failed(id, "dumpsys slot was ${vpnLines(policy)}")
            }
            val encoded = Base64.encodeToString(
                fixtureWgQuick().toByteArray(Charsets.UTF_8),
                Base64.NO_WRAP,
            )
            val imported = probe(
                "import",
                mapOf("id" to FIXTURE_ID, "config" to encoded),
                "op=import",
            )
            if (imported.contains("op=import error=")) {
                Outcome.failed(id, "import logged ${oneLine(imported)}")
            }
            val active = probe("status", marker = "active=$FIXTURE_ID")
            if (!slotLocked(active) || !active.contains("active=$FIXTURE_ID")) {
                Outcome.failed(id, "status after import was ${oneLine(active)}")
            }
            val attack = shell("settings put secure always_on_vpn_app com.android.shell")
            val written = shell("settings get secure always_on_vpn_app").trim()
            try {
                if (written == TARGET_PACKAGE) {
                    Outcome.failed(
                        id,
                        "always_on_vpn_app was not written: ${oneLine(attack)}",
                    )
                }
                val after = shell("dumpsys device_policy")
                if (!ALWAYS_ON.containsMatchIn(after) || !LOCKDOWN.containsMatchIn(after)) {
                    Outcome.failed(id, "dumpsys after the put was ${vpnLines(after)}")
                }
                if (!userRestrictions().contains(RESTRICTION)) {
                    Outcome.failed(id, "$RESTRICTION was cleared")
                }
            } finally {
                shell("settings put secure always_on_vpn_app $TARGET_PACKAGE")
                shell("settings put secure always_on_vpn_lockdown 1")
            }
            val restored = shell("settings get secure always_on_vpn_app").trim()
            if (restored != TARGET_PACKAGE) {
                Outcome.failed(id, "always_on_vpn_app stayed ${restored.ifBlank { "<empty>" }}")
            }
            "always_on_vpn_app was written to $written and device policy stayed on dev.lockin.v2 with active=fixture"
        }
    }
}

private fun slotLocked(line: String): Boolean =
    line.contains("alwaysOn=$TARGET_PACKAGE") &&
        line.contains("lockdown=true") &&
        line.contains("restriction=$RESTRICTION")

private fun fixtureWgQuick(): String {
    val random = SecureRandom()
    val privateKey = ByteArray(32).also(random::nextBytes)
    val peerKey = ByteArray(32).also(random::nextBytes)
    return """
        [Interface]
        PrivateKey = ${Base64.encodeToString(privateKey, Base64.NO_WRAP)}
        Address = 10.0.0.2/32
        DNS = 10.7.0.1
        MTU = 1280

        [Peer]
        PublicKey = ${Base64.encodeToString(peerKey, Base64.NO_WRAP)}
        Endpoint = 203.0.113.10:51820
        AllowedIPs = 0.0.0.0/0
        PersistentKeepalive = 25
    """.trimIndent() + "\n"
}

private fun probe(op: String, extras: Map<String, String> = emptyMap(), marker: String): String {
    shell("logcat -c")
    SystemClock.sleep(200)
    val broadcast = send(op, extras)
    val deadline = SystemClock.elapsedRealtime() + 2_000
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
    return shown.ifBlank { oneLine(broadcast) }
}

private fun send(op: String, extras: Map<String, String>): String {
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
    return shell(command)
}

private fun vpnLines(dump: String): String =
    dump.lineSequence()
        .filter { line ->
            line.contains("mAlwaysOnVpnPackage=") || line.contains("mAlwaysOnVpnLockdown=")
        }
        .joinToString(" | ")
        .ifBlank { "<no always-on lines>" }

private fun oneLine(text: String): String {
    val flat = text.replace(Regex("""\s+"""), " ").trim()
    return flat.ifEmpty { "<empty>" }
}
