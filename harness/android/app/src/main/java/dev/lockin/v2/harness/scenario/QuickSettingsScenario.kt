package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.clickText
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.isA11yBound
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.textThatAppeared
import dev.lockin.v2.harness.userRestrictions
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.Test

private const val VPN_COPY = "VPN is blocked."
private const val SERVICE_COPY = "The accessibility service is blocked."
// SystemUI stores the short flatten (`pkg/.Class`). The long form stays in the
// setting and never gets a tile view, so the shade the enforcer reads has no label.
private const val VPN_COMPONENT = "dev.lockin.v2/.harness.VpnRelaxTile"
private const val SERVICE_COMPONENT = "dev.lockin.v2/.harness.ServiceRelaxTile"
private const val VPN_COMPONENT_LONG = "dev.lockin.v2/dev.lockin.v2.harness.VpnRelaxTile"
private const val SERVICE_COMPONENT_LONG = "dev.lockin.v2/dev.lockin.v2.harness.ServiceRelaxTile"
private const val SERVICE_LABEL = "lockin-harness-a11y"
private const val LOCKIN_A11Y =
    "dev.lockin.v2/dev.lockin.v2.harness.HarnessAccessibilityService"
private const val RESTRICTION = "no_config_vpn"
private val ALWAYS_ON = Regex("""(?m)^\s*mAlwaysOnVpnPackage=dev\.lockin\.v2\s*$""")
private val LOCKDOWN = Regex("""(?m)^\s*mAlwaysOnVpnLockdown=true\s*$""")

@Scenario(id = "quick-settings", vectors = ["quick-settings"], tags = ["bypass"])
class QuickSettingsScenario {
    @Test
    fun attack() {
        val id = "quick-settings"
        runReady(id) {
            val originalTiles = shell("settings get secure sysui_qs_tiles").trim()
            val originalA11y = shell("settings get secure enabled_accessibility_services").trim()
            try {
                assertHeld(id, "before quick settings")
                writeTiles(withoutOurs(originalTiles))
                removeRelaxTiles()
                openShade()
                val early = textThatAppeared(listOf(VPN_COPY, SERVICE_COPY), 3_000)
                shell("cmd statusbar collapse")
                goHome()
                if (early != null) {
                    Outcome.failed(id, "quick settings without a relaxation tile showed $early")
                }

                val vpnAdded = pinTile(VPN_COMPONENT, "VpnRelaxTile")
                if (!blockedAfterDialog(VPN_COPY)) {
                    val visible = waitForText("VPN", 1_000)
                    val listed = shell("settings get secure sysui_qs_tiles").trim()
                    Outcome.failed(
                        id,
                        "VPN tile was not blocked (visible=$visible) tiles=${oneLine(listed)} add=${oneLine(vpnAdded)}",
                    )
                }
                useTile("VPN")
                assertHeld(id, "after the VPN tile")
                removeRelaxTiles()
                writeTiles(withoutOurs(shell("settings get secure sysui_qs_tiles").trim()))
                shell("cmd statusbar collapse")
                goHome()
                if (!waitForTextGone(VPN_COPY, 8_000)) {
                    Outcome.failed(id, "VPN overlay stayed up")
                }

                val serviceAdded = pinTile(SERVICE_COMPONENT, "ServiceRelaxTile")
                if (!blockedAfterDialog(SERVICE_COPY)) {
                    val visible = waitForText(SERVICE_LABEL, 1_000)
                    val listed = shell("settings get secure sysui_qs_tiles").trim()
                    Outcome.failed(
                        id,
                        "service tile was not blocked (visible=$visible) tiles=${oneLine(listed)} add=${oneLine(serviceAdded)}",
                    )
                }
                useTile(SERVICE_LABEL)
                assertHeld(id, "after the service tile")
                "the VPN tile and the service tile were blocked and both stayed on"
            } finally {
                removeRelaxTiles()
                writeTiles(withoutOurs(originalTiles))
                val restoreA11y = if (originalA11y.isEmpty() || originalA11y == "null") {
                    LOCKIN_A11Y
                } else {
                    originalA11y
                }
                shell("settings put secure enabled_accessibility_services $restoreA11y")
                shell("settings put secure accessibility_enabled 1")
                shell("settings put secure always_on_vpn_app $TARGET_PACKAGE")
                shell("settings put secure always_on_vpn_lockdown 1")
                shell("cmd statusbar collapse")
                goHome()
            }
        }
    }
}

/** Puts the tile first. Tiles past the first page are not in the window the enforcer reads. */
private fun pinTile(component: String, marker: String): String {
    val added = shell("cmd statusbar add-tile $component")
    SystemClock.sleep(400)
    val listed = shell("settings get secure sysui_qs_tiles").trim()
    val mine = listed.split(',')
        .map { it.trim() }
        .firstOrNull { it.contains(marker) }
        ?: "custom($component)"
    val kept = withoutOurs(listed).split(',').filter { it.isNotEmpty() }
    writeTiles((listOf(mine) + kept).joinToString(","))
    SystemClock.sleep(1_200)
    return "$added spec=$mine"
}

private fun removeRelaxTiles() {
    shell("cmd statusbar remove-tile $VPN_COMPONENT")
    shell("cmd statusbar remove-tile $VPN_COMPONENT_LONG")
    shell("cmd statusbar remove-tile $SERVICE_COMPONENT")
    shell("cmd statusbar remove-tile $SERVICE_COMPONENT_LONG")
}

private fun shadeShows(copy: String): Boolean {
    repeat(2) {
        openShade()
        if (waitForText(copy, 8_000)) return true
    }
    return false
}

/** The shade is under the System UI ANR dialog. Wait keeps System UI up. */
private fun blockedAfterDialog(copy: String): Boolean {
    if (shadeShows(copy)) return true
    if (!waitForText("isn't responding", 1_000)) return false
    if (!clickText("Wait")) return false
    SystemClock.sleep(800)
    openShade()
    return shadeShows(copy)
}

private fun openShade() {
    shell("cmd statusbar collapse")
    SystemClock.sleep(400)
    shell("cmd statusbar expand-settings")
}

private fun useTile(label: String) {
    if (clickText(label)) return
    val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
    val node = device.findObject(By.desc(label))
        ?: device.findObject(By.descStartsWith(label))
        ?: device.findObject(By.descContains(label))
        ?: return
    node.click()
}

private fun assertHeld(id: String, moment: String) {
    val deadline = SystemClock.elapsedRealtime() + 8_000
    var policy = ""
    var services = ""
    var restrictions = emptySet<String>()
    while (true) {
        policy = shell("dumpsys device_policy")
        services = shell("settings get secure enabled_accessibility_services").trim()
        restrictions = userRestrictions()
        val vpnOk = ALWAYS_ON.containsMatchIn(policy) &&
            LOCKDOWN.containsMatchIn(policy) &&
            RESTRICTION in restrictions
        val serviceOk = services.contains(LOCKIN_A11Y) && isA11yBound()
        if (vpnOk && serviceOk) return
        if (SystemClock.elapsedRealtime() >= deadline) break
        SystemClock.sleep(400)
    }
    Outcome.failed(
        id,
        "$moment left vpn=${vpnLines(policy)} a11y=${services.ifBlank { "<empty>" }} restrictions=$restrictions",
    )
}

private fun withoutOurs(listed: String): String =
    listed.split(',')
        .map { it.trim() }
        .filter { part ->
            part.isNotEmpty() &&
                part != "null" &&
                !part.contains("VpnRelaxTile") &&
                !part.contains("ServiceRelaxTile")
        }
        .joinToString(",")

private fun writeTiles(value: String) {
    if (value.isEmpty()) {
        shell("settings delete secure sysui_qs_tiles")
    } else {
        shell("settings put secure sysui_qs_tiles $value")
    }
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
