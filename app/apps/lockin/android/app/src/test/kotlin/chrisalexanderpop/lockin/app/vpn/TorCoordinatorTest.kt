package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress

class TorCoordinatorTest {

    @Test
    fun detectsTorConfig() {
        val torBridge = "Bridge obfs4 192.0.2.1:443 74CD798F... cert=abc"
        assertTrue(TorCoordinator.isTorConfig(torBridge))

        val snowflake = "Bridge snowflake 192.0.2.2:443"
        assertTrue(TorCoordinator.isTorConfig(snowflake))

        val plainWg = """
            [Interface]
            PrivateKey = xyz=
        """.trimIndent()
        assertFalse(TorCoordinator.isTorConfig(plainWg))
    }

    @Test
    fun torTunShapeDefaults() {
        val shape = TorCoordinator.torTunShape()
        assertEquals(1420, shape.mtu)
        assertEquals(listOf("10.9.0.1"), shape.dns)
        assertEquals("10.9.0.2", shape.addresses[0].host)
    }

    @Test
    fun syntheticOnionDnsResolutionAndLeakPrevention() {
        val resolver = SyntheticOnionResolver()
        val domain = "duckduckgogg42xjoc72x3sjasowoarfbgcmvfimaftt6twagswzczad.onion"

        // When Tor is not ready, must return null (authoritative NXDOMAIN, no leak)
        assertNull(resolver.resolve(domain, torReady = false))

        // When Tor is ready, allocates synthetic IP from RFC 2544 range
        val syntheticIp = resolver.resolve(domain, torReady = true)
        assertNotNull(syntheticIp)
        assertTrue(syntheticIp!!.startsWith("198.18.") || syntheticIp.startsWith("198.19."))

        // Check isSyntheticIp
        val addr = InetAddress.getByName(syntheticIp)
        assertTrue(TorCoordinator.isSyntheticIp(addr))

        // Reverse lookup
        assertEquals(domain, resolver.reverseLookup(syntheticIp))

        // Public domains are not handled by synthetic resolver
        assertNull(resolver.resolve("google.com", torReady = true))
    }

    @Test
    fun torStreamIsolationByUid() {
        val iso = TorStreamIsolationCoordinator()
        val token1 = iso.getOrCreateToken(10123, 1L)
        val token2 = iso.getOrCreateToken(10145, 1L)

        // Different apps have different circuits
        assertTrue(token1.circuitId != token2.circuitId)
        assertEquals(10123, token1.appUid)
        assertEquals(10145, token2.appUid)

        // Same app reuses circuit on same generation
        val token1Again = iso.getOrCreateToken(10123, 1L)
        assertEquals(token1, token1Again)

        // Rotating identity gives fresh circuit
        val token1Rotated = iso.rotateIdentity(10123, 1L)
        assertTrue(token1.circuitId != token1Rotated.circuitId)
    }

    @Test
    fun torFailClosedPacketFilter() {
        // Construct dummy IPv4 TCP packet to synthetic onion (198.18.0.5:80)
        val tcpPacket = ByteArray(28).apply {
            this[0] = 0x45
            this[9] = 6 // TCP
            this[16] = 198.toByte()
            this[17] = 18
            this[18] = 0
            this[19] = 5
            this[22] = 0 // Port 80
            this[23] = 80
        }

        val tcpVerdict = TorPacketFilter.evaluate(tcpPacket, appIsTorIsolated = false)
        assertTrue(tcpVerdict is TorPacketDecision.AllowTcp)

        // Construct UDP packet on port 443 (QUIC) to synthetic onion -> should emit ICMP Unreachable
        val quicPacket = ByteArray(28).apply {
            this[0] = 0x45
            this[9] = 17 // UDP
            this[16] = 198.toByte()
            this[17] = 18
            this[18] = 0
            this[19] = 5
            this[22] = 1 // Port 443 (0x01BB)
            this[23] = 0xBB.toByte()
        }

        val quicVerdict = TorPacketFilter.evaluate(quicPacket, appIsTorIsolated = false)
        assertTrue(quicVerdict is TorPacketDecision.RejectQuicWithIcmp)
        val icmp = (quicVerdict as TorPacketDecision.RejectQuicWithIcmp).icmpPacket
        assertEquals(1, icmp[9].toInt()) // ICMP protocol
        assertEquals(3, icmp[20].toInt()) // Type 3 (Destination Unreachable)
        assertEquals(3, icmp[21].toInt()) // Code 3 (Port Unreachable)

        // Construct arbitrary UDP packet (port 5000) on Tor isolated app -> should drop fail-closed
        val udpPacket = ByteArray(28).apply {
            this[0] = 0x45
            this[9] = 17 // UDP
            this[16] = 8
            this[17] = 8
            this[18] = 8
            this[19] = 8
            this[22] = 0x13
            this[23] = 0x88.toByte() // 5000
        }

        val udpVerdict = TorPacketFilter.evaluate(udpPacket, appIsTorIsolated = true)
        assertTrue(udpVerdict is TorPacketDecision.Drop)
        assertEquals(TorCoordinator.REASON_TOR_UNSUPPORTED, (udpVerdict as TorPacketDecision.Drop).reason)
    }

    @Test
    fun missingPluggableTransportBinaryStaysRefused() {
        val obfs4 = "Bridge obfs4 192.0.2.1:443 74CD798F00112233445566778899AABBCCDDEEFF cert=abc iat-mode=0"
        assertTrue(TorCoordinator.refusesPluggableTransport(obfs4))
        val dir = java.io.File(
            java.nio.file.Files.createTempDirectory("lockin-pt").toString(),
        )
        assertTrue(TorCoordinator.refusesPluggableTransport(obfs4, dir.absolutePath))
        assertEquals(
            "obfs4 needs obfs4proxy on this phone",
            TorCoordinator.ptRefusal(obfs4),
        )
        java.io.File(dir, "obfs4proxy").writeText("not-executed")
        assertFalse(TorCoordinator.refusesPluggableTransport(obfs4, dir.absolutePath))
        val snowflake = "Bridge snowflake 192.0.2.2:443 2B280F00112233445566778899AABBCCDDEEFF"
        assertTrue(TorCoordinator.refusesPluggableTransport(snowflake, dir.absolutePath))
        val plain = "Bridge 192.0.2.9:443 74CD798F00112233445566778899AABBCCDDEEFF"
        assertFalse(TorCoordinator.refusesPluggableTransport(plain, null))
        dir.deleteRecursively()
    }

    @Test
    fun explicitPtDirBeatsNativeLibraryDir() {
        assertEquals(
            "/opt/pt",
            TorCoordinator.resolvePtBinDir("/data/app/lib", "/opt/pt"),
        )
        assertEquals(
            "/data/app/lib",
            TorCoordinator.resolvePtBinDir("/data/app/lib", "  "),
        )
    }
}
