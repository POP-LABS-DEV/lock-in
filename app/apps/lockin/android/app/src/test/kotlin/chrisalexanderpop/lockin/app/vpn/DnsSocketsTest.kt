package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress

class DnsSocketsTest {
    @Test
    fun udpTablePrefersAppUidOverResolver() {
        val table = """
            sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
               5: 0100007F:0035 00000000:0000 07 00000000:00000000 00:00000000 00000000  1051        0 1
               6: 0100007F:0035 08080808:0035 01 00000000:00000000 00:00000000 00000000 10357        0 2
               7: 0100007F:A111 00000000:0000 07 00000000:00000000 00:00000000 00000000 10357        0 3
        """.trimIndent()
        assertEquals(10357, appUidForSocketPort(table, 53))
        assertEquals(10357, appUidForSocketPort(table, 41233))
        assertNull(appUidForSocketPort(table, 9))
    }

    @Test
    fun resolverOnlyPortIsUnattributed() {
        val table = """
            sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
               1: 00000000:1F90 00000000:0000 07 00000000:00000000 00:00000000 00000000  1051        0 1
        """.trimIndent()
        assertNull(appUidForSocketPort(table, 8080))
        assertTrue(isSharedResolverUid(1051))
        assertTrue(isSharedResolverUid(0))
        assertTrue(isSharedResolverUid(1000))
        assertTrue(isSharedResolverUid(9999))
        assertFalse(isSharedResolverUid(10357))
    }

    @Test
    fun ipv6TcpUsesSameFamilyWildcardAndNeverMixesFamilies() {
        val local = InetSocketAddress(InetAddress.getByName("fd00:107::2"), 54321)
        val remote = InetSocketAddress(InetAddress.getByName("2001:4860:4826::400"), 443)
        val queries = connectionUidQueries(local, remote, isUdp = false)

        assertEquals(2, queries.size)
        assertEquals(local, queries[0].first)
        assertEquals(remote, queries[0].second)
        assertTrue(queries[1].first.address is Inet6Address)
        assertTrue(queries[1].first.address.isAnyLocalAddress)
        assertEquals(54321, queries[1].first.port)
        assertEquals(remote, queries[1].second)
        assertAllSameFamily(queries)
    }

    @Test
    fun ipv6UdpFindsUnconnectedQuicSocket() {
        val local = InetSocketAddress(InetAddress.getByName("fd00:107::2"), 41233)
        val remote = InetSocketAddress(InetAddress.getByName("2001:4860:4826::400"), 443)
        val queries = connectionUidQueries(local, remote, isUdp = true)
        assertAllSameFamily(queries)

        val uid = resolveConnectionUid(local, remote, isUdp = true) { qLocal, qRemote ->
            if (qLocal.address is Inet6Address &&
                qLocal.address.isAnyLocalAddress &&
                qLocal.port == 41233 &&
                qRemote.address is Inet6Address &&
                qRemote.address.isAnyLocalAddress &&
                qRemote.port == 0
            ) {
                10357
            } else {
                -1
            }
        }
        assertEquals(10357, uid)
    }

    @Test
    fun ipv4UdpFindsDualStackIpv6UnconnectedQuicSocket() {
        val local = InetSocketAddress(InetAddress.getByName("10.7.0.2"), 41233)
        val remote = InetSocketAddress(InetAddress.getByName("142.250.1.2"), 443)
        val queries = connectionUidQueries(local, remote, isUdp = true)
        assertAllSameFamily(queries)

        val uid = resolveConnectionUid(local, remote, isUdp = true) { qLocal, qRemote ->
            if (qLocal.address is Inet6Address &&
                qLocal.address.isAnyLocalAddress &&
                qLocal.port == 41233 &&
                qRemote.address is Inet6Address &&
                qRemote.address.isAnyLocalAddress &&
                qRemote.port == 0
            ) {
                10357
            } else {
                -1
            }
        }
        assertEquals(10357, uid)
    }

    @Test
    fun ipv4UdpFindsUnconnectedIpv4SocketBeforeDualStack() {
        val local = InetSocketAddress(InetAddress.getByName("10.7.0.2"), 41233)
        val remote = InetSocketAddress(InetAddress.getByName("142.250.1.2"), 443)
        val seen = mutableListOf<Pair<InetSocketAddress, InetSocketAddress>>()

        val uid = resolveConnectionUid(local, remote, isUdp = true) { qLocal, qRemote ->
            seen.add(qLocal to qRemote)
            if (qLocal.address is Inet4Address &&
                qLocal.address.isAnyLocalAddress &&
                qLocal.port == 41233 &&
                qRemote.address is Inet4Address &&
                qRemote.address.isAnyLocalAddress &&
                qRemote.port == 0
            ) {
                10357
            } else {
                -1
            }
        }
        assertEquals(10357, uid)
        assertEquals(3, seen.size)
    }

    @Test
    fun ipv4TcpDoesNotProbeUnconnectedUdpTuples() {
        val local = InetSocketAddress(InetAddress.getByName("10.7.0.2"), 50000)
        val remote = InetSocketAddress(InetAddress.getByName("142.250.1.2"), 443)
        val queries = connectionUidQueries(local, remote, isUdp = false)

        assertEquals(2, queries.size)
        assertTrue(queries.none { it.second.port == 0 })
        assertAllSameFamily(queries)
    }

    private fun assertAllSameFamily(queries: List<Pair<InetSocketAddress, InetSocketAddress>>) {
        for ((qLocal, qRemote) in queries) {
            assertEquals(
                "mismatched address families: $qLocal vs $qRemote",
                qLocal.address is Inet6Address,
                qRemote.address is Inet6Address,
            )
        }
    }
}
