package chrisalexanderpop.lockin.app.vpn

/**
 * OpenVPN TCP carrier framing. Each packet is a 16-bit big-endian length
 * followed by that many payload bytes. [LockinVpnService] can call this
 * when a profile says `proto tcp`.
 */
internal object OpenVpnTcpCarrier {
    fun frame(payload: ByteArray): ByteArray {
        require(payload.size <= 0xffff) { "OpenVPN TCP packet is too large" }
        val framed = ByteArray(2 + payload.size)
        framed[0] = (payload.size ushr 8).toByte()
        framed[1] = payload.size.toByte()
        payload.copyInto(framed, destinationOffset = 2)
        return framed
    }

    /**
     * Pops one complete packet from [buffer].
     * Returns the payload and the unconsumed tail, or null when the length
     * prefix is still incomplete.
     */
    fun pop(buffer: ByteArray): Pair<ByteArray, ByteArray>? {
        if (buffer.size < 2) return null
        val length = ((buffer[0].toInt() and 0xff) shl 8) or (buffer[1].toInt() and 0xff)
        val total = 2 + length
        if (buffer.size < total) return null
        val packet = buffer.copyOfRange(2, total)
        val rest = buffer.copyOfRange(total, buffer.size)
        return packet to rest
    }
}
