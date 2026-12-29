package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress

class EndpointRefreshTest {
    @Test
    fun hostnameIsResolvedAgainAndTheAddressChanges() {
        val asked = mutableListOf<String>()
        val plan = planEndpointRefresh("vpn.example", EndpointLookup { host ->
            asked.add(host)
            listOf(InetAddress.getByAddress(byteArrayOf(203.toByte(), 0, 113.toByte(), 50)))
        })
        assertEquals(listOf("vpn.example"), asked)
        assertEquals("203.0.113.50", plan.address)
        assertFalse(plan.failed)
    }

    @Test
    fun numericEndpointIsNotResolved() {
        var calls = 0
        val plan = planEndpointRefresh("192.0.2.1", EndpointLookup {
            calls += 1
            listOf(InetAddress.getByAddress(byteArrayOf(203.toByte(), 0, 113.toByte(), 50)))
        })
        assertEquals(0, calls)
        assertEquals("", plan.address)
        assertFalse(plan.failed)
        val v6 = planEndpointRefresh("[2001:db8::1]", EndpointLookup {
            calls += 1
            emptyList()
        })
        assertEquals(0, calls)
        assertEquals("", v6.address)
    }

    @Test
    fun failedResolveDoesNotVerifyTheRouteOrSwitchToLocalDirect() {
        val plan = planEndpointRefresh("vpn.example", EndpointLookup { null })
        assertTrue(plan.failed)
        assertEquals("", plan.address)
        assertEquals("vpn.example", plan.host)
    }

    @Test
    fun dnsAQueryAndResponseParserHandleDirectAndCnameAnswers() {
        val query = requireNotNull(buildDnsAQuery("us-buf.prod.surfshark.com"))
        assertTrue(query.size > 12)
        // QDCOUNT = 1
        assertEquals(0, query[4].toInt())
        assertEquals(1, query[5].toInt())

        // Craft a DNS response echoing the question with 1 CNAME + 2 A answers.
        val out = java.io.ByteArrayOutputStream()
        out.write(query)
        val resp = out.toByteArray()
        resp[2] = 0x81.toByte()
        resp[3] = 0x80.toByte()
        resp[7] = 3 // ANCOUNT = 3

        val full = java.io.ByteArrayOutputStream()
        full.write(resp)
        // RR1: CNAME -> target.example
        full.write(byteArrayOf(0xc0.toByte(), 0x0c, 0x00, 0x05, 0x00, 0x01, 0, 0, 0, 60))
        val target = byteArrayOf(
            6, 't'.code.toByte(), 'a'.code.toByte(), 'r'.code.toByte(), 'g'.code.toByte(), 'e'.code.toByte(), 't'.code.toByte(),
            7, 'e'.code.toByte(), 'x'.code.toByte(), 'a'.code.toByte(), 'm'.code.toByte(), 'p'.code.toByte(), 'l'.code.toByte(), 'e'.code.toByte(),
            0,
        )
        full.write(byteArrayOf(0, target.size.toByte()))
        full.write(target)
        // RR2: A 82.23.1.7
        full.write(byteArrayOf(0xc0.toByte(), 0x0c, 0x00, 0x01, 0x00, 0x01, 0, 0, 0, 30, 0, 4, 82, 23, 1, 7))
        // RR3: A 64.44.38.251
        full.write(byteArrayOf(0xc0.toByte(), 0x0c, 0x00, 0x01, 0x00, 0x01, 0, 0, 0, 30, 0, 4, 64, 44, 38, 251.toByte()))

        val parsed = parseDnsAAnswers(full.toByteArray())
        assertEquals(listOf("82.23.1.7", "64.44.38.251"), parsed.map { it.hostAddress })
    }
}
