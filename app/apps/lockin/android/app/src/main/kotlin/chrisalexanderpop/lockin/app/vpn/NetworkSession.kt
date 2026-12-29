package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.provider.Settings
import android.util.Log
import dev.lockin.enforcer.SiteListSync
import dev.lockin.enforcer.UnknownBrowsers
import dev.lockin.enforcer.activeNetworkProtections
import dev.lockin.enforcer.applyRuleUids
import dev.lockin.enforcer.applySavedNetworkMode
import dev.lockin.enforcer.fullVpnPolicy
import dev.lockin.enforcer.networkEvalContext
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.netApplyBundleWithContext
import uniffi.lockin_ffi.netOpen
import uniffi.lockin_ffi.netSetBlockedLogDir
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Opens the process-wide netcore session once. A second open would drop
 * imported tunnels, so the VPN service does not call this again.
 */
/** Hostname or opportunistic Private DNS. Off and an unset mode are off. */
fun privateDnsEnabled(context: Context): Boolean {
    val mode = Settings.Global.getString(context.contentResolver, "private_dns_mode")
    return mode == "hostname" || mode == "opportunistic"
}

internal object NetworkSession {
    private const val TAG = "LockinVpn"
    private val open = AtomicBoolean(false)

    fun isOpen(): Boolean = open.get()

    fun ensure(context: Context, bundle: ByteArray): Boolean {
        SiteListSync.note(context)
        val created = !open.get()
        NetworkControls.rememberBundle(bundle)
        if (!opened(context, bundle)) return false
        return try {
            val evalContext = networkEvalContext(context, bundle)
            netApplyBundleWithContext(bundle, evalContext)
            applySavedNetworkMode(bundle)
            applyRuleUids(context, bundle, evalContext)
            if (created) SiteListSync.request(context)
            true
        } catch (error: CoreException.Network) {
            Log.i(TAG, "rules ${error.reason}")
            false
        } catch (error: CoreException) {
            Log.i(TAG, "rules ${error.message}")
            false
        }
    }

    private fun opened(context: Context, bundle: ByteArray): Boolean {
        if (open.get()) return true
        synchronized(this) {
            if (open.get()) return true
            return try {
                netOpen(
                    DeviceSigningKey.publicKey(context),
                    fullVpnPolicy(),
                    activeNetworkProtections(bundle),
                )
                open.set(true)
                netSetBlockedLogDir(
                    context.createDeviceProtectedStorageContext().filesDir.absolutePath,
                )
                NetworkControls.restore(context)
                UnknownBrowsers.start(context)
                true
            } catch (error: CoreException) {
                Log.i(TAG, "session ${error.message}")
                false
            }
        }
    }
}
