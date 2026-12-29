package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import dev.lockin.v2.harness.APP_INFO_COPY
import dev.lockin.v2.harness.INSTAGRAM_COPY
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.goHome
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone

private const val ACTION = "dev.lockin.v2.harness.PROBE_TAMPER"

internal fun flatText(text: String): String {
    val flat = text.replace(Regex("""\s+"""), " ").trim()
    return flat.ifEmpty { "<empty>" }
}

internal fun holdTamper(flag: String): String = probeTamper(flag, "hold", clear = true)

internal fun releaseTamper(flag: String): String = probeTamper(flag, "release", clear = true)

internal fun checkTamper(flag: String): String = probeTamper(flag, "check", clear = false)

internal fun attackTamper(flag: String): String = probeTamper(flag, "attack", clear = false)

internal fun refusedInstall(id: String, packageName: String, installer: String): String {
    val path = shell("pm path $packageName")
        .lineSequence()
        .map { it.trim().removePrefix("package:") }
        .firstOrNull { it.endsWith(".apk") }
    if (path == null) {
        Outcome.failed(id, "$packageName has no apk path")
    }
    val refused = flatText(shell("pm install -r -t -g -i $installer $path"))
    if (refused.contains("Success")) {
        Outcome.failed(id, "install via $installer succeeded: $refused")
    }
    if (!refused.contains("User restriction prevents installing")) {
        Outcome.failed(id, "install via $installer was not refused: $refused")
    }
    if (!shell("pm path $packageName").contains("package:")) {
        Outcome.failed(id, "the refused install removed $packageName")
    }
    return "pm install -i $installer of $packageName was refused ($refused)"
}

internal fun dismissSystemUiAnr() {
    if (!waitForText("isn't responding", 600)) return
    shell("input keyevent KEYCODE_BACK")
    SystemClock.sleep(400)
}

/**
 * Show the block, then run the escape. An assistant sheet hides the overlay
 * text while it has focus, so one Back is allowed before the block is required again.
 */
internal fun blockThenDisturb(id: String, copy: String, launch: () -> Unit, disturb: String) {
    // The assistant sheet stays up across Home and covers the next window.
    shell("am force-stop com.google.android.googlequicksearchbox")
    goHome()
    shell("input keyevent KEYCODE_BACK")
    dismissSystemUiAnr()
    if (!waitForTextGone(copy, 4_000)) {
        Outcome.failed(id, "$copy stayed up after home")
    }
    launch()
    if (!waitForText(copy, 12_000)) {
        Outcome.failed(id, "$copy did not show")
    }
    shell(disturb)
    SystemClock.sleep(500)
    val stayed = waitForText(copy, 2_000)
    if (!stayed) {
        dismissSystemUiAnr()
        shell("input keyevent KEYCODE_BACK")
        if (!waitForText(copy, 6_000)) {
            Outcome.failed(id, "$disturb left $copy down")
        }
    }
    // The assistant sheet survives Home and covers the next surface.
    shell("input keyevent KEYCODE_BACK")
    goHome()
}

internal fun swipeFrontRecentsCard(): String {
    shell("input keyevent KEYCODE_APP_SWITCH")
    SystemClock.sleep(1800)
    val size = Regex("""(\d+)x(\d+)""").find(shell("wm size"))
    val width = size?.groupValues?.get(1)?.toIntOrNull() ?: 1080
    val height = size?.groupValues?.get(2)?.toIntOrNull() ?: 1920
    val x = width / 2
    // A short drag that stays on the card opens the task. The fling has to leave the card.
    val fromY = (height * 0.625).toInt()
    val toY = (height * 0.09).toInt()
    shell("input swipe $x $fromY $x $toY 200")
    SystemClock.sleep(900)
    return "$x,$fromY->$x,$toY"
}

internal fun currentUsbFunctions(dump: String): String? =
    dump.lineSequence()
        .map { it.trim() }
        .firstOrNull { it.startsWith("mCurrentFunctions:") }
        ?.substringAfter(":")
        ?.trim()
        ?.ifEmpty { null }

internal fun usbFunctionsIncludeMtp(described: String): Boolean {
    val text = described.trim()
    if (text.contains("mtp", ignoreCase = true)) return true
    val mask = text.removePrefix("0x").toLongOrNull(16) ?: text.toLongOrNull() ?: return false
    return mask and 4L != 0L
}

internal fun quotedTexts(xml: String): List<String> =
    Regex("""text="([^"]*)"""")
        .findAll(xml)
        .map { it.groupValues[1] }
        .filter { it.isNotBlank() }
        .distinct()
        .toList()

internal fun taskIds(dump: String, packageName: String): List<String> =
    Regex("""Task\{[0-9a-fA-F]+ #(\d+)[^\n]*\b${Regex.escape(packageName)}/""")
        .findAll(dump)
        .map { it.groupValues[1] }
        .distinct()
        .toList()

internal fun accountLines(dump: String): List<String> =
    dump.lineSequence()
        .map { it.trim() }
        .filter { it.contains("Account {name=") }
        .sorted()
        .toList()

internal fun leaveOverlays() {
    goHome()
    waitForTextGone(INSTAGRAM_COPY, 8_000)
    waitForTextGone(APP_INFO_COPY, 8_000)
}

private fun probeTamper(flag: String, op: String, clear: Boolean): String {
    if (clear) {
        shell("logcat -c")
        SystemClock.sleep(200)
    }
    val broadcast = shell(
        "am broadcast -a $ACTION --es hold $flag --es op $op -p $TARGET_PACKAGE",
    )
    val deadline = SystemClock.elapsedRealtime() + 3_000
    var shown = ""
    while (true) {
        shown = shell("logcat -d -s LockinTamperProbe:I LockinSafeBoot:I")
        val useful = (shown.contains("op=$op") && shown.contains("hold=$flag")) ||
            (op == "check" && shown.contains("blocked safe mode"))
        if (useful) return shown
        if (SystemClock.elapsedRealtime() >= deadline) break
        SystemClock.sleep(200)
    }
    return shown.ifBlank { flatText(broadcast) }
}
