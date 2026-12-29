package dev.lockin.enforcer.install

import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle

/**
 * Install-time traits. A browser opens arbitrary http(s) links or holds the browser role.
 * One app-link host is not enough: the package has to answer three unrelated URLs.
 * A site saved as an app keeps the start URL from its WebAPK or Trusted Web Activity meta-data.
 */
internal fun readInstalledApp(
    context: Context,
    packageName: String,
    replacing: Boolean,
    now: Long,
): InstalledApp {
    val facts = packageFacts(context.packageManager, packageName, replacing, now)
    return InstalledApp(
        appId = packageName,
        atUnixMs = facts.at,
        browserLike = browserLike(context, packageName),
        host = facts.host,
        engine = browserEngine(context.packageManager, packageName),
    )
}

internal fun browserLike(context: Context, packageName: String): Boolean {
    if (holdsBrowserRole(context, packageName)) return true
    return try {
        handlesGenericWebLinks(context.packageManager, packageName)
    } catch (_: RuntimeException) {
        false
    }
}

private fun browserEngine(pm: PackageManager, packageName: String): Boolean =
    try {
        val info = pm.getApplicationInfo(packageName, PackageManager.ApplicationInfoFlags.of(0))
        embedsBrowserEngine(info)
    } catch (_: PackageManager.NameNotFoundException) {
        false
    } catch (_: RuntimeException) {
        false
    }

private fun holdsBrowserRole(context: Context, packageName: String): Boolean =
    try {
        val roles = context.getSystemService(RoleManager::class.java) ?: return false
        roles.getRoleHolders(RoleManager.ROLE_BROWSER).contains(packageName)
    } catch (_: RuntimeException) {
        false
    }

// The public SDK stub has no RoleManager.getRoleHolders. The device method is hidden.
internal fun RoleManager.getRoleHolders(role: String): List<String> {
    return try {
        val method = javaClass.getMethod("getRoleHolders", String::class.java)
        val holders = method.invoke(this, role) as? List<*> ?: return emptyList()
        holders.filterIsInstance<String>()
    } catch (_: ReflectiveOperationException) {
        emptyList()
    }
}

private fun handlesGenericWebLinks(pm: PackageManager, packageName: String): Boolean {
    val flags = PackageManager.ResolveInfoFlags.of(0L)
    return GENERIC_WEB_PROBES.all { url ->
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
            addCategory(Intent.CATEGORY_BROWSABLE)
            setPackage(packageName)
        }
        pm.queryIntentActivities(intent, flags).isNotEmpty()
    }
}

private data class PackageFacts(val at: Long, val host: String)

private fun packageFacts(
    pm: PackageManager,
    packageName: String,
    replacing: Boolean,
    now: Long,
): PackageFacts {
    return try {
        val flags = PackageManager.PackageInfoFlags.of(
            (PackageManager.GET_META_DATA or PackageManager.GET_ACTIVITIES).toLong(),
        )
        val info = pm.getPackageInfo(packageName, flags)
        val stamped = if (replacing) info.lastUpdateTime else info.firstInstallTime
        PackageFacts(at = if (stamped > 0L) stamped else now, host = siteUrl(info))
    } catch (_: PackageManager.NameNotFoundException) {
        PackageFacts(now, "")
    } catch (_: SecurityException) {
        PackageFacts(now, "")
    }
}

private fun siteUrl(info: PackageInfo): String {
    metaString(info.applicationInfo?.metaData)?.let { return it }
    for (activity in info.activities.orEmpty()) {
        metaString(activity.metaData)?.let { return it }
    }
    return ""
}

private fun metaString(meta: Bundle?): String? {
    if (meta == null) return null
    for (key in SITE_URL_KEYS) {
        val value = meta.getString(key)?.trim().orEmpty()
        if (value.isNotEmpty()) return value
    }
    return null
}

private val GENERIC_WEB_PROBES = listOf(
    "https://example.com/",
    "https://example.org/",
    "http://browser-probe.invalid/",
)

private val SITE_URL_KEYS = listOf(
    "org.chromium.webapk.shell_apk.startUrl",
    "org.chromium.webapk.shell_apk.scope",
    "android.support.customtabs.trusted.DEFAULT_URL",
)
