package dev.lockin.enforcer

import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class ModelWorkerTest {
    @get:Rule val dir = TemporaryFolder()
    private val weights get() = File(dir.root, "weights")
    private val catalog get() = File(dir.root, "models.toml")
    private val tasks = ArrayDeque<() -> Unit>()
    private val transfers = mutableListOf<String>()
    private var now = 1_000_000L
    private var metered = false
    private var hashes = 0
    private var reloads = 0
    private var runs = 0
    private var during: (String, File) -> Unit = { _, _ -> }
    private val files = listOf("marqo", "freepik", "figure", "tokenizer", "vision", "text")

    private fun asset(): ByteArray {
        fun hash(name: String) = MessageDigest.getInstance("SHA-256").digest(name.toByteArray())
            .joinToString("") { "%02x".format(it) }
        fun row(key: String, name: String) =
            "[$key]\nfile = \"$name\"\nurl = \"https://test/$name\"\nsha256 = \"${hash(name)}\"\n"
        return (
            row("marqo.variants.fp16", "marqo") + row("freepik.variants.fp16", "freepik") +
                row("marqo.variants.fp32", "marqo") + row("freepik.variants.fp32", "large") +
                row("figure.variants.n", "figure") +
                "[clip_vision]\nvariant = \"standard\"\n" + row("clip_vision.variants.standard", "vision") +
                "[clip_text]\nvariant = \"standard\"\ntokenizer_file = \"tokenizer\"\n" +
                "tokenizer_url = \"https://test/tokenizer\"\ntokenizer_sha256 = \"${hash("tokenizer")}\"\n" +
                row("clip_text.variants.standard", "text")
            ).toByteArray()
    }

    private fun worker(): ModelWorker {
        val installer = ModelInstaller(
            catalog, asset(), weights,
            metered = { metered },
            now = { now },
            store = WeightStore(weights) { file, expected ->
                hashes++
                hashMatches(file, expected)
            },
            download = { url, temp, progress ->
                val name = url.substringAfterLast('/')
                transfers += name
                temp.writeText(name)
                during(name, temp)
                progress(temp.length(), temp.length())
                true
            },
        )
        return ModelWorker(
            submit = { tasks.addLast(it) },
            install = { runs++; installer.install(it) },
            reload = { reloads++ },
            removeFiles = { weights.deleteRecursively() },
            now = { now },
        )
    }

    private fun drain() {
        assertEquals(1, tasks.size)
        tasks.removeFirst().invoke()
        assertTrue(tasks.isEmpty())
    }

    @Test
    fun foregroundStormAndOverlappingManualInstallShareEachTransferAndNeverRehashAtIdle() {
        val worker = worker()
        var completions = 0
        var failure: String? = null
        val request = ExplicitInstall({ _, _, _ -> }) { completions++; failure = it.error }
        during = { _, _ ->
            repeat(2_000) {
                worker.automatic("fp16")
                worker.explicit("fp16", request)
            }
        }
        repeat(10_000) { worker.automatic("fp16") }
        drain()
        assertEquals(1, runs)
        assertEquals(1, completions)
        assertNull(failure)
        assertEquals(files, transfers)
        assertEquals(1, reloads)
        assertEquals(6, hashes)
        now += 86_400_000
        repeat(10_000) { worker.automatic("fp16") }
        assertTrue(tasks.isEmpty())
        worker.explicit("fp16", request)
        drain()
        assertEquals(2, completions)
        assertEquals(files, transfers)
        assertEquals(6, hashes)
    }

    @Test
    fun differentPrecisionWaitsForTheOneWorkerAndReusesTheCommonFiles() {
        val worker = worker()
        var completed = 0
        val request = ExplicitInstall({ _, _, _ -> }) { if (it.error == null) completed++ }
        during = { name, _ ->
            if (name == "marqo") repeat(5_000) { worker.explicit("fp32", request) }
        }
        worker.automatic("fp16")
        drain()
        assertEquals(2, runs)
        assertEquals(1, completed)
        assertEquals(files + "large", transfers)
        assertEquals(7, hashes)
    }

    @Test
    fun shortHttpsResponseOnlyTouchesAPrivateTemporaryFile() {
        val live = File(weights, "marqo").apply { parentFile!!.mkdirs(); writeText("old") }
        val connection = object : HttpURLConnection(URL("https://test/marqo")) {
            var closed = false
            override fun connect() {}
            override fun usingProxy() = false
            override fun disconnect() { closed = true }
            override fun getResponseCode() = 200
            override fun getContentLengthLong() = 999L
            override fun getInputStream() = "marqo".byteInputStream()
        }
        val installer = ModelInstaller(
            catalog, asset(), weights, metered = { false },
            download = { url, temp, progress -> pullWeight(url, temp, { connection }, progress) },
        )
        val result = installer.install(ModelJob("fp16"))
        assertTrue(result.error!!.contains("download stopped"))
        assertTrue(connection.closed)
        assertEquals("old", live.readText())
        assertFalse(weights.walk().any { it.name.endsWith(".part") })
    }

    @Test
    fun interruptedBatchRetainsWorkingPrecisionAndResumesVerifiedSiblingsAfterRestart() {
        val old = File(weights, "marqo").apply { parentFile!!.mkdirs(); writeText("old") }
        catalog.writeText("old catalog")
        during = { name, temp ->
            if (name == "freepik") {
                temp.writeText("incomplete")
                throw IOException("disconnected")
            }
        }
        val worker = worker()
        worker.automatic("fp16")
        drain()
        assertEquals("old", old.readText())
        assertEquals("old catalog", catalog.readText())
        assertFalse(weights.walk().any { it.name.endsWith(".part") })
        assertEquals(0, reloads)
        repeat(5_000) { worker.automatic("fp16") }
        assertTrue(tasks.isEmpty())
        val restarted = worker()
        restarted.automatic("fp16")
        drain()
        assertEquals(listOf("marqo", "freepik"), transfers)
        during = { _, _ -> }
        now += 300_000
        restarted.automatic("fp16")
        drain()
        assertEquals(listOf("marqo", "freepik") + files.drop(1), transfers)
        assertEquals("marqo", old.readText())
        assertEquals(1, reloads)
    }

    @Test
    fun corruptOptionalResponseIsReportedAndDoesNotReplaceAnyWorkingCategoryFile() {
        val old = File(weights, "vision").apply { parentFile!!.mkdirs(); writeText("old") }
        var result: ModelResult? = null
        during = { name, temp -> if (name == "text") temp.writeText("corrupt") }
        val worker = worker()
        worker.explicit("fp16", ExplicitInstall({ _, _, _ -> }) { result = it })
        drain()
        val outcome = requireNotNull(result)
        assertNull(outcome.error)
        assertTrue(outcome.optionalError!!.contains("does not match"))
        assertEquals("old", old.readText())
        assertFalse(File(weights, "text").exists())
        assertEquals("freepik", File(weights, "freepik").readText())
        val before = catalog.lastModified()
        repeat(5_000) { worker.automatic("fp16") }
        assertTrue(tasks.isEmpty())
        during = { _, _ -> }
        now += 300_000
        worker.automatic("fp16")
        drain()
        assertEquals(files + "text", transfers)
        assertTrue(before != catalog.lastModified())
        assertEquals(2, reloads)
        assertEquals("vision", old.readText())
    }

    @Test
    fun missingOptionalCatalogEntryIsNotReportedAsASuccessfulCategoryInstall() {
        val incomplete = asset().toString(Charsets.UTF_8).substringBefore("tokenizer_file").toByteArray()
        val installer = ModelInstaller(
            catalog, incomplete, weights, metered = { false },
            download = { url, temp, _ -> temp.writeText(url.substringAfterLast('/')); true },
        )
        val result = installer.install(ModelJob("fp16"))
        assertNull(result.error)
        assertTrue(result.optionalError!!.contains("missing"))
        assertTrue(result.changed)
    }

    @Test
    fun meteredNetworkDefersAutomaticWorkButAllowsExplicitInstall() {
        metered = true
        val worker = worker()
        worker.automatic("fp16")
        drain()
        repeat(5_000) { worker.automatic("fp16") }
        assertTrue(tasks.isEmpty())
        assertTrue(transfers.isEmpty())
        worker.explicit("fp16", ExplicitInstall({ _, _, _ -> }) {})
        drain()
        assertEquals(files, transfers)
        assertEquals(1, reloads)
    }

    @Test
    fun handoverDuringAnAutomaticTransferStopsItAndRetriesOnUnmetered() {
        during = { _, _ -> now += 2_000; metered = true }
        val worker = worker()
        worker.automatic("fp16")
        drain()
        assertEquals(listOf("marqo"), transfers)
        assertFalse(File(weights, "marqo").exists())
        metered = false
        during = { _, _ -> }
        now += 60_000
        worker.automatic("fp16")
        drain()
        assertEquals(listOf("marqo") + files, transfers)
        assertEquals(1, reloads)
    }

    @Test
    fun processDeathAlreadyHasARetryDeadlineBeforeTheFirstByte() {
        class ProcessDeath : Error()
        during = { _, _ -> throw ProcessDeath() }
        worker().automatic("fp16")
        assertThrows(ProcessDeath::class.java) { drain() }
        val restart = worker()
        restart.automatic("fp16")
        drain()
        assertEquals(listOf("marqo"), transfers)
        during = { _, _ -> }
        restart.explicit("fp16", ExplicitInstall({ _, _, _ -> }) {})
        drain()
        assertEquals(listOf("marqo") + files, transfers)
    }
}
