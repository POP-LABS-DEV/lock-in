package chrisalexanderpop.lockin.app.vpn

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.lockin_ffi.ForwardSend
import java.io.DataInputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class DirectForwardTest {
    private class Resolver : DnsExchange {
        override val lastFailureDetail = ""
        val started = CountDownLatch(1)
        val closed = CountDownLatch(1)
        val returned = CountDownLatch(1)

        override fun query(spec: String, query: ByteArray, bypassCache: Boolean): ByteArray {
            started.countDown()
            try {
                if (spec == "old") closed.await(2, TimeUnit.SECONDS)
            } finally {
                returned.countDown()
            }
            return query
        }

        override fun close() = closed.countDown()
    }

    private fun send(id: ULong, port: Int, value: Int) = ForwardSend(
        flow = id,
        tcp = true,
        dest = "127.0.0.1:$port",
        bytes = byteArrayOf(value.toByte()),
    )

    @Test
    fun failedDialResetsOnceAndNeverRedialsBeforeRelease() {
        val attempts = AtomicInteger()
        val ready = CountDownLatch(1)
        val relay = DirectForward(1, {
            attempts.incrementAndGet()
            throw java.io.IOException("protection failed")
        }, { false }, ready::countDown)
        try {
            relay.dispatch(List(50) { send(1UL, 1, 42) })
            assertTrue(ready.await(2, TimeUnit.SECONDS))
            assertEquals(1UL, relay.pollReset())
            relay.dispatch(listOf(send(1UL, 1, 42)))
            assertNull(relay.pollReset())
            assertEquals(1, attempts.get())
            relay.release(1UL)
            assertFalse(relay.hasActiveFlows())
            relay.dispatch(listOf(send(2UL, 0, 9)))
            assertEquals(2UL, relay.pollReset())
        } finally {
            relay.close()
        }
    }

    @Test
    fun failedUdpDialResetsOnceAndNeverRedialsBeforeRelease() {
        val attempts = AtomicInteger()
        val ready = CountDownLatch(1)
        val relay = DirectForward(1, { false }, {
            attempts.incrementAndGet()
            false
        }, ready::countDown)
        val datagram = ForwardSend(
            flow = 3UL,
            tcp = false,
            dest = "127.0.0.1:9",
            bytes = byteArrayOf(7),
        )
        try {
            relay.dispatch(listOf(datagram))
            assertTrue(ready.await(2, TimeUnit.SECONDS))
            var reset: ULong? = null
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(2)
            while (reset == null && System.nanoTime() < deadline) {
                reset = relay.pollReset()
                if (reset == null) Thread.sleep(10)
            }
            assertEquals(3UL, reset)
            relay.dispatch(listOf(datagram))
            assertNull(relay.pollReset())
            assertEquals(1, attempts.get())
            relay.release(3UL)
            assertFalse(relay.hasActiveFlows())
        } finally {
            relay.close()
        }
    }

    @Test
    fun handoverCancelsInFlightDialAndCannotEnqueueAnOldReset() {
        val started = CountDownLatch(1)
        val finish = CountDownLatch(1)
        val returned = CountDownLatch(1)
        lateinit var dialing: Socket
        val relay = DirectForward(1, {
            dialing = it
            started.countDown()
            try {
                finish.await(2, TimeUnit.SECONDS)
            } finally {
                returned.countDown()
            }
            false
        }, { false })
        try {
            relay.dispatch(listOf(send(4UL, 1, 9)))
            assertTrue(started.await(2, TimeUnit.SECONDS))
            assertEquals(listOf(4UL), relay.close())
            assertTrue(dialing.isClosed)
            assertTrue(returned.await(2, TimeUnit.SECONDS))
            assertNull(relay.pollReset())
            assertFalse(relay.hasActiveFlows())
            assertTrue(relay.close().isEmpty())
        } finally {
            finish.countDown()
            relay.close()
        }
    }

    @Test
    fun handoverDiscardsOldDnsAndDownloadWhileFreshQueriesStillComplete() {
        val wifi = Resolver()
        val old = DirectForward(1, { true }, { true }, dnsTransport = wifi)
        val cell = Resolver()
        val ready = CountDownLatch(1)
        val current = DirectForward(1, { true }, { true }, ready::countDown, cell)
        try {
            old.submitDns(1UL, "old", byteArrayOf(1))
            assertTrue(wifi.started.await(2, TimeUnit.SECONDS))
            ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
                server.soTimeout = 2_000
                old.dispatch(listOf(send(2UL, server.localPort, 77)))
                server.accept().use { peer ->
                    peer.soTimeout = 2_000
                    assertEquals(77, peer.getInputStream().read())
                    peer.getOutputStream().write(ByteArray(16_384))
                    assertEquals(listOf(2UL), old.close())
                }
            }
            assertTrue(wifi.returned.await(2, TimeUnit.SECONDS))
            current.submitDns(1UL, "new", byteArrayOf(2))
            assertTrue(ready.await(2, TimeUnit.SECONDS))
            assertArrayEquals(byteArrayOf(2), current.pollDns()!!.second)
            assertNull(old.pollDns())
            assertNull(old.inbound.poll(0))
            assertNull(current.pollReset())
        } finally {
            old.close()
            current.close()
        }
    }

    @Test
    fun loopbackPreservesWriteOrderAndRemoteEofBehindRefusedTail() {
        val ready = CountDownLatch(2)
        val relay = DirectForward(1, { true }, { true }, ready::countDown)
        try {
            ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { server ->
                server.soTimeout = 2_000
                relay.dispatch(List(20) { send(7UL, server.localPort, it) })
                server.accept().use { peer ->
                    peer.soTimeout = 2_000
                    val request = ByteArray(20)
                    DataInputStream(peer.getInputStream()).readFully(request)
                    assertArrayEquals(ByteArray(20) { it.toByte() }, request)
                    peer.getOutputStream().write(42)
                    peer.shutdownOutput()
                    assertTrue(ready.await(2, TimeUnit.SECONDS))
                    val response = relay.inbound.poll(0)!!
                    assertArrayEquals(byteArrayOf(42), response.bytes)
                    relay.inbound.complete(response, 0, 0)
                    assertNull(relay.inbound.poll(1))
                    relay.inbound.complete(relay.inbound.poll(4)!!, 1, 4)
                    assertTrue(relay.inbound.poll(4)!!.bytes.isEmpty())
                    relay.release(7UL)
                    assertNull(relay.inbound.poll(5))
                    assertNull(relay.pollReset())
                }
            }
        } finally {
            relay.close()
        }
    }
}
