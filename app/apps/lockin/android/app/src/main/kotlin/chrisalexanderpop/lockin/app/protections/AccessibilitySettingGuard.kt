package chrisalexanderpop.lockin.app.protections

import android.content.ComponentName
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log

/**
 * Re-enables the enforcer service when the secure settings are cleared. Shell `settings put` is not
 * blocked by user restrictions, and a force stop or an app update can clear the setting while
 * nothing is running to notice.
 *
 * Needs WRITE_SECURE_SETTINGS, granted once from a computer. Device Owner is not required: the
 * repair is a Settings.Secure write, which the DO `setSecureSetting` allowlist does not cover.
 */
object AccessibilitySettingGuard {
    private var started = false

    fun start(context: Context, admin: ComponentName, serviceClass: String) {
        if (started) return
        started = true
        val app = context.applicationContext
        val flat = componentFlat(admin.packageName, serviceClass)
        val handler = Handler(Looper.getMainLooper())
        val observer = object : ContentObserver(handler) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                ensureEnabled(app, flat)
            }
        }
        app.contentResolver.registerContentObserver(
            Settings.Secure.getUriFor(Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES),
            false,
            observer,
        )
        app.contentResolver.registerContentObserver(
            Settings.Secure.getUriFor(Settings.Secure.ACCESSIBILITY_ENABLED),
            false,
            observer,
        )
        ensureEnabled(app, flat)
    }

    /** Called when the enforcer service is torn down after a settings tamper. */
    fun restoreNow(context: Context, admin: ComponentName, serviceClass: String) {
        val flat = componentFlat(admin.packageName, serviceClass)
        val app = context.applicationContext
        ensureEnabled(app, flat)
        val handler = Handler(Looper.getMainLooper())
        for (attempt in 1..12) {
            handler.postDelayed({ ensureEnabled(app, flat) }, attempt * 400L)
        }
    }

    private fun componentFlat(packageName: String, serviceClass: String): String =
        ComponentName(packageName, serviceClass).flattenToString()

    private fun ensureEnabled(context: Context, component: String) {
        val resolver = context.contentResolver
        val enabled = Settings.Secure.getInt(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, 0) == 1
        val services = Settings.Secure.getString(
            resolver,
            Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
        ).orEmpty()
        val parts = services.split(':').filter { it.isNotBlank() }
        val held = parts.any { it.equals(component, ignoreCase = true) }
        if (enabled && held) return
        val next = if (held) parts else parts + component
        try {
            Settings.Secure.putString(
                resolver,
                Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
                next.joinToString(":"),
            )
            Settings.Secure.putInt(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, 1)
            Log.i(TAG, "restored accessibility service $component")
        } catch (denied: SecurityException) {
            Log.w(TAG, "cannot restore accessibility service $component", denied)
        }
    }

    private const val TAG = "LockinA11yGuard"
}
