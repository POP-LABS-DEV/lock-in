package chrisalexanderpop.lockin.app.protections

import android.app.admin.DevicePolicyManager
import android.content.ComponentName
import android.content.Context
import android.database.ContentObserver
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import dev.lockin.enforcer.readPolicyBundle
import dev.lockin.proto.sync.v1.PolicyBundle
import chrisalexanderpop.lockin.app.vpn.NetworkControls

/**
 * `always_on_vpn_app` is a hidden setting. Shell can write it and this app cannot
 * read it back. The observer is only a nudge to put the DevicePolicyManager slot
 * back if that write also cleared lockdown. A quiet DPM slot is left alone.
 */
object VpnSlotGuard {
    private var started = false
    private var slotAdmin: ComponentName? = null

    fun remember(admin: ComponentName) {
        slotAdmin = admin
    }

    fun start(context: Context, admin: ComponentName) {
        slotAdmin = admin
        if (started) return
        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return
        if (!manager.isDeviceOwnerApp(admin.packageName)) return
        started = true
        val app = context.applicationContext
        val handler = Handler(Looper.getMainLooper())
        val observer = object : ContentObserver(handler) {
            override fun onChange(selfChange: Boolean, uri: Uri?) {
                restorePolicy(app, admin)
            }
        }
        try {
            app.contentResolver.registerContentObserver(
                Settings.Secure.getUriFor(ALWAYS_ON_APP),
                false,
                observer,
            )
            app.contentResolver.registerContentObserver(
                Settings.Secure.getUriFor(ALWAYS_ON_LOCKDOWN),
                false,
                observer,
            )
        } catch (denied: SecurityException) {
            Log.w(TAG, "cannot watch always-on vpn settings", denied)
        }
        restorePolicy(app, admin)
    }

    /** Takes or releases the slot after the Network switch changes. */
    fun sync(context: Context) {
        val admin = slotAdmin ?: return
        val app = context.applicationContext
        if (NetworkControls.forceSlot(app) && !started) {
            start(app, admin)
            return
        }
        restorePolicy(app, admin)
    }

    internal fun settingDrifted(packageName: String?, lockdown: Int, lockIn: String): Boolean =
        packageName != lockIn || lockdown != 1

    private fun restorePolicy(context: Context, admin: ComponentName) {
        if (!NetworkControls.isUserUnlocked(context)) return
        val manager = context.getSystemService(DevicePolicyManager::class.java) ?: return
        if (!manager.isDeviceOwnerApp(admin.packageName)) return
        val port = DevicePolicyManagerPort(manager, admin)
        if (!NetworkControls.forceSlot(context)) {
            if (releaseOwnVpnSlot(port, admin.packageName)) {
                Log.i(TAG, "released always-on vpn ${admin.packageName}")
            }
            return
        }
        val restored = restoreDriftedSlot(
            port,
            admin.packageName,
            activeLevelId(context),
            networkingEnabled = NetworkControls.networkingDesire(context) == "enabled",
            forceSlot = true,
        )
        if (restored) Log.i(TAG, "restored always-on vpn ${admin.packageName}")
    }

    internal fun restoreDriftedSlot(
        port: DevicePolicyPort,
        lockIn: String,
        activeLevelId: String,
        networkingEnabled: Boolean = false,
        forceSlot: Boolean = false,
    ): Boolean {
        val _unused = networkingEnabled
        val _unusedLevel = activeLevelId
        if (!forceSlot) return false
        if (port.lockInVpnSlotHeld(lockIn)) return false
        port.setLockInAlwaysOnVpn(lockIn)
        if (!port.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN)) {
            port.addUserRestriction(UserRestrictionKeys.CONFIG_VPN)
        }
        return true
    }

    private fun activeLevelId(context: Context): String {
        val bytes = try {
            readPolicyBundle(context)
        } catch (_: Exception) {
            return ""
        }
        if (bytes.isEmpty()) return ""
        return try {
            val bundle = PolicyBundle.parseFrom(bytes)
            if (bundle.hasCommitment()) bundle.commitment.activeLevelId else ""
        } catch (_: Exception) {
            ""
        }
    }

    private const val TAG = "LockinVpnGuard"
    private const val ALWAYS_ON_APP = "always_on_vpn_app"
    private const val ALWAYS_ON_LOCKDOWN = "always_on_vpn_lockdown"
}
