package dev.lockin.enforcer

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings

/**
 * Packages that resolved from the platform settings intents.
 * The label fallback is only allowed to fire while one of these is in front.
 */
internal object SettingsPackages {
    @Volatile
    private var cached: List<String>? = null

    fun resolve(context: Context): List<String> {
        val hit = cached
        if (hit != null) return hit
        val manager = context.packageManager
        val ownDetails = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).setData(
            Uri.fromParts("package", context.packageName, null),
        )
        val intents = listOf(
            Intent(Settings.ACTION_SETTINGS),
            Intent(Settings.ACTION_APPLICATION_SETTINGS),
            Intent(Settings.ACTION_MANAGE_APPLICATIONS_SETTINGS),
            Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS),
            Intent(Settings.ACTION_SECURITY_SETTINGS),
            Intent(Settings.ACTION_PRIVACY_SETTINGS),
            Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS),
            Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
            Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION),
            Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS),
            Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS),
            Intent(Settings.ACTION_VPN_SETTINGS),
            Intent(Settings.ACTION_DEVICE_INFO_SETTINGS),
            Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS),
            Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION),
            Intent("android.settings.DEVICE_ADMIN_SETTINGS"),
            ownDetails,
        )
        val resolved = intents.mapNotNull { intent ->
            manager.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY)
                ?.activityInfo
                ?.packageName
                ?.takeIf { name -> name.isNotEmpty() }
        }
        val result = (listOf(DEFAULT_SETTINGS_PACKAGE) + resolved).distinct()
        cached = result
        return result
    }

    private const val DEFAULT_SETTINGS_PACKAGE = "com.android.settings"
}
