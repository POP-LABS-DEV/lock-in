package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class OpenVpnCoordinatorTest {

    @Test
    fun detectsOpenVpnConfig() {
        val ovpn = """
            client
            dev tun
            proto udp
            remote vpn.example.com 1194
            <tls-crypt>
            dummy
            </tls-crypt>
        """.trimIndent()

        assertTrue(OpenVpnCoordinator.isOpenVpnConfig(ovpn))

        val wg = """
            [Interface]
            PrivateKey = aaaaaa=
            Address = 10.0.0.2/32
            [Peer]
            PublicKey = bbbbbb=
            Endpoint = 1.2.3.4:51820
        """.trimIndent()

        assertFalse(OpenVpnCoordinator.isOpenVpnConfig(wg))
    }

    @Test
    fun plainForwardWaitsOnlyForAnOpenVpnHandshake() {
        val ovpn = """
            client
            dev tun
            proto tcp
            remote vpn.example.com 443
        """.trimIndent()
        assertTrue(OpenVpnCoordinator.blocksPlainForward(ovpn, "connecting"))
        assertTrue(OpenVpnCoordinator.blocksPlainForward(ovpn, " failed "))
        assertFalse(OpenVpnCoordinator.blocksPlainForward(ovpn, "stopped"))
        assertFalse(OpenVpnCoordinator.blocksPlainForward(ovpn, "ready"))
        assertFalse(OpenVpnCoordinator.blocksPlainForward("tor:", "connecting"))
        assertFalse(OpenVpnCoordinator.blocksPlainForward(null, "connecting"))
    }

    @Test
    fun readsTcpRemote() {
        val ovpn = """
            client
            dev tun
            proto tcp
            remote vpn.example.com 443
        """.trimIndent()
        assertTrue(OpenVpnCoordinator.isTcpProfile(ovpn))
        val remote = OpenVpnCoordinator.remote(ovpn)
        assertEquals("vpn.example.com", remote?.host)
        assertEquals(443, remote?.port)
    }

    @Test
    fun extractsTunInterfaceShapeFromOpenVpn() {
        val ovpn = """
            client
            dev tun
            remote 192.0.2.1 1194
            tun-mtu 1380
            dhcp-option DNS 1.1.1.1
            dhcp-option DNS 8.8.8.8
        """.trimIndent()

        val shape = OpenVpnCoordinator.openVpnTunShape(ovpn)
        assertEquals(1380, shape.mtu)
        assertEquals(listOf("1.1.1.1", "8.8.8.8"), shape.dns)
        assertEquals(1, shape.addresses.size)
        assertEquals("10.8.0.2", shape.addresses[0].host)
    }

    @Test
    fun tunInterfaceRecognizesOpenVpn() {
        val ovpn = """
            client
            dev tun
            remote 192.0.2.1 1194
            tun-mtu 1420
            dhcp-option DNS 9.9.9.9
        """.trimIndent()

        val shape = tunInterface(ovpn)
        assertEquals(1420, shape.mtu)
        assertEquals(listOf("9.9.9.9"), shape.dns)
    }

    @Test
    fun pushReplyReplacesPlaceholderTun() {
        val base = OpenVpnCoordinator.openVpnTunShape("dev tun\nremote 192.0.2.1 1194\n")
        val pushed = OpenVpnCoordinator.applyPushReply(
            base,
            "PUSH_REPLY,ifconfig 10.9.0.6 255.255.255.0,dhcp-option DNS 10.9.0.1,tun-mtu 1400",
        )
        assertEquals("10.9.0.6", pushed.addresses[0].host)
        assertEquals(24, pushed.addresses[0].prefix)
        assertFalse(pushed.addresses[0].v6)
        assertEquals(1, pushed.addresses.size)
        assertEquals(listOf("10.9.0.1"), pushed.dns)
        assertEquals(1400, pushed.mtu)
    }

    @Test
    fun pushReplyAddsIpv6WhenTheServerSendsIt() {
        val base = OpenVpnCoordinator.openVpnTunShape("dev tun\nremote 192.0.2.1 1194\n")
        val pushed = OpenVpnCoordinator.applyPushReply(
            base,
            "PUSH_REPLY,ifconfig 10.9.0.6 255.255.255.0,ifconfig-ipv6 fd00:107::2/64",
        )
        assertEquals(2, pushed.addresses.size)
        assertEquals("fd00:107::2", pushed.addresses[1].host)
        assertEquals(64, pushed.addresses[1].prefix)
        assertTrue(pushed.addresses[1].v6)
    }

    @Test
    fun authRestoreFailsClosedWithoutTheStoredSecret() {
        val profile = "client\ndev tun\nremote 192.0.2.1 1194\nauth-user-pass\n"
        assertNull(OpenVpnAuthBlock.textForRestore(profile, null))
        val restored = OpenVpnAuthBlock.textForRestore(profile, "ada" to "secret")
        assertTrue(restored!!.contains("<lockin-auth>"))
        assertEquals("ada" to "secret", OpenVpnAuthBlock.split(restored))
        val cert = "client\ndev tun\nremote 192.0.2.1 1194\n"
        assertEquals(cert, OpenVpnAuthBlock.textForRestore(cert, null))
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-ovpn-auth")
        dir.mkdirs()
        val file = File(dir, OpenVpnAuthBlock.FILE_NAME)
        file.delete()
        OpenVpnAuthBlock.save(file, "abc", "ada", "secret")
        assertEquals("ada" to "secret", OpenVpnAuthBlock.load(file, "abc"))
        assertNull(OpenVpnAuthBlock.load(file, "missing"))
        file.delete()
    }

    @Test
    fun roamMarkerAsksForANewHandshake() {
        val dir = File(System.getProperty("java.io.tmpdir"), "lockin-ovpn-roam-kt")
        dir.mkdirs()
        OpenVpnCoordinator.requestHandshakeRestart(dir)
        assertTrue(File(dir, "openvpn/roam").isFile)
        File(dir, "openvpn/roam").delete()
    }

    @Test
    fun tcpCarrierFramesAndSplitsAPacket() {
        val framed = OpenVpnTcpCarrier.frame(byteArrayOf(1, 2, 3))
        assertEquals(5, framed.size)
        assertEquals(0, framed[0].toInt())
        assertEquals(3, framed[1].toInt())
        val (packet, rest) = OpenVpnTcpCarrier.pop(framed + byteArrayOf(9))!!
        assertEquals(byteArrayOf(1, 2, 3).toList(), packet.toList())
        assertEquals(listOf(9.toByte()), rest.toList())
        assertEquals(null, OpenVpnTcpCarrier.pop(byteArrayOf(0, 4, 1)))
    }
}
