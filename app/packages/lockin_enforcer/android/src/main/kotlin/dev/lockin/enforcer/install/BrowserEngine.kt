package dev.lockin.enforcer.install

import android.content.pm.ApplicationInfo
import java.io.IOException
import java.util.zip.ZipFile

private val ENGINE_LIBS = setOf(
    "libxul.so",
    "libgecko.so",
    "libmonochrome.so",
    "libchrome.so",
    "libwebviewchromium.so",
    "libbrave.so",
    "libvivaldi.so",
    "libopera.so",
    "libkiwi.so",
)

/** The system WebView provider. Its engine is not a browser the user opened. */
internal fun isWebViewProvider(packageName: String): Boolean =
    packageName == "com.google.android.webview" ||
        packageName == "com.android.webview" ||
        packageName.startsWith("com.google.android.trichromelibrary")

/**
 * True when this apk bundles a browser engine.
 * A WebView widget in some other app does not, because that engine lives in the provider package.
 */
internal fun embedsBrowserEngine(info: ApplicationInfo): Boolean {
    if (isWebViewProvider(info.packageName)) return false
    if (engineZip(info.sourceDir)) return true
    return info.splitSourceDirs?.any { engineZip(it) } == true
}

internal fun engineZip(path: String?): Boolean {
    if (path.isNullOrEmpty()) return false
    return try {
        ZipFile(path).use { zip ->
            zip.entries().asSequence().any { entry ->
                entry.name.substringAfterLast('/') in ENGINE_LIBS
            }
        }
    } catch (_: IOException) {
        false
    } catch (_: SecurityException) {
        false
    }
}
