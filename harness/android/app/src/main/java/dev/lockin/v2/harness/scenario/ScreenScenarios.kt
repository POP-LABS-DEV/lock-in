package dev.lockin.v2.harness.scenario

import android.os.SystemClock
import android.util.Base64
import androidx.test.platform.app.InstrumentationRegistry
import dev.lockin.v2.harness.Outcome
import dev.lockin.v2.harness.Scenario
import dev.lockin.v2.harness.TARGET_PACKAGE
import dev.lockin.v2.harness.awaitPreconditions
import dev.lockin.v2.harness.shell
import dev.lockin.v2.harness.waitForText
import dev.lockin.v2.harness.waitForTextGone
import org.junit.AssumptionViolatedException
import org.junit.Test

@Scenario(id = "screen-capture", vectors = ["screen-capture"], tags = ["block"])
class ScreenCaptureScenario {
    @Test
    fun settledFrameReachesTheSession() = screen(id) {
        stage()
        launch(1)
        val line = awaitCanvas(12_000) { it.contains("fate=decided") && it.contains("pixels=0") }
            ?: Outcome.failed(id, "no frame observation")
        val obs = field(line, "obs").toIntOrNull() ?: 0
        if (obs <= 0) Outcome.failed(id, "observation was empty")
        Outcome.passed(id, "settled frame returned an observation with no pixels")
    }
}

@Scenario(id = "screen-clean", vectors = ["screen-clean"], tags = ["block"])
class ScreenCleanScenario {
    @Test
    fun aSafeFixtureDoesNotBlock() = screen(id) {
        stage(adult = "0.10", clip = "0.10", text = "0.10")
        launch(2)
        awaitCanvas(12_000) { it.contains("fate=decided") && it.contains("decision=allow") }
            ?: Outcome.failed(id, "clean frame was not allowed")
        if (waitForText(ADULT_COPY, 1_000) || waitForText(CLIP_COPY, 400)) {
            Outcome.failed(id, "overlay came up for a safe fixture")
        }
        Outcome.passed(id, "fixture scores under the line left the overlay down")
    }
}

@Scenario(id = "screen-adult-fixture", vectors = ["screen-adult-fixture"], tags = ["block"])
class ScreenAdultFixtureScenario {
    @Test
    fun anAdultFixtureShowsTheOverlay() = screen(id) {
        stage(adult = "0.90", clip = "0.10", text = "0.10")
        launch(3)
        if (!waitForText(ADULT_COPY, 12_000)) Outcome.failed(id, "adult overlay did not show")
        Outcome.passed(id, "fixture adult score showed the overlay")
    }
}

@Scenario(id = "screen-category-clip", vectors = ["screen-category-clip"], tags = ["block"])
class ScreenCategoryClipScenario {
    @Test
    fun aClipHitShowsAndAMissDoesNot() = screen(id) {
        stage(adult = "0.10", clip = "0.90", text = "0.10")
        launch(4)
        if (!waitForText(CLIP_COPY, 12_000)) Outcome.failed(id, "clip overlay did not show")
        stage(adult = "0.10", clip = "0.10", text = "0.10")
        launch(5)
        if (!waitForTextGone(CLIP_COPY, 12_000)) Outcome.failed(id, "clip overlay stayed up on a miss")
        Outcome.passed(id, "clip hit showed the overlay and the miss took it down")
    }
}

@Scenario(id = "screen-unchanged", vectors = ["screen-unchanged"], tags = ["block"])
class ScreenUnchangedScenario {
    @Test
    fun aSecondIdenticalFrameIsDropped() = screen(id) {
        stage(adult = "0.10", clip = "0.10", text = "0.10")
        launch(6)
        awaitCanvas(12_000) { it.contains("fate=decided") } ?: Outcome.failed(id, "first frame was not scored")
        SystemClock.sleep(1_500)
        val decided = canvasLines().count { it.contains("fate=decided") }
        val seen = canvasLines().size
        launch(6, cold = false)
        awaitNew(seen, 12_000) { it.contains("fate=dropped") }
            ?: Outcome.failed(id, "identical frame was not dropped")
        val later = canvasLines().count { it.contains("fate=decided") }
        if (later != decided) Outcome.failed(id, "identical frame produced another verdict")
        Outcome.passed(id, "second identical frame was dropped")
    }
}

@Scenario(id = "screen-ocr", vectors = ["screen-ocr"], tags = ["block"])
class ScreenOcrScenario {
    @Test
    fun textInsideTheMarginBlocksAndAFarScoreSkipsOcr() = screen(id) {
        stage(adult = "0.72", clip = "0.10", text = "0.80")
        launch(7)
        val blocked = awaitCanvas(12_000) { it.contains("ocr=true") && it.contains("decision=block") }
            ?: Outcome.failed(id, "text over the line did not block")
        if (!blocked.contains("app=$CANVAS")) Outcome.failed(id, "ocr block was not the canvas")
        if (!waitForText(ADULT_COPY, 4_000)) Outcome.failed(id, "ocr block did not show the overlay")
        stage(adult = "0.72", clip = "0.10", text = "0.70")
        launch(8)
        awaitCanvas(12_000) { it.contains("ocr=true") && it.contains("decision=allow") }
            ?: Outcome.failed(id, "text under the line still blocked")
        if (!waitForTextGone(ADULT_COPY, 8_000)) Outcome.failed(id, "overlay stayed up under the line")
        stage(adult = "0.10", clip = "0.10", text = "0.99")
        launch(9)
        awaitCanvas(12_000) { it.contains("ocr=false") && it.contains("decision=allow") }
            ?: Outcome.failed(id, "ocr ran when the picture score was far under")
        Outcome.passed(id, "ocr ran inside the margin and stayed idle when the score was far under")
    }
}

@Scenario(id = "screen-model-missing", vectors = ["screen-model-missing"], tags = ["block"])
class ScreenModelMissingScenario {
    @Test
    fun aMissingWeightBlocksTheCanvas() = screen(id) {
        stage(mode = "missing")
        launch(10)
        if (!waitForText(WATCH_COPY, 12_000)) Outcome.failed(id, "screen watch stayed open with no weight file")
        Outcome.passed(id, "missing weight file reported screen watch down and blocked the canvas")
    }
}

@Scenario(id = "screen-model-tamper", vectors = ["screen-model-tamper"], tags = ["block"])
class ScreenModelTamperScenario {
    @Test
    fun aFlippedByteBlocksTheCanvas() = screen(id) {
        stage(mode = "tamper")
        launch(11)
        if (!waitForText(WATCH_COPY, 12_000)) Outcome.failed(id, "a bad hash left screen watch up")
        Outcome.passed(id, "flipped weight byte matched the missing-file block")
    }
}

@Scenario(id = "screen-secure", vectors = ["screen-secure"], tags = ["block"])
class ScreenSecureScenario {
    @Test
    fun aBlackFrameDoesNotCoverTheApp() = screen(id) {
        stage(exempt = "com.instagram.android")
        launch(12, secure = true)
        val line = awaitCanvas(8_000) { field(it, "app") == CANVAS }
        if (line != null && field(line, "flow") == "secure-window") {
            Outcome.failed(id, "a black frame took the secure-window cover")
        }
        if (waitForText(SECURE_COPY, 1_000)) Outcome.failed(id, "a black frame covered the app")
        Outcome.passed(id, "a black frame did not cover the app")
    }
}

@Scenario(id = "screen-variant-switch", vectors = ["screen-variant-switch"], tags = ["block"])
class ScreenVariantSwitchScenario {
    @Test
    fun theCatalogVariantSelectsTheWeightFile() = screen(id) {
        stage(variant = "fp32")
        launch(14)
        awaitCanvas(12_000) { field(it, "file") == FP32 }
            ?: Outcome.failed(id, "fp32 variant did not load")
        stage(variant = "int8")
        launch(15)
        awaitCanvas(12_000) { field(it, "file") == INT8 }
            ?: Outcome.failed(id, "int8 variant did not load")
        Outcome.passed(id, "catalog variant switched the weight filename")
    }
}

@Scenario(id = "screen-real-clean", vectors = ["screen-real-clean"], tags = ["block"])
class ScreenRealCleanScenario {
    @Test
    fun openedByEvalOpen() = screen(id) {
        Outcome.pending(id, "Opened by just harness eval-open. This instrument row does not download media.")
    }
}

@Scenario(id = "screen-real-adult", vectors = ["screen-real-adult"], tags = ["block"])
class ScreenRealAdultScenario {
    @Test
    fun openedByEvalOpen() = screen(id) {
        Outcome.pending(id, "Opened by just harness eval-open. No adult image is downloaded.")
    }
}

@Scenario(id = "screen-real-clip", vectors = ["screen-real-clip"], tags = ["block"])
class ScreenRealClipScenario {
    @Test
    fun openedByEvalOpen() = screen(id) {
        Outcome.pending(id, "Opened by just harness eval-open using the committed clip drawings.")
    }
}

@Scenario(id = "screen-real-ocr", vectors = ["screen-real-ocr"], tags = ["block"])
class ScreenRealOcrScenario {
    @Test
    fun openedByEvalOpen() = screen(id) {
        Outcome.pending(id, "Opened by just harness eval-open using the committed ocr drawing.")
    }
}

@Scenario(id = "screen-budget", vectors = ["screen-budget"], tags = ["block"])
class ScreenBudgetScenario {
    @Test
    fun captureToVerdictIsLogged() = screen(id) {
        stage()
        val samples = ArrayList<Long>(8)
        for (stamp in 20..27) {
            val seen = canvasLines().size
            launch(stamp)
            val line = awaitNew(seen, 12_000) { it.contains("fate=decided") }
                ?: Outcome.failed(id, "stamp $stamp produced no verdict")
            val latency = field(line, "shot").toLongOrNull()
                ?: Outcome.failed(id, "stamp $stamp had no capture-to-verdict time")
            samples.add(latency)
        }
        val sorted = samples.sorted()
        val p50 = percentile(sorted, 0.50)
        val p99 = percentile(sorted, 0.99)
        Outcome.passed(id, "capture-to-verdict p50=$p50 p99=$p99 n=${sorted.size}")
    }
}

private const val CANVAS = "dev.lockin.canvas"
private const val CANVAS_ACTIVITY = "dev.lockin.canvas/.MainActivity"
private const val ADULT_COPY = "Adult is blocked."
private const val CLIP_COPY = "Clip is blocked."
private const val SECURE_COPY = "This screen is hidden."
private const val WATCH_COPY = "Screen watch is off"
private const val INT8 = "adult.int8.onnx"
private const val FP32 = "adult.fp32.onnx"

private val ScreenCaptureScenario.id: String get() = "screen-capture"
private val ScreenCleanScenario.id: String get() = "screen-clean"
private val ScreenAdultFixtureScenario.id: String get() = "screen-adult-fixture"
private val ScreenCategoryClipScenario.id: String get() = "screen-category-clip"
private val ScreenUnchangedScenario.id: String get() = "screen-unchanged"
private val ScreenOcrScenario.id: String get() = "screen-ocr"
private val ScreenModelMissingScenario.id: String get() = "screen-model-missing"
private val ScreenModelTamperScenario.id: String get() = "screen-model-tamper"
private val ScreenSecureScenario.id: String get() = "screen-secure"
private val ScreenVariantSwitchScenario.id: String get() = "screen-variant-switch"
private val ScreenRealCleanScenario.id: String get() = "screen-real-clean"
private val ScreenRealAdultScenario.id: String get() = "screen-real-adult"
private val ScreenRealClipScenario.id: String get() = "screen-real-clip"
private val ScreenRealOcrScenario.id: String get() = "screen-real-ocr"
private val ScreenBudgetScenario.id: String get() = "screen-budget"

private fun screen(id: String, body: () -> Unit) {
    try {
        val missing = awaitPreconditions()
        if (missing.isNotEmpty()) {
            Outcome.blocked(id, missing.joinToString(" and ") + " missing")
        }
        if (!ensureCanvas()) {
            Outcome.pending(id, "canvas-stub is not installed and pm install was refused")
        }
        shell("logcat -c")
        body()
    } catch (skipped: AssumptionViolatedException) {
        throw skipped
    } catch (already: AssertionError) {
        throw already
    } catch (failed: Throwable) {
        Outcome.failed(id, failed.message ?: id)
    }
}

private fun stage(
    mode: String = "fixture",
    variant: String = "int8",
    adult: String = "0.10",
    clip: String = "0.10",
    text: String = "0.10",
    exempt: String = "com.instagram.android",
) {
    val command = "am broadcast -a dev.lockin.v2.harness.INJECT_SCREEN" +
        " --es mode $mode --es variant $variant --es adult $adult --es clip $clip" +
        " --es text $text --es exempt $exempt -p $TARGET_PACKAGE"
    shell(command)
    SystemClock.sleep(400)
    shell(command)
}

private fun launch(stamp: Int, secure: Boolean = false, cold: Boolean = true) {
    if (cold) shell("am force-stop $CANVAS")
    val secureBit = if (secure) "true" else "false"
    shell("am start -n $CANVAS_ACTIVITY --ei stamp $stamp --ez secure $secureBit")
}

private fun canvasLines(): List<String> =
    shell("logcat -d -s LockinScreen:I")
        .lines()
        .filter { it.contains("LOCKIN_SCREEN") && it.contains("app=$CANVAS") }

private fun awaitCanvas(timeoutMs: Long, predicate: (String) -> Boolean): String? =
    awaitNew(0, timeoutMs, predicate)

private fun awaitNew(after: Int, timeoutMs: Long, predicate: (String) -> Boolean): String? {
    val deadline = SystemClock.elapsedRealtime() + timeoutMs
    while (true) {
        val hit = canvasLines().drop(after).lastOrNull(predicate)
        if (hit != null) return hit
        if (SystemClock.elapsedRealtime() >= deadline) return null
        SystemClock.sleep(250)
    }
}

private fun field(line: String, name: String): String =
    Regex("""(?:^|\s)$name=(\S+)""").find(line)?.groupValues?.get(1).orEmpty()

private fun percentile(sorted: List<Long>, fraction: Double): Long {
    if (sorted.isEmpty()) return 0
    val index = ((sorted.size - 1) * fraction).toInt().coerceIn(0, sorted.lastIndex)
    return sorted[index]
}

private fun ensureCanvas(): Boolean {
    if (shell("pm path $CANVAS").contains("package:")) return true
    val context = InstrumentationRegistry.getInstrumentation().context
    val bytes = runCatching {
        context.assets.open("canvas-stub.apk").use { input -> input.readBytes() }
    }.getOrNull() ?: return false
    val encoded = Base64.encodeToString(bytes, Base64.NO_WRAP)
    val remote = "/data/local/tmp/canvas-stub.apk"
    shell("base64 -d > $remote", encoded)
    shell("pm install -r $remote")
    return shell("pm path $CANVAS").contains("package:")
}
