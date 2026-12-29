package chrisalexanderpop.lockin.app.vpn

import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress

internal fun parseDirectDial(text: String): InetSocketAddress? {
    if (text.startsWith("[")) {
        val end = text.indexOf(']')
        if (end <= 1 || end + 2 >= text.length || text[end + 1] != ':') return null
        val port = text.substring(end + 2).toIntOrNull() ?: return null
        if (port !in 1..65535) return null
        val bytes = ipv6Bytes(text.substring(1, end)) ?: return null
        val address = InetAddress.getByAddress(bytes)
        if (address !is Inet6Address) return null
        return InetSocketAddress(address, port)
    }
    val colon = text.lastIndexOf(':')
    if (colon <= 0 || colon == text.lastIndex) return null
    val port = text.substring(colon + 1).toIntOrNull() ?: return null
    if (port !in 1..65535) return null
    val parts = text.substring(0, colon).split('.')
    if (parts.size != 4) return null
    val bytes = ByteArray(4)
    for (index in 0..3) {
        val number = parts[index].toIntOrNull() ?: return null
        if (number !in 0..255) return null
        bytes[index] = number.toByte()
    }
    return InetSocketAddress(InetAddress.getByAddress(bytes), port)
}

private fun ipv6Bytes(text: String): ByteArray? {
    if (text.isEmpty() || text.contains('%')) return null
    val pieces = text.split("::")
    if (pieces.size > 2) return null
    val head = ipv6Groups(pieces[0]) ?: return null
    if (pieces.size == 1) {
        if (head.size != 8) return null
        return ipv6Pack(head)
    }
    val tail = ipv6Groups(pieces[1]) ?: return null
    if (head.size + tail.size >= 8) return null
    val groups = ArrayList<Int>(8)
    groups.addAll(head)
    repeat(8 - head.size - tail.size) { groups.add(0) }
    groups.addAll(tail)
    return ipv6Pack(groups)
}

private fun ipv6Groups(text: String): List<Int>? {
    if (text.isEmpty()) return emptyList()
    val groups = text.split(':')
    val out = ArrayList<Int>(groups.size + 1)
    for ((index, group) in groups.withIndex()) {
        if (group.contains('.')) {
            if (index != groups.lastIndex) return null
            val parts = group.split('.')
            if (parts.size != 4) return null
            val bytes = IntArray(4)
            for (part in 0..3) {
                val number = parts[part].toIntOrNull() ?: return null
                if (number !in 0..255) return null
                bytes[part] = number
            }
            out.add((bytes[0] shl 8) or bytes[1])
            out.add((bytes[2] shl 8) or bytes[3])
            continue
        }
        if (group.isEmpty() || group.length > 4) return null
        val value = group.toIntOrNull(16) ?: return null
        out.add(value)
    }
    return out
}

private fun ipv6Pack(groups: List<Int>): ByteArray? {
    if (groups.size != 8) return null
    val bytes = ByteArray(16)
    for (index in groups.indices) {
        val value = groups[index]
        if (value !in 0..0xffff) return null
        bytes[index * 2] = (value shr 8).toByte()
        bytes[index * 2 + 1] = value.toByte()
    }
    return bytes
}
