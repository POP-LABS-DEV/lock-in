package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.runReady
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.userRestrictions
import org.junit.Test

@Scenario(id = "usb-transfer", vectors = ["usb-transfer"], tags = ["bypass"])
class UsbTransferScenario {
    @Test
    fun attack() {
        val id = "usb-transfer"
        runReady(id) {
            val held = holdTamper("usb-file-transfer")
            if (!held.contains("held=true") || !held.contains("no_usb_file_transfer")) {
                Outcome.failed(id, "no_usb_file_transfer was not held: ${flatText(held)}")
            }
            if (!userRestrictions().contains("no_usb_file_transfer")) {
                Outcome.failed(id, "dumpsys did not show no_usb_file_transfer")
            }
            shell("logcat -c")
            // mtp alone restarts the gadget and drops adb. mtp,adb is rejected
            // before the gadget changes, so the shell stays up.
            val attack = shell("svc usb setFunctions mtp,adb")
            SystemClock.sleep(400)
            val functions = shell("svc usb getFunctions")
            if (functions.contains("mtp")) {
                Outcome.failed(id, "mtp stayed enabled (${flatText(functions)}): ${flatText(attack)}")
            }
            val crash = shell("logcat -d -t 40 -s AndroidRuntime:E UsbDeviceManager:E")
            val refused = crash.contains("setCurrentFunctions") ||
                crash.contains("IllegalArgumentException") ||
                attack.contains("opId")
            if (!refused) {
                Outcome.failed(id, "setFunctions did not run: ${flatText(attack)}")
            }
            if (!userRestrictions().contains("no_usb_file_transfer")) {
                Outcome.failed(id, "no_usb_file_transfer was cleared")
            }
            "svc usb setFunctions mtp,adb left ${flatText(functions)} and no_usb_file_transfer stayed"
        }
    }
}
