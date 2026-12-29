package chrisalexanderpop.lockin.app.protections

import android.app.admin.DevicePolicyManager

fun interface OwnerClear {
    fun clearDeviceOwnerApp(packageName: String)
}

/** Calls [DevicePolicyManager.clearDeviceOwnerApp]. Not part of [DevicePolicyPort]. */
class DeviceOwnerClear(
    private val manager: DevicePolicyManager,
) : OwnerClear {
    override fun clearDeviceOwnerApp(packageName: String) {
        manager.clearDeviceOwnerApp(packageName)
    }
}

/**
 * Removes device owner only when [fire] is true and this package is the owner.
 * A fire with no owner clears the pending record and does not start setup.
 * Returns true when [OwnerClear.clearDeviceOwnerApp] ran.
 */
@Suppress("UNUSED_PARAMETER")
fun settleDecommission(
    fire: Boolean,
    isDeviceOwner: Boolean,
    packageName: String,
    owner: OwnerClear,
    clearPending: () -> Unit,
    startSetup: () -> Unit,
): Boolean {
    if (!fire) return false
    if (!isDeviceOwner) {
        clearPending()
        return false
    }
    owner.clearDeviceOwnerApp(packageName)
    clearPending()
    return true
}
