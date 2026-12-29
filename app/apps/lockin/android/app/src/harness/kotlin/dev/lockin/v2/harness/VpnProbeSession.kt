package dev.lockin.v2.harness

import android.content.Context
import android.content.Intent
import android.os.SystemClock
import android.util.Log
import dev.lockin.enforcer.bundleWithAppException
import chrisalexanderpop.lockin.app.vpn.DeviceSigningKey
import chrisalexanderpop.lockin.app.vpn.LockinVpnService
import chrisalexanderpop.lockin.app.vpn.privateDnsEnabled
import chrisalexanderpop.lockin.app.vpn.PacketTrace
import chrisalexanderpop.lockin.app.wiring.VerticalWiring
import uniffi.lockin_ffi.CoreException
import uniffi.lockin_ffi.netActiveId
import uniffi.lockin_ffi.netApplyBundle
import uniffi.lockin_ffi.netBlockUid
import uniffi.lockin_ffi.netDeactivate
import uniffi.lockin_ffi.netDemand
import uniffi.lockin_ffi.netForgetNames
import uniffi.lockin_ffi.netImportWgQuick
import uniffi.lockin_ffi.netNotePrivateDns
import uniffi.lockin_ffi.netProbePacket
import uniffi.lockin_ffi.netRaiseFixture
import uniffi.lockin_ffi.netRejectFlipped
import uniffi.lockin_ffi.netSawCounts
import uniffi.lockin_ffi.netSetAllow
import uniffi.lockin_ffi.netSetExcluded
import uniffi.lockin_ffi.netSetHops
import uniffi.lockin_ffi.netSetIncluded
import uniffi.lockin_ffi.netSetLanBypass
import uniffi.lockin_ffi.netUnblockUid
import uniffi.lockin_ffi.quicInitial
import uniffi.lockin_ffi.signWgQuick
import uniffi.lockin_ffi.startupBundle

private const val TAG = "LockinVpnProbe"
private const val BLOCKED_UID = 4010
private const val OTHER_UID = 4011
private const val TAILSCALE_PORT = 41641

internal fun dns(context: Context, intent: Intent) {
    val name = intent.getStringExtra(VpnProbeReceiver.EXTRA_NAME).orEmpty()
    if (name.isEmpty()) {
        Log.i(TAG, "op=dns error=missing_name")
        return
    }
    settle(context)
    val seen = send(1, dnsQuery(name)) ?: return
    val sink = if (containsSink(seen.bytes)) 1 else 0
    Log.i(TAG, "op=dns name=$name tag=${seen.tag} rcode=${dnsRcode(seen.bytes)} sink=$sink")
}

internal fun quic(context: Context, intent: Intent) {
    val name = intent.getStringExtra(VpnProbeReceiver.EXTRA_NAME).orEmpty()
    if (name.isEmpty()) {
        Log.i(TAG, "op=quic error=missing_name")
        return
    }
    settle(context)
    val seen = send(1, quicPacket(quicInitial(name))) ?: return
    Log.i(TAG, "op=quic name=$name tag=${seen.tag} outcome=${seen.outcome} bypass=${seen.bypass}")
}

internal fun udp443(context: Context) {
    settle(context)
    val seen = send(1, udp443Garbage()) ?: return
    Log.i(
        TAG,
        "op=udp443 tag=${seen.tag} outcome=${seen.outcome} bypass=${seen.bypass} quic=parse_initial",
    )
}

internal fun tcp(context: Context, intent: Intent) {
    val sni = intent.getStringExtra(VpnProbeReceiver.EXTRA_SNI).orEmpty()
    val shown = sni.ifEmpty { "none" }
    settle(context)
    val seen = send(1, tcp443(if (sni == "none") "" else sni, publicDest())) ?: return
    Log.i(TAG, "op=tcp sni=$shown tag=${seen.tag} outcome=${seen.outcome} bypass=${seen.bypass}")
}

internal fun uidBlock(context: Context) {
    settle(context)
    try {
        netBlockUid(BLOCKED_UID.toUInt())
        val packet = udpPort9(publicDest())
        val first = send(BLOCKED_UID, packet) ?: return
        val second = send(OTHER_UID, packet) ?: return
        netUnblockUid(BLOCKED_UID.toUInt())
        val restored = send(BLOCKED_UID, packet) ?: return
        Log.i(
            TAG,
            "op=uid first=${first.outcome} second=${second.outcome} restored=${restored.outcome}",
        )
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=uid error=${error.reason}")
    } catch (error: CoreException) {
        Log.i(TAG, "op=uid error=${error.message}")
    } finally {
        quiet { netUnblockUid(BLOCKED_UID.toUInt()) }
    }
}

internal fun badImport(context: Context) {
    val before = activeId()
    val now = System.currentTimeMillis()
    val reason = try {
        netRejectFlipped("bad-sig", probeWgQuick(), DeviceSigningKey.seed(context), now)
    } catch (error: CoreException.Network) {
        error.reason
    } catch (error: CoreException) {
        error.message ?: "error"
    }
    Log.i(TAG, "op=bad-import error=$reason before=$before active=${activeId()}")
}

internal fun controls(context: Context) {
    val parts = ArrayList<String>()
    try {
        settle(context)
        parts += splitApps()
        parts += domainAllow()
        parts += lanBypass()
        parts += hops(context)
        parts += demand()
        val counts = if (netSawCounts()) 1 else 0
        parts += "counts=$counts"
    } catch (error: CoreException.Network) {
        parts += "error=${error.reason}"
    } catch (error: CoreException) {
        parts += "error=${error.message}"
    } finally {
        settle(context)
        val host = send(1, dnsQuery("blocked.example"))
        val open = send(1, dnsQuery("example.com"))
        val hostSink = host != null && containsSink(host.bytes)
        val openSink = open != null && containsSink(open.bytes)
        parts += "host=${if (hostSink) "sink" else "miss"}"
        parts += "open=${if (openSink) "sink" else "clear"}"
        parts += "cleared=1"
    }
    Log.i(TAG, "op=controls ${parts.joinToString(" ")}")
}

private fun splitApps(): String {
    val packet = tcp443("example.com", publicDest())
    netSetExcluded(listOf(4u))
    val excluded = send(4, packet)
    netSetExcluded(emptyList<UInt>())
    val open = send(5, packet)
    netSetIncluded(listOf(9u))
    val outsider = send(8, packet)
    val insider = send(9, packet)
    netSetIncluded(emptyList<UInt>())
    return "exclude=${excluded?.outcome} open=${open?.bypass} outsider=${outsider?.outcome} include=${insider?.bypass}"
}

private fun domainAllow(): String {
    netSetAllow(true, listOf("ok.example"))
    val denied = send(1, tcp443("other.example", byteArrayOf(1, 2, 3, 5)))
    val named = send(1, tcp443("ok.example", byteArrayOf(1, 2, 3, 6)))
    netSetAllow(false, emptyList<String>())
    return "deny=${denied?.outcome} named=${named?.bypass}"
}

private fun lanBypass(): String {
    val packet = tcp443("example.com", lanDest())
    val off = send(1, packet)
    netSetLanBypass(true)
    val on = send(1, packet)
    netSetLanBypass(false)
    return "lan_off=${off?.bypass} lan_on=${on?.outcome}"
}

private fun hops(context: Context): String {
    val now = System.currentTimeMillis()
    val text = probeWgQuick()
    val signature = signWgQuick(DeviceSigningKey.seed(context), text, now)
    try {
        netImportWgQuick("probe-hop", "probe-hop", text, signature, now, ByteArray(0))
    } catch (error: CoreException.Network) {
        if (error.reason != "duplicate_tunnel") throw error
    }
    netSetHops(listOf("probe-hop"), now)
    netSetHops(emptyList<String>(), now)
    return "hop=set"
}

private fun demand(): String {
    val leave = netDemand("wifi_only", "cell")
    val connect = netDemand("always", "wifi")
    return "demand=$leave demand_reset=$connect"
}

internal fun privateDns(context: Context) {
    settle(context)
    val now = System.currentTimeMillis()
    val on = privateDnsEnabled(context)
    try {
        netBlockUid(BLOCKED_UID.toUInt())
        val state = netNotePrivateDns(on, now)
        val seen = send(BLOCKED_UID, udpPort9(publicDest()))
        val packet = seen?.tag ?: "none"
        Log.i(
            TAG,
            "op=private-dns on=${if (on) 1 else 0} mode=${state.running} degraded=${state.degraded} tampers=${state.tampers} kind=${state.kind} packet=$packet",
        )
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=private-dns error=${error.reason}")
    } catch (error: CoreException) {
        Log.i(TAG, "op=private-dns error=${error.message}")
    } finally {
        quiet { netUnblockUid(BLOCKED_UID.toUInt()) }
    }
}

internal fun tailscale(context: Context, intent: Intent) {
    val app = intent.getStringExtra(VpnProbeReceiver.EXTRA_APP).orEmpty()
    if (app.isEmpty()) {
        Log.i(TAG, "op=tailscale error=missing_app")
        return
    }
    settle(context)
    context.startService(Intent(context, LockinVpnService::class.java))
    if (!waitForTun()) {
        Log.i(TAG, "op=tailscale error=tun")
        return
    }
    try {
        applyException(context, app)
        netRaiseFixture(DeviceSigningKey.seed(context), System.currentTimeMillis())
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=tailscale error=${error.reason}")
        return
    } catch (error: CoreException) {
        Log.i(TAG, "op=tailscale error=${error.message}")
        return
    }
    PacketTrace.setEnabled(true, TAILSCALE_PORT)
    Log.i(TAG, "op=tailscale app=$app")
}

private fun applyException(context: Context, appId: String) {
    val identity = VerticalWiring.deviceIdentity(context)
    val encoded = startupBundle(
        identity.manufacturer,
        identity.model,
        identity.settingsPackage,
        System.currentTimeMillis(),
    )
    netApplyBundle(bundleWithAppException(encoded, appId))
}

private fun waitForTun(): Boolean {
    val deadline = SystemClock.elapsedRealtime() + 4_000
    while (!PacketTrace.tunUp()) {
        if (SystemClock.elapsedRealtime() >= deadline) return false
        SystemClock.sleep(50)
    }
    return true
}

private fun settle(context: Context) {
    PacketTrace.setEnabled(false)
    val now = System.currentTimeMillis()
    quiet { netDeactivate(now, ByteArray(0)) }
    quiet { netSetHops(emptyList<String>(), now) }
    quiet { netSetExcluded(emptyList<UInt>()) }
    quiet { netSetIncluded(emptyList<UInt>()) }
    quiet { netSetAllow(false, emptyList<String>()) }
    quiet { netSetLanBypass(false) }
    quiet { netUnblockUid(BLOCKED_UID.toUInt()) }
    quiet { netUnblockUid(OTHER_UID.toUInt()) }
    quiet { netForgetNames() }
    quiet { netDemand("always", "wifi") }
    quiet { restoreHostRules(context) }
}

private fun restoreHostRules(context: Context) {
    val identity = VerticalWiring.deviceIdentity(context)
    val encoded = startupBundle(
        identity.manufacturer,
        identity.model,
        identity.settingsPackage,
        System.currentTimeMillis(),
    )
    netApplyBundle(encoded)
}

private class Seen(
    val tag: String,
    val outcome: String,
    val bypass: String,
    val bytes: ByteArray,
)

private fun send(uid: Int, packet: ByteArray): Seen? {
    return try {
        val io = netProbePacket(uid.toUInt(), packet, System.currentTimeMillis())
        Seen(io.tag, io.outcome, io.bypass, io.bytes)
    } catch (error: CoreException.Network) {
        Log.i(TAG, "op=packet error=${error.reason}")
        null
    } catch (error: CoreException) {
        Log.i(TAG, "op=packet error=${error.message}")
        null
    }
}

private fun activeId(): String = try {
    netActiveId().ifEmpty { "none" }
} catch (_: CoreException) {
    "none"
}

private fun quiet(body: () -> Unit) {
    try {
        body()
    } catch (_: CoreException) {
    }
}
