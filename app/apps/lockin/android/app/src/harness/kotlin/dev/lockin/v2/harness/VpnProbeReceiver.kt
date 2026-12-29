package dev.lockin.v2.harness

import android.app.admin.DevicePolicyManager
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.util.Base64
import android.util.Log
import chrisalexanderpop.lockin.app.protections.DevicePolicyManagerPort
import chrisalexanderpop.lockin.app.protections.UserRestrictionKeys
import chrisalexanderpop.lockin.app.vpn.DeviceSigningKey
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.netActivate
import uniffi.lockin_ffi.netActiveId
import uniffi.lockin_ffi.netImportWgQuick
import uniffi.lockin_ffi.signWgQuick

/**
 * Shell reaches the netcore session without a Flutter screen.
 * Harness flavor only. The config extra is wg-quick text, or base64 of that
 * text when the shell cannot carry spaces.
 */
class VpnProbeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION) return
        when (intent.getStringExtra(EXTRA_OP)) {
            OP_IMPORT -> import(context, intent)
            OP_ACTIVATE -> activate(intent)
            OP_STATUS -> status(context)
            OP_DNS -> dns(context, intent)
            OP_QUIC -> quic(context, intent)
            OP_UDP443 -> udp443(context)
            OP_TCP -> tcp(context, intent)
            OP_UID -> uidBlock(context)
            OP_BAD_IMPORT -> badImport(context)
            OP_CONTROLS -> controls(context)
            OP_TAILSCALE -> tailscale(context, intent)
            OP_PRIVATE_DNS -> privateDns(context)
        }
    }

    companion object {
        const val ACTION = "dev.lockin.v2.harness.PROBE_VPN"
        const val EXTRA_OP = "op"
        const val EXTRA_ID = "id"
        const val EXTRA_CONFIG = "config"
        const val EXTRA_NAME = "name"
        const val EXTRA_SNI = "sni"
        const val EXTRA_APP = "app"
        private const val OP_IMPORT = "import"
        private const val OP_ACTIVATE = "activate"
        private const val OP_STATUS = "status"
        private const val OP_DNS = "dns"
        private const val OP_QUIC = "quic"
        private const val OP_UDP443 = "udp443"
        private const val OP_TCP = "tcp"
        private const val OP_UID = "uid"
        private const val OP_BAD_IMPORT = "bad-import"
        private const val OP_CONTROLS = "controls"
        private const val OP_TAILSCALE = "tailscale"
        private const val OP_PRIVATE_DNS = "private-dns"
    }
}

private fun import(context: Context, intent: Intent) {
    val raw = intent.getStringExtra(VpnProbeReceiver.EXTRA_CONFIG) ?: return
    val id = intent.getStringExtra(VpnProbeReceiver.EXTRA_ID)?.takeIf { it.isNotEmpty() }
        ?: "fixture"
    val text = wgQuick(raw) ?: run {
        Log.i(TAG, "op=import error=bad_config")
        return
    }
    val now = System.currentTimeMillis()
    val signature = try {
        signImportedTunnel(context, text, now)
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=import error=${error.reason}")
        return
    } catch (error: CoreException) {
        Log.i(TAG, "op=import error=${error.message}")
        return
    }
    try {
        netImportWgQuick(id, id, text, signature, now, ByteArray(0))
    } catch (error: CoreException.Network) {
        if (error.reason != "duplicate_tunnel") {
            Log.i(TAG, "op=import error=${error.reason}")
            return
        }
    } catch (error: CoreException) {
        Log.i(TAG, "op=import error=${error.message}")
        return
    }
    try {
        netActivate(id, now, ByteArray(0))
        Log.i(TAG, "op=import active=$id")
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=import error=${error.reason}")
    } catch (error: CoreException) {
        Log.i(TAG, "op=import error=${error.message}")
    }
}

private fun activate(intent: Intent) {
    val id = intent.getStringExtra(VpnProbeReceiver.EXTRA_ID) ?: return
    val now = System.currentTimeMillis()
    try {
        netActivate(id, now, ByteArray(0))
        Log.i(TAG, "op=activate active=$id")
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=activate error=${error.reason}")
    } catch (error: CoreException) {
        Log.i(TAG, "op=activate error=${error.message}")
    }
}

private fun status(context: Context) {
    val manager = context.getSystemService(DevicePolicyManager::class.java)
    val owner = manager != null && manager.isDeviceOwnerApp(context.packageName)
    val port = if (owner && manager != null) {
        DevicePolicyManagerPort(manager, ComponentName(context, HarnessDeviceAdminReceiver::class.java))
    } else {
        null
    }
    val packageName = port?.alwaysOnVpnPackage()?.takeIf { it.isNotEmpty() } ?: "none"
    val lockdown = port?.alwaysOnVpnLockdown() == true
    val restriction = if (port?.hasUserRestriction(UserRestrictionKeys.CONFIG_VPN) == true) {
        "no_config_vpn"
    } else {
        "absent"
    }
    val active = try {
        netActiveId().ifEmpty { "none" }
    } catch (_: CoreException) {
        "none"
    }
    Log.i(
        TAG,
        "alwaysOn=$packageName lockdown=$lockdown restriction=$restriction active=$active",
    )
}

private fun signImportedTunnel(context: Context, text: String, now: Long): ByteArray =
    signWgQuick(DeviceSigningKey.seed(context), text, now)

private fun wgQuick(raw: String): String? {
    if (raw.startsWith("[Interface]")) return raw
    return try {
        String(Base64.decode(raw, Base64.DEFAULT), Charsets.UTF_8)
    } catch (_: IllegalArgumentException) {
        null
    }
}

private const val TAG = "LockinVpnProbe"
