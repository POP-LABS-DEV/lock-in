package dev.lockin.enforcer

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AdultWeightsTest {
    @Test
    fun fetchDoesNotRunOnTheCallerThread() {
        val caller = Thread.currentThread()
        val seen = AtomicReference<Thread>()
        val root = temp()
        val weights = File(root, "weights")
        val finished = CompletableFuture<ModelResult>()
        val worker = ModelWorker(
            install = { job ->
                val reason = installPlan(
                    variant = job.variant,
                    catalog = catalog(),
                    weights = weights,
                    pull = { url, dest ->
                        seen.set(Thread.currentThread())
                        pullBytes(url, dest)
                    },
                    probe = { _, _ -> null },
                )
                ModelResult(reason)
            },
            reload = {},
            removeFiles = {},
        )
        worker.explicit("fp16", ExplicitInstall({ _, _, _ -> }) { finished.complete(it) })
        assertNull(finished.get(10, TimeUnit.SECONDS).error)
        assertNotEquals(caller, seen.get())
        root.deleteRecursively()
    }

    @Test
    fun oneDirectorySegmentIsAllowed() {
        assertTrue(weightRelativeOk("falcons/model_fp16.onnx"))
        assertTrue(weightRelativeOk("five/model.onnx"))
        assertTrue(weightRelativeOk("figure/person_detect_v1.1_n.onnx"))
        assertTrue(weightRelativeOk("adult.int8.onnx"))
        assertFalse(weightRelativeOk("../falcons/model.onnx"))
        assertFalse(weightRelativeOk("/falcons/model.onnx"))
        assertFalse(weightRelativeOk("falcons\\model.onnx"))
        assertFalse(weightRelativeOk("falcons/five/model.onnx"))
        assertFalse(weightRelativeOk(""))
    }

    @Test
    fun int8ConvIntegerStaysABanner() {
        assertEquals(INT8_BANNER, int8Refusal("ORT ConvInteger is not supported"))
        assertNull(int8Refusal("missing file"))
    }

    @Test
    fun bothSpecialistsVerifyBeforeTheOldPrecisionIsReplaced() {
        val root = temp()
        val weights = File(root, "weights")
        File(weights, "falcons").mkdirs()
        File(weights, "falcons/model_int8.onnx").writeBytes("old-falcons".toByteArray())
        File(weights, "five").mkdirs()
        File(weights, "five/model_int8.onnx").writeBytes("old-five".toByteArray())
        val catalog = catalog()
        val fetched = mutableListOf<String>()
        val reason = installPlan(
            variant = "fp16",
            catalog = catalog,
            weights = weights,
            pull = { url, dest ->
                fetched += url
                pullBytes(url, dest)
            },
            probe = { _, _ -> null },
        )
        assertNull(reason)
        assertEquals("falcons-fp16", File(weights, "falcons/model_fp16.onnx").readText())
        assertEquals("five-fp16", File(weights, "five/model_fp16.onnx").readText())
        assertEquals("figure", File(weights, FIGURE_FILE).readText())
        assertFalse(File(weights, "falcons/model_int8.onnx").exists())
        assertFalse(File(weights, "five/model_int8.onnx").exists())
        assertTrue(fetched.contains("https://example.test/figure"))
        root.deleteRecursively()
    }

    @Test
    fun aFailedSecondFileLeavesThePreviousPrecision() {
        val root = temp()
        val weights = File(root, "weights")
        File(weights, "falcons").mkdirs()
        File(weights, "falcons/model_int8.onnx").writeBytes("old-falcons".toByteArray())
        val reason = installPlan(
            variant = "fp16",
            catalog = catalog(),
            weights = weights,
            pull = { url, dest -> if (url.contains("five")) false else pullBytes(url, dest) },
            probe = { _, _ -> null },
        )
        assertEquals(
            "The five-class model download stopped before the file arrived.",
            reason,
        )
        assertEquals("old-falcons", File(weights, "falcons/model_int8.onnx").readText())
        assertFalse(File(weights, "falcons/model_fp16.onnx").exists())
        root.deleteRecursively()
    }

    @Test
    fun aMatchingFigureFileIsNotFetchedAgain() {
        val root = temp()
        val weights = File(root, "weights")
        val figure = File(weights, FIGURE_FILE)
        figure.parentFile?.mkdirs()
        figure.writeBytes("figure".toByteArray())
        val fetched = mutableListOf<String>()
        val reason = installPlan(
            variant = "fp16",
            catalog = catalog(),
            weights = weights,
            pull = { url, dest ->
                fetched += url
                pullBytes(url, dest)
            },
            probe = { _, _ -> null },
        )
        assertNull(reason)
        assertFalse(fetched.any { it.contains("figure") })
        root.deleteRecursively()
    }

    @Test
    fun int8ThatCannotOpenDoesNotReplaceThePreviousPrecision() {
        val root = temp()
        val weights = File(root, "weights")
        File(weights, "falcons").mkdirs()
        File(weights, "falcons/model_fp16.onnx").writeBytes("keep-falcons".toByteArray())
        val reason = installPlan(
            variant = "int8",
            catalog = catalog(),
            weights = weights,
            pull = ::pullBytes,
            probe = { _, _ -> INT8_BANNER },
        )
        assertEquals(INT8_BANNER, reason)
        assertEquals("keep-falcons", File(weights, "falcons/model_fp16.onnx").readText())
        assertFalse(File(weights, "falcons/model_int8.onnx").exists())
        root.deleteRecursively()
    }

    @Test
    fun modernMarqoAndFreepikPlanInstallsAndCleansLegacyWeights() {
        val root = temp()
        val weights = File(root, "weights")
        File(weights, "falcons").mkdirs()
        File(weights, "falcons/model_fp16.onnx").writeBytes("old-falcons".toByteArray())
        File(weights, "five").mkdirs()
        File(weights, "five/model_fp16.onnx").writeBytes("old-five".toByteArray())
        fun row(file: String, url: String, bytes: String) = """
            file = "$file"
            url = "$url"
            sha256 = "${hex(bytes.toByteArray())}"
        """.trimIndent()
        val modernCatalog = """
            [marqo.variants.fp16]
            ${row("marqo/model.onnx", "https://example.test/marqo", "marqo-fp32")}

            [freepik.variants.fp16]
            ${row("freepik/model_fp16.onnx", "https://example.test/freepik-fp16", "freepik-fp16")}

            [figure.variants.n]
            ${row(FIGURE_FILE, "https://example.test/figure", "figure")}
        """.trimIndent()
        val reason = installPlan(
            variant = "fp16",
            catalog = modernCatalog,
            weights = weights,
            pull = { url, dest ->
                val data = when {
                    url.contains("marqo") -> "marqo-fp32"
                    url.contains("freepik") -> "freepik-fp16"
                    url.contains("figure") -> "figure"
                    else -> ""
                }.toByteArray()
                dest.parentFile?.mkdirs()
                dest.writeBytes(data)
                data.isNotEmpty()
            },
            probe = { _, _ -> null },
        )
        assertNull(reason)
        assertEquals("marqo-fp32", File(weights, "marqo/model.onnx").readText())
        assertEquals("freepik-fp16", File(weights, "freepik/model_fp16.onnx").readText())
        assertFalse(File(weights, "falcons/model_fp16.onnx").exists())
        assertFalse(File(weights, "five/model_fp16.onnx").exists())
        root.deleteRecursively()
    }

    @Test
    fun realCatalogMapsAdultVariantsToMarqoFreepikAndFigure() {
        val catalogFile = sequenceOf(
            File("../../../../catalog/models.toml"),
            File("../../../../../catalog/models.toml"),
            File("catalog/models.toml"),
        ).firstOrNull { it.isFile }
            ?: error("Could not locate catalog/models.toml from ${File(".").absolutePath}")
        val text = catalogFile.readText()
        val fp16 = adultPlan(text, "fp16")!!
        val int8 = adultPlan(text, "int8")!!
        val fp32 = adultPlan(text, "fp32")!!
        assertEquals("marqo/model.onnx", fp16.falcons.relative)
        assertEquals("freepik/model_fp16.onnx", fp16.five.relative)
        assertEquals(FIGURE_FILE, fp16.figure.relative)
        // Legacy `int8` alias resolves to Freepik FP16 (avoids ConvInteger(10)).
        assertEquals("marqo/model.onnx", int8.falcons.relative)
        assertEquals("freepik/model_fp16.onnx", int8.five.relative)
        assertTrue(int8.five.sha256.contentEquals(fp16.five.sha256))
        assertEquals(FIGURE_FILE, int8.figure.relative)
        assertEquals("marqo/model.onnx", fp32.falcons.relative)
        assertEquals("freepik/model.onnx", fp32.five.relative)
        assertEquals(FIGURE_FILE, fp32.figure.relative)
        assertFalse(fp32.five.sha256.contentEquals(fp16.five.sha256))
    }

    @Test
    fun aCopyStopsBeforeTheCap() {
        val input = ByteArrayInputStream(ByteArray(100))
        val output = ByteArrayOutputStream()
        assertFalse(copyCapped(input, output, 40))
        assertTrue(output.size() <= 40)
    }

    private fun pullBytes(url: String, dest: File): Boolean {
        val body = bytesFor(url)
        if (body.isEmpty()) return false
        dest.parentFile?.mkdirs()
        dest.writeBytes(body)
        return true
    }

    private fun bytesFor(url: String): ByteArray = when {
        url.contains("falcons") && url.contains("fp16") -> "falcons-fp16".toByteArray()
        url.contains("five") && url.contains("fp16") -> "five-fp16".toByteArray()
        url.contains("falcons") && url.contains("int8") -> "falcons-int8".toByteArray()
        url.contains("five") && url.contains("int8") -> "five-int8".toByteArray()
        url.contains("figure") -> "figure".toByteArray()
        else -> ByteArray(0)
    }

    private fun catalog(): String {
        fun row(file: String, url: String, bytes: String) = """
            file = "$file"
            url = "$url"
            sha256 = "${hex(bytes.toByteArray())}"
        """.trimIndent()
        return """
            [falcons.variants.fp16]
            ${row("falcons/model_fp16.onnx", "https://example.test/falcons-fp16", "falcons-fp16")}

            [falcons.variants.int8]
            ${row("falcons/model_int8.onnx", "https://example.test/falcons-int8", "falcons-int8")}

            [five.variants.fp16]
            ${row("five/model_fp16.onnx", "https://example.test/five-fp16", "five-fp16")}

            [five.variants.int8]
            ${row("five/model_int8.onnx", "https://example.test/five-int8", "five-int8")}

            [figure.variants.n]
            ${row(FIGURE_FILE, "https://example.test/figure", "figure")}
        """.trimIndent()
    }

    private fun hex(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    private fun temp(): File =
        File(System.getProperty("java.io.tmpdir"), "adult-weights-${System.nanoTime()}").also {
            it.mkdirs()
        }
}
