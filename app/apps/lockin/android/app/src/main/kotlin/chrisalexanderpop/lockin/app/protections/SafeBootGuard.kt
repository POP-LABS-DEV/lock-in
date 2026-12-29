package chrisalexanderpop.lockin.app.protections

import android.app.admin.DevicePolicyManager
import android.content.ComponentName
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log

/**
 * `no_safe_boot` is enforced on the next boot. This puts the disallow bit back
 * and clears `persist.sys.safemode` while the restriction is held, so a live
 * escape is visible without rebooting into safe mode.
 */
object SafeBootGuard {
    private const val PROPERTY = "persist.sys.safemode"
    private const val DISALLOW = "safe_boot_disallowed"
    private var started = false

    fun start(context: Context, admin: ComponentName) {
        if (started) return
        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return
        if (!manager.isDeviceOwnerApp(admin.packageName)) return
        val port = DevicePolicyManagerPort(manager, admin)
        if (!port.hasUserRestriction(UserRestrictionKeys.SAFE_BOOT)) return
        started = true
        val app = context.applicationContext
        val handler = Handler(Looper.getMainLooper())
        val observer = object : ContentObserver(handler) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                blockNow(app, port)
            }
        }
        app.contentResolver.registerContentObserver(
            Settings.Global.getUriFor(DISALLOW),
            false,
            observer,
        )
        blockNow(app, port)
    }

    fun blockNow(context: Context, port: DevicePolicyPort): Boolean {
        if (!port.hasUserRestriction(UserRestrictionKeys.SAFE_BOOT)) return false
        val resolver = context.contentResolver
        val was = Settings.Global.getInt(resolver, DISALLOW, 0)
        if (was != 1) {
            try {
                Settings.Global.putInt(resolver, DISALLOW, 1)
            } catch (denied: SecurityException) {
                Log.w(TAG, "cannot restore safe_boot_disallowed", denied)
            }
        }
        val property = systemProperty(PROPERTY)
        var cleared = false
        if (property == "1") {
            setSystemProperty(PROPERTY, "0")
            cleared = systemProperty(PROPERTY) != "1"
        }
        val setting = Settings.Global.getInt(resolver, DISALLOW, 0)
        Log.i(TAG, "blocked safe mode was=$was setting=$setting property=$property cleared=$cleared")
        return true
    }

    private fun systemProperty(name: String): String {
        return try {
            val clazz = Class.forName("android.os.SystemProperties")
            val get = clazz.getMethod("get", String::class.java, String::class.java)
            get.invoke(null, name, "") as? String ?: ""
        } catch (failed: ReflectiveOperationException) {
            ""
        }
    }

    private fun setSystemProperty(name: String, value: String) {
        try {
            val clazz = Class.forName("android.os.SystemProperties")
            val set = clazz.getMethod("set", String::class.java, String::class.java)
            set.invoke(null, name, value)
        } catch (failed: ReflectiveOperationException) {
            Log.w(TAG, "cannot set $name", failed)
        }
    }

    private const val TAG = "LockinSafeBoot"
}
