package dev.lockin.enforcer

import android.content.Context
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.zip.ZipFile
import org.json.JSONObject

internal enum class ShizukuSetupPhase {
    Idle,
    Downloading,
    Installing,
    Confirm,
    Allow,
    Failed,
}

internal data class ShizukuSetup(
    val phase: ShizukuSetupPhase = ShizukuSetupPhase.Idle,
    val failure: String = "",
)

internal fun shizukuSetupDetail(
    ready: Boolean,
    installed: Boolean,
    deviceOwner: Boolean,
    setup: ShizukuSetup,
): String {
    if (ready) {
        return "Shizuku is running and Lock-In can use it for Namida and Download Protection."
    }
    return when (setup.phase) {
        ShizukuSetupPhase.Downloading -> "Downloading Shizuku."
        ShizukuSetupPhase.Installing -> "Installing Shizuku."
        ShizukuSetupPhase.Confirm -> "Confirm the Shizuku install."
        ShizukuSetupPhase.Allow ->
            "Allow Lock-In to install apps, then tap Install Shizuku again."
        ShizukuSetupPhase.Failed ->
            setup.failure.ifBlank { "Shizuku did not install. Tap Install to try again." }
        ShizukuSetupPhase.Idle -> if (installed) {
            if (deviceOwner) {
                "Shizuku is installed. Open it and start the service. Device Owner grants access automatically."
            } else {
                "Shizuku is installed. Open it, start the service, then Allow Lock-In."
            }
        } else {
            "Optional. Lock-In downloads Shizuku and installs it so Namida and Download Protection can reach app folders."
        }
    }
}

internal fun shizukuInstallFailure(status: Int): String = when (status) {
    PackageInstaller.STATUS_FAILURE_ABORTED -> "Shizuku install was cancelled."
    PackageInstaller.STATUS_FAILURE_BLOCKED -> "Android blocked the Shizuku install."
    PackageInstaller.STATUS_FAILURE_CONFLICT ->
        "Shizuku is already installed. Open it and start the service."
    PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> "This Shizuku build does not match the phone."
    PackageInstaller.STATUS_FAILURE_INVALID -> "The Shizuku download was not a valid install."
    PackageInstaller.STATUS_FAILURE_STORAGE -> "Not enough space to install Shizuku."
    else -> "Shizuku did not install. Tap Install to try again."
}

private val releaseApk = Regex(
    """https://github\.com/RikkaApps/Shizuku/releases/download/v[^/\s]+/shizuku-[^/\s]+-release\.apk""",
)

/**
 * RikkaApps Shizuku signing certificate SHA-256 (CN=Rikka), lowercase hex.
 * Pin matches the official GitHub / IzzyOnDroid signer for moe.shizuku.privileged.api.
 */
internal const val SHIZUKU_SIGNING_CERT_SHA256 =
    "268b5590e868fb08bae7e0ac413564cd1ff88f5ccff74af9dbd0dc918e30db30"

/** The official release APK URL, or null when the release list has none. */
internal fun shizukuReleaseApkUrl(json: String): String? {
    val root = try {
        JSONObject(json)
    } catch (_: Exception) {
        return null
    }
    val assets = root.optJSONArray("assets") ?: return null
    for (index in 0 until assets.length()) {
        val asset = assets.optJSONObject(index) ?: continue
        val match = asset.optString("browser_download_url", "").trim()
        if (match.isEmpty()) continue
        if (!releaseApk.matches(match)) continue
        if (match.contains("..") || match.contains("\\") || match.contains("?")) continue
        val host = try {
            URL(match).host
        } catch (_: Exception) {
            continue
        }
        if (!shizukuDownloadHost(host)) continue
        return match
    }
    return null
}

internal fun sha256Hex(bytes: ByteArray): String =
    MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { byte ->
        "%02x".format(byte)
    }

/**
 * True when [apk] is `moe.shizuku.privileged.api` and signed by the pinned
 * RikkaApps certificate. Fails closed on any parse or pin mismatch.
 */
internal fun apkSignedByPinnedShizuku(context: Context, apk: File): Boolean {
    val flags = if (Build.VERSION.SDK_INT >= 28) {
        PackageManager.GET_SIGNING_CERTIFICATES
    } else {
        @Suppress("DEPRECATION")
        PackageManager.GET_SIGNATURES
    }
    val info = try {
        context.packageManager.getPackageArchiveInfo(apk.absolutePath, flags)
    } catch (_: Exception) {
        null
    } ?: return false
    if (info.packageName != ShizukuAccess.MANAGER_PACKAGE) return false
    val certs = if (Build.VERSION.SDK_INT >= 28) {
        val signing = info.signingInfo ?: return false
        signing.apkContentsSigners
    } else {
        @Suppress("DEPRECATION")
        info.signatures
    } ?: return false
    if (certs.isEmpty()) return false
    return certs.any { signature ->
        sha256Hex(signature.toByteArray()) == SHIZUKU_SIGNING_CERT_SHA256
    }
}

internal fun shizukuDownloadHost(host: String?): Boolean {
    if (host.isNullOrBlank()) return false
    val name = host.lowercase()
    if (name == "localhost" || name.contains("..")) return false
    return name == "github.com" ||
        name == "api.github.com" ||
        name.endsWith(".githubusercontent.com")
}

internal fun looksLikeZip(file: File): Boolean {
    if (!file.isFile || file.length() < 4L) return false
    val magic = ByteArray(4)
    file.inputStream().use { input ->
        if (input.read(magic) != 4) return false
    }
    return magic[0] == 'P'.code.toByte() &&
        magic[1] == 'K'.code.toByte() &&
        magic[2] == 3.toByte() &&
        magic[3] == 4.toByte()
}

/**
 * The manifest entry is compressed, and the package manager cannot read an
 * app-private apk. The package name is in that entry as UTF-8 or UTF-16.
 */
internal fun apkNamesShizuku(file: File): Boolean {
    if (!looksLikeZip(file) || file.length() > 32L * 1024 * 1024) return false
    return try {
        ZipFile(file).use { zip ->
            val entry = zip.getEntry("AndroidManifest.xml") ?: return false
            val bytes = zip.getInputStream(entry).use { it.readNBytes(1_048_577) }
            if (bytes.size > 1_048_576) return false
            val utf8 = ShizukuAccess.MANAGER_PACKAGE.toByteArray(Charsets.UTF_8)
            val utf16 = ShizukuAccess.MANAGER_PACKAGE.toByteArray(Charsets.UTF_16LE)
            containsBytes(bytes, utf8) || containsBytes(bytes, utf16)
        }
    } catch (_: Exception) {
        false
    }
}

internal fun containsBytes(haystack: ByteArray, needle: ByteArray): Boolean {
    if (needle.isEmpty() || haystack.size < needle.size) return false
    val last = haystack.size - needle.size
    for (start in 0..last) {
        var matched = true
        for (offset in needle.indices) {
            if (haystack[start + offset] != needle[offset]) {
                matched = false
                break
            }
        }
        if (matched) return true
    }
    return false
}

internal fun pullShizukuFile(
    start: String,
    dest: File,
    maxBytes: Long,
    accept: String,
): Boolean {
    if (!start.startsWith("https://")) return false
    val parent = dest.parentFile ?: return false
    if (!parent.isDirectory && !parent.mkdirs()) return false
    val partial = File(parent, "${dest.name}.part")
    partial.delete()
    val wrote = try {
        streamShizuku(start, partial, maxBytes, accept)
    } catch (error: Exception) {
        logShizukuInstall("download failed", error)
        false
    }
    if (!wrote || partial.length() <= 0L || partial.length() > maxBytes) {
        partial.delete()
        return false
    }
    if (dest.exists() && !dest.delete()) {
        partial.delete()
        return false
    }
    if (!partial.renameTo(dest)) {
        partial.delete()
        return false
    }
    return dest.isFile
}

private const val REDIRECT_LIMIT = 5

private fun streamShizuku(start: String, dest: File, maxBytes: Long, accept: String): Boolean {
    var url = URL(start)
    if (url.protocol != "https" || !shizukuDownloadHost(url.host)) return false
    var hops = 0
    while (true) {
        val connection = url.openConnection() as HttpURLConnection
        connection.instanceFollowRedirects = false
        connection.connectTimeout = 20_000
        connection.readTimeout = 60_000
        connection.setRequestProperty("Accept-Encoding", "identity")
        connection.setRequestProperty("User-Agent", "Lock-In")
        connection.setRequestProperty("Accept", accept)
        try {
            val code = connection.responseCode
            if (code in 300..399) {
                if (hops >= REDIRECT_LIMIT) return false
                val location = connection.getHeaderField("Location") ?: return false
                val next = URL(url, location)
                if (next.protocol != "https" || !shizukuDownloadHost(next.host)) return false
                hops += 1
                url = next
                continue
            }
            if (code !in 200..299) return false
            val length = connection.contentLengthLong
            if (length > maxBytes) return false
            val copied = dest.outputStream().use { output ->
                connection.inputStream.use { input ->
                    copyCapped(input, output, maxBytes)
                }
            }
            if (!copied || (length >= 0 && dest.length() != length)) {
                dest.delete()
                return false
            }
            return dest.length() in 1..maxBytes
        } finally {
            connection.disconnect()
        }
    }
}

internal fun logShizukuInstall(message: String, error: Exception? = null) {
    try {
        if (error == null) {
            Log.w("ShizukuInstall", message)
        } else {
            Log.w("ShizukuInstall", message, error)
        }
    } catch (_: RuntimeException) {
    }
}
