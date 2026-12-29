package dev.lockin.enforcer.install

import android.content.Context
import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.enforcer.PolicyBundleFile
import dev.lockin.proto.browser.v1.BrowserCatalog
import dev.lockin.proto.browser.v1.BrowserEntry
import dev.lockin.proto.browser.v1.ExtensionSupport
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.IOException
import org.json.JSONException
import org.json.JSONObject

/**
 * Catalog the install gate looks up. The policy bundle wins when it already has entries.
 * Otherwise the asset is `catalog/browsers.json`. Detection does not read this list.
 */
internal fun installCatalog(context: Context): BrowserCatalog {
    val fromBundle = catalogOnBundle(context)
    if (fromBundle.entriesCount > 0) return fromBundle
    return catalogAsset(context)
}

internal fun browserCatalogFromJson(text: String): BrowserCatalog {
    val root = JSONObject(text)
    val catalog = BrowserCatalog.newBuilder().setRevision(revisionOf(root.opt("revision")))
    val entries = root.optJSONArray("entries") ?: return catalog.build()
    for (index in 0 until entries.length()) {
        val raw = entries.optJSONObject(index) ?: continue
        val entry = BrowserEntry.newBuilder()
            .setId(raw.optString("id"))
            .setSupport(supportOf(raw.optString("support")))
            .setInstallUrl(raw.optString("installUrl"))
        var appIdsAdded = 0
        val appIds = raw.optJSONArray("appIds")
        if (appIds != null) {
            for (appIndex in 0 until appIds.length()) {
                val appId = appIds.optString(appIndex).trim()
                if (appId.isNotEmpty()) {
                    entry.addAppIds(appId)
                    appIdsAdded += 1
                }
            }
        }
        if (appIdsAdded > 0) catalog.addEntries(entry.build())
    }
    return catalog.build()
}

private fun catalogOnBundle(context: Context): BrowserCatalog =
    try {
        PolicyBundle.parseFrom(PolicyBundleFile.read(context)).browsers
    } catch (_: InvalidProtocolBufferException) {
        BrowserCatalog.getDefaultInstance()
    }

private fun catalogAsset(context: Context): BrowserCatalog =
    try {
        context.assets.open(ASSET).bufferedReader().use { reader ->
            browserCatalogFromJson(reader.readText())
        }
    } catch (_: IOException) {
        BrowserCatalog.getDefaultInstance()
    } catch (_: JSONException) {
        BrowserCatalog.getDefaultInstance()
    }

private fun revisionOf(raw: Any?): Long = when (raw) {
    is Number -> raw.toLong()
    is String -> raw.toLongOrNull() ?: 0L
    else -> 0L
}

private fun supportOf(raw: String): ExtensionSupport = when (raw) {
    "EXTENSION_SUPPORT_NONE" -> ExtensionSupport.EXTENSION_SUPPORT_NONE
    "EXTENSION_SUPPORT_FULL" -> ExtensionSupport.EXTENSION_SUPPORT_FULL
    "EXTENSION_SUPPORT_CURATED" -> ExtensionSupport.EXTENSION_SUPPORT_CURATED
    else -> ExtensionSupport.EXTENSION_SUPPORT_UNSPECIFIED
}

private const val ASSET = "browsers.json"
