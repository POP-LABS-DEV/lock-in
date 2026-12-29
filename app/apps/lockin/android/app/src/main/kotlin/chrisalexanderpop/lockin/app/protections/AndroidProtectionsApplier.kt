package chrisalexanderpop.lockin.app.protections

/**
 * Applies the high-value Device Owner flags for one commitment level.
 *
 * Turning a flag on is instant. Turning one off, or adding an accessibility
 * package, needs a live [LevelEditGrant] for [levelId]. This never calls
 * `dpm set-device-owner`. When [isDeviceOwner] is false the port is not touched.
 */
fun applyHighValueProtections(
    port: DevicePolicyPort,
    levelId: String,
    desired: HighValueProtections,
    grant: LevelEditGrant?,
    nowUnixMs: Long,
    lockInPackage: String,
    isDeviceOwner: Boolean = true,
    ownRuntimePermissions: Set<String> = emptySet(),
    neverHide: Set<String> = emptySet(),
    forceSlot: Boolean = false,
): ProtectionsApplyResult {
    val unsupported = splitScreenUnsupported(desired)
    if (!isDeviceOwner) return ProtectionsApplyResult.notDeviceOwner(unsupported)

    val leased = leasedOffFlag(grant, levelId, nowUnixMs)
    val effective = if (leased == null) desired else desired.withFlagOff(leased)
    val applied = mutableListOf<ProtectionFlag>()
    val refused = mutableListOf<RefusedFlag>()

    fun loosen(flag: ProtectionFlag) = loosenReasonFor(flag, grant, levelId, nowUnixMs)

    applyAccessibility(
        port,
        effective,
        lockInPackage,
        loosen(ProtectionFlag.PERMITTED_ACCESSIBILITY),
        applied,
        refused,
    )
    // no_config_accessibility blocks the settings page for every service. Lock-In
    // restores its own service instead, and drops the restriction if an older build set it.
    if (port.hasUserRestriction(UserRestrictionKeys.CONFIG_ACCESSIBILITY)) {
        port.clearUserRestriction(UserRestrictionKeys.CONFIG_ACCESSIBILITY)
    }
    applyUserControl(
        port,
        effective.blockUserControl,
        lockInPackage,
        loosen(ProtectionFlag.BLOCK_USER_CONTROL),
        applied,
        refused,
    )
    // Own-package update window clears no_install_* so Lock-In can sideload
    // an update. Treat freeze as off for this apply so a reapply mid-window
    // does not put the keys back before adb install finishes.
    synchronized(OwnPackageUpdateWindow) {
        val ownUpdateOpen = OwnPackageUpdateWindow.isOpen(nowUnixMs)
        applyRestrictions(
            port,
            UserRestrictionKeys.freezeInstalls,
            effective.freezeInstalls && !ownUpdateOpen,
            ProtectionFlag.FREEZE_INSTALLS,
            if (ownUpdateOpen) null else loosen(ProtectionFlag.FREEZE_INSTALLS),
            applied,
            refused,
        )
    }
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.ADD_MANAGED_PROFILE),
        effective.blockWorkProfile,
        ProtectionFlag.BLOCK_WORK_PROFILE,
        loosen(ProtectionFlag.BLOCK_WORK_PROFILE),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.ADD_CLONE_PROFILE),
        effective.blockCloneProfile,
        ProtectionFlag.BLOCK_CLONE_PROFILE,
        loosen(ProtectionFlag.BLOCK_CLONE_PROFILE),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.ADD_PRIVATE_PROFILE),
        effective.blockPrivateSpace,
        ProtectionFlag.BLOCK_PRIVATE_SPACE,
        loosen(ProtectionFlag.BLOCK_PRIVATE_SPACE),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.ADD_USER),
        effective.blockAddUser,
        ProtectionFlag.BLOCK_ADD_USER,
        loosen(ProtectionFlag.BLOCK_ADD_USER),
        applied,
        refused,
    )
    applyVpnSlot(
        port,
        effective.requireVpn,
        forceSlot,
        lockInPackage,
        loosen(ProtectionFlag.REQUIRE_VPN),
        applied,
        refused,
    )
    applyRestrictions(
        port,
        setOf(UserRestrictionKeys.CONFIG_PRIVATE_DNS),
        effective.lockPrivateDns,
        ProtectionFlag.LOCK_PRIVATE_DNS,
        loosen(ProtectionFlag.LOCK_PRIVATE_DNS),
        applied,
        refused,
    )
    applyRestShields(
        port = port,
        desired = effective,
        lockInPackage = lockInPackage,
        ownRuntimePermissions = ownRuntimePermissions,
        neverHide = neverHide,
        loosen = { flag -> loosen(flag) },
        applied = applied,
        refused = refused,
    )

    return ProtectionsApplyResult(applied, refused, deviceOwner = true, unsupported = unsupported)
}

/**
 * Drops the shields this applier set. The unlock barrier already authorized
 * leaving the level, so this takes no [LevelEditGrant]. Not device owner
 * writes nothing. Restrictions, packages, and a VPN slot this applier does
 * not own stay. [keepVpnSlot] leaves Lock-In's always-on package in place.
 */
fun clearAppliedProtections(
    port: DevicePolicyPort,
    lockInPackage: String,
    isDeviceOwner: Boolean = true,
    keepVpnSlot: Boolean = false,
): ProtectionsApplyResult {
    if (!isDeviceOwner) return ProtectionsApplyResult.notDeviceOwner()

    val applied = mutableListOf<ProtectionFlag>()
    val lockIn = lockInPackage.trim()

    if (port.permittedAccessibilityPackages() != null) {
        port.setPermittedAccessibilityPackages(null)
        applied += ProtectionFlag.PERMITTED_ACCESSIBILITY
    }
    if (port.hasUserRestriction(UserRestrictionKeys.CONFIG_ACCESSIBILITY)) {
        port.clearUserRestriction(UserRestrictionKeys.CONFIG_ACCESSIBILITY)
    }
    if (lockIn.isNotEmpty()) {
        val current = port.userControlDisabledPackages()
        if (lockIn in current) {
            port.setUserControlDisabledPackages(current - lockIn)
            applied += ProtectionFlag.BLOCK_USER_CONTROL
        }
    }
    clearOwned(
        port,
        UserRestrictionKeys.freezeInstalls,
        ProtectionFlag.FREEZE_INSTALLS,
        applied,
    )
    clearOwned(
        port,
        setOf(UserRestrictionKeys.ADD_MANAGED_PROFILE),
        ProtectionFlag.BLOCK_WORK_PROFILE,
        applied,
    )
    clearOwned(
        port,
        setOf(UserRestrictionKeys.ADD_CLONE_PROFILE),
        ProtectionFlag.BLOCK_CLONE_PROFILE,
        applied,
    )
    clearOwned(
        port,
        setOf(UserRestrictionKeys.ADD_PRIVATE_PROFILE),
        ProtectionFlag.BLOCK_PRIVATE_SPACE,
        applied,
    )
    clearOwned(
        port,
        setOf(UserRestrictionKeys.ADD_USER),
        ProtectionFlag.BLOCK_ADD_USER,
        applied,
    )
    clearOwned(
        port,
        setOf(UserRestrictionKeys.CONFIG_PRIVATE_DNS),
        ProtectionFlag.LOCK_PRIVATE_DNS,
        applied,
    )
    if (!keepVpnSlot && lockIn.isNotEmpty() && port.alwaysOnVpnPackage() == lockIn) {
        port.setAlwaysOnVpnPackage(null, false)
        if (port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)) {
            port.clearUserRestriction(UserRestrictionKeys.CONFIG_VPN)
        }
        applied += ProtectionFlag.REQUIRE_VPN
    }

    return ProtectionsApplyResult(applied, emptyList(), deviceOwner = true)
}

private fun clearOwned(
    port: DevicePolicyPort,
    keys: Set<String>,
    flag: ProtectionFlag,
    applied: MutableList<ProtectionFlag>,
) {
    val active = keys.filter { port.hasUserRestriction(it) }
    if (active.isEmpty()) return
    active.forEach(port::clearUserRestriction)
    applied += flag
}

/**
 * A live grant whose [LevelEditGrant.reason] is one flag name loosens that
 * flag even when the stored level still wants it. An empty reason does not
 * pick a flag: the caller decides what is desired-off.
 */
private fun leasedOffFlag(
    grant: LevelEditGrant?,
    levelId: String,
    nowUnixMs: Long,
): ProtectionFlag? {
    if (grant == null || grant.reason.isEmpty()) return null
    val flag = ProtectionFlag.entries.firstOrNull { it.name == grant.reason } ?: return null
    if (grantRefusal(grant, levelId, nowUnixMs) != null) return null
    return flag
}

/**
 * Empty reason covers whatever the caller marked desired-off. A named reason
 * covers that flag only. Anything else stays refused.
 */
private fun loosenReasonFor(
    flag: ProtectionFlag,
    grant: LevelEditGrant?,
    levelId: String,
    nowUnixMs: Long,
): RefuseReason? {
    val refusal = grantRefusal(grant, levelId, nowUnixMs)
    if (refusal != null) return refusal
    val reason = grant?.reason.orEmpty()
    if (reason.isEmpty() || reason == flag.name) return null
    return RefuseReason.MISSING_GRANT
}

private fun HighValueProtections.withFlagOff(flag: ProtectionFlag): HighValueProtections =
    when (flag) {
        ProtectionFlag.PERMITTED_ACCESSIBILITY -> copy(restrictAccessibility = false)
        ProtectionFlag.BLOCK_USER_CONTROL -> copy(blockUserControl = false)
        ProtectionFlag.FREEZE_INSTALLS -> copy(freezeInstalls = false)
        ProtectionFlag.BLOCK_WORK_PROFILE -> copy(blockWorkProfile = false)
        ProtectionFlag.BLOCK_CLONE_PROFILE -> copy(blockCloneProfile = false)
        ProtectionFlag.BLOCK_PRIVATE_SPACE -> copy(blockPrivateSpace = false)
        ProtectionFlag.BLOCK_ADD_USER -> copy(blockAddUser = false)
        ProtectionFlag.REQUIRE_VPN -> copy(requireVpn = false)
        ProtectionFlag.LOCK_PRIVATE_DNS -> copy(lockPrivateDns = false)
        else -> withRestFlagOff(flag)
    }

internal fun grantRefusal(
    grant: LevelEditGrant?,
    levelId: String,
    nowUnixMs: Long,
): RefuseReason? {
    if (grant == null) return RefuseReason.MISSING_GRANT
    if (levelId.isEmpty() || grant.levelId != levelId) return RefuseReason.GRANT_LEVEL
    if (nowUnixMs < grant.startsAtUnixMs || nowUnixMs >= grant.endsAtUnixMs) {
        return RefuseReason.GRANT_WINDOW
    }
    return null
}

private fun applyAccessibility(
    port: DevicePolicyPort,
    desired: HighValueProtections,
    lockInPackage: String,
    loosenReason: RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val current = port.permittedAccessibilityPackages()
    if (!desired.restrictAccessibility) {
        if (current == null) return
        if (loosenReason != null) {
            refused += RefusedFlag(ProtectionFlag.PERMITTED_ACCESSIBILITY, loosenReason)
            return
        }
        port.setPermittedAccessibilityPackages(null)
        applied += ProtectionFlag.PERMITTED_ACCESSIBILITY
        return
    }

    val lockIn = lockInPackage.trim()
    val wantedExtras = desired.extraAccessibilityPackages
        .map { it.trim() }
        .filter { it.isNotEmpty() && it != lockIn }
        .toSet()
    if (current == null) {
        val next = if (lockIn.isEmpty()) wantedExtras else wantedExtras + lockIn
        if (next.isEmpty()) return
        port.setPermittedAccessibilityPackages(next)
        applied += ProtectionFlag.PERMITTED_ACCESSIBILITY
        return
    }

    val currentExtras = current - lockIn
    val additions = wantedExtras - currentExtras
    val kept = if (loosenReason == null) wantedExtras else currentExtras intersect wantedExtras
    if (loosenReason != null && additions.isNotEmpty()) {
        refused += RefusedFlag(ProtectionFlag.PERMITTED_ACCESSIBILITY, loosenReason)
    }
    val next = if (lockIn.isEmpty()) kept else kept + lockIn
    if (next.isEmpty() || next == current) return
    port.setPermittedAccessibilityPackages(next)
    applied += ProtectionFlag.PERMITTED_ACCESSIBILITY
}

private fun applyUserControl(
    port: DevicePolicyPort,
    desiredOn: Boolean,
    lockInPackage: String,
    loosenReason: RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val lockIn = lockInPackage.trim()
    if (lockIn.isEmpty()) return
    val current = port.userControlDisabledPackages()
    val held = lockIn in current
    if (desiredOn) {
        if (held) return
        port.setUserControlDisabledPackages(current + lockIn)
        applied += ProtectionFlag.BLOCK_USER_CONTROL
        return
    }
    if (!held) return
    if (loosenReason != null) {
        refused += RefusedFlag(ProtectionFlag.BLOCK_USER_CONTROL, loosenReason)
        return
    }
    port.setUserControlDisabledPackages(current - lockIn)
    applied += ProtectionFlag.BLOCK_USER_CONTROL
}

internal fun applyRestrictions(
    port: DevicePolicyPort,
    keys: Set<String>,
    desiredOn: Boolean,
    flag: ProtectionFlag,
    loosenReason: RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val active = keys.filter { port.hasUserRestriction(it) }.toSet()
    if (desiredOn) {
        val missing = keys - active
        if (missing.isEmpty()) return
        missing.forEach(port::addUserRestriction)
        applied += flag
        return
    }
    if (active.isEmpty()) return
    if (loosenReason != null) {
        refused += RefusedFlag(flag, loosenReason)
        return
    }
    active.forEach(port::clearUserRestriction)
    applied += flag
}

internal fun releaseOwnVpnSlot(port: DevicePolicyPort, lockInPackage: String): Boolean {
    val lockIn = lockInPackage.trim()
    if (lockIn.isEmpty() || port.alwaysOnVpnPackage() != lockIn) return false
    port.setAlwaysOnVpnPackage(null, false)
    if (port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)) {
        port.clearUserRestriction(UserRestrictionKeys.CONFIG_VPN)
    }
    return true
}

private fun applyVpnSlot(
    port: DevicePolicyPort,
    desiredOn: Boolean,
    forceSlot: Boolean,
    lockInPackage: String,
    loosenReason: RefuseReason?,
    applied: MutableList<ProtectionFlag>,
    refused: MutableList<RefusedFlag>,
) {
    val lockIn = lockInPackage.trim()
    if (lockIn.isEmpty()) return
    if (!forceSlot) {
        releaseOwnVpnSlot(port, lockIn)
        return
    }
    if (desiredOn) {
        if (port.lockInVpnSlotHeld(lockIn)) return
        port.setLockInAlwaysOnVpn(lockIn)
        if (!port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)) {
            port.addUserRestriction(UserRestrictionKeys.CONFIG_VPN)
        }
        applied += ProtectionFlag.REQUIRE_VPN
        return
    }
    if (!vpnConfigured(port)) return
    if (loosenReason != null) {
        refused += RefusedFlag(ProtectionFlag.REQUIRE_VPN, loosenReason)
        return
    }
    port.setAlwaysOnVpnPackage(null, false)
    if (port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)) {
        port.clearUserRestriction(UserRestrictionKeys.CONFIG_VPN)
    }
    applied += ProtectionFlag.REQUIRE_VPN
}

private fun vpnConfigured(port: DevicePolicyPort): Boolean =
    !port.alwaysOnVpnPackage().isNullOrEmpty() ||
        port.alwaysOnVpnLockdown() ||
        port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)
