package dev.lockin.enforcer.install

import dev.lockin.proto.browser.v1.BrowserCatalog
import dev.lockin.proto.browser.v1.BrowserEntry

/** App id lookup for `catalog/browsers.json` once it is a [BrowserCatalog]. */
internal class BrowserCatalogIndex(catalog: BrowserCatalog) {
    private val byAppId: Map<String, BrowserEntry>

    init {
        val found = linkedMapOf<String, BrowserEntry>()
        for (entry in catalog.entriesList) {
            for (appId in entry.appIdsList) {
                if (appId.isNotEmpty() && appId !in found) found[appId] = entry
            }
        }
        byAppId = found
    }

    fun entry(appId: String): BrowserEntry? = byAppId[appId]
}
