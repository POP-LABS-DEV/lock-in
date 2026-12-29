package dev.lockin.enforcer

/**
 * Address-bar view ids for capture and browsing observation.
 * Keep aligned with `lockin_phone_ui::url_bars::URL_BARS` / catalog Firefox surfaces.
 */
internal object UrlBars {
    /**
     * A needle with `/` is a substring of the full view id.
     * Any other needle is the resource name, matched whole.
     */
    val NEEDLES: List<String> = listOf(
        "mozac_browser_toolbar_url_view",
        "mozac_browser_toolbar_title_view",
        "mozac_browser_toolbar_origin_view",
        "mozac_browser_toolbar_edit_url_view",
        "toolbar_text",
        "url_bar_title",
        "ADDRESSBAR_URL_BOX",
        "url_bar",
        "location_bar_edit_text",
        "omnibarTextInput",
        "omnibarTextInputBottom",
        "url_field",
        "addressbarEdit",
        "org.lineageos.jelly:id/autoCompleteTextView",
    )

    /** Full view ids queried via findAccessibilityNodeInfosByViewId for one package. */
    fun viewIdsFor(packageName: String): List<String>? = when (packageName) {
        "org.mozilla.firefox",
        "org.mozilla.fenix",
        "org.mozilla.firefox_beta",
        -> listOf(
            "ADDRESSBAR_URL_BOX",
            "$packageName:id/mozac_browser_toolbar_url_view",
            "$packageName:id/mozac_browser_toolbar_origin_view",
            "$packageName:id/mozac_browser_toolbar_title_view",
            "$packageName:id/mozac_browser_toolbar_edit_url_view",
            "$packageName:id/url_bar_title",
            "$packageName:id/toolbar_text",
        )
        "com.android.chrome",
        "com.chrome.beta",
        "com.chrome.canary",
        "com.chrome.dev",
        "com.google.android.apps.chrome",
        "com.google.android.apps.chrome_dev",
        "com.brave.browser",
        "com.brave.browser_beta",
        "com.brave.browser_default",
        "com.brave.browser_dev",
        "com.brave.browser_nightly",
        "com.microsoft.emmx",
        "com.microsoft.emmx.beta",
        "com.microsoft.emmx.canary",
        "com.microsoft.emmx.dev",
        "com.kiwibrowser.browser",
        "com.kiwibrowser.browser.dev",
        "com.vivaldi.browser",
        "com.vivaldi.browser.snapshot",
        "com.vivaldi.browser.sopranos",
        "com.ecosia.android",
        "com.naver.whale",
        "com.neeva.app",
        "com.yandex.browser",
        "org.chromium.chrome",
        "org.cromite.cromite",
        "org.bromite.bromite",
        "org.bromite.chromium",
        "org.ungoogled.chromium.stable",
        "org.ungoogled.chromium.extensions.stable",
        "org.adblockplus.browser",
        "org.adblockplus.browser.beta",
        "org.iron.srware",
        "org.codeaurora.swe.browser",
        "app.vanadium.browser",
        "com.lemurbrowser.exts",
        "com.lemurbrowser.exts.beta",
        "net.dezor.browser",
        "net.quetta.browser",
        "site.mises.browser",
        "site.mises.browser_stable",
        -> listOf("$packageName:id/url_bar")
        "com.sec.android.app.sbrowser",
        "com.sec.android.app.sbrowser.beta",
        -> listOf("$packageName:id/location_bar_edit_text")
        "com.duckduckgo.mobile.android" -> listOf(
            "$packageName:id/omnibarTextInput",
            "$packageName:id/omnibarTextInputBottom",
        )
        "com.opera.browser",
        "com.opera.browser.beta",
        "com.opera.mini.native",
        "com.opera.mini.native.beta",
        -> listOf("$packageName:id/url_field")
        "org.lineageos.jelly" -> listOf("$packageName:id/autoCompleteTextView")
        else -> null
    }

    fun matches(viewId: String): Boolean {
        if (viewId.isEmpty()) return false
        val name = viewId.substringAfterLast('/')
        return NEEDLES.any { needle ->
            if (needle.contains('/')) viewId.contains(needle) else name == needle
        }
    }
}
