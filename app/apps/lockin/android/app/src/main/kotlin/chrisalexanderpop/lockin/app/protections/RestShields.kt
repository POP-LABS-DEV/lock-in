package chrisalexanderpop.lockin.app.protections

/**
 * The device-lock flags that used to die in the bundle mapping.
 * Split screen has no safe device-policy call, so it is recorded on
 * [ProtectionsApplyResult.unsupported] and nothing is written.
 */
internal fun splitScreenUnsupported(desired: HighValueProtections): List<String> =
    if (desired.blockSplitScreen) listOf(BLOCK_SPLIT_SCREEN) else emptyList()

internal fun HighValueProtections.withRestFlagOff(flag: ProtectionFlag): HighValueProtections =
    when (flag) {
        ProtectionFlag.PREVENT_UNINSTALL -> copy(preventUninstall = false)
        ProtectionFlag.LOCK_ADB -> copy(lockAdb = false)
        ProtectionFlag.BLOCK_SAFE_BOOT -> copy(blockSafeBoot = false)
        ProtectionFlag.BLOCK_FACTORY_RESET -> copy(blockFactoryReset = false)
        ProtectionFlag.LOCK_DATE_TIME -> copy(lockDateTime = false)
        ProtectionFlag.BLOCK_USB_FILE_TRANSFER -> copy(blockUsbFileTransfer = false)
        ProtectionFlag.BLOCK_PERMISSION_REMOVAL -> copy(blockPermissionRemoval = false)
        ProtectionFlag.DISABLE_BACKUP_SERVICE -> copy(disableBackupService = false)
        ProtectionFlag.HIDDEN_APPS -> copy(hiddenAppIds = emptySet())
        ProtectionFlag.UNINSTALL_PROTECTED_APPS -> copy(uninstallProtectedAppIds = emptySet())
        ProtectionFlag.PERMITTED_INPUT_METHODS -> copy(permittedInputMethods = emptySet())
        ProtectionFlag.DISABLE_TRUST_AGENTS -> copy(disableTrustAgents = false)
        ProtectionFlag.BLOCK_USER_CREDENTIALS -> copy(blockUserCredentials = false)
        else -> this
    }

internal fun applyRestShields(
    port: DevicePolicyPort,
    desired: HighValueProtections,
    lockInPackage: String,
    ownRuntimePermissions: Set<String>,
    neverHide: Set<String>,
    loosen: (ProtectionFlag) -> RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val lockIn = lockInPackage.trim()
    applyLockInUninstall(port, desired.preventUninstall, lockIn, applied)
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.DEBUGGING_FEATURES),
        desired.lockAdb,
        ProtectionFlag.LOCK_ADB,
        loosen(ProtectionFlag.LOCK_ADB),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.SAFE_BOOT),
        desired.blockSafeBoot,
        ProtectionFlag.BLOCK_SAFE_BOOT,
        loosen(ProtectionFlag.BLOCK_SAFE_BOOT),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.FACTORY_RESET),
        desired.blockFactoryReset,
        ProtectionFlag.BLOCK_FACTORY_RESET,
        loosen(ProtectionFlag.BLOCK_FACTORY_RESET),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.CONFIG_DATE_TIME),
        desired.lockDateTime,
        ProtectionFlag.LOCK_DATE_TIME,
        loosen(ProtectionFlag.LOCK_DATE_TIME),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.USB_FILE_TRANSFER),
        desired.blockUsbFileTransfer,
        ProtectionFlag.BLOCK_USB_FILE_TRANSFER,
        loosen(ProtectionFlag.BLOCK_USB_FILE_TRANSFER),
        applied,
        refused,
    )
    applyPermissionLock(port, desired.blockPermissionRemoval, lockIn, ownRuntimePermissions, applied)
    applyBackup(port, desired.disableBackupService, applied)
    applyHidden(port, desired.hiddenAppIds, lockIn, neverHide, applied)
    applyExtraUninstall(port, desired.uninstallProtectedAppIds, applied)
    applyKeyboards(port, desired.permittedInputMethods, loosen(ProtectionFlag.PERMITTED_INPUT_METHODS), applied, refused)
    applyTrustAgents(port, desired.disableTrustAgents, loosen(ProtectionFlag.DISABLE_TRUST_AGENTS), applied, refused)
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.CONFIG_CREDENTIALS),
        desired.blockUserCredentials,
        ProtectionFlag.BLOCK_USER_CREDENTIALS,
        loosen(ProtectionFlag.BLOCK_USER_CREDENTIALS),
        applied,
        refused,
    )
}

private fun applyLockInUninstall(
    port: DevicePolicyPort,
    desiredOn: Boolean,
    lockIn: String,
    applied: MutableList<ProtectionFlag>,
) {
    if (!desiredOn || lockIn.isEmpty()) return
    if (port.isUninstallBlocked(lockIn)) return
    port.setUninstallBlocked(lockIn, true)
    if (!port.isUninstallBlocked(lockIn)) return
    applied += ProtectionFlag.PREVENT_UNINSTALL
}

private fun applyPermissionLock(
    port: DevicePolicyPort,
    desiredOn: Boolean,
    lockIn: String,
    permissions: Set<String>,
    applied: MutableList<ProtectionFlag>,
) {
    if (!desiredOn || lockIn.isEmpty() || permissions.isEmpty()) return
    var changed = false
    for (permission in permissions) {
        if (port.permissionGrantState(lockIn, permission) == PermissionGrantStates.GRANTED) continue
        val granted = port.setPermissionGrantState(lockIn, permission, PermissionGrantStates.GRANTED)
        if (!granted) return
        changed = true
    }
    if (changed) applied += ProtectionFlag.BLOCK_PERMISSION_REMOVAL
}

private fun applyBackup(
    port: DevicePolicyPort,
    desiredOn: Boolean,
    applied: MutableList<ProtectionFlag>,
) {
    if (!desiredOn || !port.isBackupServiceEnabled()) return
    port.setBackupServiceEnabled(false)
    if (port.isBackupServiceEnabled()) return
    applied += ProtectionFlag.DISABLE_BACKUP_SERVICE
}

private fun applyHidden(
    port: DevicePolicyPort,
    ids: Set<String>,
    lockIn: String,
    neverHide: Set<String>,
    applied: MutableList<ProtectionFlag>,
) {
    val skip = buildSet {
        addAll(neverHide)
        if (lockIn.isNotEmpty()) add(lockIn)
    }
    val wanted = packageIds(ids).filter { it !in skip }
    if (wanted.isEmpty()) return
    var changed = false
    for (id in wanted) {
        if (port.isApplicationHidden(id)) continue
        if (!port.setApplicationHidden(id, true)) return
        changed = true
    }
    if (changed) applied += ProtectionFlag.HIDDEN_APPS
}

private fun applyExtraUninstall(
    port: DevicePolicyPort,
    ids: Set<String>,
    applied: MutableList<ProtectionFlag>,
) {
    val wanted = packageIds(ids)
    if (wanted.isEmpty()) return
    var changed = false
    for (id in wanted) {
        if (port.isUninstallBlocked(id)) continue
        port.setUninstallBlocked(id, true)
        if (!port.isUninstallBlocked(id)) return
        changed = true
    }
    if (changed) applied += ProtectionFlag.UNINSTALL_PROTECTED_APPS
}

private fun applyKeyboards(
    port: DevicePolicyPort,
    packages: Set<String>,
    loosenReason: RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val wanted = packageIds(packages).toSet()
    val current = port.permittedInputMethods()
    if (wanted.isEmpty()) {
        if (current == null) return
        if (loosenReason != null) {
            refused += RefusedFlag(ProtectionFlag.PERMITTED_INPUT_METHODS, loosenReason)
            return
        }
        if (!port.setPermittedInputMethods(null)) return
        applied += ProtectionFlag.PERMITTED_INPUT_METHODS
        return
    }
    if (current == null) {
        if (!port.setPermittedInputMethods(wanted)) return
        applied += ProtectionFlag.PERMITTED_INPUT_METHODS
        return
    }
    val additions = wanted - current
    val kept = if (loosenReason == null) wanted else current intersect wanted
    if (loosenReason != null && additions.isNotEmpty()) {
        refused += RefusedFlag(ProtectionFlag.PERMITTED_INPUT_METHODS, loosenReason)
    }
    if (kept.isEmpty() || kept == current) return
    if (!port.setPermittedInputMethods(kept)) return
    applied += ProtectionFlag.PERMITTED_INPUT_METHODS
}

private fun applyTrustAgents(
    port: DevicePolicyPort,
    desiredOn: Boolean,
    loosenReason: RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val mask = port.keyguardDisabledFeatures()
    val bit = KeyguardFeatureBits.DISABLE_TRUST_AGENTS
    val held = (mask and bit) != 0
    if (desiredOn) {
        if (held) return
        port.setKeyguardDisabledFeatures(mask or bit)
        applied += ProtectionFlag.DISABLE_TRUST_AGENTS
        return
    }
    if (!held) return
    if (loosenReason != null) {
        refused += RefusedFlag(ProtectionFlag.DISABLE_TRUST_AGENTS, loosenReason)
        return
    }
    port.setKeyguardDisabledFeatures(mask and bit.inv())
    applied += ProtectionFlag.DISABLE_TRUST_AGENTS
}

private fun packageIds(ids: Set<String>): List<String> =
    ids.map { it.trim() }.filter { it.isNotEmpty() }.distinct()
