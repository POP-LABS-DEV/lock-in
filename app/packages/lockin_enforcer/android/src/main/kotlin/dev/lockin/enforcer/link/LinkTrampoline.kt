package dev.lockin.enforcer.link

/**
 * Applies a handoff. Pass does nothing. Open starts that browser.
 * Picker shows the link screen. The browser intent has no extras.
 */
internal class LinkTrampoline(
    private val openBrowser: (appId: String, url: String) -> Unit,
    private val showPicker: (url: String, allowed: List<String>, privateBrowsing: Int) -> Unit,
) {
    fun apply(handoff: LinkHandoff, selfPackage: String) {
        when (val action = handoff.action) {
            LinkAction.Pass -> Unit
            is LinkAction.Open -> {
                if (handoff.url.isEmpty() ||
                    action.browserAppId.isEmpty() ||
                    action.browserAppId == selfPackage
                ) {
                    showPicker(handoff.url, emptyList(), handoff.privateBrowsing)
                } else {
                    openBrowser(action.browserAppId, handoff.url)
                }
            }
            is LinkAction.Picker -> showPicker(handoff.url, action.allowed, handoff.privateBrowsing)
        }
    }
}

/** Extras on Lock-In's own link screen. Not a browser intent. */
object LinkOpenExtras {
    const val URL = "dev.lockin.enforcer.LINK_URL"
    const val ALLOWED = "dev.lockin.enforcer.LINK_ALLOWED"
}
