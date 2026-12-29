package dev.lockin.enforcer.install

import dev.lockin.proto.browser.v1.BrowserCatalog
import dev.lockin.proto.browser.v1.BrowserEntry
import dev.lockin.proto.browser.v1.BrowserHello
import dev.lockin.proto.browser.v1.BrowserRegistration
import dev.lockin.proto.browser.v1.BrowserRegistrations
import dev.lockin.proto.browser.v1.BrowserStatus
import dev.lockin.proto.browser.v1.CapabilityReport
import dev.lockin.proto.browser.v1.ExtensionSupport
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.sync.v1.PolicyBundle
import java.security.MessageDigest
import java.security.SecureRandom

internal data class InstalledApp(
    val appId: String,
    val atUnixMs: Long,
    val browserLike: Boolean = false,
    val host: String = "",
    val engine: Boolean = false,
)

internal data class InstallDecision(
    val event: Event,
    val tamper: dev.lockin.proto.activity.v1.TamperRecord?,
    val registration: BrowserRegistration?,
    val installUrl: String,
    val unsupportedReason: String = "",
)

/**
 * Package installs. [dev.lockin.enforcer.ForegroundEnforcer] calls [onInstall] when a package is added.
 */
internal fun interface InstallEvents {
    fun onInstall(app: InstalledApp): InstallDecision?
}

internal class InstallGate(catalog: BrowserCatalog) : InstallEvents {
    constructor(bundle: PolicyBundle) : this(bundle.browsers)

    private val index = BrowserCatalogIndex(catalog)
    private val registrations = mutableMapOf<String, BrowserRegistration>()
    private val tokens = mutableMapOf<String, String>()
    private val phases = mutableMapOf<String, Int>()
    private val reconnectGraceStartMs = mutableMapOf<String, Long>()
    private val reconnectGraceExhausted = mutableSetOf<String>()
    private var dirty = false
    private var tokensDirty = false

    override fun onInstall(app: InstalledApp): InstallDecision? = decide(app, fromInstall = true)

    fun onHello(hello: BrowserHello, atUnixMs: Long): InstallDecision? {
        if (hello.appId.isEmpty()) return null
        val prior = registrations[hello.appId]
        registrations[hello.appId] = registration(
            appId = hello.appId,
            entry = index.entry(hello.appId),
            status = BrowserStatus.BROWSER_STATUS_CONNECTED,
            version = hello.extensionVersion,
            heartbeat = atUnixMs,
            heartbeatSeconds = HEARTBEAT_SECONDS,
            privateBrowsingSupported = prior?.privateBrowsingSupported ?: false,
            privateBrowsingGranted = prior?.privateBrowsingGranted ?: false,
        )
        phases.remove(hello.appId)
        reconnectGraceStartMs.remove(hello.appId)
        reconnectGraceExhausted.remove(hello.appId)
        dirty = true
        return decide(
            InstalledApp(hello.appId, atUnixMs, browserLike = true),
            fromInstall = false,
        )
    }

    fun restore(saved: BrowserRegistrations) {
        registrations.clear()
        reconnectGraceStartMs.clear()
        reconnectGraceExhausted.clear()
        for (row in saved.browsersList) {
            if (row.appId.isNotEmpty()) registrations[row.appId] = row
        }
        dirty = false
    }

    fun restoreTokens(saved: Map<String, String>) {
        tokens.clear()
        for ((appId, token) in saved) {
            if (appId.isNotEmpty() && token.isNotEmpty()) tokens[appId] = token
        }
    }

    fun exportTokens(): Map<String, String> = tokens.toMap()

    fun export(): BrowserRegistrations =
        BrowserRegistrations.newBuilder().addAllBrowsers(registrations.values).build()

    fun consumeDirty(): Boolean = dirty.also { dirty = false }

    /**
     * True when [requireExtension] is on and this catalog browser is not ready.
     * Unsupported browsers (Chrome, etc.) block immediately on open.
     * Extension-capable browsers (Firefox) only block on a real web host, so home,
     * Settings, about:addons, and install-flow URLs stay open for setup.
     * A miss marks a connected registration stale. When [reconnectGraceMs] > 0, a
     * previously paired browser whose heartbeat went stale in the background gets
     * one bounded foreground grace window to wake its extension and reconnect before
     * showing the missing-extension cover.
     */
    fun blocksForeground(
        appId: String,
        now: Long,
        requireExtension: Boolean,
        url: String = "",
        requirePrivateBrowsing: Boolean = false,
        reconnectGraceMs: Long = 0L,
    ): Boolean {
        if (!requireExtension || appId.isEmpty()) return false
        val entry = index.entry(appId) ?: return false
        if (!listedSupport(entry)) return false
        if (!supportsExtensions(entry)) return true
        val prior = registrations[appId]
        val privateOk = prior != null &&
            (!requirePrivateBrowsing || (prior.privateBrowsingSupported && prior.privateBrowsingGranted))
        if (prior != null && prior.status == BrowserStatus.BROWSER_STATUS_CONNECTED) {
            if (fresh(prior, now)) {
                reconnectGraceStartMs.remove(appId)
                reconnectGraceExhausted.remove(appId)
                if (privateOk) return false
            } else {
                registrations[appId] = prior.toBuilder()
                    .setStatus(BrowserStatus.BROWSER_STATUS_STALE)
                    .build()
                phases.remove(appId)
                dirty = true
            }
        }
        if (url.isBlank() || isInstallFlowUrl(url, entry)) return false
        val updated = registrations[appId]
        if (reconnectGraceMs > 0L &&
            updated != null &&
            updated.status == BrowserStatus.BROWSER_STATUS_STALE &&
            privateOk &&
            appId !in reconnectGraceExhausted
        ) {
            val started = reconnectGraceStartMs.getOrPut(appId) { now }
            if (now >= started && now - started < reconnectGraceMs) {
                return false
            }
            reconnectGraceStartMs.remove(appId)
            reconnectGraceExhausted.add(appId)
        }
        return true
    }

    /** Remaining reconnect grace ms for [appId], or 0 when no grace window is active. */
    fun reconnectGraceRemainingMs(
        appId: String,
        now: Long,
        reconnectGraceMs: Long = RECONNECT_GRACE_MS,
    ): Long {
        if (reconnectGraceMs <= 0L) return 0L
        val started = reconnectGraceStartMs[appId] ?: return 0L
        val remaining = reconnectGraceMs - (now - started)
        return if (remaining > 0L) remaining else 0L
    }

    /**
     * The store page once, then the pairing page once, for automatic offers.
     * A browser with no install URL skips the store page.
     */
    fun claimOffer(appId: String): String? {
        val entry = index.entry(appId) ?: return null
        if (!supportsExtensions(entry)) return null
        val phase = phases[appId] ?: 0
        if (phase == 0 && entry.installUrl.isNotEmpty()) {
            phases[appId] = 1
            return entry.installUrl
        }
        if (phase < 2) {
            phases[appId] = 2
            return pairingUrl(appId, tokenFor(appId))
        }
        return null
    }

    /**
     * Explicit user-initiated install/pair tap: opens the store page on first
     * tap if present, and always re-offers the pairing URL afterward so upgrades
     * or manual .xpi installs can pair again.
     */
    fun offerInstallFlow(appId: String): String? {
        val entry = index.entry(appId) ?: return null
        if (!supportsExtensions(entry)) return null
        val phase = phases[appId] ?: 0
        if (phase == 0 && entry.installUrl.isNotEmpty()) {
            phases[appId] = 1
            return entry.installUrl
        }
        phases[appId] = 2
        return pairingUrl(appId, tokenFor(appId))
    }

    /**
     * Issues the loopback pairing URL directly for an extension-capable catalog browser
     * whose already-installed extension connected without a pairing token.
     */
    fun pairingOffer(appId: String): String? {
        if (appId.isEmpty()) return null
        val resolvedAppId = resolveAutomaticAppId(appId)
        val entry = index.entry(resolvedAppId) ?: return null
        if (!supportsExtensions(entry)) return null
        phases[resolvedAppId] = 2
        return pairingUrl(resolvedAppId, tokenFor(resolvedAppId))
    }

    fun consumeTokensDirty(): Boolean {
        val was = tokensDirty
        tokensDirty = false
        return was
    }

    private fun tokenFor(appId: String): String {
        tokens[appId]?.let { return it }
        val bytes = ByteArray(16)
        SecureRandom().nextBytes(bytes)
        val token = bytes.joinToString("") { byte -> "%02x".format(byte) }
        tokens[appId] = token
        tokensDirty = true
        return token
    }

    /** Resolved catalog app id, or empty when the hello is rejected. */
    fun acceptHello(appId: String, token: String, version: String, now: Long): String {
        if (appId.isEmpty()) return ""
        val resolvedAppId = resolveAutomaticAppId(appId)
        val expected = tokens[resolvedAppId]
        if (token.isEmpty() ||
            expected == null ||
            expected.isEmpty() ||
            !MessageDigest.isEqual(
                token.toByteArray(Charsets.UTF_8),
                expected.toByteArray(Charsets.UTF_8),
            )
        ) {
            return ""
        }
        onHello(
            BrowserHello.newBuilder().setAppId(resolvedAppId).setExtensionVersion(version).build(),
            now,
        )
        return resolvedAppId
    }

    private fun resolveAutomaticAppId(appId: String): String {
        if (index.entry(appId) != null) return appId
        if (appId != "firefox") return appId
        return listOf("org.mozilla.fenix", "org.mozilla.firefox", "org.mozilla.firefox_beta")
            .firstOrNull { index.entry(it)?.let(::supportsExtensions) == true }
            ?: appId
    }

    fun noteHeartbeat(appId: String, now: Long): Boolean {
        val resolved = resolveAutomaticAppId(appId)
        val prior = registrations[resolved] ?: return false
        if (prior.status != BrowserStatus.BROWSER_STATUS_CONNECTED &&
            prior.status != BrowserStatus.BROWSER_STATUS_STALE
        ) {
            return false
        }
        val revived = prior.status != BrowserStatus.BROWSER_STATUS_CONNECTED || !fresh(prior, now)
        registrations[resolved] = prior.toBuilder()
            .setStatus(BrowserStatus.BROWSER_STATUS_CONNECTED)
            .setLastHeartbeatUnixMs(now)
            .setHeartbeatSeconds(if (prior.heartbeatSeconds > 0) prior.heartbeatSeconds else HEARTBEAT_SECONDS)
            .build()
        reconnectGraceStartMs.remove(resolved)
        reconnectGraceExhausted.remove(resolved)
        dirty = true
        return revived
    }

    fun noteProxyBlock(appId: String) {
        val resolved = resolveAutomaticAppId(appId)
        val prior = registrations[resolved] ?: return
        reconnectGraceStartMs.remove(resolved)
        reconnectGraceExhausted.add(resolved)
        if (prior.status == BrowserStatus.BROWSER_STATUS_STALE) return
        registrations[resolved] = prior.toBuilder()
            .setStatus(BrowserStatus.BROWSER_STATUS_STALE)
            .build()
        dirty = true
    }

    fun noteCapabilityReport(appId: String, report: CapabilityReport): Boolean {
        val resolved = resolveAutomaticAppId(appId)
        val prior = registrations[resolved] ?: return false
        if (prior.privateBrowsingGranted == report.privateBrowsingGranted &&
            prior.privateBrowsingSupported == report.privateBrowsingSupported
        ) return false
        registrations[resolved] = prior.toBuilder()
            .setPrivateBrowsingGranted(report.privateBrowsingGranted)
            .setPrivateBrowsingSupported(report.privateBrowsingSupported)
            .build()
        dirty = true
        return true
    }

    private fun decide(app: InstalledApp, fromInstall: Boolean): InstallDecision? {
        val host = siteHost(app.host)
        val entry = if (app.appId.isEmpty()) null else index.entry(app.appId)
        if (entry == null && !app.browserLike && !app.engine && host.isEmpty()) return null

        val prior = if (app.appId.isEmpty()) null else registrations[app.appId]
        val connected = prior?.status == BrowserStatus.BROWSER_STATUS_CONNECTED
        val missing = extensionMissing(entry, app.browserLike, app.engine, connected)
        val status = registrationStatus(entry, app.browserLike, app.engine, connected)
        val unsupportedReason = when {
            entry != null -> ""
            app.engine -> "engine"
            app.browserLike -> "links"
            else -> ""
        }
        val stored = status?.let { chosen ->
            registration(
                appId = app.appId,
                entry = entry,
                status = chosen,
                version = prior?.extensionVersion ?: "",
                heartbeat = if (connected) prior.lastHeartbeatUnixMs else 0,
                heartbeatSeconds = if (connected) prior.heartbeatSeconds else 0,
                privateBrowsingSupported = prior?.privateBrowsingSupported ?: false,
                privateBrowsingGranted = prior?.privateBrowsingGranted ?: false,
            )
        }
        if (stored != null && app.appId.isNotEmpty()) registrations[app.appId] = stored

        val tamper = if (fromInstall && missing) {
            browserExtensionTamper(app.appId, app.atUnixMs)
        } else {
            null
        }
        val installUrl = if (status == BrowserStatus.BROWSER_STATUS_INSTALL_PENDING) {
            entry?.installUrl ?: ""
        } else {
            ""
        }
        return InstallDecision(
            event = installEvent(app.appId, app.atUnixMs, host, missing, unsupportedReason.isNotEmpty()),
            tamper = tamper,
            registration = stored,
            installUrl = installUrl,
            unsupportedReason = unsupportedReason,
        )
    }
}

/**
 * `EXTENSION_SUPPORT_NONE` is the Android fallback. Policy allows it while
 * screen watch is on. Full VPN is required only when the commitment sets
 * `fallback_requires_full_vpn`. This gate only labels the registration.
 */
internal fun extensionMissing(
    entry: BrowserEntry?,
    browserLike: Boolean,
    engine: Boolean,
    connected: Boolean,
): Boolean {
    if (connected) return false
    if (entry?.support == ExtensionSupport.EXTENSION_SUPPORT_NONE) return false
    if (entry != null && supportsExtensions(entry)) return true
    return browserLike || engine
}

internal fun supportsExtensions(entry: BrowserEntry): Boolean =
    entry.support == ExtensionSupport.EXTENSION_SUPPORT_FULL ||
        entry.support == ExtensionSupport.EXTENSION_SUPPORT_CURATED

/**
 * True when [url] is part of the extension install flow this [entry] offers: its
 * AMO store page, or the loopback pairing page and its websocket upgrade. The
 * enforcer reads the host off the window, so a bare host matches too.
 */
internal fun isInstallFlowUrl(url: String, entry: BrowserEntry): Boolean {
    if (url.isEmpty()) return false
    val install = entry.installUrl
    if (install.isNotEmpty() && (url == install || sameHost(url, install))) return true
    if (supportsExtensions(entry) && siteHost(url) == AMO_HOST) return true
    return isPairingFlow(url)
}

private fun sameHost(a: String, b: String): Boolean {
    val host = siteHost(a)
    return host.isNotEmpty() && host == siteHost(b)
}

private fun isPairingFlow(url: String): Boolean {
    return url.startsWith("http://127.0.0.1:$BROWSER_HOST_PORT/pair") ||
        url.startsWith("http://127.0.0.1:$BROWSER_HOST_PORT/setup") ||
        url.startsWith("ws://127.0.0.1:$BROWSER_HOST_PORT/ext")
}

private const val AMO_HOST = "addons.mozilla.org"

private fun registrationStatus(
    entry: BrowserEntry?,
    browserLike: Boolean,
    engine: Boolean,
    connected: Boolean,
): BrowserStatus? {
    if (entry == null && !browserLike && !engine) return null
    if (connected) return BrowserStatus.BROWSER_STATUS_CONNECTED
    if (entry?.support == ExtensionSupport.EXTENSION_SUPPORT_NONE) {
        return BrowserStatus.BROWSER_STATUS_FALLBACK
    }
    if (entry != null && supportsExtensions(entry)) return BrowserStatus.BROWSER_STATUS_INSTALL_PENDING
    return BrowserStatus.BROWSER_STATUS_UNREGISTERED
}

private fun registration(
    appId: String,
    entry: BrowserEntry?,
    status: BrowserStatus,
    version: String,
    heartbeat: Long,
    heartbeatSeconds: Int = 0,
    privateBrowsingSupported: Boolean = false,
    privateBrowsingGranted: Boolean = false,
): BrowserRegistration =
    BrowserRegistration.newBuilder()
        .setAppId(appId)
        .setEntryId(entry?.id ?: "")
        .setStatus(status)
        .setExtensionVersion(version)
        .setLastHeartbeatUnixMs(heartbeat)
        .setHeartbeatSeconds(heartbeatSeconds)
        .setPrivateBrowsingSupported(privateBrowsingSupported)
        .setPrivateBrowsingGranted(privateBrowsingGranted)
        .build()

private fun listedSupport(entry: BrowserEntry): Boolean =
    entry.support == ExtensionSupport.EXTENSION_SUPPORT_NONE || supportsExtensions(entry)

internal fun fresh(registration: BrowserRegistration, now: Long): Boolean {
    val seconds = if (registration.heartbeatSeconds > 0) {
        registration.heartbeatSeconds
    } else {
        HEARTBEAT_SECONDS
    }
    return now - registration.lastHeartbeatUnixMs <= seconds.toLong() * 2L * 1000L
}

internal const val HEARTBEAT_SECONDS = 15
internal const val RECONNECT_GRACE_MS = 5_000L
internal const val BROWSER_HOST_PORT = 8796

internal fun pairingUrl(appId: String, token: String, port: Int = BROWSER_HOST_PORT): String {
    val socket = queryEncode("ws://127.0.0.1:$port/ext")
    return "http://127.0.0.1:$port/pair?app_id=${queryEncode(appId)}&pairing_token=${queryEncode(token)}&socket=$socket"
}

internal fun queryEncode(value: String): String =
    value.map { char ->
        when (char) {
            in 'A'..'Z', in 'a'..'z', in '0'..'9', '.', '-', '_', '~' -> char.toString()
            else -> "%${char.code.toString(16).uppercase().padStart(2, '0')}"
        }
    }.joinToString("")
