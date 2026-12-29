package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream

class DnsTransportTest {

    private fun dnsQuery(txId: Int, qname: List<String>, qtype: Int = 1): ByteArray {
        val out = ArrayList<Byte>()
        out.add(((txId ushr 8) and 0xff).toByte())
        out.add((txId and 0xff).toByte())
        out.add(0x01); out.add(0x00) // RD=1
        out.add(0x00); out.add(0x01) // QDCOUNT=1
        out.add(0x00); out.add(0x00) // ANCOUNT=0
        out.add(0x00); out.add(0x00) // NSCOUNT=0
        out.add(0x00); out.add(0x00) // ARCOUNT=0
        for (label in qname) {
            out.add(label.length.toByte())
            for (ch in label) out.add(ch.code.toByte())
        }
        out.add(0x00)
        out.add(((qtype ushr 8) and 0xff).toByte())
        out.add((qtype and 0xff).toByte())
        out.add(0x00); out.add(0x01) // QCLASS=IN
        return out.toByteArray()
    }

    @Test
    fun secondaryIpPairsKnownProviders() {
        assertEquals("94.140.15.15", DnsTransport.secondaryIpFor("94.140.14.14"))
        assertEquals("94.140.14.14", DnsTransport.secondaryIpFor("94.140.15.15"))
        assertEquals("1.0.0.1", DnsTransport.secondaryIpFor("1.1.1.1"))
        assertEquals("8.8.4.4", DnsTransport.secondaryIpFor("8.8.8.8"))
        assertEquals("149.112.112.112", DnsTransport.secondaryIpFor("9.9.9.9"))
        assertNull(DnsTransport.secondaryIpFor("192.0.2.1"))
    }

    @Test
    fun parseIpv4RejectsMalformedAddresses() {
        val ok = DnsTransport.parseIpv4("94.140.14.14")
        assertNotNull(ok)
        assertEquals("94.140.14.14", ok!!.hostAddress)
        assertNull(DnsTransport.parseIpv4("94.140.14"))
        assertNull(DnsTransport.parseIpv4("94.140.14.256"))
        assertNull(DnsTransport.parseIpv4("dns.adguard-dns.com"))
    }

    @Test
    fun validDnsAnswerChecksResponseBitAndRcode() {
        val noError = ByteArray(16).apply { this[2] = 0x81.toByte(); this[3] = 0x80.toByte() }
        val nxDomain = ByteArray(16).apply { this[2] = 0x81.toByte(); this[3] = 0x83.toByte() }
        val servFail = ByteArray(16).apply { this[2] = 0x81.toByte(); this[3] = 0x82.toByte() }
        val queryNotAnswer = ByteArray(16).apply { this[2] = 0x01; this[3] = 0x00 }

        assertTrue(DnsTransport.validDnsAnswer(noError))
        assertTrue(DnsTransport.validDnsAnswer(nxDomain))
        assertFalse(DnsTransport.validDnsAnswer(servFail))
        assertFalse(DnsTransport.validDnsAnswer(queryNotAnswer))
        assertFalse(DnsTransport.validDnsAnswer(ByteArray(8)))
        assertFalse(DnsTransport.validDnsAnswer(null))
    }

    @Test
    fun cacheKeyNormalizesCaseAndIgnoresTransactionId() {
        val spec = "doh 1.1.1.1 cloudflare-dns.com /dns-query"
        val q1 = dnsQuery(0x1111, listOf("Example", "COM"), qtype = 1)
        val q2 = dnsQuery(0x6abc, listOf("example", "com"), qtype = 1)
        val qAaaa = dnsQuery(0x6abc, listOf("example", "com"), qtype = 28)

        val k1 = DnsTransport.cacheKeyOf(spec, q1)
        val k2 = DnsTransport.cacheKeyOf(spec, q2)
        val kAaaa = DnsTransport.cacheKeyOf(spec, qAaaa)
        assertNotNull(k1)
        assertEquals(k1, k2)
        assertNotEquals(k1, kAaaa)
    }

    @Test
    fun readHttpHandlesContentLengthChunkedCloseAndEof() {
        val transport = DnsTransport()
        val payload = ByteArray(20) { (it + 1).toByte() }

        // 1. Content-Length with HTTP/1.1 keep-alive
        val keepAliveBytes = (
            "HTTP/1.1 200 OK\r\n" +
                "Content-Type: application/dns-message\r\n" +
                "Content-Length: ${payload.size}\r\n\r\n"
            ).toByteArray(Charsets.ISO_8859_1) + payload
        val resKeepAlive = transport.readHttp(ByteArrayInputStream(keepAliveBytes))
        assertNotNull(resKeepAlive)
        assertTrue(resKeepAlive!!.keepAlive)
        assertArrayEquals(payload, resKeepAlive.body)

        // 2. Transfer-Encoding: chunked across multiple chunks
        val partA = payload.copyOfRange(0, 7)
        val partB = payload.copyOfRange(7, payload.size)
        val chunkedBytes = (
            "HTTP/1.1 200 OK\r\n" +
                "Transfer-Encoding: chunked\r\n" +
                "Connection: keep-alive\r\n\r\n" +
                "${partA.size.toString(16)}\r\n"
            ).toByteArray(Charsets.ISO_8859_1) + partA +
            "\r\n${partB.size.toString(16)};ext=1\r\n".toByteArray(Charsets.ISO_8859_1) + partB +
            "\r\n0\r\nX-Trailer: ok\r\n\r\n".toByteArray(Charsets.ISO_8859_1)
        val resChunked = transport.readHttp(ByteArrayInputStream(chunkedBytes))
        assertNotNull(resChunked)
        assertTrue(resChunked!!.keepAlive)
        assertArrayEquals(payload, resChunked.body)

        // 3. Connection: close disables keepAlive
        val closeBytes = (
            "HTTP/1.1 200 OK\r\n" +
                "Connection: close\r\n" +
                "Content-Length: ${payload.size}\r\n\r\n"
            ).toByteArray(Charsets.ISO_8859_1) + payload
        val resClose = transport.readHttp(ByteArrayInputStream(closeBytes))
        assertNotNull(resClose)
        assertFalse(resClose!!.keepAlive)
        assertArrayEquals(payload, resClose.body)

        // 4. EOF-delimited body without Content-Length
        val eofBytes = "HTTP/1.1 200 OK\r\n\r\n".toByteArray(Charsets.ISO_8859_1) + payload
        val resEof = transport.readHttp(ByteArrayInputStream(eofBytes))
        assertNotNull(resEof)
        assertFalse(resEof!!.keepAlive)
        assertArrayEquals(payload, resEof.body)

        // 5. Non-200 status rejected
        val errBytes = "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 4\r\n\r\noops"
            .toByteArray(Charsets.ISO_8859_1)
        assertNull(transport.readHttp(ByteArrayInputStream(errBytes)))
    }

    @Test
    fun crossProviderFallbacksExcludeSelfAndProvideAlternatePins() {
        val adguard = DnsTransport.crossProviderFallbacksFor("94.140.14.14")
        assertTrue(adguard.any { it.first == "1.1.1.1" })
        assertTrue(adguard.any { it.first == "9.9.9.9" })
        assertFalse(adguard.any { it.first == "94.140.14.14" })

        val cloudflare = DnsTransport.crossProviderFallbacksFor("1.1.1.1")
        assertTrue(cloudflare.any { it.first == "94.140.14.14" })
        assertTrue(cloudflare.any { it.first == "9.9.9.9" })
        assertFalse(cloudflare.any { it.first == "1.1.1.1" })
    }

    @Test
    fun udpFailoverRetriesPrimaryThenSecondaryAndFallbacks() {
        val transport = DnsTransport()
        val ordered = transport.udpSpecsForFailover(listOf("162.252.172.57", "162.252.172.58", "bad"))
        assertEquals(
            listOf("162.252.172.57", "162.252.172.57", "162.252.172.58", "94.140.14.15", "1.1.1.1"),
            ordered,
        )
    }
}
