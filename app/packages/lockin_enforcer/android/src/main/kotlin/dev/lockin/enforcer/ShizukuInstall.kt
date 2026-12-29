package dev.lockin.enforcer

import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.provider.Settings
import java.io.File
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Shizuku is not on the Play Store. That listing says "Item not found".
 * Setup downloads the official release and commits a package-install session.
 */
internal object ShizukuInstall {
    private const val RELEASES = "https://api.github.com/repos/RikkaApps/Shizuku/releases/latest"
    private const val MAX_INDEX = 1_048_576L
    private const val MAX_APK = 32L * 1024 * 1024
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Any()
    private val setup = AtomicReference(ShizukuSetup())
    private var active = false
    private var pending: CompletableDeferred<Unit>? = null

    fun current(): ShizukuSetup = setup.get()

    fun start(context: Context) {
        if (!AppSuspender.isDeviceOwner(context) &&
            !context.packageManager.canRequestPackageInstalls()
        ) {
            setup.set(ShizukuSetup(ShizukuSetupPhase.Allow))
            openInstallPermission(context)
            return
        }
        synchronized(lock) {
            if (active) return
            active = true
        }
        setup.set(ShizukuSetup(ShizukuSetupPhase.Downloading))
        val app = context.applicationContext
        scope.launch {
            try {
                run(app)
            } finally {
                synchronized(lock) { active = false }
            }
        }
    }

    fun onSessionResult(context: Context, status: Int, confirm: Intent?) {
        val waiter = synchronized(lock) { pending.also { pending = null } }
        when (status) {
            PackageInstaller.STATUS_SUCCESS -> {
                setup.set(ShizukuSetup())
                ShizukuAccess.launchIfInstalled(context)
            }
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val next = confirm?.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                if (next == null) {
                    setup.set(
                        ShizukuSetup(
                            ShizukuSetupPhase.Failed,
                            "Android did not open the Shizuku installer.",
                        ),
                    )
                } else {
                    try {
                        context.startActivity(next)
                        setup.set(ShizukuSetup(ShizukuSetupPhase.Confirm))
                    } catch (error: ActivityNotFoundException) {
                        logShizukuInstall("could not open the Shizuku installer", error)
                        setup.set(
                            ShizukuSetup(
                                ShizukuSetupPhase.Failed,
                                "Android did not open the Shizuku installer.",
                            ),
                        )
                    }
                }
            }
            else -> {
                logShizukuInstall("install status=$status")
                fail(shizukuInstallFailure(status))
            }
        }
        waiter?.complete(Unit)
    }

    private suspend fun run(context: Context) {
        val index = File(context.cacheDir, "shizuku-release.json")
        val apk = File(context.cacheDir, "shizuku-manager.apk")
        try {
            setup.set(ShizukuSetup(ShizukuSetupPhase.Downloading))
            if (!pullShizukuFile(RELEASES, index, MAX_INDEX, "application/vnd.github+json")) {
                fail("Shizuku did not download. Check the connection and tap Install again.")
                return
            }
            val url = shizukuReleaseApkUrl(index.readText())
            if (url == null) {
                fail("Shizuku did not download. The release list had no install file.")
                return
            }
            if (!pullShizukuFile(url, apk, MAX_APK, "application/vnd.android.package-archive")) {
                fail("Shizuku did not download. Check the connection and tap Install again.")
                return
            }
            if (!apkNamesShizuku(apk) || !apkSignedByPinnedShizuku(context, apk)) {
                fail("The download was not the Shizuku app.")
                return
            }
            setup.set(ShizukuSetup(ShizukuSetupPhase.Installing))
            val waiter = commitSession(context, apk)
            try {
                val finished = withTimeoutOrNull(90_000) { waiter.await() }
                if (finished == null && setup.get().phase == ShizukuSetupPhase.Installing) {
                    fail("Shizuku install did not finish. Tap Install to try again.")
                }
            } finally {
                disarm(waiter)
            }
        } catch (error: Exception) {
            logShizukuInstall("shizuku install failed", error)
            val phase = setup.get().phase
            if (phase != ShizukuSetupPhase.Confirm &&
                phase != ShizukuSetupPhase.Allow &&
                phase != ShizukuSetupPhase.Failed
            ) {
                fail("Shizuku did not install. Tap Install to try again.")
            }
        } finally {
            index.delete()
            apk.delete()
        }
    }

    private fun commitSession(context: Context, apk: File): CompletableDeferred<Unit> {
        val owner = AppSuspender.isDeviceOwner(context)
        var waiter = arm()
        try {
            try {
                commitInstall(context, apk, silent = owner)
                return waiter
            } catch (error: SecurityException) {
                logShizukuInstall("install refused silent=$owner", error)
                disarm(waiter)
                if (!owner) {
                    askInstallPermission(context)
                    return CompletableDeferred(Unit)
                }
            }
            waiter = arm()
            try {
                commitInstall(context, apk, silent = false)
                return waiter
            } catch (error: SecurityException) {
                logShizukuInstall("install refused", error)
                disarm(waiter)
                askInstallPermission(context)
                return CompletableDeferred(Unit)
            }
        } catch (error: Exception) {
            disarm(waiter)
            throw error
        }
    }

    private fun askInstallPermission(context: Context) {
        setup.set(ShizukuSetup(ShizukuSetupPhase.Allow))
        openInstallPermission(context)
    }

    private fun arm(): CompletableDeferred<Unit> {
        val waiter = CompletableDeferred<Unit>()
        synchronized(lock) { pending = waiter }
        return waiter
    }

    private fun disarm(waiter: CompletableDeferred<Unit>) {
        synchronized(lock) {
            if (pending === waiter) pending = null
        }
    }

    private fun fail(message: String) {
        if (setup.get().phase == ShizukuSetupPhase.Confirm) return
        setup.set(ShizukuSetup(ShizukuSetupPhase.Failed, message))
    }

    private fun openInstallPermission(context: Context) {
        val intent = Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}"),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(intent)
        } catch (error: ActivityNotFoundException) {
            logShizukuInstall("unknown-sources screen missing", error)
            fail("Android has no screen to allow this install.")
        }
    }
}

private fun commitInstall(context: Context, apk: File, silent: Boolean) {
    if (!apkSignedByPinnedShizuku(context, apk)) {
        error("Shizuku apk signing certificate did not match the pinned RikkaApps key")
    }
    val installer = context.packageManager.packageInstaller
    val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
    params.setAppPackageName(ShizukuAccess.MANAGER_PACKAGE)
    params.setSize(apk.length())
    if (silent) {
        params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
    }
    val sessionId = installer.createSession(params)
    val session = installer.openSession(sessionId)
    try {
        session.openWrite("base.apk", 0, apk.length()).use { output ->
            apk.inputStream().use { input ->
                if (!copyCapped(input, output, apk.length())) {
                    error("Shizuku apk was truncated")
                }
            }
            session.fsync(output)
        }
        val callback = Intent(context, ShizukuInstallReceiver::class.java)
        callback.setPackage(context.packageName)
        val pendingIntent = PendingIntent.getBroadcast(
            context,
            sessionId,
            callback,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
        )
        session.commit(pendingIntent.intentSender)
    } catch (error: Exception) {
        try {
            session.abandon()
        } catch (_: Exception) {
        }
        throw error
    } finally {
        session.close()
    }
}
