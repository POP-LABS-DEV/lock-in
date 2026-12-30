package dev.lockin.enforcer

import android.content.Context
import android.content.pm.PackageManager
import android.util.Log
import dev.lockin.enforcer.install.BrowserCatalogIndex
import dev.lockin.enforcer.install.browserLike
import dev.lockin.enforcer.install.embedsBrowserEngine
import dev.lockin.enforcer.install.installCatalog
import dev.lockin.enforcer.namida.NAMIDA_PACKAGE
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.netSetDnsSinkUids
import uniffi.lockin_ffi.noteBrowserTraffic
import uniffi.lockin_ffi.noteUnknownBrowser
import uniffi.lockin_ffi.openUnknownBrowsers
import uniffi.lockin_ffi.unsupportedBrowsers
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * Remembers packages core classified as unsupported browsers and sinks their DNS.
 * Full VPN also drops the uid. The system WebView package is not on this list.
 */
object UnknownBrowsers {
    private const val TAG = "LockinBrowser"
    private val COMPANION_PACKAGES = setOf(NAMIDA_PACKAGE)
    private fun exemptPackages(context: Context): Set<String> {
        val bundle = runCatching { PolicyBundleFile.readParsed(context) }.getOrNull()
        val dynamic = if (bundle != null) exemptCompanionPackages(bundle) else emptySet()
        return if (dynamic.isEmpty()) COMPANION_PACKAGES else COMPANION_PACKAGES + dynamic
    }
    private val scanning = AtomicBoolean(false)
    private val considered = ConcurrentHashMap.newKeySet<String>()
    private val lock = Any()
    private var applied = emptySet<String>()

    /** Engine and link probes for the app just brought forward, without waiting for the full scan. */
    fun consider(context: Context, appId: String) {
        if (appId.isEmpty() || !considered.add(appId)) return
        val app = context.applicationContext
        thread(name = "unknown-browser-one", isDaemon = true) {
            val reason = foregroundReason(app, appId)
            if (reason == null) {
                if (!open(app)) considered.remove(appId)
                return@thread
            }
            note(app, appId, reason, System.currentTimeMillis())
        }
    }

    fun refresh(context: Context) {
        sync(context.applicationContext, force = true)
    }

    fun start(context: Context) {
        val app = context.applicationContext
        if (!open(app)) return
        sync(app, force = true)
        if (!scanning.compareAndSet(false, true)) return
        thread(name = "unknown-browsers", isDaemon = true) {
            scan(app)
            sync(app)
        }
    }

    fun note(context: Context, appId: String, reason: String, nowUnixMs: Long) {
        if (appId.isEmpty() || reason.isEmpty()) return
        val app = context.applicationContext
        if (!open(app)) return
        try {
            if (noteUnknownBrowser(appId, reason, nowUnixMs)) sync(app)
        } catch (error: Exception) {
            Log.i(TAG, "note ${error.message}")
        }
    }

    /** True when this query newly classified the package. Names before a web view are ignored. */
    fun noteTraffic(context: Context, appId: String, host: String, nowUnixMs: Long): Boolean {
        if (appId.isEmpty() || host.isEmpty()) return false
        val app = context.applicationContext
        if (!open(app)) return false
        return try {
            val added = noteBrowserTraffic(appId, host, nowUnixMs)
            if (added) sync(app)
            added
        } catch (error: Exception) {
            Log.i(TAG, "traffic ${error.message}")
            false
        }
    }

    private fun open(context: Context): Boolean {
        return try {
            val ids = installCatalog(context).entriesList.flatMap { it.appIdsList }
            openUnknownBrowsers(
                deviceFiles(context).absolutePath,
                ids + context.packageName + exemptPackages(context),
            )
            true
        } catch (error: Exception) {
            Log.i(TAG, "open ${error.message}")
            false
        }
    }

    private fun foregroundReason(context: Context, appId: String): String? {
        if (appId in exemptPackages(context)) return null
        if (!open(context)) return null
        if (BrowserCatalogIndex(installCatalog(context)).entry(appId) != null) return null
        val info = try {
            context.packageManager.getApplicationInfo(appId, PackageManager.ApplicationInfoFlags.of(0))
        } catch (_: PackageManager.NameNotFoundException) {
            return null
        } catch (_: RuntimeException) {
            return null
        }
        if (embedsBrowserEngine(info)) return "engine"
        if (browserLike(context, appId)) return "links"
        return null
    }

    private fun scan(context: Context) {
        val index = BrowserCatalogIndex(installCatalog(context))
        val apps = try {
            context.packageManager.getInstalledApplications(PackageManager.ApplicationInfoFlags.of(0))
        } catch (error: RuntimeException) {
            Log.i(TAG, "scan ${error.message}")
            return
        }
        val exempt = exemptPackages(context)
        for (info in apps) {
            if (info.packageName == context.packageName) continue
            if (info.packageName in exempt) continue
            if (index.entry(info.packageName) != null) continue
            val reason = when {
                embedsBrowserEngine(info) -> "engine"
                browserLike(context, info.packageName) -> "links"
                else -> continue
            }
            try {
                noteUnknownBrowser(info.packageName, reason, System.currentTimeMillis())
            } catch (error: Exception) {
                Log.i(TAG, "scan ${info.packageName} ${error.message}")
            }
        }
    }

    private fun sync(context: Context, force: Boolean = false) {
        val ids = try {
            unsupportedBrowsers().toSet()
        } catch (error: Exception) {
            Log.i(TAG, "list ${error.message}")
            return
        }
        val uids = synchronized(lock) {
            if (!force && ids == applied) return
            applied = ids
            resolve(context, ids)
        }
        apply(uids)
    }

    private fun resolve(context: Context, ids: Set<String>): Set<UInt> {
        val manager = context.packageManager
        val uids = linkedSetOf<UInt>()
        for (id in ids) {
            try {
                val uid = manager.getPackageUid(id, 0)
                if (uid > 0) uids.add(uid.toUInt())
            } catch (_: PackageManager.NameNotFoundException) {
                continue
            }
        }
        return uids
    }

    private fun apply(uids: Set<UInt>) {
        try {
            netSetDnsSinkUids(uids.toList())
        } catch (error: CoreException) {
            Log.i(TAG, "uids ${error.message}")
        } catch (error: Exception) {
            Log.i(TAG, "uids ${error.message}")
        }
    }
}
