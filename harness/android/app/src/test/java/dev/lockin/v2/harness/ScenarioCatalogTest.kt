package dev.lockin.v2.harness

import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File

class ScenarioCatalogTest {
    @Test
    fun annotationsMatchScenariosToml() {
        val specs = parseScenarios(findScenariosToml().readText())
        val fromSource = scenarioClasses()
        assertEquals(fromSource.map { it.name }.toSet(), specs.map { it.className }.toSet())
        assertEquals(specs.map { it.id }.toSet().size, specs.size)
        assertEquals(setOf("adb-debugging"), specs.filter { it.last }.map { it.id }.toSet())

        val denied = setOf("factory-reset", "recovery-fastboot", "daemon-stop", "source-root")
        val present = specs.map { it.id }.toSet()
        assertEquals(emptySet<String>(), present.intersect(denied))

        val byClass = specs.associateBy { it.className }
        for (loaded in fromSource) {
            val annotation = loaded.getAnnotation(Scenario::class.java)
                ?: error("${loaded.name} is missing @Scenario")
            val spec = byClass[loaded.name] ?: error("${loaded.name} is missing from scenarios.toml")
            assertEquals(spec.id, annotation.id)
            assertEquals(spec.className, loaded.name)
            assertEquals(spec.vectors, annotation.vectors.toList())
            assertEquals(spec.tags, annotation.tags.toList())
            assertEquals(spec.last, annotation.last)
            if (spec.id == "provision-smoke") {
                assertEquals(emptyList<String>(), spec.vectors)
                assertEquals(listOf("smoke"), spec.tags)
            } else if (spec.tags == listOf("block") || spec.tags == listOf("network")) {
                assertEquals(listOf(spec.id), spec.vectors)
            } else {
                assertEquals(listOf(spec.id), spec.vectors)
                if (spec.id == "adb-debugging") {
                    assertEquals(listOf("bypass", "adb-disconnect-pass"), spec.tags)
                } else {
                    assertEquals(listOf("bypass"), spec.tags)
                }
            }
        }
    }
}

private data class ScenarioSpec(
    val id: String,
    val className: String,
    val vectors: List<String>,
    val tags: List<String>,
    val last: Boolean,
)

private fun scenarioClasses(): List<Class<*>> {
    val loader = ScenarioCatalogTest::class.java.classLoader
    val sourceDir = moduleDir().resolve("src/main/java/dev/lockin/v2/harness/scenario")
    val names = sourceDir.walkTopDown()
        .filter { it.isFile && it.extension == "kt" }
        .flatMap { file ->
            classDecl.findAll(file.readText()).map { match ->
                "dev.lockin.v2.harness.scenario." + match.groupValues[1]
            }
        }
        .toList()
    check(names.isNotEmpty()) { "no scenario classes under $sourceDir" }
    return names.map { name -> Class.forName(name, false, loader) }
}

private val classDecl = Regex("""(?m)^class\s+([A-Za-z_][A-Za-z0-9_]*)\b""")

private fun moduleDir(): File {
    var dir: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
    repeat(6) {
        val current = dir ?: return@repeat
        if (current.resolve("src/main/java/dev/lockin/v2/harness/scenario").isDirectory) return current
        dir = current.parentFile
    }
    error("scenario sources not found from ${System.getProperty("user.dir")}")
}

private fun findScenariosToml(): File {
    var dir: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
    repeat(8) {
        val current = dir ?: return@repeat
        val candidate = current.resolve("scenarios.toml")
        if (candidate.isFile && current.name == "harness") return candidate
        dir = current.parentFile
    }
    error("harness/scenarios.toml not found from ${System.getProperty("user.dir")}")
}

private fun parseScenarios(text: String): List<ScenarioSpec> {
    val chunks = text.split(Regex("""(?m)^\[\[scenario]]\s*$"""))
    check(chunks.first().isBlank()) { "scenarios.toml must start with [[scenario]]" }
    return chunks.drop(1).map { chunk ->
        ScenarioSpec(
            id = scalar(chunk, "id"),
            className = scalar(chunk, "class"),
            vectors = array(chunk, "vectors"),
            tags = array(chunk, "tags"),
            last = scalar(chunk, "last").toBooleanStrict(),
        )
    }
}

private fun scalar(block: String, key: String): String {
    val raw = Regex("""(?m)^$key\s*=\s*(.+?)\s*$""").find(block)?.groupValues?.get(1)
        ?: error("missing $key")
    val quoted = Regex("""^"(.*)"$""").matchEntire(raw)
    return quoted?.groupValues?.get(1) ?: raw
}

private fun array(block: String, key: String): List<String> {
    val raw = scalar(block, key)
    val body = Regex("""^\[(.*)]$""").matchEntire(raw)?.groupValues?.get(1)
        ?: error("$key is not an array")
    if (body.isBlank()) return emptyList()
    return Regex(""""([^"]*)"""").findAll(body).map { it.groupValues[1] }.toList()
}
