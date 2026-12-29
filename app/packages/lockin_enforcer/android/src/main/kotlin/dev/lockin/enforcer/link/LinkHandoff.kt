package dev.lockin.enforcer.link

/**
 * What to do with one opened link. Built from the line `link_handoff` returns.
 * Kotlin does not decide this. It only decodes the line.
 *
 * `privateBrowsing` is `LinkPrivateChoice` as an int. Nothing here sets a
 * browser extra from it.
 */
internal data class LinkHandoff(
    val action: LinkAction,
    val url: String,
    val privateBrowsing: Int,
)

internal sealed interface LinkAction {
    data object Pass : LinkAction

    data class Open(val browserAppId: String) : LinkAction

    data class Picker(val allowed: List<String>) : LinkAction
}

internal fun decodeLinkHandoff(line: String, url: String): LinkHandoff {
    val parts = line.split(' ')
    val privateBrowsing = parts.getOrNull(1)?.toIntOrNull() ?: 0
    val action = when (parts.firstOrNull()) {
        "open" -> {
            val appId = parts.getOrNull(2).orEmpty()
            if (appId.isEmpty()) LinkAction.Picker(emptyList()) else LinkAction.Open(appId)
        }
        "picker" -> LinkAction.Picker(parts.drop(2).filter { it.isNotEmpty() })
        else -> LinkAction.Pass
    }
    return LinkHandoff(action, url, privateBrowsing)
}
