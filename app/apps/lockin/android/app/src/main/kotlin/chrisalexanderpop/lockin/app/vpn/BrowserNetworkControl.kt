package chrisalexanderpop.lockin.app.vpn

import android.content.Context
import android.content.Intent
import chrisalexanderpop.lockin.app.MainActivity
import dev.lockin.proto.browser.v1.NetworkControlRequest
import dev.lockin.proto.browser.v1.NetworkControlResult
import dev.lockin.proto.browser.v1.NetworkServer
import uniffi.lockin_ffi.netActiveId

/** Popup network actions. Protected stops and exceptions open Lock-In. */
internal object BrowserNetworkControl {
    private val openRoutes = setOf("/network", "/network/blocked", "/settings/device")

    fun handle(context: Context, request: NetworkControlRequest): NetworkControlResult {
        val outcome = when (request.action.trim()) {
            "status" -> null
            "start" -> runCatching { NetworkControls.start(context) }.exceptionOrNull()?.message
            "activate" -> activate(context, request.upstreamId.trim())
            "direct" -> deactivate(context)
            "open" -> open(context, request.route.trim())
            "stop", "add", "exception" -> open(context, "/network")
            else -> "Unknown network action."
        }
        return status(context, outcome)
    }

    private fun activate(context: Context, id: String): String? {
        if (id.isEmpty()) return "Pick a saved server."
        if (NetworkControls.networkGuarded()) {
            return "Network protection is on. Change the VPN in Lock-In."
        }
        return runCatching { NetworkControls.activate(context, id, ByteArray(0)) }
            .exceptionOrNull()?.message
    }

    private fun deactivate(context: Context): String? {
        if (NetworkControls.networkGuarded()) {
            return "Network protection is on. Change the VPN in Lock-In."
        }
        return runCatching { NetworkControls.deactivate(context, ByteArray(0)) }
            .exceptionOrNull()?.message
    }

    private fun open(context: Context, route: String): String? {
        val target = if (route in openRoutes) route else "/network"
        return try {
            val intent = Intent(context, MainActivity::class.java)
                .putExtra("lockin_route", target)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            context.startActivity(intent)
            null
        } catch (error: Exception) {
            error.message ?: "Lock-In could not open."
        }
    }

    private fun status(context: Context, error: String?): NetworkControlResult {
        val saved = TunnelStore.load(context)
        val active = runCatching { netActiveId() }.getOrDefault(saved.activeId)
        val servers = saved.tunnels.map { tunnel ->
            NetworkServer.newBuilder().setId(tunnel.id).setName(tunnel.name).build()
        }
        return NetworkControlResult.newBuilder()
            .setOk(error == null)
            .setReason(error ?: "")
            .setRunning(VpnStatus.running)
            .setActiveUpstreamId(active)
            .addAllServers(servers)
            .build()
    }
}
