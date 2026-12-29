package dev.lockin.enforcer

import android.content.Context
import java.io.File
import java.security.MessageDigest

internal const val ADULT_SCREEN_ID = "lock-in.extension.vision.adult"
internal const val INT8_BANNER = "This phone cannot run int8."
internal const val FIGURE_FILE = "figure/person_detect_v1.1_n.onnx"

internal data class WeightSpec(
    val relative: String,
    val url: String,
    val sha256: ByteArray,
    val label: String = "model",
)

internal data class AdultPlan(
    val falcons: WeightSpec,
    val five: WeightSpec,
    val figure: WeightSpec,
)

internal object AdultWeights {
    fun deleteInstalled(context: Context) {
        ScreenModels.remove(context)
    }

    fun removeFiles(weights: File) {
        for (dir in listOf("marqo", "freepik", "falcons", "five")) {
            for (name in listOf("model_int8.onnx", "model_fp16.onnx", "model.onnx")) {
                File(weights, "$dir/$name").delete()
            }
        }
        File(weights, FIGURE_FILE).delete()
        File(weights, ".incoming").deleteRecursively()
    }
}

internal fun installPlan(
    variant: String,
    catalog: String,
    weights: File,
    pull: (String, File) -> Boolean,
    probe: (String, File) -> String?,
    onStage: (String) -> Unit = {},
    store: WeightStore = WeightStore(weights),
    cleanOld: Boolean = true,
): String? {
    if (variant != "int8" && variant != "fp16" && variant != "fp32") {
        return "Choose a precision."
    }
    val plan = adultPlan(catalog, variant) ?: return "That precision is not in the catalog."
    val error = store.install(listOf(plan.falcons, plan.five, plan.figure), pull, onStage) { file ->
        if (variant == "int8") probe(variant, file) else null
    }
    if (error == null && cleanOld) dropOtherPrecisions(weights, plan)
    return error
}

internal fun adultPlan(catalog: String, variant: String): AdultPlan? {
    val figure = section(catalog, "figure.variants.n", "figure detector") ?: return null
    val marqo = section(catalog, "marqo.variants.$variant", "primary vision model")
    val freepik = section(catalog, "freepik.variants.$variant", "confirmer vision model")
    if (marqo != null && freepik != null) {
        return AdultPlan(marqo, freepik, figure)
    }
    val falcons = section(catalog, "falcons.variants.$variant", "Falcons model") ?: return null
    val five = section(catalog, "five.variants.$variant", "five-class model") ?: return null
    return AdultPlan(falcons, five, figure)
}

internal fun int8Refusal(message: String?): String? {
    if (message == null) return null
    if (message.contains("ConvInteger")) return INT8_BANNER
    return null
}

private fun section(catalog: String, name: String, label: String): WeightSpec? {
    val header = "[$name]"
    val start = catalog.indexOf(header)
    if (start < 0) return null
    val body = catalog.substring(start + header.length)
    val next = body.indexOf("\n[")
    val block = if (next < 0) body else body.substring(0, next)
    val file = field(block, "file") ?: return null
    val url = field(block, "url") ?: return null
    val sha = field(block, "sha256") ?: return null
    val bytes = decodeSha(sha) ?: return null
    if (!weightRelativeOk(file)) return null
    return WeightSpec(file, url, bytes, label)
}

private fun field(block: String, key: String): String? {
    val marker = "$key = \""
    val start = block.indexOf(marker)
    if (start < 0) return null
    val value = block.substring(start + marker.length)
    val end = value.indexOf('"')
    if (end < 0) return null
    return value.substring(0, end)
}

internal fun dropOtherPrecisions(weights: File, plan: AdultPlan) {
    val keep = setOf(File(weights, plan.falcons.relative).path, File(weights, plan.five.relative).path)
    for (dir in listOf("marqo", "freepik", "falcons", "five")) {
        for (name in listOf("model_int8.onnx", "model_fp16.onnx", "model.onnx")) {
            val file = File(weights, "$dir/$name")
            if (file.path !in keep) file.delete()
        }
    }
}

internal fun hashMatches(file: File, expected: ByteArray): Boolean {
    if (!file.isFile || expected.size != 32) return false
    return try {
        sha256(file).contentEquals(expected)
    } catch (_: Exception) {
        false
    }
}

private fun sha256(file: File): ByteArray {
    val digest = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
        val buf = ByteArray(64 * 1024)
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            digest.update(buf, 0, n)
        }
    }
    return digest.digest()
}

internal fun decodeSha(hex: String): ByteArray? {
    val text = hex.trim()
    if (text.length != 64) return null
    return try {
        ByteArray(32) { index ->
            text.substring(index * 2, index * 2 + 2).toInt(16).toByte()
        }
    } catch (_: NumberFormatException) {
        null
    }
}

internal fun probeSpecialist(variant: String, file: File): String? {
    if (variant != "int8") return null
    return try {
        val env = Class.forName("ai.onnxruntime.OrtEnvironment")
            .getMethod("getEnvironment")
            .invoke(null)
        val options = Class.forName("ai.onnxruntime.OrtSession\$SessionOptions").getDeclaredConstructor().newInstance()
        val session = env.javaClass.getMethod("createSession", String::class.java, options.javaClass)
            .invoke(env, file.absolutePath, options)
        session.javaClass.getMethod("close").invoke(session)
        null
    } catch (error: Throwable) {
        val text = generateSequence<Throwable>(error) { it.cause }
            .mapNotNull { it.message }
            .joinToString(" ")
        int8Refusal(text) ?: text.ifBlank { INT8_BANNER }
    }
}
