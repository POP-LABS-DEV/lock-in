package chrisalexanderpop.lockin.app.protections

/**
 * The DevicePolicyManager calls the applier is allowed to make.
 * Null accessibility packages means the allow-list is not set.
 */
interface DevicePolicyPort {
    fun permittedAccessibilityPackages(): Set<String>?

    fun setPermittedAccessibilityPackages(packages: Set<String>?)

    fun userControlDisabledPackages(): Set<String>

    fun setUserControlDisabledPackages(packages: Set<String>)

    fun hasUserRestriction(restriction: String): Boolean

    fun addUserRestriction(restriction: String)

    fun clearUserRestriction(restriction: String)

    fun alwaysOnVpnPackage(): String?

    fun alwaysOnVpnLockdown(): Boolean

    /** Packages allowed to use the underlay while always-on lockdown is on. */
    fun alwaysOnVpnLockdownAllowlist(): Set<String>

    fun setAlwaysOnVpnPackage(
        packageName: String?,
        lockdown: Boolean,
        lockdownAllowlist: Set<String> = emptySet(),
    )

    fun isUninstallBlocked(packageName: String): Boolean

    fun setUninstallBlocked(packageName: String, blocked: Boolean)

    fun isApplicationHidden(packageName: String): Boolean

    fun setApplicationHidden(packageName: String, hidden: Boolean): Boolean

    fun permittedInputMethods(): Set<String>?

    fun setPermittedInputMethods(packageNames: Set<String>?): Boolean

    fun isBackupServiceEnabled(): Boolean

    fun setBackupServiceEnabled(enabled: Boolean)

    fun keyguardDisabledFeatures(): Int

    fun setKeyguardDisabledFeatures(features: Int)

    fun permissionGrantState(packageName: String, permission: String): Int

    fun setPermissionGrantState(packageName: String, permission: String, grantState: Int): Boolean
}
