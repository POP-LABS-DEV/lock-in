package chrisalexanderpop.lockin.app

import android.app.Activity
import android.app.AppOpsManager
import android.app.NotificationManager
import android.app.admin.DevicePolicyManager
import android.app.role.RoleManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.os.Process
import android.provider.Settings
import com.google.protobuf.ByteString
import dev.lockin.enforcer.link.browserRoleRequest
import dev.lockin.proto.browser.v1.BrowserRegistrations
import dev.lockin.proto.browser.v1.CapabilityReport
import dev.lockin.proto.commitment.v1.ProvisioningStatus
import dev.lockin.proto.commitment.v1.ProvisioningStep
import dev.lockin.proto.commitment.v1.ProvisioningStepState
import dev.lockin.proto.device.v1.DeviceState
import dev.lockin.proto.device.v1.InstalledApp
import dev.lockin.proto.device.v1.InstalledApps
import dev.lockin.proto.device.v1.PermissionBits
import dev.lockin.enforcer.ShizukuAccess
import dev.lockin.enforcer.deleteBlockScreenImage
import dev.lockin.enforcer.writeBlockScreenImage
import dev.lockin.enforcer.install.BrowserRegistrationFile
import dev.lockin.enforcer.install.BrowserHost
import chrisalexanderpop.lockin.app.nfc.NfcSession
import chrisalexanderpop.lockin.app.vpn.NetworkControls
import chrisalexanderpop.lockin.app.vpn.NetworkSession
import chrisalexanderpop.lockin.app.vpn.UnresolvedEndpoint
import chrisalexanderpop.lockin.app.vpn.resolveEndpoints
import chrisalexanderpop.lockin.app.wiring.VerticalWiring
import io.flutter.plugin.common.BinaryMessenger
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlin.coroutines.resume

/**
 * Device and link calls, plus the network knobs.
 * [pushNetState] and [pushLink] tell Flutter when that state changes.
 * [netStart] asks for VPN consent through [MainActivity] when Android needs it.
 * An imported WireGuard profile and device owner are not required.
 */
class DeviceHost(
    @Suppress("unused") private val activity: Activity,
    messenger: BinaryMessenger,
) : DeviceApi {
    val events = DeviceEvents(messenger)

    init {
        BrowserHost.onNetworkControl = { context, request ->
            chrisalexanderpop.lockin.app.vpn.BrowserNetworkControl.handle(context, request)
        }
    }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val nfc = NfcSession(activity)
    private val bundleExecutor = java.util.concurrent.Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "lockin-bundle-push").apply { isDaemon = true }
    }

    fun pushNetState(state: ByteArray) {
        scope.launch {
            try {
                events.onNetState(state)
            } catch (_: Throwable) {
            }
        }
    }

    fun pushLink(link: ByteArray) {
        scope.launch {
            try {
                events.onLink(link)
            } catch (_: Throwable) {
            }
        }
    }

    fun pushAskRoute(route: String, onResult: (Boolean) -> Unit) {
        if (route != "/buddy/ask" && !route.startsWith("/rules/classify?")) {
            onResult(false)
            return
        }
        scope.launch {
            val ok = try {
                events.onAskRoute(route)
                true
            } catch (_: Throwable) {
                false
            }
            onResult(ok)
        }
    }

    fun pushUpdateProgress(stage: String, progress: Double, message: String) {
        scope.launch {
            try {
                events.onUpdateProgress(stage, progress, message)
            } catch (_: Throwable) {
            }
        }
    }

    fun close() {
        nfc.cancel()
        scope.cancel()
        bundleExecutor.shutdown()
    }

    override fun deviceState(): ByteArray = hostBytes("device_state") { readDeviceState(activity) }

    override fun installedApps(): ByteArray = hostBytes("installed_apps") { readInstalledApps(activity) }

    override fun openPermission(step: String) = hostCall("permission") { openPermissionScreen(activity, step) }

    override fun requestBrowserRole() = hostCall("browser_role") { requestBrowser(activity) }

    override fun getBrowserRegistrations(): ByteArray =
        hostBytes("browser_registrations") {
            BrowserRegistrationFile.read(activity)
        }

    override fun getExtensionCapabilities(appId: String): ByteArray =
        hostBytes("extension_capabilities") {
            val registrations = BrowserRegistrationFile.read(activity)
            val reg = registrations.browsersList.firstOrNull { it.appId == appId }
            if (reg == null) {
                CapabilityReport.getDefaultInstance()
            } else {
                CapabilityReport.newBuilder()
                    .setExtensionVersion(reg.extensionVersion)
                .setPrivateBrowsingSupported(reg.privateBrowsingSupported)
                    .setPrivateBrowsingGranted(reg.privateBrowsingGranted)
                    .setDnrSupported(true)
                    .setDnrWithHostAccess(true)
                    .setOffscreenDocuments(false)
                    .build()
            }
        }

    override fun requestCapabilityReport(appId: String) =
        hostCall("request_capability_report") {
            BrowserHost.requestCapabilityReport(activity, appId)
        }

    override suspend fun biometricAuth(): Boolean =
        (activity as? MainActivity)?.authenticateBiometricForDeviceApi() ?: false

    override fun pendingLink(): ByteArray =
        dev.lockin.enforcer.link.LinkInbox.bind { pushLink(it) }

    override fun openLink(appId: String, url: String, privateTab: Boolean) {
        val opened = dev.lockin.enforcer.link.openChosenLink(
            activity,
            appId,
            url,
            privateTab,
        )
        if (!opened) {
            throw FlutterError("UNAVAILABLE", "That browser is not installed.", null)
        }
    }

    override fun netState(): ByteArray {
        NetworkControls.attach { pushNetState(it) }
        return NetworkControls.snapshot(activity)
    }

    override fun netRuntime(): ByteArray = try {
        uniffi.lockin_ffi.networkRuntime()
    } catch (error: Exception) {
        ByteArray(0)
    }

    override fun netBlockedRequests(): ByteArray = try {
        uniffi.lockin_ffi.netBlockedRequests()
    } catch (_: Exception) {
        ByteArray(0)
    }

    override fun netClearBlockedRequests() {
        runCatching { uniffi.lockin_ffi.netClearBlockedRequests() }
        pushNetState(NetworkControls.snapshot(activity))
    }

    override fun pushBundle(bundle: ByteArray) {
        if (bundle.isNotEmpty()) {
            val app = activity.applicationContext
            val copy = bundle.copyOf()
            bundleExecutor.execute {
                // Update both the Android-side gate and the process-wide Rust
                // coordinator off the UI thread while preserving bundle order.
                NetworkSession.ensure(app, copy)
                BrowserHost.publishPolicy(app)
            }
        }
    }

    override suspend fun netImport(text: String, grant: ByteArray) {
        val resolved = try {
            withContext(Dispatchers.IO) { resolveEndpoints(text) }
        } catch (error: UnresolvedEndpoint) {
            throw FlutterError("refused", "endpoint_unresolved:${error.host}", null)
        }
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.import(activity, text, resolved, grant)
        }
    }

    override suspend fun netImportFiles(files: List<WgFile>, grant: ByteArray): List<String> {
        val ids = NetworkControls.importFiles(activity, files, grant)
        pushNetState(NetworkControls.snapshot(activity))
        return ids
    }

    override suspend fun netImportOpenvpn(rawOvpn: String, grant: ByteArray) {
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.importOpenVpn(activity, rawOvpn, grant)
        }
    }

    override suspend fun netImportTor(
        displayName: String,
        grant: ByteArray,
        bridgeLine: String,
        ptBinDir: String,
    ): String =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.importTor(activity, displayName, grant, bridgeLine, ptBinDir)
        }

    override fun netTorStatus(): String = NetworkControls.torStatus()

    override fun netStart(): String = NetworkControls.run(activity, ::pushNetState) {
        val step = NetworkControls.start(activity)
        if (step.permissionGeneration != 0UL) {
            val consent = VpnService.prepare(activity)
            if (consent != null) (activity as MainActivity).askVpnConsent(consent)
        }
        step.status
    }

    override fun netStop(): String = NetworkControls.run(activity, ::pushNetState) {
        NetworkControls.stop(activity).status
    }

    override fun netOtherVpnActive(): Boolean = NetworkControls.otherVpnActive(activity)

    override fun netActivate(id: String, grant: ByteArray): String =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.activate(activity, id, grant).status
        }

    override fun netDeactivate(grant: ByteArray): String =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.deactivate(activity, grant).status
        }

    override fun netRemove(id: String, grant: ByteArray): String =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.remove(activity, id, grant).status
        }

    override fun netRename(id: String, name: String) =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.rename(activity, id, name)
        }

    override suspend fun netUpdate(id: String, name: String, text: String, grant: ByteArray): String {
        NetworkControls.attach(::pushNetState)
        val status = NetworkControls.update(activity, id, name, text, grant).status
        pushNetState(NetworkControls.snapshot(activity))
        return status
    }

    override fun netTunnelConfig(id: String): String =
        NetworkControls.text(activity, id) ?: ""

    override fun netSetSplit(included: List<String>, excluded: List<String>) =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.setSplit(activity, included, excluded)
        }

    override fun netSetDomainAllow(enabled: Boolean, names: List<String>) =
        NetworkControls.run(activity, ::pushNetState) {
            NetworkControls.setDomainAllow(activity, enabled, names)
        }

    override fun netSetLanBypass(enabled: Boolean) = NetworkControls.run(activity, ::pushNetState) {
        NetworkControls.setLanBypass(activity, enabled)
    }

    override fun netSetHops(tunnelIds: List<String>) = NetworkControls.run(activity, ::pushNetState) {
        NetworkControls.setHops(activity, tunnelIds)
    }

    override fun netSetOnDemand(rules: ByteArray) = NetworkControls.run(activity, ::pushNetState) {
        NetworkControls.setOnDemand(activity, rules)
    }

    override fun netSetMode(dnsOnly: Boolean) = NetworkControls.run(activity, ::pushNetState) {
        NetworkControls.setMode(activity, dnsOnly)
    }

    override fun netSetForceSlot(on: Boolean?): Boolean = NetworkControls.run(activity, ::pushNetState) {
        if (on != null) NetworkControls.setForceSlot(activity, on)
        NetworkControls.forceSlot(activity)
    }

    override fun netSetCoexist(on: Boolean?): Boolean = false

    override suspend fun pickBlockScreenImages(): List<String> {
        val host = activity as? MainActivity ?: return emptyList()
        return try {
            val uris = suspendCancellableCoroutine<List<Uri>> { cont ->
                host.pickBlockScreenImages { picked ->
                    if (cont.isActive) cont.resume(picked)
                }
            }
            if (uris.isEmpty()) return emptyList()
            withContext(Dispatchers.IO) {
                uris.take(BLOCK_PHOTO_CAP).mapNotNull { uri ->
                    val bytes = readPickedImage(activity, uri) ?: return@mapNotNull null
                    writeBlockScreenImage(activity, bytes).ifEmpty { null }
                }
            }
        } catch (_: Exception) {
            emptyList()
        }
    }

    override fun dropBlockScreenImage(id: String) {
        deleteBlockScreenImage(activity, id)
    }

    override fun nfcReader(): String = nfc.reader()

    override suspend fun writeNfcKey(payload: ByteArray) {
        nfc.write(payload)
    }

    override suspend fun readNfcKey(): ByteArray = nfc.read()

    override fun cancelNfc() {
        nfc.cancel()
    }

    override fun cameraState(): String = cameraLabel(activity)

    override suspend fun requestCamera(): String {
        if (cameraLabel(activity) != "denied") return cameraLabel(activity)
        val host = activity as? MainActivity ?: return cameraLabel(activity)
        suspendCancellableCoroutine { cont ->
            host.requestCameraPermission {
                if (cont.isActive) cont.resume(Unit)
            }
        }
        return cameraLabel(activity)
    }

    override fun currentLocation(): LocationFix? {
        val loc = dev.lockin.enforcer.ContextWatch.bestLastKnownLocation(activity) ?: return null
        return LocationFix(
            latitude = loc.latitude,
            longitude = loc.longitude,
            accuracyMeters = loc.accuracy.toDouble(),
        )
    }

    override fun observedWifiSsids(): List<String> =
        dev.lockin.enforcer.ContextWatch.observedWifiSsids(activity)

    @android.annotation.SuppressLint("MissingPermission")
    override fun cellularSubscriptions(): List<CellularSubInfo> {
        if (activity.checkSelfPermission(android.Manifest.permission.READ_PHONE_STATE) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            return emptyList()
        }
        val mgr = activity.getSystemService(android.telephony.SubscriptionManager::class.java)
            ?: return emptyList()
        val list = runCatching { mgr.activeSubscriptionInfoList }.getOrNull().orEmpty()
        return list.map { info ->
            val embedded = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) info.isEmbedded else false
            val carrier = info.displayName?.toString()?.takeIf { it.isNotBlank() }
                ?: info.carrierName?.toString()?.takeIf { it.isNotBlank() }
                ?: if (embedded) "eSIM" else "SIM ${info.simSlotIndex + 1}"
            CellularSubInfo(
                subscriptionId = info.subscriptionId.toLong(),
                displayName = carrier,
                simSlotIndex = info.simSlotIndex.toLong(),
                isEmbedded = embedded,
            )
        }
    }

    override fun bondedBluetoothDevices(): List<BondedBtDevice> =
        dev.lockin.enforcer.ContextWatch.bondedBluetoothDevices(activity).map { dev ->
            BondedBtDevice(id = dev.id, name = dev.name, address = dev.address)
        }

    override fun hasContextPermission(kind: String): Boolean = when (kind) {
        "location" -> dev.lockin.enforcer.ContextWatch.hasLocationPermission(activity)
        "background_location" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            activity.checkSelfPermission(android.Manifest.permission.ACCESS_BACKGROUND_LOCATION) ==
                PackageManager.PERMISSION_GRANTED
        } else {
            dev.lockin.enforcer.ContextWatch.hasLocationPermission(activity)
        }
        "phone_state" -> activity.checkSelfPermission(android.Manifest.permission.READ_PHONE_STATE) ==
            PackageManager.PERMISSION_GRANTED
        "bluetooth" -> dev.lockin.enforcer.ContextWatch.hasBluetoothPermission(activity)
        else -> false
    }

    override fun appVersionInfo(): AppVersionInfo =
        hostCall("update") {
            chrisalexanderpop.lockin.app.protections.AppSelfUpdate.versionInfo(activity)
        }

    override suspend fun installAppUpdate(
        filePath: String,
        manifestJson: String,
        manifestSigHex: String,
    ): AppUpdateInstallResult = kotlinx.coroutines.withContext(Dispatchers.IO) {
        chrisalexanderpop.lockin.app.protections.AppSelfUpdate.install(
            activity,
            filePath,
            manifestJson,
            manifestSigHex,
            onProgress = { stage, progress, message ->
                pushUpdateProgress(stage, progress, message)
            },
        )
    }
}

private fun cameraLabel(activity: Activity): String {
    val present = activity.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
    if (!present) return "missing"
    val granted = activity.checkSelfPermission(android.Manifest.permission.CAMERA) ==
        PackageManager.PERMISSION_GRANTED
    return if (granted) "ready" else "denied"
}

private fun readPickedImage(activity: Activity, uri: Uri): ByteArray? {
    val length = activity.contentResolver.openAssetFileDescriptor(uri, "r")?.use { it.length } ?: -1L
    if (length > MAX_BLOCK_IMAGE) return null
    val bytes = activity.contentResolver.openInputStream(uri)?.use { it.readBytes() } ?: return null
    if (bytes.size > MAX_BLOCK_IMAGE) return null
    return bytes
}

private const val MAX_BLOCK_IMAGE = 8L * 1024 * 1024
private const val BLOCK_PHOTO_CAP = 12
private const val CONTEXT_PERMISSION_REQUEST = 4107

private fun hostBytes(code: String, body: () -> com.google.protobuf.MessageLite): ByteArray =
    hostCall(code) { body().toByteArray() }

private inline fun <T> hostCall(code: String, body: () -> T): T {
    try {
        return body()
    } catch (error: FlutterError) {
        throw error
    } catch (error: Throwable) {
        val message = error.message ?: "Could not finish."
        throw FlutterError(code, message, null)
    }
}

private fun readDeviceState(activity: Activity): DeviceState {
    val owner = deviceOwner(activity)
    val accessibility = accessibilityEnabled(activity)
    val usage = usageAccess(activity)
    val overlay = canDrawOverlays(activity)
    val notifications = notificationsEnabled(activity)
    val admin = deviceAdmin(activity, owner)
    val vpn = vpnConsent(activity)
    val permissions = PermissionBits.newBuilder()
        .setNotifications(notifications)
        .setAccessibility(accessibility)
        .setDeviceAdmin(admin)
        .setUsageAccess(usage)
        .setOverlay(overlay)
        .setVpn(vpn)
        .setNotificationListener(notificationListenerEnabled(activity))
        .build()
    val provisioning = ProvisioningStatus.newBuilder()
        .setDeviceOwner(owner)
        .setAccessibilityEnabled(accessibility)
        .setVpnAlwaysOn(vpnAlwaysOn(activity))
        .addSteps(permissionStep("accessibility", "Turn on accessibility", accessibilityDetail, accessibility))
        .addSteps(permissionStep("usage_access", "Allow usage access", usageDetail, usage))
        .addSteps(permissionStep("overlay", "Allow drawing over other apps", overlayDetail, overlay))
        .addSteps(permissionStep("notifications", "Allow notifications", notificationDetail, notifications))
        .addSteps(permissionStep("vpn", "Allow the Lock-In VPN", vpnDetail, vpn))
        .addSteps(adminStep(admin))
        .addSteps(shizukuStep(activity))
        .build()
    return DeviceState.newBuilder()
        .setProvisioning(provisioning)
        .setPermissions(permissions)
        .setBrowserRoleHeld(browserRoleHeld(activity))
        .build()
}

/**
 * Every app with a launcher icon, preinstalled ones included, so YouTube and Chrome can be
 * picked. Icons are 96 px PNGs cached per install path, so a second open does not redraw them.
 */
private fun readInstalledApps(activity: Activity): InstalledApps {
    val manager = activity.packageManager
    val launcher = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    val resolved = manager.queryIntentActivities(launcher, PackageManager.ResolveInfoFlags.of(0))
    val rows = linkedMapOf<String, InstalledApp>()
    for (entry in resolved) {
        val info = entry.activityInfo?.applicationInfo ?: continue
        val name = info.packageName
        if (name == activity.packageName || name in rows) continue
        try {
            val label = info.loadLabel(manager).toString().ifBlank { name }
            val row = InstalledApp.newBuilder().setPackageName(name).setLabel(label)
            appIcon(manager, info)?.let { row.setIcon(ByteString.copyFrom(it)) }
            rows[name] = row.build()
        } catch (_: Throwable) {
            continue
        }
    }
    val builder = InstalledApps.newBuilder()
    for (app in rows.values.sortedBy { it.label.lowercase() }) builder.addApps(app)
    return builder.build()
}

private const val ICON_PX = 96

private val iconCache = HashMap<String, ByteArray>()

private fun appIcon(manager: PackageManager, info: ApplicationInfo): ByteArray? {
    val key = "${info.packageName}@${info.sourceDir}"
    synchronized(iconCache) { iconCache[key]?.let { return it } }
    val png = try {
        val drawable = info.loadIcon(manager)
        val bitmap = Bitmap.createBitmap(ICON_PX, ICON_PX, Bitmap.Config.ARGB_8888)
        drawable.setBounds(0, 0, ICON_PX, ICON_PX)
        drawable.draw(Canvas(bitmap))
        val out = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
        bitmap.recycle()
        out.toByteArray()
    } catch (_: Throwable) {
        return null
    }
    synchronized(iconCache) { iconCache[key] = png }
    return png
}

private fun openPermissionScreen(activity: Activity, step: String) {
    if (step == "notifications") {
        openNotificationGrant(activity)
        return
    }
    if (step == "vpn") {
        openVpnGrant(activity)
        return
    }
    if (step == "shizuku") {
        ShizukuAccess.openSetup(activity)
        return
    }
    if (step == "battery_optimization") {
        val pm = activity.getSystemService(android.os.PowerManager::class.java)
        val ignoring = runCatching { pm?.isIgnoringBatteryOptimizations(activity.packageName) ?: false }
            .getOrDefault(false)
        val intents = buildList {
            if (!ignoring) {
                add(
                    Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS)
                        .setData(Uri.fromParts("package", activity.packageName, null)),
                )
            }
            add(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
            add(
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS)
                    .setData(Uri.fromParts("package", activity.packageName, null)),
            )
        }
        for (candidate in intents) {
            try {
                activity.startActivity(candidate)
                return
            } catch (_: ActivityNotFoundException) {
                continue
            } catch (_: SecurityException) {
                continue
            }
        }
        return
    }
    if (step == "location") {
        activity.requestPermissions(
            arrayOf(
                android.Manifest.permission.ACCESS_FINE_LOCATION,
                android.Manifest.permission.ACCESS_COARSE_LOCATION,
            ),
            CONTEXT_PERMISSION_REQUEST,
        )
        return
    }
    if (step == "background_location" && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        activity.requestPermissions(
            arrayOf(android.Manifest.permission.ACCESS_BACKGROUND_LOCATION),
            CONTEXT_PERMISSION_REQUEST,
        )
        return
    }
    if (step == "phone_state") {
        activity.requestPermissions(
            arrayOf(android.Manifest.permission.READ_PHONE_STATE),
            CONTEXT_PERMISSION_REQUEST,
        )
        return
    }
    if (step == "bluetooth" && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        activity.requestPermissions(
            arrayOf(android.Manifest.permission.BLUETOOTH_CONNECT),
            CONTEXT_PERMISSION_REQUEST,
        )
        return
    }
    if (step == "device_admin" && deviceAdmin(activity, deviceOwner(activity))) return
    val intent = permissionIntent(activity, step)
        ?: throw FlutterError("permission", "Unknown permission: $step", null)
    try {
        // Settings closes ADD_DEVICE_ADMIN at once when it arrives as a new task.
        if (intent.action == DevicePolicyManager.ACTION_ADD_DEVICE_ADMIN) {
            activity.startActivityForResult(intent, DEVICE_ADMIN_REQUEST)
        } else {
            activity.startActivity(intent)
        }
    } catch (_: ActivityNotFoundException) {
        throw FlutterError("permission", "Android has no screen for $step.", null)
    }
}

private fun openNotificationGrant(activity: Activity) {
    if (notificationsEnabled(activity)) return
    val permission = android.Manifest.permission.POST_NOTIFICATIONS
    val host = activity as? MainActivity
    val prefs = activity.getSharedPreferences(PERMISSION_PREFS, android.content.Context.MODE_PRIVATE)
    val asked = prefs.getBoolean(ASKED_NOTIFICATIONS, false)
    val showAgain = activity.shouldShowRequestPermissionRationale(permission)
    if (host == null || (asked && !showAgain)) {
        try {
            activity.startActivity(notificationSettings(activity))
        } catch (_: ActivityNotFoundException) {
            throw FlutterError("permission", "Android has no screen for notifications.", null)
        }
        return
    }
    prefs.edit().putBoolean(ASKED_NOTIFICATIONS, true).apply()
    host.requestNotificationPermission { }
}

private fun openVpnGrant(activity: Activity) {
    val consent = try {
        VpnService.prepare(activity)
    } catch (_: Throwable) {
        throw FlutterError("permission", "Android has no VPN permission screen.", null)
    } ?: return
    val host = activity as? MainActivity
        ?: throw FlutterError("permission", "Android has no VPN permission screen.", null)
    host.askVpnConsent(consent, startAfter = false)
}

private fun notificationSettings(activity: Activity): Intent =
    Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)

private fun requestBrowser(activity: Activity) {
    val roles = activity.getSystemService(RoleManager::class.java)
        ?: throw FlutterError("browser_role", "This phone has no role service.", null)
    if (!roles.isRoleAvailable(RoleManager.ROLE_BROWSER)) {
        throw FlutterError("browser_role", "This phone has no browser role.", null)
    }
    if (roles.isRoleHeld(RoleManager.ROLE_BROWSER)) return
    val intent = browserRoleRequest(activity)
        ?: throw FlutterError("browser_role", "Android did not offer the browser role.", null)
    val host = activity as? MainActivity
        ?: throw FlutterError("browser_role", "Android did not open the browser role.", null)
    try {
        host.askBrowserRole(intent)
    } catch (_: ActivityNotFoundException) {
        throw FlutterError("browser_role", "Android did not open the browser role.", null)
    }
}

private fun permissionIntent(activity: Activity, step: String): Intent? {
    val packageName = activity.packageName
    return when (step) {
        "notifications" -> notificationSettings(activity)
        "accessibility" -> Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)
        "device_admin" -> Intent(DevicePolicyManager.ACTION_ADD_DEVICE_ADMIN)
            .putExtra(
                DevicePolicyManager.EXTRA_DEVICE_ADMIN,
                ComponentName(packageName, VerticalWiring.ADMIN_CLASS),
            )
            .putExtra(
                DevicePolicyManager.EXTRA_ADD_EXPLANATION,
                "Lets Lock-In lock uninstall and system settings on this phone.",
            )
        "usage_access" -> Intent(
            Settings.ACTION_USAGE_ACCESS_SETTINGS,
            Uri.fromParts("package", packageName, null),
        )
        "overlay" -> Intent(
            Settings.ACTION_MANAGE_OVERLAY_PERMISSION,
            Uri.parse("package:$packageName"),
        )
        "date_time" -> Intent(Settings.ACTION_DATE_SETTINGS)
        "camera" -> Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", packageName, null),
        )
        "notification_listener" -> Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
            .putExtra(
                Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME,
                ComponentName(
                    packageName,
                    "dev.lockin.enforcer.LockinNotificationListener",
                ).flattenToString(),
            )
        else -> null
    }
}

private const val DEVICE_ADMIN_REQUEST = 4701
private const val PERMISSION_PREFS = "lockin.permissions"
private const val ASKED_NOTIFICATIONS = "post_notifications_asked"

private fun adminStep(done: Boolean): ProvisioningStep {
    return ProvisioningStep.newBuilder()
        .setId("device_admin")
        .setTitle("Device admin")
        .setDetail(
            "Delete Private Space and remove every account, then set device " +
                "owner from a computer. Reboot if it still says accounts are " +
                "on the phone.",
        )
        .setState(stepState(done))
        .build()
}

private fun shizukuStep(activity: Activity): ProvisioningStep {
    return ProvisioningStep.newBuilder()
        .setId("shizuku")
        .setTitle("Shizuku")
        .setDetail(ShizukuAccess.setupDetail(activity))
        .setState(stepState(ShizukuAccess.ready()))
        .build()
}

private fun permissionStep(id: String, title: String, detail: String, done: Boolean): ProvisioningStep =
    ProvisioningStep.newBuilder()
        .setId(id)
        .setTitle(title)
        .setDetail(detail)
        .setState(stepState(done))
        .build()

private fun stepState(done: Boolean): ProvisioningStepState =
    if (done) {
        ProvisioningStepState.PROVISIONING_STEP_STATE_DONE
    } else {
        ProvisioningStepState.PROVISIONING_STEP_STATE_TODO
    }

private fun deviceOwner(activity: Activity): Boolean {
    val manager = activity.getSystemService(DevicePolicyManager::class.java) ?: return false
    return manager.isDeviceOwnerApp(activity.packageName)
}

private fun deviceAdmin(activity: Activity, owner: Boolean): Boolean {
    if (owner) return true
    val manager = activity.getSystemService(DevicePolicyManager::class.java) ?: return false
    val admin = ComponentName(activity.packageName, VerticalWiring.ADMIN_CLASS)
    return try {
        manager.isAdminActive(admin)
    } catch (_: Throwable) {
        false
    }
}

private fun notificationListenerEnabled(activity: Activity): Boolean {
    val flat = ComponentName(
        activity.packageName,
        "dev.lockin.enforcer.LockinNotificationListener",
    ).flattenToString()
    val enabled = Settings.Secure.getString(
        activity.contentResolver,
        "enabled_notification_listeners",
    ).orEmpty()
    return enabled.contains(flat)
}

private fun accessibilityEnabled(activity: Activity): Boolean {
    return try {
        val resolver = activity.contentResolver
        val enabled = Settings.Secure.getInt(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, 0) == 1
        if (!enabled) return false
        val services = Settings.Secure.getString(
            resolver,
            Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
        ).orEmpty()
        services.split(':').any { it.startsWith("${activity.packageName}/") }
    } catch (_: Throwable) {
        false
    }
}

private fun usageAccess(activity: Activity): Boolean {
    val appOps = activity.getSystemService(AppOpsManager::class.java) ?: return false
    return try {
        val mode = appOps.unsafeCheckOpNoThrow(
            AppOpsManager.OPSTR_GET_USAGE_STATS,
            Process.myUid(),
            activity.packageName,
        )
        mode == AppOpsManager.MODE_ALLOWED
    } catch (_: Throwable) {
        false
    }
}

private fun canDrawOverlays(activity: Activity): Boolean =
    try {
        Settings.canDrawOverlays(activity)
    } catch (_: Throwable) {
        false
    }

private fun notificationsEnabled(activity: Activity): Boolean {
    val manager = activity.getSystemService(NotificationManager::class.java) ?: return false
    return try {
        manager.areNotificationsEnabled()
    } catch (_: Throwable) {
        false
    }
}

private fun vpnConsent(activity: Activity): Boolean =
    try {
        VpnService.prepare(activity) == null
    } catch (_: Throwable) {
        false
    }

private fun vpnAlwaysOn(activity: Activity): Boolean =
    try {
        Settings.Secure.getString(activity.contentResolver, "always_on_vpn_app") == activity.packageName
    } catch (_: Throwable) {
        false
    }

private fun browserRoleHeld(activity: Activity): Boolean {
    val roles = activity.getSystemService(RoleManager::class.java) ?: return false
    return try {
        roles.isRoleHeld(RoleManager.ROLE_BROWSER)
    } catch (_: Throwable) {
        false
    }
}

private const val accessibilityDetail =
    "Accessibility lets Lock-In see which app is in front, so a block can show when that app opens."

private const val usageDetail =
    "Without usage access, app timers and daily limits cannot measure time."

private const val overlayDetail =
    "This is the cover Lock-In uses while accessibility is off. The block screen does not need it."

private const val notificationDetail =
    "Lock-In uses a notification when a limit is close and when a wait ends."

private const val vpnDetail =
    "Site blocks go through the Lock-In VPN. This step is the consent prompt. Always-on is separate."
