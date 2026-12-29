package dev.lockin.enforcer

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.admin.DevicePolicyManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.net.Uri

internal object AppSuspender {
    private const val PREFS_NAME = "lockin_suspensions"
    private const val KEY_PACKAGES = "suspended_packages"
    private const val KEY_UNTIL_PREFIX = "until:"
    const val EXTRA_SUSPEND_CHECK = "lockin_suspend_check"
    private const val ACTION_SUSPEND_CHECK = "dev.lockin.enforcer.SUSPEND_CHECK"
    private val reconcileLock = Any()

    /**
     * Prod and harness use different admin class names. Prefer the active
     * Device Owner / Device Admin for this package when one is registered.
     */
    fun adminComponent(context: Context): ComponentName {
        val dpm = context.getSystemService(DevicePolicyManager::class.java)
        val active = dpm?.getActiveAdmins().orEmpty()
            .firstOrNull { it.packageName == context.packageName }
        if (active != null) return active
        return ComponentName(
            context.packageName,
            "${context.packageName}.LockInDeviceAdminReceiver",
        )
    }

    fun isDeviceOwner(context: Context): Boolean {
        val dpm = context.getSystemService(DevicePolicyManager::class.java) ?: return false
        return dpm.isDeviceOwnerApp(context.packageName)
    }

    fun suspendPackage(context: Context, packageName: String, untilUnixMs: Long = 0L): Boolean {
        if (packageName.isBlank()) return false
        synchronized(reconcileLock) {
            val unlocked = CredentialUnlock.ready(context)
            val prefs = suspensionPrefs(context, unlocked)
            if (!setSuspended(context, packageName, true)) return false
            val tracked = prefs.getStringSet(KEY_PACKAGES, emptySet())?.toMutableSet() ?: mutableSetOf()
            tracked.add(packageName)
            val editor = prefs.edit().putStringSet(KEY_PACKAGES, tracked)
            val key = KEY_UNTIL_PREFIX + packageName
            editor.putLong(key, maxOf(untilUnixMs, prefs.getLong(key, 0L)))
            if (unlocked) editor.apply() else editor.commit()
        }
        if (untilUnixMs > System.currentTimeMillis()) {
            scheduleExpiryCheck(context, untilUnixMs)
        }
        return true
    }

    // Only new pre-unlock suspensions need a device-protected journal. Import it
    // under reconcileLock before any release. Replay after a crash is idempotent.
    private fun suspensionPrefs(context: Context, unlocked: Boolean): SharedPreferences = importSuspensions(
        unlocked = unlocked,
        pending = context.createDeviceProtectedStorageContext().getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE),
        stored = { context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE) },
        read = { prefs ->
            prefs.getStringSet(KEY_PACKAGES, emptySet()).orEmpty()
                .associateWith { prefs.getLong(KEY_UNTIL_PREFIX + it, 0L) }
        },
        write = { prefs, holds ->
            val editor = prefs.edit().putStringSet(KEY_PACKAGES, holds.keys)
            holds.forEach { (pkg, deadline) -> editor.putLong(KEY_UNTIL_PREFIX + pkg, deadline) }
            editor.commit()
        },
        clear = { it.edit().clear().apply() },
    )

    internal fun <T> importSuspensions(
        unlocked: Boolean,
        pending: T,
        stored: () -> T,
        read: (T) -> Map<String, Long>,
        write: (T, Map<String, Long>) -> Boolean,
        clear: (T) -> Unit,
    ): T {
        if (!unlocked) return pending
        val prefs = stored()
        val journal = read(pending)
        if (journal.isEmpty()) return prefs
        val merged = read(prefs).toMutableMap()
        journal.forEach { (pkg, until) -> merged[pkg] = maxOf(until, merged[pkg] ?: 0L) }
        if (write(prefs, merged)) clear(pending)
        return prefs
    }

    private fun setSuspended(context: Context, packageName: String, suspended: Boolean): Boolean {
        val dpm = context.getSystemService(DevicePolicyManager::class.java) ?: return false
        if (!dpm.isDeviceOwnerApp(context.packageName)) return false
        val admin = adminComponent(context)
        return try {
            val failed = dpm.setPackagesSuspended(admin, arrayOf(packageName), suspended)
            failed.isEmpty()
        } catch (_: Exception) {
            false
        }
    }

    /**
     * Reconciles Device Owner package suspensions against [activeSuspendedPackages].
     * Tracks Lock-In-managed suspensions in SharedPreferences so expired or cleared
     * suspensions are cleanly lifted while newly active ones are applied.
     * Local timed suspensions (screen-check / dismiss lockout) stay until their until-ms.
     */
    fun reconcileSuspensions(context: Context, activeSuspendedPackages: Set<String>) {
        if (!CredentialUnlock.ready(context) || !isDeviceOwner(context)) return
        synchronized(reconcileLock) {
            val prefs = suspensionPrefs(context, unlocked = true)
            val previouslySuspended =
                prefs.getStringSet(KEY_PACKAGES, emptySet())?.toSet().orEmpty()
            val now = System.currentTimeMillis()
            val nextTracked = mutableSetOf<String>()
            var soonestExpiry = 0L

            for (pkg in previouslySuspended) {
                val until = prefs.getLong(KEY_UNTIL_PREFIX + pkg, 0L)
                val rustActive = pkg in activeSuspendedPackages
                val timedActive = lockoutStillActive(until, now)
                if (!rustActive && !timedActive) {
                    if (!setSuspended(context, pkg, false)) {
                        nextTracked.add(pkg)
                    } else {
                        prefs.edit().remove(KEY_UNTIL_PREFIX + pkg).apply()
                    }
                } else {
                    nextTracked.add(pkg)
                    if (timedActive && (soonestExpiry == 0L || until < soonestExpiry)) {
                        soonestExpiry = until
                    }
                }
            }

            for (pkg in activeSuspendedPackages) {
                if (pkg.isBlank()) continue
                if (pkg !in previouslySuspended) {
                    if (setSuspended(context, pkg, true)) {
                        nextTracked.add(pkg)
                    }
                } else {
                    nextTracked.add(pkg)
                }
            }

            if (nextTracked != previouslySuspended) {
                prefs.edit().putStringSet(KEY_PACKAGES, nextTracked).apply()
            }
            if (soonestExpiry > now) {
                scheduleExpiryCheck(context, soonestExpiry)
            }
        }
    }

    /** Never release an expired local hold until Rust confirms no other suspension remains. */
    fun onExpiryCheck(context: Context) {
        StrikeRuntimeBridge.init(context)
        StrikeRuntimeBridge.reconcileNow(System.currentTimeMillis())
    }

    internal fun lockoutStillActive(untilUnixMs: Long, nowUnixMs: Long): Boolean =
        untilUnixMs > nowUnixMs

    private fun scheduleExpiryCheck(context: Context, atUnixMs: Long) {
        val manager = context.getSystemService(AlarmManager::class.java) ?: return
        val intent = Intent(context, AlarmTickReceiver::class.java)
            .setAction(ACTION_SUSPEND_CHECK)
            .setData(Uri.parse("lockin://suspend-check/$atUnixMs"))
            .putExtra(EXTRA_SUSPEND_CHECK, true)
        val pending = PendingIntent.getBroadcast(
            context,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        try {
            if (manager.canScheduleExactAlarms()) {
                manager.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atUnixMs, pending)
                return
            }
        } catch (_: SecurityException) {
        }
        manager.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, atUnixMs, pending)
    }
}
