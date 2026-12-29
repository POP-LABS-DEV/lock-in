package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WgQuickTextTest {
    private val surfshark = """
        [Interface]
        PrivateKey = aaaa
        Address = 10.14.0.2/16, fd00:14::2/64
        DNS = 162.252.172.57, 149.154.159.92, search.example
        MTU = 1420

        [Peer]
        PublicKey = bbbb
        AllowedIPs = 0.0.0.0/0
        Endpoint = localhost:51820
        # Address = 192.0.2.9/32
    """.trimIndent()

    @Test
    fun localCaptureDoesNotNeedAnImportedProfile() {
        val shape = localCaptureShape()
        assertEquals(listOf(TunAddress("10.7.0.2", 32, false)), shape.addresses)
        assertTrue(shape.dns.isEmpty())
        assertEquals(1280, shape.mtu)
    }

    @Test
    fun interfaceKeepsAddressesDnsAndMtu() {
        val shape = tunInterface(surfshark)
        assertEquals(
            listOf(TunAddress("10.14.0.2", 16, false), TunAddress("fd00:14::2", 64, true)),
            shape.addresses,
        )
        assertEquals(listOf("162.252.172.57", "149.154.159.92"), shape.dns)
        assertEquals(1420, shape.mtu)
    }

    @Test
    fun missingMtuAndBareAddressUseDefaults() {
        val shape = tunInterface(
            """
            [Interface]
            Address = 10.0.0.2
            [Peer]
            Endpoint = 192.0.2.1:51820
            """.trimIndent(),
        )
        assertEquals(listOf(TunAddress("10.0.0.2", 32, false)), shape.addresses)
        assertTrue(shape.dns.isEmpty())
        assertEquals(1280, shape.mtu)
    }

    @Test
    fun hostnameEndpointBecomesALiteralAndLiteralsStay() {
        val resolved = resolveEndpoints(surfshark)
        assertTrue(resolved.contains("Endpoint = localhost=127.0.0.1:51820"))
        val literal = """
            [Peer]
            Endpoint = [2001:db8::1]:51820
            Endpoint = 192.0.2.1:51820
        """.trimIndent() + "\n"
        assertEquals(literal, resolveEndpoints(literal))
    }
}
