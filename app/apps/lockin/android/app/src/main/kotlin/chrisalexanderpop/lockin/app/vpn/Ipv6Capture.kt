package chrisalexanderpop.lockin.app.vpn

import android.net.VpnService

/**
 * Captures IPv6 into the TUN. A v4-only profile still gets a ULA so Android
 * does not send v6 around the VPN. Netcore drops that traffic unless the
 * active tunnel has a v6 address and a v6 route.
 */
internal object Ipv6Capture {
    const val FALLBACK_HOST = "fd00:107:0::2"
    const val FALLBACK_PREFIX = 128

    fun plan(addresses: List<TunAddress>): String? {
        if (addresses.any { it.v6 }) return null
        return FALLBACK_HOST
    }

    fun apply(builder: VpnService.Builder, shape: TunInterface) {
        val fallback = plan(shape.addresses)
        if (fallback != null) builder.addAddress(fallback, FALLBACK_PREFIX)
        builder.addRoute("::", 0)
    }
}
