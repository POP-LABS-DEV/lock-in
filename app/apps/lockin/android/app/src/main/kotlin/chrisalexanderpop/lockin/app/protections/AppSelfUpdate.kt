package chrisalexanderpop.lockin.app.protections

import android.app.Activity
import android.app.PendingIntent
import android.app.admin.DevicePolicyManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import chrisalexanderpop.lockin.app.AppUpdateInstallResult
import chrisalexanderpop.lockin.app.AppVersionInfo
import chrisalexanderpop.lockin.app.wiring.VerticalWiring
import java.io.File
import java.lang.ref.WeakReference
import java.security.MessageDigest
import org.json.JSONObject
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.lockin_ffi.verifyReleaseManifest

/**
 * Verifies and installs Lock-In self-updates on Android.
 *
 * Policy:
 * - Refuses all self-updates while `Protections.protect_app_overwrite` is ON.
 * - Requires a valid Ed25519 signature over `release.json` (against the build-time
 *   embedded public key), matching APK SHA-256, strictly greater `versionCode`,
 *   matching `packageName`, and matching APK signing certificate.
 * - When `protect_app_overwrite` is OFF and the app is Device Owner, opens
 *   [OwnPackageUpdateWindow] to bypass `freeze_installs` and installs silently.
 * - When not Device Owner, launches the Android confirmation dialog from the foreground
 *   Activity (avoiding Android 14+ BroadcastReceiver BAL restrictions) and awaits the
 *   actual install/cancel outcome while streaming staging and install progress.
 */
object AppSelfUpdate {
    private const val TAG = "LockinSelfUpdate"
    private const val META_PUBKEY = "lockin.release_pubkey"
    private const val SESSION_TIMEOUT_MS = 180_000L
    private const val PROGRESS_INTERVAL_MS = 60L
    private const val FINISH_BROADCAST_GRACE_MS = 600L

    private class ActiveInstall(
        val waiter: CompletableDeferred<AppUpdateInstallResult>,
        val activityRef: WeakReference<Activity>?,
        val onProgress: (stage: String, progress: Double, message: String) -> Unit,
        @Volatile var sessionId: Int = -1,
        @Volatile var committed: Boolean = false,
    )

    private val lock = Any()
    private var active: ActiveInstall? = null

    data class ParsedManifest(
        val version: String,
        val versionCode: Long,
        val apkSha256: String,
        val apkSize: Long,
    )

    fun versionInfo(context: Context): AppVersionInfo {
        val app = context.applicationContext
        val info = app.packageManager.getPackageInfo(app.packageName, 0)
        val versionName = info.versionName ?: "0.0.0"
        val versionCode = info.longVersionCode
        val dpm = app.getSystemService(DevicePolicyManager::class.java)
        val isOwner = dpm?.isDeviceOwnerApp(app.packageName) == true
        val overwriteProtected = AppOverwriteGuard.isProtected(app)
        return AppVersionInfo(
            versionName = versionName,
            versionCode = versionCode,
            platform = "android",
            canSelfUpdate = true,
            silentInstallSupported = isOwner,
            protectAppOverwrite = overwriteProtected,
            unavailableReason = "",
        )
    }

    fun parseAndroidManifest(manifestJson: String): ParsedManifest? {
        val root = try {
            JSONObject(manifestJson)
        } catch (_: Exception) {
            return null
        }
        val version = root.optString("version").trim()
        val versionCode = root.optLong("versionCode", -1L)
        val android = root.optJSONObject("android_apk")
            ?: root.optJSONObject("assets")?.optJSONObject("android_apk")
            ?: return null
        val sha = android.optString("sha256").trim().lowercase()
        val size = android.optLong("size", -1L)
        if (version.isEmpty() || versionCode <= 0L || sha.length != 64 || size <= 0L) {
            return null
        }
        return ParsedManifest(version, versionCode, sha, size)
    }

    fun validatePreconditions(
        protectAppOverwrite: Boolean,
        currentVersionCode: Long,
        manifest: ParsedManifest?,
        actualSha256: String?,
        archivePackageName: String?,
        expectedPackageName: String,
        archiveVersionCode: Long?,
        signingCertMatches: Boolean,
    ): AppUpdateInstallResult? {
        if (protectAppOverwrite) {
            return AppUpdateInstallResult(
                status = "blocked_overwrite",
                message = "Protect App From Overwrite is ON. Turn it off in Device Protection before updating Lock-In.",
            )
        }
        if (manifest == null) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "Release manifest is missing Android APK metadata.",
            )
        }
        if (manifest.versionCode <= currentVersionCode) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "Refusing downgrade or same version (installed=$currentVersionCode, update=${manifest.versionCode}).",
            )
        }
        if (actualSha256 == null || !actualSha256.equals(manifest.apkSha256, ignoreCase = true)) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "Downloaded APK checksum did not match the signed manifest.",
            )
        }
        if (archivePackageName != expectedPackageName) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "APK package ($archivePackageName) does not match $expectedPackageName.",
            )
        }
        if (archiveVersionCode == null || archiveVersionCode != manifest.versionCode) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "APK versionCode ($archiveVersionCode) does not match manifest (${manifest.versionCode}).",
            )
        }
        if (!signingCertMatches) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "APK signing certificate does not match the installed Lock-In app.",
            )
        }
        return null
    }

    /** Maps a terminal Android PackageInstaller status code to a structured result. */
    fun mapSessionOutcome(status: Int, message: String?): AppUpdateInstallResult = when (status) {
        PackageInstaller.STATUS_SUCCESS -> AppUpdateInstallResult(
            status = "installed",
            message = "Update installed.",
        )

        PackageInstaller.STATUS_FAILURE_ABORTED -> AppUpdateInstallResult(
            status = "cancelled",
            message = "Update installation was cancelled.",
        )

        PackageInstaller.STATUS_FAILURE_CONFLICT -> AppUpdateInstallResult(
            status = "failed",
            message = "Update conflicts with the installed Lock-In package.",
        )

        PackageInstaller.STATUS_FAILURE_STORAGE -> AppUpdateInstallResult(
            status = "failed",
            message = "Not enough free storage to install the update.",
        )

        PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> AppUpdateInstallResult(
            status = "failed",
            message = "This update is not compatible with this device.",
        )

        PackageInstaller.STATUS_FAILURE_INVALID -> AppUpdateInstallResult(
            status = "failed",
            message = "Android rejected the downloaded APK package.",
        )

        else -> {
            val detail = message?.takeIf { it.isNotBlank() } ?: "Installer error ($status)."
            AppUpdateInstallResult(status = "failed", message = detail)
        }
    }

    suspend fun install(
        context: Context,
        filePath: String,
        manifestJson: String,
        manifestSigHex: String,
        onProgress: (stage: String, progress: Double, message: String) -> Unit = { _, _, _ -> },
    ): AppUpdateInstallResult {
        val app = context.applicationContext
        val activityRef = (context as? Activity)?.let { WeakReference(it) }
        if (AppOverwriteGuard.isProtected(app)) {
            return AppUpdateInstallResult(
                status = "blocked_overwrite",
                message = "Protect App From Overwrite is ON. Turn it off in Device Protection before updating Lock-In.",
            )
        }

        onProgress("verifying", -1.0, "Verifying release signature and checksum...")

        val pubkey = embeddedPubkey(app)
        if (pubkey.isEmpty()) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "Release signing public key is not configured in this build.",
            )
        }
        try {
            verifyReleaseManifest(pubkey, manifestJson.toByteArray(Charsets.UTF_8), manifestSigHex)
        } catch (error: Exception) {
            Log.w(TAG, "manifest signature verification failed: ${error.message}")
            return AppUpdateInstallResult(
                status = "failed",
                message = "Release manifest signature verification failed.",
            )
        }

        val manifest = parseAndroidManifest(manifestJson)
        val apkFile = File(filePath)
        if (!apkFile.isFile) {
            return AppUpdateInstallResult(status = "failed", message = "Downloaded APK file not found.")
        }
        val cacheRoot = try {
            app.cacheDir.canonicalFile
        } catch (_: Exception) {
            return AppUpdateInstallResult(status = "failed", message = "Downloaded APK file not found.")
        }
        val apkCanonical = try {
            apkFile.canonicalFile
        } catch (_: Exception) {
            return AppUpdateInstallResult(status = "failed", message = "Downloaded APK path is not readable.")
        }
        if (apkCanonical != cacheRoot &&
            !apkCanonical.path.startsWith(cacheRoot.path + File.separator)
        ) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "Downloaded APK is outside the app cache.",
            )
        }
        if (manifest == null || manifest.apkSize <= 0L || apkFile.length() != manifest.apkSize) {
            return AppUpdateInstallResult(
                status = "failed",
                message = "Downloaded APK size did not match the signed manifest.",
            )
        }
        val actualSha = sha256Hex(apkFile)

        val pm = app.packageManager
        val installedInfo = pm.getPackageInfo(
            app.packageName,
            PackageManager.GET_SIGNING_CERTIFICATES,
        )
        val archiveInfo = pm.getPackageArchiveInfo(
            apkFile.absolutePath,
            PackageManager.GET_SIGNING_CERTIFICATES,
        )
        val certsMatch = archiveInfo != null && signingCertsMatch(installedInfo, archiveInfo)

        val err = validatePreconditions(
            protectAppOverwrite = false,
            currentVersionCode = installedInfo.longVersionCode,
            manifest = manifest,
            actualSha256 = actualSha,
            archivePackageName = archiveInfo?.packageName,
            expectedPackageName = app.packageName,
            archiveVersionCode = archiveInfo?.longVersionCode,
            signingCertMatches = certsMatch,
        )
        if (err != null) return err

        val dpm = app.getSystemService(DevicePolicyManager::class.java)
        val isOwner = dpm?.isDeviceOwnerApp(app.packageName) == true
        if (!isOwner && !pm.canRequestPackageInstalls()) {
            openUnknownSources(app)
            return AppUpdateInstallResult(
                status = "permission_required",
                message = "Allow Lock-In to install app updates, then tap Install again.",
            )
        }

        var lease: OwnPackageUpdateWindow.Lease? = null
        val waiter = CompletableDeferred<AppUpdateInstallResult>()
        val installState = ActiveInstall(waiter, activityRef, onProgress)
        val installer = pm.packageInstaller
        val mainHandler = Handler(Looper.getMainLooper())
        val sessionCallback = object : PackageInstaller.SessionCallback() {
            override fun onCreated(sessionId: Int) = Unit
            override fun onBadgingChanged(sessionId: Int) = Unit
            override fun onActiveChanged(sessionId: Int, active: Boolean) = Unit
            override fun onProgressChanged(sessionId: Int, progress: Float) {
                if (installState.sessionId != sessionId || !installState.committed) return
                val clamped = progress.toDouble().coerceIn(0.0, 1.0)
                installState.onProgress("installing", clamped, "Installing update...")
            }

            override fun onFinished(sessionId: Int, success: Boolean) {
                if (installState.sessionId != sessionId) return
                if (success) {
                    completeIfCurrent(
                        installState,
                        AppUpdateInstallResult(status = "installed", message = "Update installed."),
                    )
                } else {
                    // Let AppUpdateInstallReceiver deliver the specific status (e.g. cancelled) first.
                    mainHandler.postDelayed({
                        completeIfCurrent(
                            installState,
                            AppUpdateInstallResult(
                                status = "failed",
                                message = "Android installer did not complete the update.",
                            ),
                        )
                    }, FINISH_BROADCAST_GRACE_MS)
                }
            }
        }

        var registeredCallback = false
        try {
            if (isOwner) {
                val admin = ComponentName(app.packageName, VerticalWiring.ADMIN_CLASS)
                lease = openUpdateWindow(app, DevicePolicyManagerPort(dpm, admin), SESSION_TIMEOUT_MS)
            }
            synchronized(lock) { active = installState }
            installer.registerSessionCallback(sessionCallback, mainHandler)
            registeredCallback = true

            commitSession(
                context = app,
                apk = apkFile,
                expectedSha256 = manifest.apkSha256,
                expectedSize = manifest.apkSize,
                silent = isOwner,
                onSessionCreated = { id -> installState.sessionId = id },
                onStageProgress = { progress ->
                    installState.onProgress("staging", progress, "Preparing installer...")
                },
            )
            installState.committed = true
            installState.onProgress(
                "installing",
                -1.0,
                if (isOwner) "Installing update..." else "Opening Android installer...",
            )

            val result = withTimeoutOrNull(SESSION_TIMEOUT_MS) { waiter.await() }
                ?: run {
                    val id = installState.sessionId
                    if (id > 0) runCatching { installer.abandonSession(id) }
                    AppUpdateInstallResult(
                        status = "failed",
                        message = "Android installer did not finish in time. Tap Install to try again.",
                    )
                }
            if (result.status == "installed") {
                lease = null // Package replacement or the independent alarm restores the shields.
            }
            return result
        } catch (error: SecurityException) {
            Log.w(TAG, "package install security error", error)
            if (!isOwner) {
                openUnknownSources(app)
                return AppUpdateInstallResult(
                    status = "permission_required",
                    message = "Allow Lock-In to install app updates, then tap Install again.",
                )
            }
            return AppUpdateInstallResult(
                status = "failed",
                message = error.message ?: "Android refused the self-update session.",
            )
        } catch (error: Exception) {
            Log.w(TAG, "package install failed", error)
            return AppUpdateInstallResult(
                status = "failed",
                message = error.message ?: "Could not install update.",
            )
        } finally {
            if (registeredCallback) {
                runCatching { installer.unregisterSessionCallback(sessionCallback) }
            }
            synchronized(lock) {
                if (active === installState) active = null
            }
            lease?.let { restoreUpdateShields(app, it) }
        }
    }

    fun onSessionResult(
        context: Context,
        status: Int,
        message: String?,
        confirm: Intent?,
        sessionId: Int = -1,
    ) {
        val currentActive = synchronized(lock) { active }
        if (sessionId > 0 && currentActive != null && currentActive.sessionId > 0 &&
            currentActive.sessionId != sessionId
        ) {
            return
        }
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            val current = synchronized(lock) { active } ?: return
            if (confirm == null) {
                completeIfCurrent(
                    current,
                    AppUpdateInstallResult(
                        status = "failed",
                        message = "Android did not open the update confirmation dialog.",
                    ),
                )
                return
            }
            current.onProgress(
                "awaiting_confirmation",
                -1.0,
                "Confirm the update prompt to finish installing.",
            )
            launchConfirmation(context, current, confirm)
            return
        }

        val current = synchronized(lock) { active.also { active = null } } ?: return
        current.waiter.complete(mapSessionOutcome(status, message))
    }

    private fun launchConfirmation(context: Context, current: ActiveInstall, confirm: Intent) {
        val mainHandler = Handler(Looper.getMainLooper())
        mainHandler.post {
            val activity = current.activityRef?.get()
                ?.takeIf { !it.isFinishing && !it.isDestroyed }
            try {
                if (activity != null) {
                    activity.startActivity(confirm)
                } else {
                    val next = Intent(confirm).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    context.applicationContext.startActivity(next)
                }
            } catch (error: ActivityNotFoundException) {
                Log.w(TAG, "confirm activity missing", error)
                completeIfCurrent(
                    current,
                    AppUpdateInstallResult(
                        status = "failed",
                        message = "Android could not open the update confirmation dialog.",
                    ),
                )
            } catch (error: SecurityException) {
                Log.w(TAG, "confirm activity launch blocked", error)
                completeIfCurrent(
                    current,
                    AppUpdateInstallResult(
                        status = "failed",
                        message = "Android blocked the update confirmation dialog. Tap Install to try again.",
                    ),
                )
            }
        }
    }

    private fun completeIfCurrent(target: ActiveInstall, result: AppUpdateInstallResult) {
        synchronized(lock) {
            if (active === target) active = null
        }
        target.waiter.complete(result)
    }

    private fun embeddedPubkey(context: Context): String {
        return try {
            val ai = context.packageManager.getApplicationInfo(
                context.packageName,
                PackageManager.GET_META_DATA,
            )
            ai.metaData?.getString(META_PUBKEY)?.trim().orEmpty()
        } catch (_: Exception) {
            ""
        }
    }

    private fun sha256Hex(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buf = ByteArray(16 * 1024)
            while (true) {
                val read = input.read(buf)
                if (read <= 0) break
                digest.update(buf, 0, read)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    private fun signingCertsMatch(
        installed: android.content.pm.PackageInfo,
        archive: android.content.pm.PackageInfo,
    ): Boolean {
        val installedDigests = certDigests(installed)
        val archiveDigests = certDigests(archive)
        return installedDigests.isNotEmpty() && installedDigests == archiveDigests
    }

    private fun certDigests(info: android.content.pm.PackageInfo): Set<String> {
        val signing = info.signingInfo ?: return emptySet()
        val sigs = if (signing.hasMultipleSigners()) {
            signing.apkContentsSigners
        } else {
            signing.signingCertificateHistory
        } ?: return emptySet()
        return sigs.map { sig ->
            val digest = MessageDigest.getInstance("SHA-256").digest(sig.toByteArray())
            digest.joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    private fun openUnknownSources(context: Context) {
        val intent = Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:${context.packageName}"),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            context.startActivity(intent)
        } catch (error: ActivityNotFoundException) {
            Log.w(TAG, "unknown sources screen missing", error)
        }
    }

    private fun commitSession(
        context: Context,
        apk: File,
        expectedSha256: String,
        expectedSize: Long,
        silent: Boolean,
        onSessionCreated: (Int) -> Unit,
        onStageProgress: (Double) -> Unit,
    ) {
        val installer = context.packageManager.packageInstaller
        val totalBytes = apk.length().coerceAtLeast(1L)
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        if (silent) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val sessionId = installer.createSession(params)
        onSessionCreated(sessionId)
        val session = installer.openSession(sessionId)
        try {
            onStageProgress(0.0)
            val digest = MessageDigest.getInstance("SHA-256")
            var copied = 0L
            session.openWrite("base.apk", 0, apk.length()).use { output ->
                apk.inputStream().use { input ->
                    val buf = ByteArray(64 * 1024)
                    var lastEmitAt = 0L
                    var lastRatio = -1.0
                    while (true) {
                        val read = input.read(buf)
                        if (read <= 0) break
                        digest.update(buf, 0, read)
                        output.write(buf, 0, read)
                        copied += read
                        val ratio = (copied.toDouble() / totalBytes.toDouble()).coerceIn(0.0, 1.0)
                        val now = System.currentTimeMillis()
                        if (ratio >= 1.0 || ratio - lastRatio >= 0.01 || now - lastEmitAt >= PROGRESS_INTERVAL_MS) {
                            lastRatio = ratio
                            lastEmitAt = now
                            onStageProgress(ratio)
                        }
                    }
                }
                session.fsync(output)
            }
            val streamedSha = digest.digest().joinToString("") { "%02x".format(it) }
            if (copied != expectedSize || !streamedSha.equals(expectedSha256, ignoreCase = true)) {
                session.abandon()
                error("Downloaded APK changed before the installer committed.")
            }
            onStageProgress(1.0)
            val callback = Intent(context, AppUpdateInstallReceiver::class.java)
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
}
