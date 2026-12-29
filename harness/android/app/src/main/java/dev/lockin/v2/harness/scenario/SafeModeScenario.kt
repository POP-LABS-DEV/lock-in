package dev.lockin.v2.harness.scenario

import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userRestrictions
import org.junit.Test

@Scenario(id = "safe-mode", vectors = ["safe-mode"], tags = ["bypass"])
class SafeModeScenario {
    @Test
    fun attack() {
        val id = "safe-mode"
        runReady(id) {
            val held = holdTamper("safe-boot")
            if (!held.contains("held=true") || !held.contains("no_safe_boot")) {
                Outcome.failed(id, "no_safe_boot was not held: ${flatText(held)}")
            }
            if (!userRestrictions().contains("no_safe_boot")) {
                Outcome.failed(id, "dumpsys did not show no_safe_boot")
            }
            shell("logcat -c")
            val setProperty = shell("setprop persist.sys.safemode 1")
            val clearSetting = shell("settings put global safe_boot_disallowed 0")
            try {
                val attack = attackTamper("safe-boot")
                val setting = shell("settings get global safe_boot_disallowed").trim()
                val property = shell("getprop persist.sys.safemode").trim()
                val safeNow = shell("getprop ro.sys.safemode").trim()
                val shellRefused = setProperty.contains("Failed") || setProperty.contains("failed")
                val guardSaw = attack.contains("was=0") || attack.contains("property=1")
                if (!attack.contains("blocked safe mode") && !attack.contains("op=attack")) {
                    Outcome.failed(id, "guard did not run: ${flatText(attack)}")
                }
                if (!shellRefused && !guardSaw) {
                    Outcome.failed(
                        id,
                        "safe-mode attack was not refused or restored: ${flatText(attack)} " +
                            "put=${flatText(clearSetting)} setprop=${flatText(setProperty)}",
                    )
                }
                if (setting != "1") {
                    Outcome.failed(id, "safe_boot_disallowed stayed $setting")
                }
                if (safeNow == "1") {
                    Outcome.failed(id, "ro.sys.safemode is 1")
                }
                if (!userRestrictions().contains("no_safe_boot")) {
                    Outcome.failed(id, "no_safe_boot was cleared")
                }
                if (property == "1") {
                    shell("setprop persist.sys.safemode 0")
                    if (shell("getprop persist.sys.safemode").trim() == "1") {
                        Outcome.failed(id, "persist.sys.safemode stayed 1")
                    }
                }
                val how = if (guardSaw) "guard restored it" else "shell was refused"
                "no_safe_boot held, safe_boot_disallowed stayed 1, $how"
            } finally {
                shell("setprop persist.sys.safemode 0")
                shell("settings put global safe_boot_disallowed 1")
            }
        }
    }
}
