package dev.lockin.enforcer.install

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.google.protobuf.InvalidProtocolBufferException
import dev.lockin.enforcer.ForegroundEnforcer
import dev.lockin.enforcer.PolicyBundleFile
import dev.lockin.enforcer.SensorHooks
import dev.lockin.enforcer.UnknownBrowsers
import dev.lockin.enforcer.WindowHit
import dev.lockin.enforcer.deviceFiles
import dev.lockin.proto.browser.v1.BrowserRegistrations
import dev.lockin.proto.browser.v1.CapabilityReport
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.policy.v1.Event
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.sync.v1.PolicyBundle
import java.io.File
import java.util.concurrent.atomic.AtomicReference

/** One [InstallGate] for this process. Package adds and the enforcer share it. */
internal object InstallRegistry {
    internal val lock = Any()
    private val gate = AtomicReference<InstallGate?>(null)
    private val setupTransitionUntilMs = java.util.concurrent.ConcurrentHashMap<String, Long>()
    private val autoPairOfferAtMs = java.util.concurrent.ConcurrentHashMap<String, Long>()
    private val pendingGraceRechecks = java.util.concurrent.ConcurrentHashMap<String, Runnable>()
    private val mainHandler by lazy { Handler(Looper.getMainLooper()) }
    private const val SETUP_TRANSITION_MS = 4_000L
    private const val AUTO_PAIR_COOLDOWN_MS = 30_000L
    private const val GRACE_RECHECK_PADDING_MS = 100L

    fun noteSetupTransition(appId: String, now: Long = System.currentTimeMillis()) {
        if (appId.isEmpty()) return
        setupTransitionUntilMs[appId] = now + SETUP_TRANSITION_MS
    }

    fun events(context: Context): InstallEvents {
        gate.get()?.let { return it }
        synchronized(lock) {
            gate.get()?.let { return it }
            val created = InstallGate(installCatalog(context))
            created.restore(BrowserRegistrationFile.read(context))
            created.restoreTokens(BrowserPairingTokenFile.read(context))
            gate.set(created)
            return created
        }
    }

    fun annotate(context: Context, event: ByteArray, now: Long): ByteArray {
        val parsed = try {
            Event.parseFrom(event)
        } catch (_: InvalidProtocolBufferException) {
            return event
        }
        val appId = parsed.hit.appId
        if (appId.isEmpty()) return event
        val requireExtension = try {
            val bytes = PolicyBundleFile.read(context)
            if (bytes.isEmpty()) {
                false
            } else {
                browserExtensionRuleEnabled(
                    dev.lockin.proto.sync.v1.PolicyBundle.parseFrom(bytes),
                )
            }
        } catch (_: InvalidProtocolBufferException) {
            false
        }
        if (!requireExtension) return event
        val transitionUntil = setupTransitionUntilMs[appId] ?: 0L
        if (transitionUntil > now) return event
        val current = events(context) as? InstallGate ?: return event
        val host = parsed.hit.selectorsList
            .firstOrNull { it.kind == InstallSelectors.HOST }
            ?.key
            .orEmpty()
        var graceRemainingMs = 0L
        val block = synchronized(lock) {
            val blocked = current.blocksForeground(
                appId,
                now,
                requireExtension = true,
                url = host,
                requirePrivateBrowsing = true,
                reconnectGraceMs = RECONNECT_GRACE_MS,
            )
            if (!blocked) {
                graceRemainingMs = current.reconnectGraceRemainingMs(appId, now, RECONNECT_GRACE_MS)
            }
            if (current.consumeDirty()) BrowserRegistrationFile.write(context, current.export())
            blocked
        }
        if (!block) {
            if (graceRemainingMs > 0L) {
                scheduleGraceRecheck(appId, graceRemainingMs)
            } else {
                cancelGraceRecheck(appId)
            }
            return event
        }
        cancelGraceRecheck(appId)
        if (parsed.hit.selectorsList.any { it.kind == InstallSelectors.EXTENSION && it.key == InstallSelectors.MISSING }) {
            return event
        }
        val hit = parsed.hit.toBuilder().addSelectors(
            SelectorRef.newBuilder()
                .setExtensionId(InstallSelectors.APPS)
                .setKind(InstallSelectors.EXTENSION)
                .setKey(InstallSelectors.MISSING)
                .build(),
        )
        return parsed.toBuilder().setHit(hit).build().toByteArray()
    }

    /** Opens a blank setup tab in [appId] so a restored site tab can be left. */
    fun openNewTab(context: Context, appId: String) {
        if (appId.isEmpty()) return
        noteSetupTransition(appId)
        openBrowserPage(context, appId, SETUP_URL)
    }

    /** Resolved catalog app id, or empty when the hello is rejected. */
    fun acceptHello(context: Context, appId: String, token: String, version: String, now: Long): String {
        val current = events(context) as? InstallGate ?: return ""
        val effectiveAppId = resolveInstalledFirefoxAppId(context, appId)
        val resolved = synchronized(lock) {
            val accepted = current.acceptHello(effectiveAppId, token, version, now)
            if (current.consumeDirty()) BrowserRegistrationFile.write(context, current.export())
            if (current.consumeTokensDirty()) BrowserPairingTokenFile.write(context, current.exportTokens())
            accepted
        }
        if (resolved.isNotEmpty()) {
            autoPairOfferAtMs.remove(resolved)
            cancelGraceRecheck(resolved)
            ForegroundEnforcer.reconsider()
        }
        return resolved
    }

    /**
     * When an already-installed extension in a foreground catalog browser sends an empty-token
     * hello (for example right after an APK upgrade or sideloaded `.xpi` install), deliver its
     * 128-bit pairing token exclusively to that browser package via an explicit ACTION_VIEW intent.
     * Rate-limited so rejected loops never spam tabs and background callers cannot hijack focus.
     */
    fun offerPairingIfForeground(
        context: Context,
        rawAppId: String,
        now: Long = System.currentTimeMillis(),
    ): Boolean {
        if (rawAppId.isEmpty()) return false
        val effectiveAppId = resolveInstalledFirefoxAppId(context, rawAppId)
        if (!ForegroundEnforcer.isForeground(effectiveAppId)) return false
        val prior = autoPairOfferAtMs[effectiveAppId] ?: 0L
        if (prior != 0L && now >= prior && now - prior < AUTO_PAIR_COOLDOWN_MS) return false
        val url = synchronized(lock) {
            val current = events(context) as? InstallGate ?: return false
            val offered = current.pairingOffer(effectiveAppId) ?: return false
            if (current.consumeTokensDirty()) {
                BrowserPairingTokenFile.write(context, current.exportTokens())
            }
            offered
        }
        autoPairOfferAtMs[effectiveAppId] = now
        noteSetupTransition(effectiveAppId, now)
        Log.i("LockinBrowser", "auto-offering pairing page appId=$effectiveAppId")
        openBrowserPage(context, effectiveAppId, url)
        return true
    }

    private fun resolveInstalledFirefoxAppId(context: Context, appId: String): String {
        if (appId != "org.mozilla.fenix" && appId != "firefox") return appId
        val pm = context.packageManager
        fun isInstalled(pkg: String): Boolean = runCatching {
            pm.getPackageInfo(pkg, 0)
            true
        }.getOrDefault(false)
        if (appId == "org.mozilla.fenix" && isInstalled("org.mozilla.fenix")) {
            return "org.mozilla.fenix"
        }
        val candidates = listOf(
            "org.mozilla.fenix",
            "org.mozilla.firefox",
            "org.mozilla.firefox_beta",
            "org.mozilla.fennec_fdroid",
            "io.github.forkmaintainers.iceraven",
        )
        return candidates.firstOrNull(::isInstalled) ?: appId
    }

    fun noteHeartbeat(context: Context, appId: String, now: Long) {
        val current = events(context) as? InstallGate ?: return
        val revived = synchronized(lock) {
            val recovered = current.noteHeartbeat(appId, now)
            if (current.consumeDirty()) BrowserRegistrationFile.write(context, current.export())
            recovered
        }
        if (revived) {
            cancelGraceRecheck(appId)
            ForegroundEnforcer.reconsider()
        }
    }

    private fun scheduleGraceRecheck(appId: String, delayMs: Long) {
        if (pendingGraceRechecks.containsKey(appId)) return
        val runnable = Runnable {
            pendingGraceRechecks.remove(appId)
            ForegroundEnforcer.reconsider()
        }
        if (pendingGraceRechecks.putIfAbsent(appId, runnable) == null) {
            runCatching {
                mainHandler.postDelayed(runnable, delayMs + GRACE_RECHECK_PADDING_MS)
            }.onFailure {
                pendingGraceRechecks.remove(appId, runnable)
            }
        }
    }

    private fun cancelGraceRecheck(appId: String) {
        val pending = pendingGraceRechecks.remove(appId) ?: return
        runCatching { mainHandler.removeCallbacks(pending) }
    }

    fun noteProxyBlock(context: Context, appId: String, blocked: Boolean) {
        if (!blocked) return
        val current = events(context) as? InstallGate ?: return
        synchronized(lock) {
            current.noteProxyBlock(appId)
            if (current.consumeDirty()) BrowserRegistrationFile.write(context, current.export())
        }
        cancelGraceRecheck(appId)
        ForegroundEnforcer.reconsider()
    }

    fun noteCapabilityReport(context: Context, appId: String, report: CapabilityReport) {
        val current = events(context) as? InstallGate ?: return
        val changed = synchronized(lock) {
            val updated = current.noteCapabilityReport(appId, report)
            if (current.consumeDirty()) BrowserRegistrationFile.write(context, current.export())
            updated
        }
        if (changed) ForegroundEnforcer.reconsider()
    }

    fun openPending(context: Context, event: ByteArray) {
        val parsed = try {
            Event.parseFrom(event)
        } catch (_: InvalidProtocolBufferException) {
            return
        }
        val missing = parsed.hit.selectorsList.any {
            it.kind == InstallSelectors.EXTENSION && it.key == InstallSelectors.MISSING
        }
        if (!missing) return
        val appId = parsed.hit.appId
        if (appId.isEmpty()) return
        val url = synchronized(lock) {
            val current = events(context) as? InstallGate
            val offered = current?.claimOffer(appId)
            if (current != null && current.consumeTokensDirty()) {
                BrowserPairingTokenFile.write(context, current.exportTokens())
            }
            offered
        } ?: return
        openBrowserPage(context, appId, url)
    }

    /** Opens the next install-flow page for [appId]. The block screen calls this. */
    fun openInstallFlow(context: Context, appId: String) {
        if (appId.isEmpty()) return
        val url = synchronized(lock) {
            val current = events(context) as? InstallGate
            val offered = current?.offerInstallFlow(appId)
            if (current != null && current.consumeTokensDirty()) {
                BrowserPairingTokenFile.write(context, current.exportTokens())
            }
            offered
        } ?: return
        openBrowserPage(context, appId, url)
    }

    fun acceptDetached(context: Context, app: InstalledApp) {
        HoldInstall.onPackageAdded(context, app.appId)
        val decision = synchronized(lock) { events(context).onInstall(app) } ?: return
        InstallOutcome.record(context, decision)
    }
}

internal object InstallOutcome {
    fun record(context: Context, decision: InstallDecision) {
        if (decision.unsupportedReason.isNotEmpty()) {
            UnknownBrowsers.note(
                context,
                decision.event.hit.appId,
                decision.unsupportedReason,
                decision.event.atUnixMs,
            )
        }
        val tamper = decision.tamper
        if (tamper != null) {
            Log.i(TAG, "tamper ${tamper.kind.name} ${tamper.id}")
            val bytes = tamper.toByteArray()
            try {
                uniffi.lockin_ffi.appendTamper(deviceFiles(context).absolutePath, bytes)
            } catch (error: Exception) {
                Log.e(TAG, "tamper append failed", error)
            }
            SensorHooks.onTamper?.invoke(bytes)
        }
        try {
            val verdict = Verdict.parseFrom(
                uniffi.lockin_ffi.evaluate(
                    PolicyBundleFile.read(context),
                    WindowHit.context(decision.event.atUnixMs, 0).toByteArray(),
                    decision.event.toByteArray(),
                ),
            )
            val appId = decision.event.hit.appId
            Log.i(TAG, "install $appId ${verdict.decision.name} ${verdict.flowId}")
        } catch (error: Exception) {
            Log.e(TAG, "install evaluate failed", error)
        }
    }

    private const val TAG = "LockinInstall"
}

internal fun openBrowserPage(context: Context, appId: String, url: String) {
    if (appId.isEmpty() || url.isEmpty()) return
    val uri = Uri.parse(url)
    val view = Intent(Intent.ACTION_VIEW, uri)
        .setPackage(appId)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (uri.scheme == "content") {
        view.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    try {
        context.startActivity(view)
    } catch (_: ActivityNotFoundException) {
        Log.i("LockinInstall", "no page for $appId")
    }
}

/** True when an enabled flow selects browser_extension / missing. */
internal fun browserExtensionRuleEnabled(bundle: PolicyBundle): Boolean =
    bundle.flowsList.any { flow ->
        flow.enabled && (
            flow.id == BROWSER_EXTENSION_FLOW_ID ||
                flow.selectsList.any { selector ->
                    selector.extensionId == InstallSelectors.APPS &&
                        selector.kind == InstallSelectors.EXTENSION &&
                        selector.key == InstallSelectors.MISSING
                }
            )
    }

internal const val BROWSER_EXTENSION_FLOW_ID = "browser-extension"
internal const val SETUP_URL = "http://127.0.0.1:$BROWSER_HOST_PORT/setup"

object BrowserRegistrationFile {
    private const val NAME = "browser-registrations.pb"

    fun read(context: Context): BrowserRegistrations {
        val file = File(deviceFiles(context), NAME)
        if (!file.isFile) return BrowserRegistrations.getDefaultInstance()
        return try {
            BrowserRegistrations.parseFrom(file.readBytes())
        } catch (_: InvalidProtocolBufferException) {
            BrowserRegistrations.getDefaultInstance()
        }
    }

    fun write(context: Context, saved: BrowserRegistrations) {
        val file = File(deviceFiles(context), NAME)
        file.parentFile?.mkdirs()
        val tmp = File(file.parentFile, "$NAME.tmp")
        tmp.writeBytes(saved.toByteArray())
        if (!tmp.renameTo(file)) {
            file.writeBytes(saved.toByteArray())
            tmp.delete()
        }
    }
}

internal object BrowserPairingTokenFile {
    private const val NAME = "browser-pairing-tokens"

    fun read(context: Context): Map<String, String> {
        val file = File(deviceFiles(context), NAME)
        if (!file.isFile) return emptyMap()
        val tokens = linkedMapOf<String, String>()
        for (line in file.readLines()) {
            val split = line.indexOf('\t')
            if (split <= 0 || split == line.lastIndex) continue
            val appId = line.substring(0, split)
            val token = line.substring(split + 1)
            if (appId.isNotEmpty() && token.isNotEmpty() && '\t' !in token) {
                tokens[appId] = token
            }
        }
        return tokens
    }

    fun write(context: Context, tokens: Map<String, String>) {
        val file = File(deviceFiles(context), NAME)
        file.parentFile?.mkdirs()
        val body = tokens.entries
            .filter { it.key.isNotEmpty() && it.value.isNotEmpty() && '\t' !in it.key && '\t' !in it.value }
            .joinToString("\n") { "${it.key}\t${it.value}" }
        val tmp = File(file.parentFile, "$NAME.tmp")
        tmp.writeText(body)
        if (!tmp.renameTo(file)) {
            file.writeText(body)
            tmp.delete()
        }
    }
}
