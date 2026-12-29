package dev.lockin.enforcer.install

import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.policy.v1.HitSource
import dev.lockin.proto.policy.v1.SelectorHit
import java.util.Locale

/**
 * Selectors an install hit carries. `evaluate` matches these and does not read
 * [dev.lockin.proto.browser.v1.BrowserStatus]. `EXTENSION` / `MISSING` is attached
 * only while an extension-capable browser is not connected.
 */
internal object InstallSelectors {
    const val APPS = "lockin.builtin.apps"
    const val WEB = "lockin.builtin.web"
    const val APP = "app"
    const val HOST = "host"
    const val EXTENSION = "browser_extension"
    const val MISSING = "missing"
    const val UNSUPPORTED = "unsupported"
    const val BROWSER = "browser"
}

internal fun siteHost(raw: String): String {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return ""
    val authority = trimmed
        .substringAfter("://")
        .substringBefore('/')
        .substringBefore('?')
        .substringBefore('#')
        .substringAfter('@')
    return authority.substringBefore(':').trim().trimEnd('.').lowercase(Locale.ROOT)
}

internal fun installEvent(
    appId: String,
    atUnixMs: Long,
    host: String,
    extensionMissing: Boolean,
    unsupported: Boolean = false,
): Event {
    val hit = SelectorHit.newBuilder()
        .setAppId(appId)
        .setSource(HitSource.HIT_SOURCE_INSTALL)
    if (appId.isNotEmpty()) {
        hit.addSelectors(selector(InstallSelectors.APPS, InstallSelectors.APP, appId))
    }
    if (host.isNotEmpty()) {
        hit.addSelectors(selector(InstallSelectors.WEB, InstallSelectors.HOST, host))
    }
    if (extensionMissing) {
        hit.addSelectors(
            selector(InstallSelectors.APPS, InstallSelectors.EXTENSION, InstallSelectors.MISSING),
        )
    }
    if (unsupported) {
        hit.addSelectors(
            selector(InstallSelectors.APPS, InstallSelectors.UNSUPPORTED, InstallSelectors.BROWSER),
        )
    }
    return Event.newBuilder()
        .setAtUnixMs(atUnixMs)
        .setHit(hit)
        .build()
}

private fun selector(extensionId: String, kind: String, key: String): SelectorRef =
    SelectorRef.newBuilder()
        .setExtensionId(extensionId)
        .setKind(kind)
        .setKey(key)
        .build()
