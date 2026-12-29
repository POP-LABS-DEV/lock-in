package dev.lockin.v2.harness

import android.util.Base64
import java.security.SecureRandom

internal fun dnsQuery(name: String): ByteArray = ipv4Udp(byteArrayOf(10, 7, 0, 1), 53, dnsMessage(name))

internal fun quicPacket(payload: ByteArray): ByteArray =
    ipv4Udp(byteArrayOf(203.toByte(), 0, 113, 50), 443, payload)

internal fun udp443Garbage(): ByteArray =
    ipv4Udp(byteArrayOf(203.toByte(), 0, 113, 52), 443, byteArrayOf(0, 1, 2, 3, 4))

internal fun tcp443(sni: String, dest: ByteArray): ByteArray {
    val payload = if (sni.isEmpty()) ByteArray(0) else tlsHello(sni)
    return ipv4Tcp(dest, 443, payload)
}

internal fun udpPort9(dest: ByteArray): ByteArray = ipv4Udp(dest, 9, byteArrayOf(1))

internal fun publicDest(): ByteArray = byteArrayOf(1, 2, 3, 4)

internal fun lanDest(): ByteArray = byteArrayOf(192.toByte(), 168.toByte(), 1, 20)

internal fun containsSink(packet: ByteArray): Boolean {
    val sink = byteArrayOf(203.toByte(), 0, 113, 10)
    if (packet.size < sink.size) return false
    for (index in 0..packet.size - sink.size) {
        if (packet[index] == sink[0] &&
            packet[index + 1] == sink[1] &&
            packet[index + 2] == sink[2] &&
            packet[index + 3] == sink[3]
        ) {
            return true
        }
    }
    return false
}

internal fun dnsRcode(packet: ByteArray): Int {
    if (packet.isEmpty()) return -1
    val header = (packet[0].toInt() and 0x0f) * 4
    val at = header + 8 + 3
    if (at >= packet.size) return -1
    return packet[at].toInt() and 0x0f
}

internal fun probeWgQuick(): String {
    val random = SecureRandom()
    val privateKey = ByteArray(32).also(random::nextBytes)
    val peerKey = ByteArray(32).also(random::nextBytes)
    return """
        [Interface]
        PrivateKey = ${Base64.encodeToString(privateKey, Base64.NO_WRAP)}
        Address = 10.0.0.2/32
        DNS = 10.7.0.1
        MTU = 1280

        [Peer]
        PublicKey = ${Base64.encodeToString(peerKey, Base64.NO_WRAP)}
        Endpoint = 203.0.113.8:51820
        AllowedIPs = 0.0.0.0/0
        PersistentKeepalive = 25
    """.trimIndent() + "\n"
}

private fun dnsMessage(name: String): ByteArray {
    val out = ArrayList<Byte>(64)
    byteArrayOf(0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00)
        .forEach { out += it }
    for (label in name.split('.')) {
        val bytes = label.toByteArray(Charsets.US_ASCII)
        out += bytes.size.toByte()
        bytes.forEach { out += it }
    }
    out += 0
    out += 0
    out += 1
    out += 0
    out += 1
    return out.toByteArray()
}

private fun tlsHello(sni: String): ByteArray {
    val name = sni.toByteArray(Charsets.US_ASCII)
    val sniBody = 5 + name.size
    val extTotal = 4 + sniBody
    val body = ArrayList<Byte>()
    body += 0x03
    body += 0x03
    repeat(32) { body += 0x11 }
    body += 0
    body += 0
    body += 2
    body += 0x13
    body += 0x01
    body += 1
    body += 0
    body += (extTotal shr 8).toByte()
    body += extTotal.toByte()
    body += 0
    body += 0
    body += (sniBody shr 8).toByte()
    body += sniBody.toByte()
    body += ((sniBody - 2) shr 8).toByte()
    body += (sniBody - 2).toByte()
    body += 0
    body += (name.size shr 8).toByte()
    body += name.size.toByte()
    name.forEach { body += it }
    val handshake = ArrayList<Byte>()
    handshake += 0x01
    val len = body.size
    handshake += ((len shr 16) and 0xff).toByte()
    handshake += ((len shr 8) and 0xff).toByte()
    handshake += (len and 0xff).toByte()
    body.forEach { handshake += it }
    val record = ArrayList<Byte>()
    record += 0x16
    record += 0x03
    record += 0x01
    record += (handshake.size shr 8).toByte()
    record += handshake.size.toByte()
    handshake.forEach { record += it }
    return record.toByteArray()
}

private fun ipv4Udp(dst: ByteArray, dport: Int, payload: ByteArray): ByteArray {
    val packet = ByteArray(28 + payload.size)
    packet[0] = 0x45
    val total = packet.size
    packet[2] = (total shr 8).toByte()
    packet[3] = total.toByte()
    packet[8] = 64
    packet[9] = 17
    packet[12] = 10
    packet[13] = 7
    packet[15] = 2
    dst.copyInto(packet, 16)
    writePort(packet, 20, 40_000)
    writePort(packet, 22, dport)
    val udpLen = 8 + payload.size
    packet[24] = (udpLen shr 8).toByte()
    packet[25] = udpLen.toByte()
    payload.copyInto(packet, 28)
    return packet
}

private fun ipv4Tcp(dst: ByteArray, dport: Int, payload: ByteArray): ByteArray {
    val packet = ByteArray(40 + payload.size)
    packet[0] = 0x45
    val total = packet.size
    packet[2] = (total shr 8).toByte()
    packet[3] = total.toByte()
    packet[8] = 64
    packet[9] = 6
    packet[12] = 10
    packet[13] = 7
    packet[15] = 2
    dst.copyInto(packet, 16)
    writePort(packet, 20, 40_000)
    writePort(packet, 22, dport)
    packet[32] = 0x50
    payload.copyInto(packet, 40)
    return packet
}

private fun writePort(packet: ByteArray, at: Int, port: Int) {
    packet[at] = (port shr 8).toByte()
    packet[at + 1] = port.toByte()
}
