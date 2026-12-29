package dev.lockin.enforcer.install

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.util.Log
import android.widget.Toast
import androidx.core.content.FileProvider
import dev.lockin.proto.browser.v1.BrowserEntry
import dev.lockin.proto.browser.v1.BrowserRegistration
import dev.lockin.proto.browser.v1.BrowserStatus
import java.io.File
import java.io.IOException

/** The three steps Firefox on Android needs before it can load the Lock-In extension. */
internal val firefoxGuideSteps: List<String> = listOf(
    "1. Open Firefox, tap the menu, go to Settings \u2192 About Firefox and tap the logo 5 times.",
    "2. Back in Settings, tap \"Install extension from file\".",
    "3. Pick the Lock-In .xpi.",
)

/**
 * Whether the guided install card shows for one browser. The block screen and
 * Settings \u2192 Browsers and Links both answer from this, so they never disagree.
 */
internal fun extensionGuideState(
    entry: BrowserEntry?,
    registration: BrowserRegistration?,
    now: Long,
): Boolean {
    if (entry == null || !supportsExtensions(entry)) return false
    if (registration == null) return true
    if (registration.status != BrowserStatus.BROWSER_STATUS_CONNECTED) return true
    return !fresh(registration, now)
}

/** [extensionGuideState] over the store [InstallGate] writes, `browser-registrations.pb`. */
internal fun browserExtensionMissing(context: Context, appId: String, now: Long): Boolean {
    if (appId.isEmpty()) return false
    val entry = BrowserCatalogIndex(installCatalog(context)).entry(appId)
    val registration = savedRegistration(context, appId)
    return extensionGuideState(entry, registration, now)
}

/**
 * Connected and fresh, but private-window access is still missing.
 * The block cover uses this when the install guide should become a private-window prompt.
 */
internal fun browserPrivateBrowsingMissing(context: Context, appId: String, now: Long): Boolean {
    if (appId.isEmpty()) return false
    val entry = BrowserCatalogIndex(installCatalog(context)).entry(appId) ?: return false
    if (!supportsExtensions(entry)) return false
    val registration = savedRegistration(context, appId) ?: return false
    if (registration.status != BrowserStatus.BROWSER_STATUS_CONNECTED) return false
    if (!fresh(registration, now)) return false
    return !registration.privateBrowsingSupported || !registration.privateBrowsingGranted
}

/** True when this catalog browser can load the Lock-In extension. */
internal fun browserSupportsExtension(context: Context, appId: String): Boolean {
    if (appId.isEmpty()) return false
    val entry = BrowserCatalogIndex(installCatalog(context)).entry(appId) ?: return false
    return supportsExtensions(entry)
}

internal fun savedRegistration(context: Context, appId: String): BrowserRegistration? {
    if (appId.isEmpty()) return null
    return BrowserRegistrationFile.read(context).browsersList.firstOrNull { it.appId == appId }
}

internal const val FIREFOX_XPI_ASSET = "lockin-firefox.xpi"
private const val XPI_MIME = "application/x-xpinstall"

/** True when a signed unlisted .xpi ships in the assets. Without one, only the steps show. */
internal fun hasBundledExtension(context: Context): Boolean = try {
    context.assets.open(FIREFOX_XPI_ASSET).close()
    true
} catch (_: IOException) {
    false
}

/**
 * Hands the bundled .xpi to [appId] through the app's FileProvider.
 * Returns true if the browser handled it, false if both attempts failed.
 * shortcut: unverified on the device. Whether Fenix 162 opens a shared .xpi or only
 * downloads it is not tested yet, so the three steps above stay the real instruction.
 */
internal fun openBundledExtension(context: Context, appId: String): Boolean {
    val exportDir = File(context.cacheDir, "export")
    if (!exportDir.isDirectory) exportDir.mkdirs()
    val cache = File(context.cacheDir, "export/lockin-firefox.xpi")
    try {
        context.assets.open(FIREFOX_XPI_ASSET).use { input ->
            cache.outputStream().use { output -> input.copyTo(output) }
        }
    } catch (error: IOException) {
        Log.i(TAG, "xpi copy failed", error)
        return false
    }
    val uri = try {
        FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", cache)
    } catch (error: IllegalArgumentException) {
        // No FileProvider in the merged manifest, so there is no content URI to share.
        Log.i(TAG, "no file provider for the xpi", error)
        return false
    }
    val view = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, XPI_MIME)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
    }
    if (appId.isNotEmpty()) view.setPackage(appId)
    try {
        context.startActivity(view)
        return true
    } catch (_: ActivityNotFoundException) {
        view.setPackage(null)
        try {
            context.startActivity(view)
            return true
        } catch (_: ActivityNotFoundException) {
            Toast.makeText(
                context,
                "Could not open directly. Use 'Export .xpi to Downloads' in Settings, then pick the file in Firefox.",
                Toast.LENGTH_LONG
            ).show()
            return false
        }
    }
}

private const val TAG = "LockinInstall"
