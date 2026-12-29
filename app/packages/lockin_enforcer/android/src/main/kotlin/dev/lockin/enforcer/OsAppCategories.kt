package dev.lockin.enforcer

import android.app.role.RoleManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Telephony
import android.util.Log
import dev.lockin.enforcer.install.getRoleHolders
import uniffi.lockin_ffi.syncOsAppCategories as rustSyncOsAppCategories
import java.util.concurrent.Executors

/**
 * Copies `ApplicationInfo.category` into app profiles.
 *
 * Audio stays off the entertainment label. Shortform & Video auto-matches
 * entertainment, and Android puts headphone companions in the audio bucket.
 */
internal object OsAppCategories {
    private val executor = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "os-app-categories").apply { isDaemon = true }
    }
    private val lock = Any()
    private const val TAG = "LockinEnforcer"

    fun syncAsync(context: Context) {
        val app = context.applicationContext
        executor.execute { sync(app) }
    }

    fun sync(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val app = context.applicationContext
        runCatching { syncLocked(app) }.onFailure { error ->
            Log.w(TAG, "os category sync failed", error)
        }
    }

    private fun syncLocked(app: Context) {
        synchronized(lock) {
            val pm = app.packageManager
            val apps = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getInstalledApplications(PackageManager.ApplicationInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                pm.getInstalledApplications(0)
            }
            val ids = ArrayList<String>(apps.size)
            val categories = ArrayList<String>(apps.size)
            val defaultSms = defaultSmsPackage(app)
            for (info in apps) {
                if (info.packageName.isNullOrEmpty()) continue
                ids.add(info.packageName)
                categories.add(categoryFor(info.packageName, info.category, defaultSms).orEmpty())
            }
            rustSyncOsAppCategories(
                deviceFiles(app).absolutePath,
                ids,
                categories,
                System.currentTimeMillis(),
            )
        }
    }

    /**
     * Android has no communication bucket. SMS, Contacts/Phone, Discord, and
     * WhatsApp arrive as [ApplicationInfo.CATEGORY_SOCIAL], which the Social
     * Media list auto-matches. SMS and the address book stay unlabeled. Chat
     * apps are communication, so they only meet Messaging.
     */
    internal fun categoryFor(packageName: String, category: Int, defaultSms: String?): String? {
        if (isSms(packageName, defaultSms)) return null
        if (ADDRESS_BOOK_PACKAGES.contains(packageName)) return null
        if (CHAT_PACKAGES.contains(packageName)) return "communication"
        return osCategoryName(category)
    }

    /** Android audio is not the entertainment bucket the shortform list auto-matches. */
    internal fun osCategoryName(category: Int): String? {
        return when (category) {
            ApplicationInfo.CATEGORY_GAME -> "games"
            ApplicationInfo.CATEGORY_SOCIAL -> "social"
            ApplicationInfo.CATEGORY_VIDEO -> "entertainment"
            ApplicationInfo.CATEGORY_IMAGE -> "creativity"
            ApplicationInfo.CATEGORY_NEWS -> "news"
            ApplicationInfo.CATEGORY_MAPS -> "travel"
            ApplicationInfo.CATEGORY_PRODUCTIVITY -> "productivity"
            else -> null
        }
    }

    private fun defaultSmsPackage(context: Context): String? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val holders = context.getSystemService(RoleManager::class.java)
                ?.getRoleHolders(RoleManager.ROLE_SMS)
            if (!holders.isNullOrEmpty()) return holders.first()
        }
        return Telephony.Sms.getDefaultSmsPackage(context)
    }

    private fun isSms(packageName: String, defaultSms: String?): Boolean {
        if (packageName.isEmpty()) return false
        if (packageName == defaultSms) return true
        return SMS_PACKAGES.contains(packageName)
    }

    private val SMS_PACKAGES = setOf(
        "com.google.android.apps.messaging",
        "com.samsung.android.messaging",
        "com.android.mms",
    )

    private val ADDRESS_BOOK_PACKAGES = setOf(
        "com.google.android.contacts",
        "com.android.contacts",
        "com.google.android.dialer",
        "com.android.dialer",
    )

    private val CHAT_PACKAGES = setOf(
        "com.discord",
        "com.whatsapp",
        "com.whatsapp.w4b",
        "org.telegram.messenger",
        "org.thoughtcrime.securesms",
        "com.facebook.orca",
        "com.Slack",
        "com.viber.voip",
        "jp.naver.line.android",
        "com.microsoft.teams",
        "us.zoom.videomeetings",
        "com.google.android.apps.dynamite",
    )
}
