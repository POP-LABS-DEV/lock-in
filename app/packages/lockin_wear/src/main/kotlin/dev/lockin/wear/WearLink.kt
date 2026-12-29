package dev.lockin.wear

import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.util.UUID

/** Phone and watch talk over one bonded Bluetooth socket. No Play services. */
object WearLink {
    val SERVICE_UUID: UUID = UUID.fromString("6b1c0e2a-4d7f-4a91-9c3e-2f8a1b0d5e77")
    const val NAME: String = "LockInWear"
    const val KIND_HR: Int = 1
    const val KIND_START: Int = 2
    const val KIND_STOP: Int = 3
    const val KIND_PAIR_REQ: Int = 4
    const val KIND_PAIR: Int = 5

    fun write(out: OutputStream, kind: Int, payload: ByteArray = byteArrayOf()) {
        val stream = DataOutputStream(out)
        stream.writeByte(kind)
        stream.writeShort(payload.size)
        stream.write(payload)
        stream.flush()
    }

    fun read(input: InputStream): Pair<Int, ByteArray>? {
        val stream = DataInputStream(input)
        val kind = stream.readUnsignedByte()
        val size = stream.readUnsignedShort()
        if (size > 64) return null
        val payload = ByteArray(size)
        stream.readFully(payload)
        return kind to payload
    }
}
