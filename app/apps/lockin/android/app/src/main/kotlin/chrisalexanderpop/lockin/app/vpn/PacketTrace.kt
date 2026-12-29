package chrisalexanderpop.lockin.app.vpn

import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Harness-only packet log. Off until a probe asks for one destination port.
 */
internal object PacketTrace {
    private val enabled = AtomicBoolean(false)
    private val tunUp = AtomicBoolean(false)
    private val port = AtomicInteger(0)

    fun setEnabled(on: Boolean, watchPort: Int = 0) {
        port.set(if (on) watchPort else 0)
        enabled.set(on)
    }

    fun isEnabled(): Boolean = enabled.get()

    fun watch(destPort: Int): Boolean {
        if (!enabled.get()) return false
        val wanted = port.get()
        return wanted == 0 || wanted == destPort
    }

    fun markTun(up: Boolean) {
        tunUp.set(up)
    }

    fun tunUp(): Boolean = tunUp.get()
}
