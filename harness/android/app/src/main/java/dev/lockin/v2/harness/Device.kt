package dev.lockin.v2.harness

import android.app.UiAutomation
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Configurator
import androidx.test.uiautomator.UiDevice
import org.junit.AssumptionViolatedException

const val TARGET_PACKAGE = "dev.lockin.v2"

// UiDevice reads these flags on every query. The default is 0, and that connection
// disconnects every other accessibility service, including the enforcer.
private fun keepEnforcerConnected() {
    Configurator.getInstance().setUiAutomationFlags(
        UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES,
    )
}

private fun device(): UiDevice {
    keepEnforcerConnected()
    return UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
}

fun shell(command: String, stdin: String = ""): String {
    keepEnforcerConnected()
    val automation = InstrumentationRegistry.getInstrumentation()
        .getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
    // [0] stdout, [1] stdin, [2] stderr. pm prints a refusal on stderr.
    val pipes = automation.executeShellCommandRwe(command)
    ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).use { input ->
        if (stdin.isNotEmpty()) input.write(stdin.toByteArray(Charsets.UTF_8))
    }
    val stdout = ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).bufferedReader().use { reader ->
        reader.readText()
    }
    val stderr = ParcelFileDescriptor.AutoCloseInputStream(pipes[2]).bufferedReader().use { reader ->
        reader.readText()
    }
    return stdout + stderr
}

fun isDeviceOwner(): Boolean = isDeviceOwnerDump(shell("dumpsys device_policy"))

fun isA11yBound(): Boolean = isHarnessA11yBound(shell("dumpsys accessibility"))

fun userRestrictions(): Set<String> {
    val fromUser = parseUserRestrictions(shell("dumpsys user"))
    val fromPolicy = parseUserRestrictions(shell("dumpsys device_policy"))
    if (fromUser == null && fromPolicy == null) {
        error("dumpsys user and device_policy had no parseable restrictions output")
    }
    return (fromUser.orEmpty() + fromPolicy.orEmpty()).toSet()
}

fun missingPreconditions(): List<String> {
    val missing = mutableListOf<String>()
    if (!isDeviceOwner()) missing += "device owner"
    if (!isA11yBound()) missing += "accessibility"
    return missing
}

// Snapshot resume reports boot_completed before secure settings and the
// accessibility service are back. Keep polling for the whole window.
fun awaitPreconditions(timeoutMs: Long = 20_000): List<String> {
    val deadline = SystemClock.elapsedRealtime() + timeoutMs
    var missing = missingPreconditions()
    while (missing.isNotEmpty() && SystemClock.elapsedRealtime() < deadline) {
        SystemClock.sleep(400)
        missing = missingPreconditions()
    }
    return missing
}

fun pendingBypass(id: String): Nothing {
    try {
        val missing = awaitPreconditions()
        if (missing.isNotEmpty()) {
            Outcome.blocked(id, missing.joinToString(" and ") + " missing")
        }
        Outcome.pending(id, "enforcer not built")
    } catch (skipped: AssumptionViolatedException) {
        throw skipped
    } catch (already: AssertionError) {
        throw already
    } catch (failed: Throwable) {
        Outcome.failed(id, failed.message ?: "precondition check failed")
    }
}

const val BLOCKED_PACKAGE = "com.android.settings"
const val FIXTURE_PACKAGE = "dev.lockin.v2.harness"
const val ALLOWED_ACTIVITY = "dev.lockin.v2.harness.fixture.AllowedActivity"
const val BLOCKED_ACTIVITY = "dev.lockin.v2.harness.fixture.BlockedActivity"
const val SURFACE_ACTIVITY = "dev.lockin.v2.harness.fixture.SurfaceActivity"
const val SURFACE_VIEW_ID = "dev.lockin.v2.harness:id/guarded_toggle"
const val ALLOWED_TEXT = "allowed activity"
const val SURFACE_COPY = "Guarded surface is blocked."
const val LOCKIN_ACTIVITY = "dev.lockin.v2/dev.lockin.v2.MainActivity"
const val INSTAGRAM_PACKAGE = "com.instagram.android"
const val INSTAGRAM_ACTIVITY = "com.instagram.android/.MainActivity"
const val CHROME_PACKAGE = "com.android.chrome"
const val SETTINGS_GUARD_COPY = "Settings is blocked."
const val APP_INFO_COPY = "Lock-In app info is blocked."
const val A11Y_SURFACE_COPY = "Lock-In accessibility is blocked."
const val ADMIN_SURFACE_COPY = "Lock-In device admin is blocked."
const val INSTAGRAM_COPY = "Instagram is blocked."
const val FAKE_A11Y_COMPONENT =
    "dev.lockin.v2.harness/dev.lockin.v2.harness.FakeAccessibilityService"
const val FAKE_A11Y_LABEL = "harness-fake-a11y"

fun injectBlock(appId: String) {
    shell(
        "am broadcast -a dev.lockin.v2.harness.INJECT_BLOCK --es app $appId -p $TARGET_PACKAGE",
    )
}

fun injectActivity(appId: String, activityClass: String) {
    val command =
        "am broadcast -a dev.lockin.v2.harness.INJECT_ACTIVITY --es app $appId --es activity $activityClass -p $TARGET_PACKAGE"
    shell(command)
    shell(command)
}

fun injectUncovered() {
    val command = "am broadcast -a dev.lockin.v2.harness.INJECT_UNCOVERED -p $TARGET_PACKAGE"
    shell(command)
    shell(command)
}

fun injectSurface(viewId: String) {
    // executeShellCommand does not run a shell, so a quoted extra would keep the quotes.
    val command =
        "am broadcast -a dev.lockin.v2.harness.INJECT_SURFACE --es view_id $viewId -p $TARGET_PACKAGE"
    shell(command)
    shell(command)
}

fun startComponent(component: String) {
    // NEW_TASK alone delivers to the task root and leaves whatever is on top in place.
    shell("am start -n $component --activity-reorder-to-front")
}

fun goHome() {
    shell("am start -a android.intent.action.MAIN -c android.intent.category.HOME")
}

fun homePackage(): String {
    val resolved = shell(
        "cmd package resolve-activity --brief -a android.intent.action.MAIN -c android.intent.category.HOME",
    )
    val component = resolved.lines().lastOrNull { it.contains('/') } ?: resolved
    return component.substringBefore('/').trim()
}

/** One upward swipe on the workspace. The gesture bar itself is home, not the drawer. */
fun openLauncherDrawer() {
    goHome()
    val shown = device()
    val width = shown.displayWidth
    val height = shown.displayHeight
    shown.swipe(width / 2, height * 62 / 100, width / 2, height * 16 / 100, 40)
}

fun foregroundPackage(): String = device().currentPackageName

fun waitForPackage(packageName: String, timeoutMs: Long): Boolean {
    val deadline = SystemClock.elapsedRealtime() + timeoutMs
    while (true) {
        if (foregroundPackage() == packageName) return true
        if (SystemClock.elapsedRealtime() >= deadline) return false
        SystemClock.sleep(200)
    }
}

/** The text that appeared during the dwell, or null when every text stayed off screen. */
fun textThatAppeared(texts: List<String>, dwellMs: Long): String? {
    val device = device()
    val deadline = SystemClock.elapsedRealtime() + dwellMs
    while (true) {
        for (text in texts) {
            val found = runCatching { device.hasObject(By.textContains(text)) }.getOrDefault(false)
            if (found) return text
        }
        if (SystemClock.elapsedRealtime() >= deadline) return null
        SystemClock.sleep(200)
    }
}

fun runReady(id: String, body: () -> String) {
    try {
        val missing = awaitPreconditions()
        if (missing.isNotEmpty()) {
            Outcome.blocked(id, missing.joinToString(" and ") + " missing")
        }
        Outcome.passed(id, body())
    } catch (skipped: AssumptionViolatedException) {
        throw skipped
    } catch (already: AssertionError) {
        throw already
    } catch (failed: Throwable) {
        Outcome.failed(id, failed.message ?: "$id failed")
    }
}

fun clickText(text: String): Boolean {
    val node = device().findObject(By.text(text)) ?: return false
    node.click()
    return true
}

fun waitForText(text: String, timeoutMs: Long): Boolean = waitForText(text, timeoutMs, present = true)

fun waitForTextGone(text: String, timeoutMs: Long): Boolean = waitForText(text, timeoutMs, present = false)

private fun waitForText(text: String, timeoutMs: Long, present: Boolean): Boolean {
    val device = device()
    // The overlay view is the headline plus the detail, so the node text is not the headline alone.
    val selector = By.textContains(text)
    val deadline = SystemClock.elapsedRealtime() + timeoutMs
    while (true) {
        val found = runCatching { device.hasObject(selector) }.getOrDefault(false)
        if (found == present) return true
        if (SystemClock.elapsedRealtime() >= deadline) return false
        SystemClock.sleep(200)
    }
}

fun waitForOverlay(timeoutMs: Long): Boolean {
    val device = device()
    val deadline = SystemClock.elapsedRealtime() + timeoutMs
    while (true) {
        if (overlayVisible(device)) return true
        if (SystemClock.elapsedRealtime() >= deadline) return false
        SystemClock.sleep(200)
    }
}

fun readMarks(): List<LockInMark> = parseMarks(shell("logcat -d -s LockInMark:*"))

data class LockInMark(
    val kind: String,
    val id: String,
    val t: Long,
)

private fun overlayVisible(device: UiDevice): Boolean {
    val roots = runCatching { device.windowRoots }.getOrNull() ?: return false
    return roots.any { node -> node.packageName?.toString() == TARGET_PACKAGE }
}
