package chrisalexanderpop.lockin.app.wiring

import dev.lockin.enforcer.BundledLevel
import chrisalexanderpop.lockin.app.protections.HighValueProtections

fun BundledLevel.toHighValueProtections(): HighValueProtections =
    HighValueProtections(
        restrictAccessibility = guardSettings,
        extraAccessibilityPackages = extraAccessibilityPackages,
        blockUserControl = blockUserControl,
        freezeInstalls = freezeInstalls,
        blockWorkProfile = blockWorkProfile,
        blockCloneProfile = blockCloneProfile,
        blockPrivateSpace = blockPrivateSpace,
        blockAddUser = blockAddUser,
        requireVpn = requireVpn,
        lockPrivateDns = lockPrivateDns,
        preventUninstall = preventUninstall,
        lockAdb = lockAdb,
        blockSafeBoot = blockSafeBoot,
        blockFactoryReset = blockFactoryReset,
        lockDateTime = lockDateTime,
        blockUsbFileTransfer = blockUsbFileTransfer,
        blockPermissionRemoval = blockPermissionRemoval,
        disableBackupService = disableBackupService,
        hiddenAppIds = hiddenAppIds,
        uninstallProtectedAppIds = uninstallProtectedAppIds,
        permittedInputMethods = permittedInputMethods,
        blockSplitScreen = blockSplitScreen,
        disableTrustAgents = disableTrustAgents,
        blockUserCredentials = blockUserCredentials,
    )
