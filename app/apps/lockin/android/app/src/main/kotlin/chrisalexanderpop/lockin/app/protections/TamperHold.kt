package chrisalexanderpop.lockin.app.protections

/**
 * Device Owner user restrictions for tamper escapes that are not part of
 * [HighValueProtections]. Holding one is instant. Releasing one is a level
 * edit and needs a live [LevelEditGrant].
 */
enum class TamperHold {
    SAFE_BOOT,
    USB_FILE_TRANSFER,
    MODIFY_ACCOUNTS,
    DEBUGGING,
}

fun tamperRestriction(hold: TamperHold): String = when (hold) {
    TamperHold.SAFE_BOOT -> UserRestrictionKeys.SAFE_BOOT
    TamperHold.USB_FILE_TRANSFER -> UserRestrictionKeys.USB_FILE_TRANSFER
    TamperHold.MODIFY_ACCOUNTS -> UserRestrictionKeys.MODIFY_ACCOUNTS
    TamperHold.DEBUGGING -> UserRestrictionKeys.DEBUGGING_FEATURES
}

fun tamperHoldNamed(name: String): TamperHold? = when (name) {
    "safe-boot" -> TamperHold.SAFE_BOOT
    "usb-file-transfer" -> TamperHold.USB_FILE_TRANSFER
    "modify-accounts" -> TamperHold.MODIFY_ACCOUNTS
    "debugging" -> TamperHold.DEBUGGING
    else -> null
}

data class TamperHoldResult(
    val restriction: String,
    val held: Boolean,
    val changed: Boolean,
    val refused: RefuseReason?,
    val deviceOwner: Boolean,
)

fun applyTamperHold(
    port: DevicePolicyPort,
    hold: TamperHold,
    enabled: Boolean,
    grant: LevelEditGrant?,
    levelId: String,
    nowUnixMs: Long,
    isDeviceOwner: Boolean = true,
): TamperHoldResult {
    val key = tamperRestriction(hold)
    if (!isDeviceOwner) {
        return TamperHoldResult(
            restriction = key,
            held = false,
            changed = false,
            refused = RefuseReason.NOT_DEVICE_OWNER,
            deviceOwner = false,
        )
    }
    val active = port.hasUserRestriction(key)
    if (enabled) {
        if (active) {
            return TamperHoldResult(key, held = true, changed = false, refused = null, deviceOwner = true)
        }
        port.addUserRestriction(key)
        return TamperHoldResult(key, held = true, changed = true, refused = null, deviceOwner = true)
    }
    if (!active) {
        return TamperHoldResult(key, held = false, changed = false, refused = null, deviceOwner = true)
    }
    val reason = grantRefusal(grant, levelId, nowUnixMs)
    if (reason != null) {
        return TamperHoldResult(key, held = true, changed = false, refused = reason, deviceOwner = true)
    }
    port.clearUserRestriction(key)
    return TamperHoldResult(key, held = false, changed = true, refused = null, deviceOwner = true)
}

fun tamperProbeLine(op: String, name: String, result: TamperHoldResult): String {
    val refused = result.refused?.name ?: "none"
    return "op=$op hold=$name restriction=${result.restriction} held=${result.held} " +
        "changed=${result.changed} refused=$refused"
}
