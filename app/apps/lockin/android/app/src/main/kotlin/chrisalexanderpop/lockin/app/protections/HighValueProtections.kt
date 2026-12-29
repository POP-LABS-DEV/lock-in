package chrisalexanderpop.lockin.app.protections

/**
 * The high-value [commitment.v1.AndroidProtections] fields this applier owns.
 * Screen patterns that reach these settings live in the phone UI extension.
 *
 * [restrictAccessibility] false clears the accessibility allow-list. While it
 * is true, Lock-In is always permitted and [extraAccessibilityPackages] are
 * the only other packages. Those strings are package names.
 */
data class HighValueProtections(
    val restrictAccessibility: Boolean = false,
    val extraAccessibilityPackages: Set<String> = emptySet(),
    val blockUserControl: Boolean = false,
    val freezeInstalls: Boolean = false,
    val blockWorkProfile: Boolean = false,
    val blockCloneProfile: Boolean = false,
    val blockPrivateSpace: Boolean = false,
    val blockAddUser: Boolean = false,
    val requireVpn: Boolean = false,
    val lockPrivateDns: Boolean = false,
    val preventUninstall: Boolean = false,
    val lockAdb: Boolean = false,
    val blockSafeBoot: Boolean = false,
    val blockFactoryReset: Boolean = false,
    val lockDateTime: Boolean = false,
    val blockUsbFileTransfer: Boolean = false,
    val blockPermissionRemoval: Boolean = false,
    val disableBackupService: Boolean = false,
    val hiddenAppIds: Set<String> = emptySet(),
    val uninstallProtectedAppIds: Set<String> = emptySet(),
    val permittedInputMethods: Set<String> = emptySet(),
    val blockSplitScreen: Boolean = false,
    val disableTrustAgents: Boolean = false,
    val blockUserCredentials: Boolean = false,
)

/**
 * A [commitment.v1.LevelEditGrant] plus the window from its parent Grant.
 * Tightening never needs one. Loosening needs one whose [levelId] is the
 * level being applied and whose window contains now.
 */
data class LevelEditGrant(
    val levelId: String,
    val startsAtUnixMs: Long,
    val endsAtUnixMs: Long,
    val reason: String = "",
)

enum class ProtectionFlag {
    PERMITTED_ACCESSIBILITY,
    BLOCK_USER_CONTROL,
    FREEZE_INSTALLS,
    BLOCK_WORK_PROFILE,
    BLOCK_CLONE_PROFILE,
    BLOCK_PRIVATE_SPACE,
    BLOCK_ADD_USER,
    REQUIRE_VPN,
    LOCK_PRIVATE_DNS,
    PREVENT_UNINSTALL,
    LOCK_ADB,
    BLOCK_SAFE_BOOT,
    BLOCK_FACTORY_RESET,
    LOCK_DATE_TIME,
    BLOCK_USB_FILE_TRANSFER,
    BLOCK_PERMISSION_REMOVAL,
    DISABLE_BACKUP_SERVICE,
    HIDDEN_APPS,
    UNINSTALL_PROTECTED_APPS,
    PERMITTED_INPUT_METHODS,
    DISABLE_TRUST_AGENTS,
    BLOCK_USER_CREDENTIALS,
}

enum class RefuseReason {
    MISSING_GRANT,
    GRANT_LEVEL,
    GRANT_WINDOW,
    NOT_DEVICE_OWNER,
}

data class RefusedFlag(
    val flag: ProtectionFlag,
    val reason: RefuseReason,
)

data class ProtectionsApplyResult(
    val applied: List<ProtectionFlag>,
    val refused: List<RefusedFlag>,
    val deviceOwner: Boolean,
    val unsupported: List<String> = emptyList(),
) {
    companion object {
        fun notDeviceOwner(unsupported: List<String> = emptyList()): ProtectionsApplyResult =
            ProtectionsApplyResult(
                applied = emptyList(),
                refused = ProtectionFlag.entries.map { RefusedFlag(it, RefuseReason.NOT_DEVICE_OWNER) },
                deviceOwner = false,
                unsupported = unsupported,
            )
    }
}

/** Reported when a level asks for split screen and nothing is written. */
const val BLOCK_SPLIT_SCREEN = "block_split_screen"

object KeyguardFeatureBits {
    const val DISABLE_TRUST_AGENTS = 16
}

object PermissionGrantStates {
    const val GRANTED = 1
}

object UserRestrictionKeys {
    const val INSTALL_APPS = "no_install_apps"
    const val INSTALL_UNKNOWN_SOURCES = "no_install_unknown_sources"
    const val INSTALL_UNKNOWN_SOURCES_GLOBALLY = "no_install_unknown_sources_globally"
    const val ADD_MANAGED_PROFILE = "no_add_managed_profile"
    const val ADD_CLONE_PROFILE = "no_add_clone_profile"
    const val ADD_PRIVATE_PROFILE = "no_add_private_profile"
    const val ADD_USER = "no_add_user"
    const val CONFIG_VPN = "no_config_vpn"
    const val CONFIG_PRIVATE_DNS = "no_config_private_dns"
    const val CONFIG_ACCESSIBILITY = "no_config_accessibility"
    const val SAFE_BOOT = "no_safe_boot"
    const val USB_FILE_TRANSFER = "no_usb_file_transfer"
    const val MODIFY_ACCOUNTS = "no_modify_accounts"
    const val DEBUGGING_FEATURES = "no_debugging_features"
    const val FACTORY_RESET = "no_factory_reset"
    const val CONFIG_DATE_TIME = "no_config_date_time"
    const val CONFIG_CREDENTIALS = "no_config_credentials"

    val freezeInstalls: Set<String> = setOf(
        INSTALL_APPS,
        INSTALL_UNKNOWN_SOURCES,
        INSTALL_UNKNOWN_SOURCES_GLOBALLY,
    )
}
