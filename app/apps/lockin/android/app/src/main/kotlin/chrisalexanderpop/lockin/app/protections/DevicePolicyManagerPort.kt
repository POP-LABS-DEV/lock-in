package chrisalexanderpop.lockin.app.protections

import android.app.admin.DevicePolicyManager
import android.content.ComponentName

/**
 * DevicePolicyManager behind [DevicePolicyPort]. The wiring agent calls
 * [applyCommitmentProtections] when a commitment level changes. This does not
 * provision Device Owner.
 */
class DevicePolicyManagerPort(
    private val manager: DevicePolicyManager,
    private val admin: ComponentName,
) : DevicePolicyPort {
    override fun permittedAccessibilityPackages(): Set<String>? =
        manager.getPermittedAccessibilityServices(admin)?.toSet()

    override fun setPermittedAccessibilityPackages(packages: Set<String>?) {
        manager.setPermittedAccessibilityServices(admin, packages?.toList())
    }

    override fun userControlDisabledPackages(): Set<String> =
        manager.getUserControlDisabledPackages(admin).toSet()

    override fun setUserControlDisabledPackages(packages: Set<String>) {
        manager.setUserControlDisabledPackages(admin, packages.toList())
    }

    override fun hasUserRestriction(restriction: String): Boolean =
        manager.getUserRestrictions(admin).getBoolean(restriction)

    override fun addUserRestriction(restriction: String) {
        manager.addUserRestriction(admin, restriction)
    }

    override fun clearUserRestriction(restriction: String) {
        manager.clearUserRestriction(admin, restriction)
    }

    override fun alwaysOnVpnPackage(): String? = manager.getAlwaysOnVpnPackage(admin)

    override fun alwaysOnVpnLockdown(): Boolean = manager.isAlwaysOnVpnLockdownEnabled(admin)

    override fun alwaysOnVpnLockdownAllowlist(): Set<String> =
        try {
            // Framework still spells the getter "Whitelist".
            manager.getAlwaysOnVpnLockdownWhitelist(admin)?.toSet() ?: emptySet()
        } catch (_: UnsupportedOperationException) {
            emptySet()
        }

    override fun setAlwaysOnVpnPackage(
        packageName: String?,
        lockdown: Boolean,
        lockdownAllowlist: Set<String>,
    ) {
        if (packageName == null) {
            manager.setAlwaysOnVpnPackage(admin, null, false)
            return
        }
        // API 29+: allowlist keeps TailSocks on the underlay under lockdown.
        manager.setAlwaysOnVpnPackage(admin, packageName, lockdown, lockdownAllowlist)
    }

    override fun isUninstallBlocked(packageName: String): Boolean =
        manager.isUninstallBlocked(admin, packageName)

    override fun setUninstallBlocked(packageName: String, blocked: Boolean) {
        manager.setUninstallBlocked(admin, packageName, blocked)
    }

    override fun isApplicationHidden(packageName: String): Boolean =
        manager.isApplicationHidden(admin, packageName)

    override fun setApplicationHidden(packageName: String, hidden: Boolean): Boolean =
        manager.setApplicationHidden(admin, packageName, hidden)

    override fun permittedInputMethods(): Set<String>? =
        manager.getPermittedInputMethods(admin)?.toSet()

    override fun setPermittedInputMethods(packageNames: Set<String>?): Boolean =
        manager.setPermittedInputMethods(admin, packageNames?.toList())

    override fun isBackupServiceEnabled(): Boolean = manager.isBackupServiceEnabled(admin)

    override fun setBackupServiceEnabled(enabled: Boolean) {
        manager.setBackupServiceEnabled(admin, enabled)
    }

    override fun keyguardDisabledFeatures(): Int = manager.getKeyguardDisabledFeatures(admin)

    override fun setKeyguardDisabledFeatures(features: Int) {
        manager.setKeyguardDisabledFeatures(admin, features)
    }

    override fun permissionGrantState(packageName: String, permission: String): Int =
        manager.getPermissionGrantState(admin, packageName, permission)

    override fun setPermissionGrantState(
        packageName: String,
        permission: String,
        grantState: Int,
    ): Boolean = manager.setPermissionGrantState(admin, packageName, permission, grantState)
}

/**
 * Apply [desired] for [levelId] on the emulator Device Owner.
 *
 * Returns without writing when this package is not Device Owner. A missing,
 * mismatched, or expired [grant] leaves every flag that would loosen as it is.
 */
fun applyCommitmentProtections(
    devicePolicy: DevicePolicyManager,
    admin: ComponentName,
    levelId: String,
    desired: HighValueProtections,
    grant: LevelEditGrant?,
    nowUnixMs: Long,
    ownRuntimePermissions: Set<String> = emptySet(),
    neverHide: Set<String> = emptySet(),
    forceSlot: Boolean = false,
): ProtectionsApplyResult {
    val lockInPackage = admin.packageName
    if (!devicePolicy.isDeviceOwnerApp(lockInPackage)) {
        return ProtectionsApplyResult.notDeviceOwner(splitScreenUnsupported(desired))
    }
    return applyHighValueProtections(
        port = DevicePolicyManagerPort(devicePolicy, admin),
        levelId = levelId,
        desired = desired,
        grant = grant,
        nowUnixMs = nowUnixMs,
        lockInPackage = lockInPackage,
        ownRuntimePermissions = ownRuntimePermissions,
        neverHide = neverHide,
        forceSlot = forceSlot,
    )
}
