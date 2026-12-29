package chrisalexanderpop.lockin.app

import android.app.KeyguardManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.provider.OpenableColumns
import androidx.core.content.ContextCompat
import chrisalexanderpop.lockin.app.vpn.NetworkControls
import chrisalexanderpop.lockin.app.vpn.VpnStatus
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.embedding.engine.FlutterEngineCache
import io.flutter.plugin.common.MethodChannel
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

class MainActivity : FlutterActivity() {
    private var deviceHost: DeviceHost? = null
    private var pendingRoute: String? = null
    private var pendingDeepLink: String? = null
    private var deliveringAsk = false
    private var imageCallback: ((List<Uri>) -> Unit)? = null
    private var configsCallback: ((List<Map<String, Any>>?) -> Unit)? = null
    private var configChannel: MethodChannel? = null
    private var biometricChannel: MethodChannel? = null
    private var cameraCallback: ((Boolean) -> Unit)? = null
    private var notificationCallback: ((Boolean) -> Unit)? = null
    private var startVpnAfterConsent = true
    private var biometricCallback: ((Boolean, String?) -> Unit)? = null

    fun requestCameraPermission(onResult: (Boolean) -> Unit) {
        if (checkSelfPermission(android.Manifest.permission.CAMERA) ==
            android.content.pm.PackageManager.PERMISSION_GRANTED
        ) {
            onResult(true)
            return
        }
        if (cameraCallback != null) {
            onResult(false)
            return
        }
        cameraCallback = onResult
        requestPermissions(arrayOf(android.Manifest.permission.CAMERA), CAMERA_PERMISSION)
    }

    fun requestNotificationPermission(onResult: (Boolean) -> Unit) {
        val granted = checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) ==
            android.content.pm.PackageManager.PERMISSION_GRANTED
        if (granted) {
            onResult(true)
            return
        }
        if (notificationCallback != null) {
            onResult(false)
            return
        }
        notificationCallback = onResult
        requestPermissions(
            arrayOf(android.Manifest.permission.POST_NOTIFICATIONS),
            NOTIFICATION_PERMISSION,
        )
    }

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        val granted = grantResults.firstOrNull() ==
            android.content.pm.PackageManager.PERMISSION_GRANTED
        if (requestCode == CAMERA_PERMISSION) {
            val callback = cameraCallback
            cameraCallback = null
            callback?.invoke(granted)
            return
        }
        if (requestCode == NOTIFICATION_PERMISSION) {
            val callback = notificationCallback
            notificationCallback = null
            callback?.invoke(granted)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        noteAsk(intent)
        noteDeepLink(intent)
        noteLauncherHome(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        noteAsk(intent)
        noteDeepLink(intent)
        noteLauncherHome(intent)
        scheduleAsk()
        scheduleDeepLink()
    }

    override fun onResume() {
        super.onResume()
        NetworkControls.resumeDeferredIfNeeded(this)
        scheduleAsk()
        scheduleDeepLink()
    }

    override fun getCachedEngineId(): String? = lockinEngineId()

    override fun shouldDestroyEngineWithHost(): Boolean = false

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        if (FlutterEngineCache.getInstance().get(LOCKIN_ENGINE_ID) == null) {
            FlutterEngineCache.getInstance().put(LOCKIN_ENGINE_ID, flutterEngine)
        }
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        val host = DeviceHost(this, messenger)
        deviceHost = host
        DeviceApi.setUp(messenger, host)
        val configs = MethodChannel(messenger, "chrisalexanderpop.lockin.app/wg")
        configChannel = configs
        configs.setMethodCallHandler { call, result ->
            when (call.method) {
                "pickFiles" -> pickWgFiles { files -> result.success(files) }
                else -> result.notImplemented()
            }
        }
        val biometric = MethodChannel(messenger, "chrisalexanderpop.lockin.app/biometric")
        biometricChannel = biometric
        biometric.setMethodCallHandler { call, result ->
            when (call.method) {
                "authenticate" -> authenticateBiometric { success, error ->
                    if (success) result.success(true) else result.error("BIOMETRIC_FAILED", error, null)
                }
                else -> result.notImplemented()
            }
        }
        attachSecretsChannel(flutterEngine)
        noteAsk(intent)
        noteDeepLink(intent)
        noteLauncherHome(intent)
        scheduleAsk()
        scheduleDeepLink()
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        configChannel?.setMethodCallHandler(null)
        configChannel = null
        biometricChannel?.setMethodCallHandler(null)
        biometricChannel = null
        deviceHost?.close()
        deviceHost = null
        DeviceApi.setUp(flutterEngine.dartExecutor.binaryMessenger, null)
        super.cleanUpFlutterEngine(flutterEngine)
    }

    /**
     * [consent] is what VpnService.prepare returned. The answer lands in [onActivityResult].
     * [startAfter] starts the Lock-In VPN only for the network switch, not the permission step.
     */
    fun askVpnConsent(consent: Intent, startAfter: Boolean = true) {
        startVpnAfterConsent = startAfter
        try {
            startActivityForResult(consent, VPN_CONSENT)
        } catch (_: ActivityNotFoundException) {
            startVpnAfterConsent = true
            VpnStatus.note = "Android has no VPN permission screen."
        }
    }

    fun askBrowserRole(intent: Intent) {
        startActivityForResult(intent, BROWSER_ROLE)
    }

    fun pickWgFiles(onFiles: (List<Map<String, Any>>?) -> Unit) {
        if (configsCallback != null) {
            onFiles(null)
            return
        }
        configsCallback = onFiles
        val open = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = tunnelConfigPickerType
            putExtra(Intent.EXTRA_MIME_TYPES, tunnelConfigMimeTypes)
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        try {
            startActivityForResult(open, PICK_WG_CONFIGS)
        } catch (_: ActivityNotFoundException) {
            configsCallback = null
            onFiles(null)
        }
    }

    suspend fun authenticateBiometricForDeviceApi(): Boolean =
        suspendCancellableCoroutine { continuation ->
            authenticateBiometric { success, _ ->
                if (continuation.isActive) continuation.resume(success)
            }
        }

    fun pickBlockScreenImages(onUris: (List<Uri>) -> Unit) {
        if (imageCallback != null) {
            onUris(emptyList())
            return
        }
        imageCallback = onUris
        val open = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "image/*"
            putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        }
        try {
            startActivityForResult(open, PICK_BLOCK_IMAGE)
        } catch (_: ActivityNotFoundException) {
            imageCallback = null
            onUris(emptyList())
        }
    }

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == PICK_WG_CONFIGS) {
            val callback = configsCallback
            configsCallback = null
            val uris = pickedImageUris(data)
            if (resultCode != RESULT_OK || uris.isEmpty()) {
                callback?.invoke(null)
                return
            }
            val files = uris.mapNotNull { uri -> pickedConfig(uri) }
            callback?.invoke(files)
            return
        }
        if (requestCode == PICK_BLOCK_IMAGE) {
            val callback = imageCallback
            imageCallback = null
            if (resultCode != RESULT_OK) {
                callback?.invoke(emptyList())
                return
            }
            callback?.invoke(pickedImageUris(data))
            return
        }
        if (requestCode == VPN_CONSENT) {
            val start = startVpnAfterConsent
            startVpnAfterConsent = true
            if (resultCode == RESULT_OK && start) {
                VpnStatus.note = ""
                val step = NetworkControls.consent(this)
                if (step.status == "cancelled") VpnStatus.note = "The VPN stayed off."
            } else if (start) {
                VpnStatus.note = "VPN permission was not given, so the Lock-In VPN stayed off."
            }
            deviceHost?.pushNetState(NetworkControls.snapshot(this))
            return
        }
        if (requestCode == BROWSER_ROLE) return
        if (requestCode == CONFIRM_CREDENTIAL) {
            val cb = biometricCallback
            biometricCallback = null
            if (resultCode == RESULT_OK) {
                cb?.invoke(true, null)
            } else {
                cb?.invoke(false, "Authentication cancelled")
            }
            return
        }
    }

    private fun noteAsk(source: Intent?) {
        val route = source?.getStringExtra(ROUTE_EXTRA) ?: return
        if (route == ASK_ROUTE || route.startsWith("/rules/classify?")) pendingRoute = route
    }

    private fun noteDeepLink(source: Intent?) {
        if (source == null) return
        val gap = source.getIntExtra(CALENDAR_GAP_EXTRA, 0) == 1 ||
            source.getStringExtra(CALENDAR_GAP_EXTRA) == "1"
        if (gap) {
            pendingDeepLink = "lockin_calendar_gap=1"
            return
        }
        val route = source.getStringExtra(REVIEW_EXTRA)
        val allowed = allowedExternalLockinRoute(route)
        if (allowed != null) pendingDeepLink = allowed
    }

    /**
     * Launcher icon reopen should land on Rules home, not the last deep route
     * still held by the warm singleTask activity. Ask / review / calendar extras
     * keep precedence via [noteAsk] / [noteDeepLink].
     */
    private fun noteLauncherHome(source: Intent?) {
        val home = launcherHomeRoute(source) ?: return
        if (pendingRoute != null) return
        if (pendingDeepLink != null) return
        pendingDeepLink = home
    }

    private fun scheduleDeepLink() {
        val view = window?.decorView ?: return
        view.post { deliverDeepLink() }
    }

    private fun deliverDeepLink() {
        val route = pendingDeepLink ?: return
        val messenger = flutterEngine?.dartExecutor?.binaryMessenger ?: return
        MethodChannel(messenger, "chrisalexanderpop.lockin.app/route").invokeMethod(
            "open",
            route,
            object : MethodChannel.Result {
                override fun success(result: Any?) {
                    pendingDeepLink = null
                }

                override fun error(errorCode: String, errorMessage: String?, errorDetails: Any?) {}

                override fun notImplemented() {}
            },
        )
    }

    private fun scheduleAsk() {
        val view = window?.decorView ?: return
        view.post { deliverAskRoute() }
        view.postDelayed({ deliverAskRoute() }, 400)
    }

    private fun deliverAskRoute() {
        val route = pendingRoute ?: return
        if (deliveringAsk) return
        val host = deviceHost ?: return
        deliveringAsk = true
        host.pushAskRoute(route) { ok ->
            deliveringAsk = false
            if (ok) pendingRoute = null
        }
    }

    private fun pickedImageUris(data: Intent?): List<Uri> {
        if (data == null) return emptyList()
        val clip = data.clipData
        if (clip != null && clip.itemCount > 0) {
            return (0 until clip.itemCount).mapNotNull { index -> clip.getItemAt(index).uri }
        }
        return listOfNotNull(data.data)
    }

    private fun pickedConfig(uri: Uri): Map<String, Any>? {
        val bytes = readConfigBytes(uri)
        if (bytes.isEmpty()) return null
        val name = tunnelConfigFileName(configDisplayName(uri), uri.lastPathSegment)
        return mapOf("name" to name, "bytes" to bytes)
    }

    private fun configDisplayName(uri: Uri): String? {
        return try {
            contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME),
                null,
                null,
                null,
            )?.use { cursor ->
                if (!cursor.moveToFirst()) return null
                val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (index < 0) null else cursor.getString(index)
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun readConfigBytes(uri: Uri): ByteArray {
        return try {
            contentResolver.openInputStream(uri)?.use { input ->
                input.readBytes()
            } ?: ByteArray(0)
        } catch (_: Exception) {
            ByteArray(0)
        }
    }

    @Suppress("DEPRECATION")
    private fun launchConfirmDeviceCredential(): Boolean {
        val km = getSystemService(Context.KEYGUARD_SERVICE) as? KeyguardManager ?: return false
        if (!km.isDeviceSecure) return false
        val intent = km.createConfirmDeviceCredentialIntent(
            "Unlock Lock-In",
            "Confirm your screen lock",
        ) ?: return false
        return try {
            startActivityForResult(intent, CONFIRM_CREDENTIAL)
            true
        } catch (_: Exception) {
            false
        }
    }

    @Suppress("DEPRECATION")
    private fun authenticateBiometric(onResult: (Boolean, String?) -> Unit) {
        if (biometricCallback != null) {
            onResult(false, "Authentication already in progress")
            return
        }
        biometricCallback = onResult
        val executor = ContextCompat.getMainExecutor(this)
        val builder = BiometricPrompt.Builder(this)
            .setTitle("Unlock Lock-In")
            .setSubtitle("Confirm with your fingerprint, face, or screen lock")
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            builder.setAllowedAuthenticators(
                BiometricManager.Authenticators.BIOMETRIC_STRONG or
                    BiometricManager.Authenticators.DEVICE_CREDENTIAL,
            )
        } else {
            builder.setDeviceCredentialAllowed(true)
        }
        val callback = object : BiometricPrompt.AuthenticationCallback() {
            override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                val cb = biometricCallback
                biometricCallback = null
                cb?.invoke(true, null)
            }
            override fun onAuthenticationError(errorCode: Int, errString: CharSequence) {
                if (errorCode != BiometricPrompt.BIOMETRIC_ERROR_CANCELED &&
                    errorCode != BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED &&
                    launchConfirmDeviceCredential()
                ) {
                    return
                }
                val cb = biometricCallback
                biometricCallback = null
                cb?.invoke(false, errString.toString())
            }
            override fun onAuthenticationFailed() {
                // Keep callback alive while BiometricPrompt lets the user retry.
            }
        }
        try {
            builder.build().authenticate(CancellationSignal(), executor, callback)
        } catch (e: Exception) {
            if (!launchConfirmDeviceCredential()) {
                val cb = biometricCallback
                biometricCallback = null
                cb?.invoke(false, e.message ?: "Authentication failed")
            }
        }
    }

    private companion object {
        const val VPN_CONSENT = 0x564e
        const val PICK_BLOCK_IMAGE = 0x4243
        const val PICK_WG_CONFIGS = 0x5748
        const val CAMERA_PERMISSION = 0x4341
        const val NOTIFICATION_PERMISSION = 0x4e4f
        const val BROWSER_ROLE = 0x4252
        const val CONFIRM_CREDENTIAL = 0x4443
        const val ROUTE_EXTRA = "route"
        const val ASK_ROUTE = "/buddy/ask"
        const val REVIEW_EXTRA = "lockin_route"
        const val CALENDAR_GAP_EXTRA = "lockin_calendar_gap"
    }
}

/** Returns `/` for a plain MAIN/LAUNCHER open with no navigation extras. */
internal fun launcherHomeRoute(source: Intent?): String? {
    if (source == null) return null
    val gap = source.getIntExtra("lockin_calendar_gap", 0) == 1 ||
        source.getStringExtra("lockin_calendar_gap") == "1"
    return launcherHomeRoute(
        action = source.action,
        categories = source.categories,
        routeExtra = source.getStringExtra("route"),
        reviewExtra = source.getStringExtra("lockin_route"),
        calendarGap = gap,
    )
}

internal fun launcherHomeRoute(
    action: String?,
    categories: Set<String>?,
    routeExtra: String?,
    reviewExtra: String?,
    calendarGap: Boolean,
): String? {
    if (action != Intent.ACTION_MAIN) return null
    if (categories?.contains(Intent.CATEGORY_LAUNCHER) != true) return null
    if (!routeExtra.isNullOrEmpty()) return null
    if (!reviewExtra.isNullOrEmpty()) return null
    if (calendarGap) return null
    return "/"
}

/** Routes an exported [MainActivity] may open from `lockin_route`. */
internal fun allowedExternalLockinRoute(raw: String?): String? {
    val trimmed = raw?.trim().orEmpty()
    if (trimmed.isEmpty()) return null
    if (trimmed == "/calendar/log" ||
        trimmed == "lockin_calendar_gap" ||
        trimmed == "lockin_calendar_gap=1"
    ) {
        return "/calendar/log"
    }
    val path = trimmed.substringBefore('?')
    if (path == "/settings/decommission" ||
        path.startsWith("/settings/decommission/") ||
        path == "/settings/turn-off" ||
        path.startsWith("/settings/turn-off/") ||
        path == "/buddy/grant" ||
        path.startsWith("/buddy/grant/")
    ) {
        return null
    }
    val allowed = setOf(
        "/",
        "/rules/review",
        "/rules/classify",
        "/rules/alarms",
        "/rules/alarms/disarm",
        "/rules/places",
        "/buddy/ask",
        "/network",
        "/network/blocked",
        "/settings",
        "/settings/device",
        "/settings/extensions",
        "/settings/browsers",
        "/settings/driving",
        "/settings/download-protection",
        "/settings/calendar",
        "/calendar/log",
        "/health",
        "/link",
    )
    return if (path in allowed) trimmed else null
}
