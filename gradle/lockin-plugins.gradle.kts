// Keep the names and aliases aligned with ExtensionPlugins in common/model.
//
// Resolution order:
// 1. -PlockinPlugins (make PLUGINS= or ALL_PLUGINS=1)
// 2. LOCKIN_PLUGINS in the environment, then repo-root .env
// 3. When none of those are set, Ro Prayers stays on if the older flag is true

val pluginIds = listOf("animal", "namida", "screen-ml", "speed", "health", "ro-prayers")

fun envFileValue(key: String): String? {
    val envFile = rootProject.file("../.env")
    if (!envFile.isFile) return null
    for (line in envFile.readLines()) {
        val trimmed = line.trim()
        if (trimmed.isEmpty() || trimmed.startsWith("#")) continue
        val eq = trimmed.indexOf('=')
        if (eq <= 0) continue
        if (trimmed.substring(0, eq).trim() != key) continue
        var value = trimmed.substring(eq + 1).trim()
        if (
            (value.startsWith("\"") && value.endsWith("\"")) ||
            (value.startsWith("'") && value.endsWith("'"))
        ) {
            value = value.substring(1, value.length - 1)
        }
        return value.takeIf { it.isNotBlank() }
    }
    return null
}

fun canonicalPlugin(token: String): String =
    when (token) {
        "exercise" -> "health"
        "prayers", "lychnikon", "roprayers", "ro_prayers" -> "ro-prayers"
        "screenml", "screen_ml" -> "screen-ml"
        else -> token
    }

fun parsePlugins(raw: String): Set<String> =
    raw.split(',', ' ')
        .map { it.trim().lowercase() }
        .filter { it.isNotEmpty() }
        .map { canonicalPlugin(it) }
        .filter { it in pluginIds }
        .toSet()

fun legacyRoPrayers(): Boolean {
    val raw =
        System.getenv("LOCKIN_RO_PRAYERS_INTEGRATION_ENABLED")?.trim()?.takeIf { it.isNotBlank() }
            ?: envFileValue("LOCKIN_RO_PRAYERS_INTEGRATION_ENABLED")
            ?: (project.findProperty("lockinRoPrayersIntegration") as? String)?.trim()?.takeIf { it.isNotBlank() }
    return raw != null && raw.lowercase() in setOf("1", "true", "yes", "on")
}

val explicitPlugins =
    (project.findProperty("lockinPlugins") as? String)
        ?: System.getenv("LOCKIN_PLUGINS")
        ?: envFileValue("LOCKIN_PLUGINS")

val resolvedPlugins: Set<String> =
    when {
        explicitPlugins == null -> if (legacyRoPrayers()) setOf("ro-prayers") else emptySet()
        explicitPlugins.trim().equals("all", ignoreCase = true) -> pluginIds.toSet()
        explicitPlugins.isBlank() || explicitPlugins.trim().equals("none", ignoreCase = true) -> emptySet()
        else -> parsePlugins(explicitPlugins)
    }

extra["lockInPlugins"] = resolvedPlugins.sorted().joinToString(",")
