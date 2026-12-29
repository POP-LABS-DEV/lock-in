package dev.lockin.enforcer

import java.io.File

/** Selects the SigLIP 2 files. A miss leaves category matching off. */
internal object ClipWeights {
    fun specs(catalog: String): List<WeightSpec>? {
        val vision = selected(catalog, "clip_vision") ?: return null
        val text = selected(catalog, "clip_text") ?: return null
        val tokenizer = tokenizer(catalog) ?: return null
        // Publish the tokenizer first: the scorer can open the pair as soon as both graphs exist.
        return listOf(tokenizer, vision, text)
    }

    private fun selected(catalog: String, id: String): WeightSpec? {
        val header = "[$id]"
        val start = catalog.indexOf(header)
        if (start < 0) return null
        val body = catalog.substring(start + header.length)
        val next = body.indexOf("\n[")
        val block = if (next < 0) body else body.substring(0, next)
        val catalogVariant = field(block, "variant") ?: return null
        val variant = hostClipVariant(catalog, id, catalogVariant)
        val label = if (id == "clip_vision") "category image model" else "category text model"
        return section(catalog, "$id.variants.$variant", label)
    }

    /** Light under 6 GiB, strong at 14 GiB and up, otherwise standard. */
    private fun hostClipVariant(catalog: String, id: String, fallback: String): String {
        if (!hasSection(catalog, "$id.variants.light") ||
            !hasSection(catalog, "$id.variants.standard") ||
            !hasSection(catalog, "$id.variants.strong")
        ) {
            return fallback
        }
        val kib = memTotalKib()
        if (kib <= 0L) return "standard"
        val bytes = kib * 1024L
        return when {
            bytes < 6L * 1024L * 1024L * 1024L -> "light"
            bytes >= 14L * 1024L * 1024L * 1024L -> "strong"
            else -> "standard"
        }
    }

    private fun hasSection(catalog: String, name: String): Boolean =
        catalog.contains("[$name]")

    private fun memTotalKib(): Long =
        try {
            File("/proc/meminfo").bufferedReader().use { reader ->
                val line = reader.lineSequence().firstOrNull { it.startsWith("MemTotal:") }
                    ?: return 0L
                line.split(Regex("\\s+")).getOrNull(1)?.toLongOrNull() ?: 0L
            }
        } catch (_: Exception) {
            0L
        }

    private fun tokenizer(catalog: String): WeightSpec? {
        val header = "[clip_text]"
        val start = catalog.indexOf(header)
        if (start < 0) return null
        val body = catalog.substring(start + header.length)
        val next = body.indexOf("\n[")
        val block = if (next < 0) body else body.substring(0, next)
        val file = field(block, "tokenizer_file") ?: return null
        val url = field(block, "tokenizer_url") ?: return null
        val sha = field(block, "tokenizer_sha256") ?: return null
        val bytes = decodeSha(sha) ?: return null
        if (!weightRelativeOk(file) || !url.startsWith("https://")) return null
        return WeightSpec(file, url, bytes, "category tokenizer")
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
        if (!weightRelativeOk(file) || !url.startsWith("https://")) return null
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
}
