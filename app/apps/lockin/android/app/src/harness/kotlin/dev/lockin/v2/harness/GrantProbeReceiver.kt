package dev.lockin.v2.harness

import android.app.admin.DevicePolicyManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.util.Log
import chrisalexanderpop.lockin.app.protections.DevicePolicyManagerPort
import chrisalexanderpop.lockin.app.protections.DevicePolicyPort
import chrisalexanderpop.lockin.app.protections.HighValueProtections
import chrisalexanderpop.lockin.app.protections.KeyguardFeatureBits
import chrisalexanderpop.lockin.app.protections.LevelEditGrant
import chrisalexanderpop.lockin.app.protections.ProtectionFlag
import chrisalexanderpop.lockin.app.protections.ProtectionsApplyResult
import chrisalexanderpop.lockin.app.protections.UserRestrictionKeys
import chrisalexanderpop.lockin.app.protections.applyHighValueProtections

/**
 * Shell broadcasts a loosen or tighten of freeze-installs.
 * Other desired flags stay as the device-policy port currently has them.
 * This receiver is in the harness flavor only.
 */
class GrantProbeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_PROBE) return
        val direction = intent.getStringExtra(EXTRA_DIRECTION) ?: return
        val grantKind = intent.getStringExtra(EXTRA_GRANT) ?: return
        if (direction != DIRECTION_LOOSEN && direction != DIRECTION_TIGHTEN) return
        if (grantKind != GRANT_NONE && grantKind != GRANT_WRONG_LEVEL && grantKind != GRANT_LIVE) return

        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return
        val admin = ComponentName(context, HarnessDeviceAdminReceiver::class.java)
        val port = DevicePolicyManagerPort(manager, admin)
        val owner = manager.isDeviceOwnerApp(context.packageName)
        val held = if (owner) heldProtections(port, context.packageName) else HighValueProtections()
        val desired = when (direction) {
            DIRECTION_LOOSEN -> held.copy(freezeInstalls = false)
            else -> held.copy(freezeInstalls = true)
        }
        val now = System.currentTimeMillis()
        val grant = when (grantKind) {
            GRANT_NONE -> null
            GRANT_WRONG_LEVEL -> LevelEditGrant(OTHER_LEVEL_ID, now - WINDOW_MS, now + WINDOW_MS)
            else -> LevelEditGrant(LEVEL_ID, now - WINDOW_MS, now + WINDOW_MS)
        }
        val result = applyHighValueProtections(
            port = port,
            levelId = LEVEL_ID,
            desired = desired,
            grant = grant,
            nowUnixMs = now,
            lockInPackage = context.packageName,
            isDeviceOwner = owner,
            forceSlot = true,
        )
        val addedFreezeInstalls = desired.freezeInstalls &&
            result.applied.contains(ProtectionFlag.FREEZE_INSTALLS)
        Log.i(TAG, probeLine(direction, result, addedFreezeInstalls))
    }

    companion object {
        const val ACTION_PROBE = "dev.lockin.v2.harness.PROBE_GRANT"
        const val EXTRA_DIRECTION = "direction"
        const val EXTRA_GRANT = "grant"
        private const val TAG = "LockinGrantProbe"
        private const val DIRECTION_LOOSEN = "loosen"
        private const val DIRECTION_TIGHTEN = "tighten"
        private const val GRANT_NONE = "none"
        private const val GRANT_WRONG_LEVEL = "wrong-level"
        private const val GRANT_LIVE = "live"
        private const val LEVEL_ID = "device-lock"
        private const val OTHER_LEVEL_ID = "other"
        private const val WINDOW_MS = 60_000L
    }
}

private fun heldProtections(port: DevicePolicyPort, lockInPackage: String): HighValueProtections {
    val permitted = port.permittedAccessibilityPackages()
    return HighValueProtections(
        restrictAccessibility = permitted != null,
        extraAccessibilityPackages = permitted.orEmpty() - lockInPackage,
        blockUserControl = lockInPackage in port.userControlDisabledPackages(),
        freezeInstalls = UserRestrictionKeys.freezeInstalls.any { port.hasUserRestriction(it) },
        blockWorkProfile = port.hasUserRestriction(UserRestrictionKeys.ADD_MANAGED_PROFILE),
        blockCloneProfile = port.hasUserRestriction(UserRestrictionKeys.ADD_CLONE_PROFILE),
        blockPrivateSpace = port.hasUserRestriction(UserRestrictionKeys.ADD_PRIVATE_PROFILE),
        blockAddUser = port.hasUserRestriction(UserRestrictionKeys.ADD_USER),
        requireVpn = port.alwaysOnVpnPackage() == lockInPackage &&
            port.alwaysOnVpnLockdown() &&
            port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN),
        lockAdb = port.hasUserRestriction(UserRestrictionKeys.DEBUGGING_FEATURES),
        blockSafeBoot = port.hasUserRestriction(UserRestrictionKeys.SAFE_BOOT),
        blockFactoryReset = port.hasUserRestriction(UserRestrictionKeys.FACTORY_RESET),
        lockDateTime = port.hasUserRestriction(UserRestrictionKeys.CONFIG_DATE_TIME),
        blockUsbFileTransfer = port.hasUserRestriction(UserRestrictionKeys.USB_FILE_TRANSFER),
        blockUserCredentials = port.hasUserRestriction(UserRestrictionKeys.CONFIG_CREDENTIALS),
        permittedInputMethods = port.permittedInputMethods().orEmpty(),
        disableTrustAgents =
            (port.keyguardDisabledFeatures() and KeyguardFeatureBits.DISABLE_TRUST_AGENTS) != 0,
    )
}

private fun probeLine(
    direction: String,
    result: ProtectionsApplyResult,
    addedFreezeInstalls: Boolean,
): String {
    val refused = result.refused.joinToString(" ") { "${it.flag.name}:${it.reason.name}" }
    val applied = if (addedFreezeInstalls) "applied=FREEZE_INSTALLS" else ""
    return listOf(direction, refused, applied).filter { it.isNotEmpty() }.joinToString(" ")
}
