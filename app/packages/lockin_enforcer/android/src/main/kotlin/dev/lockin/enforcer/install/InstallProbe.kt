package dev.lockin.enforcer.install

import dev.lockin.proto.browser.v1.BrowserCatalog
import dev.lockin.proto.browser.v1.BrowserEntry
import dev.lockin.proto.browser.v1.BrowserHello
import dev.lockin.proto.browser.v1.ExtensionSupport
import dev.lockin.proto.extension.v1.ExtensionManifest
import dev.lockin.proto.extension.v1.InstalledExtension
import dev.lockin.proto.extension.v1.SelectorMatch
import dev.lockin.proto.extension.v1.SelectorRef
import dev.lockin.proto.extension.v1.SelectorSpec
import dev.lockin.proto.policy.v1.Decision
import dev.lockin.proto.policy.v1.EvalContext
import dev.lockin.proto.policy.v1.Flow
import dev.lockin.proto.policy.v1.Verdict
import dev.lockin.proto.sync.v1.PolicyBundle

/**
 * Harness entry for [InstallGate]. A real package add goes through
 * [dev.lockin.enforcer.ForegroundEnforcer]. This probe evaluates the gate's event
 * against an injected bundle.
 */
class InstallProbe(catalog: BrowserCatalog) {
    private val gate = InstallGate(catalog)
    private var seq = 0L

    fun onInstall(appId: String, atUnixMs: Long, browserLike: Boolean, host: String): String =
        render(gate.onInstall(InstalledApp(appId, atUnixMs, browserLike, host)))

    fun onHello(appId: String, version: String, atUnixMs: Long): String {
        val hello = BrowserHello.newBuilder()
            .setAppId(appId)
            .setExtensionVersion(version)
            .build()
        return render(gate.onHello(hello, atUnixMs))
    }

    private fun render(decision: InstallDecision?): String {
        if (decision == null) {
            return probeLine("none", "-", null, "-", 0, "-")
        }
        val verdict = Verdict.parseFrom(
            uniffi.lockin_ffi.evaluate(
                installProbeBundle(),
                EvalContext.getDefaultInstance().toByteArray(),
                decision.event.toByteArray(),
            ),
        )
        val name = when (verdict.decision) {
            Decision.DECISION_BLOCK -> "block"
            Decision.DECISION_ALLOW -> "allow"
            else -> verdict.decision.name
        }
        val tamper = decision.tamper
        val entrySeq = if (tamper == null) {
            0L
        } else {
            seq += 1
            tamperEntry(tamper, seq).seq
        }
        val selectors = decision.event.hit.selectorsList.joinToString("|") { selector ->
            "${selector.extensionId}/${selector.kind}/${selector.key}"
        }
        return probeLine(
            name,
            field(verdict.flowId),
            tamper?.kind?.name,
            field(decision.registration?.status?.name),
            entrySeq,
            field(selectors),
            tamper?.id,
        )
    }
}

fun installProbeBundle(): ByteArray =
    PolicyBundle.newBuilder()
        .setRevision(1)
        .addFlows(selectorFlow("browser-extension", APPS, "browser_extension", "missing"))
        .addFlows(selectorFlow("reddit", WEB, "host", "reddit.com"))
        .addFlows(selectorFlow("firefox-app", APPS, "app", "org.mozilla.firefox"))
        .addExtensions(installed(APPS, "app", SelectorMatch.SELECTOR_MATCH_EXACT))
        .addExtensions(installed(WEB, "host", SelectorMatch.SELECTOR_MATCH_DOMAIN_SUFFIX))
        .build()
        .toByteArray()

fun probeCatalog(): BrowserCatalog =
    BrowserCatalog.newBuilder()
        .addEntries(entry("firefox", "org.mozilla.firefox", ExtensionSupport.EXTENSION_SUPPORT_FULL))
        .addEntries(
            entry("firefox-beta", "org.mozilla.firefox_beta", ExtensionSupport.EXTENSION_SUPPORT_FULL),
        )
        .addEntries(entry("edge", "com.microsoft.emmx", ExtensionSupport.EXTENSION_SUPPORT_CURATED))
        .addEntries(entry("chrome", "com.android.chrome", ExtensionSupport.EXTENSION_SUPPORT_NONE))
        .build()

private fun probeLine(
    decision: String,
    flow: String,
    tamperKind: String?,
    status: String,
    seq: Long,
    selectors: String,
    tamperId: String? = null,
): String {
    val kind = field(tamperKind)
    return "decision=$decision flow=$flow tamper=$kind tamper_id=${field(tamperId)} " +
        "status=$status entry=$kind seq=$seq selectors=$selectors"
}

private fun field(value: String?): String = if (value.isNullOrEmpty()) "-" else value

private fun selectorFlow(id: String, extensionId: String, kind: String, key: String): Flow =
    Flow.newBuilder()
        .setId(id)
        .setEnabled(true)
        .addSelects(
            SelectorRef.newBuilder()
                .setExtensionId(extensionId)
                .setKind(kind)
                .setKey(key),
        )
        .build()

private fun installed(id: String, kind: String, style: SelectorMatch): InstalledExtension =
    InstalledExtension.newBuilder()
        .setEnabled(true)
        .setManifest(
            ExtensionManifest.newBuilder()
                .setId(id)
                .addSelectors(
                    SelectorSpec.newBuilder()
                        .setKind(kind)
                        .setMatch(style),
                ),
        )
        .build()

private fun entry(id: String, appId: String, support: ExtensionSupport): BrowserEntry =
    BrowserEntry.newBuilder()
        .setId(id)
        .addAppIds(appId)
        .setSupport(support)
        .build()

private const val APPS = "lockin.builtin.apps"
private const val WEB = "lockin.builtin.web"
