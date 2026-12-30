package chrisalexanderpop.lockin.app.wiring

import android.app.admin.DevicePolicyManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.PermissionInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import dev.lockin.enforcer.ContextWatch
import dev.lockin.enforcer.ExternalCompanionWatch
import dev.lockin.enforcer.ShieldLeaseFile
import dev.lockin.enforcer.SiteListSync
import dev.lockin.enforcer.applyNetworkRules
import dev.lockin.enforcer.bundledLevel
import dev.lockin.enforcer.packagesThatStayOpen
import dev.lockin.enforcer.reapplyFlowEdits
import dev.lockin.enforcer.reapplyInstalledExtensions
import dev.lockin.enforcer.syncProtectionArm
import dev.lockin.enforcer.writeStartupBundle
import dev.lockin.proto.commitment.v1.Grant
import dev.lockin.proto.sync.v1.PolicyBundle
import chrisalexanderpop.lockin.app.protections.AccessibilitySettingGuard
import chrisalexanderpop.lockin.app.protections.AppOverwriteGuard
import chrisalexanderpop.lockin.app.protections.DecommissionWatch
import chrisalexanderpop.lockin.app.protections.DevicePolicyManagerPort
import chrisalexanderpop.lockin.app.protections.LevelEditGrant
import chrisalexanderpop.lockin.app.protections.NetworkEngine
import chrisalexanderpop.lockin.app.protections.ProtectionFlag
import chrisalexanderpop.lockin.app.protections.SafeBootGuard
import chrisalexanderpop.lockin.app.protections.VpnSlotGuard
import chrisalexanderpop.lockin.app.protections.applyCommitmentProtections
import chrisalexanderpop.lockin.app.protections.applyProtectionOff
import chrisalexanderpop.lockin.app.protections.protectionOffKeepsSlot
import chrisalexanderpop.lockin.app.vpn.NetworkControls
import chrisalexanderpop.lockin.app.vpn.NetworkSession

/**
 * Seeds the demo bundle, puts saved rule edits back on top, and applies its commitment level.
 */
object VerticalWiring {
    /** This flavor's device admin receiver. Protections still apply only when it is device owner. */
    const val ADMIN_CLASS = AdminComponent.CLASS_NAME
    private const val A11Y_SERVICE_CLASS = "dev.lockin.enforcer.LockinAccessibilityService"

    fun start(context: Context) {
        SiteListSync.note(context)
        val identity = deviceIdentity(context)
        writeStartupBundle(
            context,
            identity.manufacturer,
            identity.model,
            identity.settingsPackage,
            System.currentTimeMillis(),
            StartupSeed.DEMO,
        )
        reapplyFlowEdits(context)
        val encoded = reapplyInstalledExtensions(context)
        if (!NetworkSession.ensure(context, encoded)) SiteListSync.request(context)
        ExternalCompanionWatch.start(context)
        ContextWatch.start(context)
        val slotAdmin = ComponentName(context.packageName, ADMIN_CLASS)
        VpnSlotGuard.remember(slotAdmin)
        val unlocked = NetworkControls.isUserUnlocked(context)
        if (unlocked) {
            syncProtectionArm(context)
        }
        if (applyActiveLevel(context, encoded) && unlocked) {
            VpnSlotGuard.start(context, slotAdmin)
            if (NetworkControls.forceSlot(context)) startVpn(context)
        }
        val admin = ComponentName(context.packageName, ADMIN_CLASS)
        AccessibilitySettingGuard.start(context, admin, A11Y_SERVICE_CLASS)
        DecommissionWatch.check(context)
        AppOverwriteGuard.auditInstall(context, fromPackageReplaced = false)
    }

    fun deviceIdentity(context: Context): DeviceIdentity = DeviceIdentity(
        manufacturer = Build.MANUFACTURER ?: "",
        model = Build.MODEL ?: "",
        settingsPackage = resolveSettingsPackage(context.packageManager),
    )

    fun resolveSettingsPackage(packageManager: PackageManager): String {
        val intent = Intent(Settings.ACTION_SETTINGS)
        val resolved = packageManager.resolveActivity(intent, PackageManager.MATCH_DEFAULT_ONLY)
        return resolved?.activityInfo?.packageName ?: ""
    }

    fun applyActiveLevel(context: Context, encoded: ByteArray): Boolean =
        applyStoredLevel(context, encoded, startup = true)

    /** Applies the active level's shields now. Does not start the VPN. */
    fun applyShields(context: Context) {
        applyStoredLevel(context, reapplyFlowEdits(context), startup = false)
    }

    private fun applyStoredLevel(context: Context, encoded: ByteArray, startup: Boolean): Boolean {
        val levelId = activeLevelId(encoded) ?: return false
        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return false
        val admin = ComponentName(context.packageName, ADMIN_CLASS)
        val owner = manager.isDeviceOwnerApp(context.packageName)
        val now = System.currentTimeMillis()
        val label = if (startup) "protections" else "shields now"
        if (levelId == OFF_LEVEL) {
            ShieldLeaseFile.delete(context)
            cancelLeaseEnd()
            val networking = NetworkControls.networkingDesire(context)
            val forceSlot = NetworkControls.forceSlot(context)
            val result = applyProtectionOff(
                port = DevicePolicyManagerPort(manager, admin),
                lockInPackage = context.packageName,
                isDeviceOwner = owner,
                networking = networking,
                engine = object : NetworkEngine {
                    override fun stop() {
                        NetworkControls.stop(context)
                    }

                    override fun start() {
                        startVpn(context)
                    }
                },
                forceSlot = forceSlot,
            )
            if (protectionOffKeepsSlot(networking, forceSlot) && owner) {
                VpnSlotGuard.start(context, admin)
            }
            applyNetworkBundle(context, encoded)
            Log.i(TAG, "$label deviceOwner=${result.deviceOwner} applied=${result.applied}")
            return false
        }
        val level = bundledLevel(encoded)
        if (level == null) {
            applyNetworkBundle(context, encoded)
            return false
        }
        val grant = storedLease(context, levelId)
        val unlocked = NetworkControls.isUserUnlocked(context)
        if (!unlocked) {
            // CE storage (`noBackupFilesDir`) is still locked during Direct Boot, so
            // DesireStore cannot be read yet; never clear the Device Owner Always-On slot here.
            val result = applyCommitmentProtections(
                devicePolicy = manager,
                admin = admin,
                levelId = level.id,
                desired = level.toHighValueProtections(),
                grant = grant,
                nowUnixMs = now,
                ownRuntimePermissions = ownRuntimePermissions(context),
                neverHide = neverHide(context),
                forceSlot = level.requireVpn,
            )
            SafeBootGuard.start(context, admin)
            scheduleLeaseEnd(context, grant, levelId, now)
            applyNetworkBundle(context, encoded)
            Log.i(TAG, "$label (direct boot) deviceOwner=${result.deviceOwner} applied=${result.applied}")
            return false
        }
        val result = applyCommitmentProtections(
            devicePolicy = manager,
            admin = admin,
            levelId = level.id,
            desired = level.toHighValueProtections(),
            grant = grant,
            nowUnixMs = now,
            ownRuntimePermissions = ownRuntimePermissions(context),
            neverHide = neverHide(context),
            forceSlot = NetworkControls.forceSlot(context),
        )
        SafeBootGuard.start(context, admin)
        scheduleLeaseEnd(context, grant, levelId, now)
        applyNetworkBundle(context, encoded)
        Log.i(TAG, "$label deviceOwner=${result.deviceOwner} applied=${result.applied}")
        return result.deviceOwner && level.requireVpn
    }

    private fun applyNetworkBundle(context: Context, encoded: ByteArray) {
        applyNetworkRules(context, encoded)
    }

    private fun activeLevelId(encoded: ByteArray): String? {
        val bundle = try {
            PolicyBundle.parseFrom(encoded)
        } catch (_: Exception) {
            return null
        }
        if (!bundle.hasCommitment()) return null
        val id = bundle.commitment.activeLevelId
        if (id.isEmpty()) return null
        return id
    }

    private fun storedLease(context: Context, activeLevelId: String): LevelEditGrant? {
        val bytes = ShieldLeaseFile.read(context) ?: return null
        val grant = try {
            Grant.parseFrom(bytes)
        } catch (_: Exception) {
            return null
        }
        if (!grant.hasScope() || !grant.scope.hasLevelEdit()) return null
        val raw = grant.scope.levelEdit.levelId
        val levelId = if (raw.isEmpty()) activeLevelId else raw
        return LevelEditGrant(
            levelId = levelId,
            startsAtUnixMs = grant.startsAtUnixMs,
            endsAtUnixMs = grant.endsAtUnixMs,
            reason = leaseKind(grant.reason),
        )
    }

    private fun leaseKind(reason: String): String {
        val prefix = "Allow a change to "
        if (reason.startsWith(prefix) && reason.endsWith(".") && reason.length > prefix.length + 1) {
            return reason.substring(prefix.length, reason.length - 1)
        }
        return reason
    }

    private fun scheduleLeaseEnd(
        context: Context,
        grant: LevelEditGrant?,
        activeLevelId: String,
        now: Long,
    ) {
        cancelLeaseEnd()
        if (grant == null || grant.levelId != activeLevelId) return
        if (ProtectionFlag.entries.none { it.name == grant.reason }) return
        if (now < grant.startsAtUnixMs || now >= grant.endsAtUnixMs) return
        val app = context.applicationContext
        val task = Runnable { applyShields(app) }
        leaseEnd = task
        main.postDelayed(task, grant.endsAtUnixMs - now)
    }

    private fun cancelLeaseEnd() {
        leaseEnd?.let { main.removeCallbacks(it) }
        leaseEnd = null
    }

    private fun ownRuntimePermissions(context: Context): Set<String> {
        val manager = context.packageManager
        val info = try {
            manager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
        } catch (_: PackageManager.NameNotFoundException) {
            return emptySet()
        }
        val names = info.requestedPermissions ?: return emptySet()
        return names.filter { permission ->
            val declared = try {
                manager.getPermissionInfo(permission, 0)
            } catch (_: PackageManager.NameNotFoundException) {
                return@filter false
            }
            declared.protectionLevel and PermissionInfo.PROTECTION_MASK_BASE ==
                PermissionInfo.PROTECTION_DANGEROUS
        }.toSet()
    }

    private fun neverHide(context: Context): Set<String> {
        val manager = context.packageManager
        val home = manager.resolveActivity(
            Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME),
            PackageManager.MATCH_DEFAULT_ONLY,
        )?.activityInfo?.packageName
        val dialer = manager.resolveActivity(
            Intent(Intent.ACTION_DIAL),
            PackageManager.MATCH_DEFAULT_ONLY,
        )?.activityInfo?.packageName
        return (listOfNotNull(home, dialer) + packagesThatStayOpen(context))
            .filter { it.isNotEmpty() }
            .toSet()
    }

    private fun startVpn(context: Context) {
        val started = runCatching { NetworkControls.start(context) }
        if (started.isFailure) {
            Log.i(TAG, "vpn start ${started.exceptionOrNull()?.javaClass?.simpleName}")
        }
    }

    private val main = Handler(Looper.getMainLooper())
    private var leaseEnd: Runnable? = null

    private const val TAG = "LockinWiring"
    private const val OFF_LEVEL = "off"
}

data class DeviceIdentity(
    val manufacturer: String,
    val model: String,
    val settingsPackage: String,
)
